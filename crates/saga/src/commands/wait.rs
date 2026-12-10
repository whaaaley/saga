use crate::Outcome;
use crate::format::include;
use crate::output::warn;
use crate::trust::request;
use crate::trust::sign::NO_STATE_FOLDER;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// A hold left unanswered this long ends the wait, so a forgotten request leaves no process behind.
const WAIT_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);

// Records every decision in the ledger as reported to the agent, so a later wait wakes only on presses made since.
pub(crate) fn mark_reported() {
  let Some(state) = request::project_state_folder() else { return };
  let finished = ledger_ids(&state.join("decided")).into_iter().filter(|id| request::read_decision(id).is_some_and(|decision| decision.done));
  let ids: Vec<String> = finished.collect();
  if let Err(problem) = record_reported(&state, &ids) {
    warn::warn(problem);
  }
}

// Adds `ids` to the decisions reported to the agent under the project's report lock, keeping every id already there,
// so a wake and a command reporting at once never drop each other's ids.
fn record_reported(state: &Path, ids: &[String]) -> Result<(), String> {
  if ids.is_empty() {
    return Ok(());
  }
  let lock_path = state.join("reported.lock");
  let lock = fs::File::create(&lock_path).map_err(|error| format!("cannot open {}: {}", lock_path.display(), error))?;
  lock.lock().map_err(|error| format!("cannot lock {}: {}", lock_path.display(), error))?;
  let path = state.join("reported");
  let text = match fs::read_to_string(&path) {
    Ok(text) => text,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
    Err(error) => return Err(format!("cannot read {}: {}", path.display(), error)),
  };
  let mut all: Vec<String> = text.lines().filter(|line| !line.is_empty()).map(String::from).collect();
  let known: HashSet<String> = all.iter().cloned().collect();
  all.extend(ids.iter().filter(|id| !known.contains(*id)).cloned());
  // The list is renamed into place whole, so a wait reading it never sees half of it.
  let partial = state.join("reported.partial");
  fs::write(&partial, all.join("\n")).map_err(|error| format!("cannot write {}: {}", partial.display(), error))?;
  fs::rename(&partial, &path).map_err(|error| format!("cannot write {}: {}", path.display(), error))
}

// A session id names its lock file, so it may hold only letters, digits and dashes.
pub(crate) fn wait(session: Option<&str>) -> Outcome {
  let state = request::project_state_folder().ok_or(NO_STATE_FOLDER)?;
  // One session's waits share a lock held for the whole wait, so a second Stop of the same session adds no waiter.
  let _held = match session {
    Some(session) => match hold_session(&state, session)? {
      Some(held) => Some(held),
      None => return Ok(0),
    },
    None => None,
  };
  let folder = state.join("decided");
  fs::create_dir_all(&folder).map_err(|error| format!("cannot create {}: {}", folder.display(), error))?;
  let watch = watch_folder(&folder)?;
  // Every tool's requests, saga's own included, are read as the files each writes, so one wait covers them all.
  let mut tracked = filed_requests();
  let mut watched = HashMap::new();
  watch_requests(&watch, &tracked, &mut watched);
  // Earlier means reported to the agent by a command it ran, so a press made before this wait started, as while the
  // agent was still finishing its turn, still wakes it.
  let earlier: HashSet<String> = fs::read_to_string(state.join("reported")).unwrap_or_default().lines().map(String::from).collect();
  // A press finishing after the snapshot retires its request, so the requests are read first and the ledger after, and
  // a press finishing after either read is still caught by the ledger read or the watch.
  let pending = !tracked.is_empty();
  if woken(&folder, &earlier) {
    return Ok(2);
  }
  if !pending {
    return Ok(0);
  }
  println!("waiting for the user's press");
  let deadline = Instant::now() + WAIT_TIMEOUT;
  loop {
    let current = filed_requests();
    if woken(&folder, &earlier) || answered(&tracked, &current) {
      return Ok(2);
    }
    // A request filed after the wait started is tracked from the read that first sees it, so its answer wakes too, and a
    // request replaced under a new id is tracked by its new file.
    tracked = current;
    watch_requests(&watch, &tracked, &mut watched);
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
      return Ok(0);
    }
    // A request filed and answered between two reads leaves only its events, so one gone by the time they are read
    // was answered in that gap.
    let gone = next_change(&watch, left, &watched).into_iter().find(|path| !path.exists() && !tracked.contains_key(path));
    if let Some(path) = gone {
      if woken(&folder, &earlier) {
        return Ok(2);
      }
      let tool = path.parent().and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
      eprintln!("the user answered a request of {}", tool);
      eprintln!("hint: saga current shows what to do next");
      return Ok(2);
    }
  }
}

// Watches the project's request folder for new tool folders, and each tool folder for requests filed and removed.
fn watch_requests(watch: &OwnedFd, tracked: &HashMap<PathBuf, Filed>, watched: &mut HashMap<i32, PathBuf>) {
  let Some(saga_folder) = request::request_folder() else { return };
  let mut folders: Vec<PathBuf> = tracked.keys().filter_map(|path| path.parent().map(Path::to_path_buf)).collect();
  if let Some(project) = saga_folder.parent() {
    folders.push(project.to_path_buf());
    folders.extend(fs::read_dir(project).into_iter().flatten().flatten().map(|tool| tool.path()));
  }
  for folder in folders {
    if watched.values().any(|known| *known == folder) {
      continue;
    }
    let events = libc::IN_CREATE | libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_DELETE | libc::IN_MOVED_FROM;
    if let Ok(descriptor) = add_watch(watch, &folder, events) {
      watched.insert(descriptor, folder);
    }
  }
}

// Whether a path names a filed request, `<id>.toml` with a hex id, so a temporary file a tool renames into place is
// never taken for a request that left.
fn request_file(path: &Path) -> bool {
  let Some(name) = path.file_name().and_then(|name| name.to_str()) else { return false };
  name.strip_suffix(".toml").is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

// A request, as its file names it.
struct Filed {
  tool: String,
  kind: String,
  title: String,
}

// Every request any tool filed for this project, by its file, saga's folder among them.
fn filed_requests() -> HashMap<PathBuf, Filed> {
  let mut found = HashMap::new();
  let Some(saga_folder) = request::request_folder() else { return found };
  let Some(project) = saga_folder.parent() else { return found };
  let Ok(tools) = fs::read_dir(project) else { return found };
  for tool in tools.flatten() {
    let Ok(files) = fs::read_dir(tool.path()) else { continue };
    for path in files.flatten().map(|file| file.path()).filter(|path| request_file(path)) {
      // A request removed between the listing and its read is left out, so the read before it keeps its title.
      let Ok(text) = fs::read_to_string(&path) else { continue };
      let Ok(table) = text.parse::<toml::Table>() else { continue };
      let text = |key: &str| table.get(key).and_then(|value| value.as_str()).unwrap_or_default().to_string();
      let request = Filed {
        tool: text("tool"),
        kind: text("kind"),
        title: text("title"),
      };
      found.insert(path, request);
    }
  }
  found
}

// Whether a request that waited at the start has left its folder, answered or withdrawn,, printing what the user answered.
fn answered(tracked: &HashMap<PathBuf, Filed>, current: &HashMap<PathBuf, Filed>) -> bool {
  // A request replaced under a new id, as saga files one again when its binding changes, still waits.
  let fresh: Vec<&Filed> = current.iter().filter(|(path, _)| !tracked.contains_key(*path)).map(|(_, request)| request).collect();
  let replaced = |request: &Filed| fresh.iter().any(|now| now.tool == request.tool && now.kind == request.kind && now.title == request.title);
  let left = tracked.iter().filter(|(path, _)| !current.contains_key(*path)).map(|(_, request)| request);
  let Some(request) = left.into_iter().find(|request| !replaced(request)) else { return false };
  eprintln!("the user answered the {} request of {}: {}", request.kind, request.tool, request.title);
  eprintln!("hint: saga current shows what to do next");
  true
}

// Takes the session's wait lock without blocking, none when another wait of the session holds it.
fn hold_session(state: &Path, session: &str) -> Result<Option<fs::File>, String> {
  let named = !session.is_empty() && session.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
  if !named {
    return Err(String::from("--session takes an id of letters, digits and dashes"));
  }
  let folder = state.join("waits");
  fs::create_dir_all(&folder).map_err(|error| format!("cannot create {}: {}", folder.display(), error))?;
  let path = folder.join(format!("{}.lock", session));
  let file = fs::File::create(&path).map_err(|error| format!("cannot open {}: {}", path.display(), error))?;
  match file.try_lock() {
    Ok(()) => Ok(Some(file)),
    Err(fs::TryLockError::WouldBlock) => Ok(None),
    Err(fs::TryLockError::Error(error)) => Err(format!("cannot lock {}: {}", path.display(), error)),
  }
}

// Whether a decision finished since the snapshot, printing what the user pressed when one has.
fn woken(folder: &Path, earlier: &HashSet<String>) -> bool {
  let fresh = ledger_ids(folder).into_iter().filter(|id| !earlier.contains(id)).filter_map(|id| request::read_decision(&id));
  let Some(decision) = fresh.into_iter().find(|decision| decision.done) else { return false };
  // The wake itself reports the press, so an agent that answers it without running a reporting command is not woken
  // by the same press at its next stop.
  if let Some(state) = folder.parent()
    && let Err(problem) = record_reported(state, std::slice::from_ref(&decision.id))
  {
    warn::warn(problem);
  }
  let pressed = format!("the user pressed {} on the {} request of {}", decision.answer, decision.kind, decision.saga);
  if decision.stale.is_empty() {
    eprintln!("{}", pressed);
  } else {
    eprintln!("{}, which changed nothing: {}", pressed, decision.stale);
  }
  eprintln!("hint: saga current --saga {} shows what to do next", decision.saga);
  true
}

fn ledger_ids(folder: &Path) -> HashSet<String> {
  let Ok(entries) = fs::read_dir(folder) else { return HashSet::new() };
  entries.flatten().map(|entry| include::stem(&entry.path().to_string_lossy())).collect()
}

fn watch_folder(folder: &Path) -> Result<OwnedFd, String> {
  // SAFETY: inotify_init1 takes only flags and returns a new descriptor or -1.
  let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
  if raw < 0 {
    return Err(String::from("cannot watch the decided ledger"));
  }
  // SAFETY: raw is a fresh descriptor this function alone owns.
  let fd = unsafe { OwnedFd::from_raw_fd(raw) };
  add_watch(&fd, folder, libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO)?;
  Ok(fd)
}

fn add_watch(fd: &OwnedFd, folder: &Path, events: u32) -> Result<i32, String> {
  let path = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).map_err(|error| error.to_string())?;
  // SAFETY: fd is open and path is a NUL-terminated string that outlives the call.
  let added = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), events) };
  if added < 0 {
    return Err(format!("cannot watch {}", folder.display()));
  }
  Ok(added)
}

// Blocks until a watched folder changes or `left` runs out, returning each request file the events name in a request
// folder, since the ledger and the requests are read again either way.
fn next_change(fd: &OwnedFd, left: Duration, watched: &HashMap<i32, PathBuf>) -> Vec<PathBuf> {
  let mut poll = libc::pollfd {
    fd: fd.as_raw_fd(),
    events: libc::POLLIN,
    revents: 0,
  };
  let millis = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
  // SAFETY: poll reads one valid pollfd for the length given.
  let ready = unsafe { libc::poll(&mut poll, 1, millis) };
  let mut named = Vec::new();
  if ready <= 0 {
    return named;
  }
  let mut buffer = [0u8; 4096];
  // SAFETY: the buffer is writable for its whole length.
  let read = unsafe { libc::read(fd.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
  let Ok(read) = usize::try_from(read) else { return named };
  let header = std::mem::size_of::<libc::inotify_event>();
  let mut offset = 0;
  while offset + header <= read {
    let [d0, d1, d2, d3] = [buffer[offset], buffer[offset + 1], buffer[offset + 2], buffer[offset + 3]];
    let descriptor = i32::from_ne_bytes([d0, d1, d2, d3]);
    let [l0, l1, l2, l3] = [buffer[offset + 12], buffer[offset + 13], buffer[offset + 14], buffer[offset + 15]];
    let length = usize::try_from(u32::from_ne_bytes([l0, l1, l2, l3])).unwrap_or(0);
    let end = (offset + header + length).min(read);
    let name = buffer[offset + header..end].split(|byte| *byte == 0).next().unwrap_or_default();
    let name = String::from_utf8_lossy(name);
    if let Some(folder) = watched.get(&descriptor)
      && request_file(&folder.join(name.as_ref()))
    {
      named.push(folder.join(name.as_ref()));
    }
    offset = end;
  }
  named
}

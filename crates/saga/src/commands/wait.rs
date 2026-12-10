use crate::Outcome;
use crate::format::include;
use crate::output::warn;
use crate::trust::request;
use crate::trust::sign::NO_STATE_FOLDER;
use std::collections::HashSet;
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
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
  // Earlier means reported to the agent by a command it ran, so a press made before this wait started, as while the
  // agent was still finishing its turn, still wakes it.
  let earlier: HashSet<String> = fs::read_to_string(state.join("reported")).unwrap_or_default().lines().map(String::from).collect();
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  // A press finishing after the snapshot retires its request, so the requests are read first and the ledger after, and
  // a press finishing after either read is still caught by the ledger read or the watch.
  let pending = request::filed_requests().iter().any(|(_, file)| file.project == project);
  if woken(&folder, &earlier) {
    return Ok(2);
  }
  if !pending {
    return Ok(0);
  }
  println!("waiting for the user's press");
  let deadline = Instant::now() + WAIT_TIMEOUT;
  loop {
    if woken(&folder, &earlier) {
      return Ok(2);
    }
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
      return Ok(0);
    }
    next_change(&watch, left);
  }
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
  let path = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).map_err(|error| error.to_string())?;
  // SAFETY: fd is open and path is a NUL-terminated string that outlives the call.
  let added = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO) };
  if added < 0 {
    return Err(format!("cannot watch {}", folder.display()));
  }
  Ok(fd)
}

// Blocks until the ledger changes or `left` runs out, draining the events, since the ledger is read again either way.
fn next_change(fd: &OwnedFd, left: Duration) {
  let mut poll = libc::pollfd {
    fd: fd.as_raw_fd(),
    events: libc::POLLIN,
    revents: 0,
  };
  let millis = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
  // SAFETY: poll reads one valid pollfd for the length given.
  let ready = unsafe { libc::poll(&mut poll, 1, millis) };
  if ready > 0 {
    let mut buffer = [0u8; 4096];
    // SAFETY: the buffer is writable for its whole length.
    unsafe { libc::read(fd.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
  }
}

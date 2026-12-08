use crate::Outcome;
use crate::format::include;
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
  let _ = fs::write(state.join("reported"), ids.join("\n"));
}

pub(crate) fn wait() -> Outcome {
  let state = request::project_state_folder().ok_or(NO_STATE_FOLDER)?;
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

// Whether a decision finished since the snapshot, printing what the user pressed when one has.
fn woken(folder: &Path, earlier: &HashSet<String>) -> bool {
  let fresh = ledger_ids(folder).into_iter().filter(|id| !earlier.contains(id)).filter_map(|id| request::read_decision(&id));
  let Some(decision) = fresh.into_iter().find(|decision| decision.done) else { return false };
  eprintln!("the user pressed {} on the {} request of {}", decision.answer, decision.kind, decision.saga);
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

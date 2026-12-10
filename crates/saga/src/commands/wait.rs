use crate::Outcome;
use crate::output::warn;
use crate::trust::request;
use crate::trust::sign::NO_STATE_FOLDER;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::time::{Duration, Instant};

// A hold left unanswered this long ends the wait, so a forgotten request leaves no process behind.
const WAIT_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);

const STREAM: &str = "presses.log";

pub(crate) fn wait(session: Option<&str>) -> Outcome {
  let state = request::project_state_folder().ok_or(NO_STATE_FOLDER)?;
  fs::create_dir_all(&state).map_err(|error| format!("cannot create {}: {}", state.display(), error))?;
  // One session's waits share a lock held for the whole wait, so a second Stop of the same session adds no waiter.
  let _held = match session {
    Some(session) => match hold_session(&state, session)? {
      Some(held) => Some(held),
      None => return Ok(0),
    },
    None => None,
  };
  // The watch is placed before the stream's end is read, so a press landing between the two still wakes the wait.
  let watch = watch_folder(&state)?;
  let stream = state.join(STREAM);
  let cursor_path = session.map(|session| state.join("waits").join(format!("{}.cursor", session)));
  let mut cursor = match &cursor_path {
    Some(path) => match fs::read_to_string(path) {
      Ok(text) => text.trim().parse::<u64>().map_err(|_| format!("{} holds no byte offset", path.display()))?,
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
        let end = stream_end(&stream);
        save_cursor(path, end);
        end
      }
      Err(error) => return Err(format!("cannot read {}: {}", path.display(), error)),
    },
    None => stream_end(&stream),
  };
  let deadline = Instant::now() + WAIT_TIMEOUT;
  let mut announced = false;
  loop {
    if let Some(press) = next_press(&stream, &mut cursor) {
      if let Some(path) = &cursor_path {
        save_cursor(path, cursor);
      }
      eprintln!("{}", press);
      eprintln!("hint: saga current shows what to do next");
      return Ok(2);
    }
    if let Some(path) = &cursor_path {
      save_cursor(path, cursor);
    }
    if !announced {
      println!("waiting for the user's press");
      announced = true;
    }
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
      return Ok(0);
    }
    next_change(&watch, left);
  }
}

fn stream_end(stream: &Path) -> u64 {
  fs::metadata(stream).map(|metadata| metadata.len()).unwrap_or(0)
}

fn save_cursor(path: &Path, cursor: u64) {
  let partial = path.with_extension("cursor.partial");
  let saved = fs::write(&partial, cursor.to_string()).and_then(|()| fs::rename(&partial, path));
  if let Err(error) = saved {
    warn::warn(format!("cannot write {}: {}", path.display(), error));
  }
}

// Reads complete lines past `cursor`, moving it past each, and returns the first press as the agent is told it,
// skipping with a warning any line that does not hold seven fields.
fn next_press(stream: &Path, cursor: &mut u64) -> Option<String> {
  let mut file = fs::File::open(stream).ok()?;
  file.seek(SeekFrom::Start(*cursor)).ok()?;
  let mut bytes = Vec::new();
  file.read_to_end(&mut bytes).ok()?;
  let mut start = 0;
  while let Some(offset) = bytes[start..].iter().position(|&byte| byte == b'\n') {
    let line = String::from_utf8_lossy(&bytes[start..start + offset]).into_owned();
    start += offset + 1;
    *cursor += u64::try_from(offset + 1).unwrap_or(u64::MAX);
    let fields: Vec<&str> = line.split('\t').collect();
    let [_, tool, _, kind, title, answer, outcome] = fields.as_slice() else {
      warn::warn(format!("skipped a press stream line without seven fields: {}", line));
      continue;
    };
    let pressed = format!("the user pressed {} on the {} request of {}: {}", answer, kind, tool, title);
    return Some(match *outcome {
      "acted" => pressed,
      "stale" => format!("{}, which was stale", pressed),
      "dismissed" => format!("{}, which was dismissed", pressed),
      failed => format!("{}, which {}", pressed, failed),
    });
  }
  None
}

// Takes the session's wait lock without blocking, none when another wait of the session holds it.
fn hold_session(state: &Path, session: &str) -> Result<Option<fs::File>, String> {
  // A session id names its lock and cursor files, so it may hold only letters, digits and dashes.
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

fn watch_folder(folder: &Path) -> Result<OwnedFd, String> {
  // SAFETY: inotify_init1 takes only flags and returns a new descriptor or -1.
  let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
  if raw < 0 {
    return Err(String::from("cannot watch the press stream"));
  }
  // SAFETY: raw is a fresh descriptor this function alone owns.
  let fd = unsafe { OwnedFd::from_raw_fd(raw) };
  let path = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).map_err(|error| error.to_string())?;
  let events = libc::IN_MODIFY | libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE;
  // SAFETY: fd is open and path is a NUL-terminated string that outlives the call.
  let added = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), events) };
  if added < 0 {
    return Err(format!("cannot watch {}", folder.display()));
  }
  Ok(fd)
}

// Blocks until the state folder changes or `left` runs out, draining the events, since the stream is read again either way.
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

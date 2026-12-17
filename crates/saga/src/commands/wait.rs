use crate::Outcome;
use crate::gates::process;
use crate::output::{print, warn};
use crate::progression::progress;
use crate::state::store;
use crate::state::types::Lifecycle;
use crate::trust::request;
use crate::trust::sign::NO_STATE_FOLDER;
use anyhow::Context;
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// A hold left unanswered this long ends the wait, so a forgotten request leaves no process behind.
const WAIT_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);

// One command's several state writes land within this, so the wait reads the state once they settle.
const WAIT_SETTLE: Duration = Duration::from_millis(50);

const STREAM: &str = "presses.log";

// A step the agent acts on: its saga, run, entry id and place, fix, round and attempt count, so renumbering is no new
// step while a restart, a new fix, a new round or a failed check handing the step back is.
type Step = (String, u64, String, usize, Option<usize>, usize, usize);

pub(crate) fn wait(session: Option<&str>) -> Outcome {
  let state = request::project_state_folder().ok_or(NO_STATE_FOLDER).map_err(anyhow::Error::msg)?;
  fs::create_dir_all(&state).with_context(|| format!("cannot create {}", state.display()))?;
  let owned = session.map(|session| take_session(&state, session)).transpose()?;
  // The watches are placed before anything is read, so a change landing between the two still wakes the wait.
  let mut watch = Watch::new(&state)?;
  let stream = state.join(STREAM);
  let cursor_path = session.map(|session| state.join("waits").join(format!("{}.cursor", session)));
  let mut cursor = match &cursor_path {
    Some(path) => match fs::read_to_string(path) {
      Ok(text) => text.trim().parse::<u64>().map_err(|_| format!("{} holds no byte offset", path.display())).map_err(anyhow::Error::msg)?,
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
        let end = stream_end(&stream);
        save_cursor(path, end);
        end
      }
      Err(error) => return Err(anyhow::anyhow!("cannot read {}: {}", path.display(), error)),
    },
    None => stream_end(&stream),
  };
  let before = actionable();
  let deadline = Instant::now() + WAIT_TIMEOUT;
  let mut pressed: Option<String> = None;
  let mut acted: Option<String> = None;
  let mut saved = cursor;
  println!("waiting for a step to act on");
  loop {
    if owned.as_ref().is_some_and(|owned| !owned.still_ours()) {
      return Ok(0);
    }
    while let Some(press) = next_press(&stream, &mut cursor) {
      acted = if press.acted { Some(press.told.clone()) } else { acted };
      pressed = Some(press.told);
    }
    // The cursor file sits in a watched folder, so it is written only when it moves, or each write would wake the loop.
    cursor_path.as_ref().filter(|_| cursor != saved).inspect(|path| save_cursor(path, cursor));
    saved = cursor;
    let fresh: BTreeSet<String> = actionable().difference(&before).map(|step| step.0.clone()).collect();
    if let Some(woken) = wake(fresh, acted.clone(), pressed.clone(), || store::started().unwrap_or_default()) {
      if let Some(press) = woken.press {
        println!("{}", press);
      }
      for (index, name) in woken.sagas.iter().enumerate() {
        print!("{}", if index > 0 { "\n" } else { "" });
        let (saga, state) = store::load(name)?;
        print::print_saga(&saga, &state, name)?;
      }
      eprintln!("hint: saga current shows what to do next");
      return Ok(2);
    }
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
      return Ok(0);
    }
    watch.next_change(left);
  }
}

// What a wake prints: the press line above, and the sagas whose blocks follow, sorted by name.
#[derive(Debug, PartialEq)]
struct Woken {
  press: Option<String>,
  sagas: BTreeSet<String>,
}

// Decides whether a read wakes the wait. A new step the agent acts on wakes it with that step's sagas, named under the
// last press read; an acted press wakes it even with no new step, as a Reject or a config Accept leaves, or no saga at
// all, as the last saga's Drop leaves, with every started saga, since a press line names none, named under the acted
// press rather than any later line that decided nothing.
fn wake(fresh: BTreeSet<String>, acted: Option<String>, pressed: Option<String>, started: impl FnOnce() -> Vec<String>) -> Option<Woken> {
  match acted {
    Some(press) => Some(Woken {
      press: Some(press),
      sagas: started().into_iter().collect(),
    }),
    None if !fresh.is_empty() => Some(Woken { press: pressed, sagas: fresh }),
    None => None,
  }
}

// Every step of a started saga the agent acts on now: an active step no check, build or review of runs.
fn actionable() -> BTreeSet<Step> {
  let mut steps = BTreeSet::new();
  for name in store::started().unwrap_or_default() {
    let Ok((_, state)) = store::load(&name) else { continue };
    let acting = progress::lifecycle(&state) == Lifecycle::InProgress && state.running().is_none();
    let place = state.entry().clone().zip(state.inner()).filter(|_| acting);
    steps.extend(place.map(|(entry, inner)| (name, state.run, entry, inner, state.fixing(), state.rejected(), state.attempts)));
  }
  steps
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

// A press as the agent is told it, and whether it acted, since only an acted press wakes the wait on its own.
struct Press {
  told: String,
  acted: bool,
}

// Reads complete lines past `cursor`, moving it past each, and returns the first press,
// skipping with a warning any line that does not hold seven fields.
fn next_press(stream: &Path, cursor: &mut u64) -> Option<Press> {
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
    let told = match *outcome {
      "acted" => pressed,
      "stale" => format!("{}, which was stale", pressed),
      "dismissed" => format!("{}, which was dismissed", pressed),
      failed => format!("{}, which {}", pressed, failed),
    };
    return Some(Press { told, acted: *outcome == "acted" });
  }
  None
}

// A session's one wait, which owns the session while its identity stays in the owner file.
struct Owned {
  _lock: fs::File,
  owner: PathBuf,
  mine: String,
}

impl Owned {
  // A newer wait of the session writes its own identity over this one's, so this one ends.
  fn still_ours(&self) -> bool {
    fs::read_to_string(&self.owner).map_or(true, |owner| owner == self.mine)
  }
}

// Claims the session for this wait, writing its identity where an earlier wait sees it and ends, then takes the lock
// that earlier wait releases as it exits.
fn take_session(state: &Path, session: &str) -> anyhow::Result<Owned> {
  // A session id names its lock and cursor files, so it may hold only letters, digits and dashes.
  let named = !session.is_empty() && session.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
  if !named {
    return Err(anyhow::Error::msg("--session takes an id of letters, digits and dashes"));
  }
  let folder = state.join("waits");
  fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  let own = process::own_identity()?;
  let mine = format!("{} {} {}", own.pid, own.start, own.boot);
  let owner = folder.join(format!("{}.owner", session));
  let partial = folder.join(format!("{}.owner.{}.partial", session, own.pid));
  let written = fs::write(&partial, &mine).and_then(|()| fs::rename(&partial, &owner));
  written.with_context(|| format!("cannot write {}", owner.display()))?;
  let path = folder.join(format!("{}.lock", session));
  let lock = fs::File::create(&path).with_context(|| format!("cannot open {}", path.display()))?;
  lock.lock().with_context(|| format!("cannot lock {}", path.display()))?;
  Ok(Owned { _lock: lock, owner, mine })
}

// One inotify descriptor on saga's state folder, its waits folder and the project's `.saga/state/`, that last watched
// through its nearest existing parent until it exists.
struct Watch {
  fd: OwnedFd,
  project: bool,
}

impl Watch {
  fn new(state: &Path) -> anyhow::Result<Watch> {
    // SAFETY: inotify_init1 takes only flags and returns a new descriptor or -1.
    let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    let refused = format!("cannot watch {}", state.display());
    // SAFETY: raw is a fresh descriptor this function alone owns, taken only when inotify_init1 gave one.
    let fd = (raw >= 0).then(|| unsafe { OwnedFd::from_raw_fd(raw) }).ok_or(refused.clone()).map_err(anyhow::Error::msg)?;
    let mut watch = Watch { fd, project: false };
    watch.add(state).then_some(()).ok_or(refused).map_err(anyhow::Error::msg)?;
    watch.add(&state.join("waits"));
    watch.place_project();
    Ok(watch)
  }

  fn add(&self, folder: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()) else { return false };
    let events = libc::IN_MODIFY | libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE;
    // SAFETY: fd is open and path is a NUL-terminated string that outlives the call.
    unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), path.as_ptr(), events) >= 0 }
  }

  // Watches `.saga/state/` once it exists, else the nearest folder above it that does, so its creation is seen.
  fn place_project(&mut self) {
    if self.project {
      return;
    }
    for folder in [".saga/state", ".saga", "."] {
      if Path::new(folder).is_dir() && self.add(Path::new(folder)) {
        self.project = folder == ".saga/state";
        return;
      }
    }
  }

  // Blocks until a watched folder changes or `left` runs out, then lets the burst settle and drains it.
  fn next_change(&mut self, left: Duration) {
    let mut poll = libc::pollfd {
      fd: self.fd.as_raw_fd(),
      events: libc::POLLIN,
      revents: 0,
    };
    let millis = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: poll reads one valid pollfd for the length given.
    unsafe { libc::poll(&mut poll, 1, millis) };
    std::thread::sleep(WAIT_SETTLE);
    let mut buffer = [0u8; 4096];
    // SAFETY: the buffer is writable for its whole length, and the descriptor is nonblocking, so the read returns.
    while unsafe { libc::read(self.fd.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) } > 0 {}
    self.place_project();
  }
}

#[cfg(test)]
mod tests {
  use super::{Woken, wake};
  use std::collections::BTreeSet;

  fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| String::from(*name)).collect()
  }

  fn started() -> Vec<String> {
    vec![String::from("plan"), String::from("work")]
  }

  #[test]
  fn an_acted_press_with_a_new_step_wakes_with_every_started_saga_under_the_acted_press() {
    let woken = wake(set(&["plan"]), Some(String::from("acted")), Some(String::from("later dismissal")), started);

    assert_eq!(
      woken,
      Some(Woken {
        press: Some(String::from("acted")),
        sagas: set(&["plan", "work"])
      })
    );
  }

  #[test]
  fn an_acted_press_with_no_saga_started_wakes_with_the_press_alone() {
    let woken = wake(set(&[]), Some(String::from("acted")), None, Vec::new);

    assert_eq!(
      woken,
      Some(Woken {
        press: Some(String::from("acted")),
        sagas: set(&[])
      })
    );
  }

  #[test]
  fn a_new_step_alone_wakes_with_its_saga_under_the_last_press() {
    let woken = wake(set(&["plan"]), None, Some(String::from("stale")), started);

    assert_eq!(
      woken,
      Some(Woken {
        press: Some(String::from("stale")),
        sagas: set(&["plan"])
      })
    );
  }

  #[test]
  fn a_press_that_did_not_act_and_no_new_step_wakes_nothing() {
    assert_eq!(wake(set(&[]), None, Some(String::from("dismissed")), started), None);
  }
}

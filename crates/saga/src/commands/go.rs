use crate::Outcome;
use crate::format::saga::{Check, Saga};
use crate::gates::drive::{Gates, Live};
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::outcome::{Answer, Target};
use crate::gates::{attempt, build, check, keys, outcome, process, review};
use crate::output::message::{self, Message, Reason, StopBlock};
use crate::output::{print, warn};
use crate::progression::machine;
use crate::progression::machine::Stop;
use crate::progression::run;
use crate::progression::session;
use crate::progression::types::{Gate, State};
use crate::requests::pin;
use crate::requests::request;
use crate::requests::request::NO_STATE_FOLDER;
use crate::state::agents::Log;
use crate::state::{history, owners, runners, store};
use anyhow::Context;
use saga_format::stream::EventLog;
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const WAIT_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);

const WAIT_SETTLE: Duration = Duration::from_millis(50);

const RUNNING_POLL: Duration = Duration::from_millis(200);

const IN_FLIGHT_LIMIT: Duration = Duration::from_secs(5);

pub(crate) fn go(chosen: Option<String>) -> Outcome {
  let mut code = 0;
  let chose = chosen.is_some();
  let names = names(chosen)?;
  if names.is_empty() {
    return Err(anyhow::Error::msg(crate::output::texts::NO_SAGA));
  }
  let mut waiting = None;
  let mut reported = 0;
  for name in &names {
    let ran = drive(name, None)?;
    if ran.1 == Stop::Waiting {
      waiting = waiting.or(Some(name));
      continue;
    }
    print!("{}", if reported > 0 { "\n" } else { "" });
    reported += 1;
    code = code.max(report(name, &ran)?);
  }
  if let Some(name) = waiting.filter(|_| chose || reported == 0) {
    return Err(anyhow::anyhow!("{} waits for the user to begin it", name));
  }
  Ok(code)
}

pub(crate) fn retry(chosen: Option<String>) -> Outcome {
  let name = store::pick(chosen)?.ok_or_else(|| anyhow::Error::msg("no saga is in progress"))?;
  let guard = store::lock()?;
  let (saga, state) = store::load_unchanged(&name)?;
  drop(guard);
  let ran = drive(&name, Some(state.at(&saga)))?;
  if ran.1 == Stop::Waiting {
    return Err(anyhow::anyhow!("{} waits for the user to begin it", name));
  }
  report(&name, &ran)
}

pub(crate) fn go_on(name: &str) -> Outcome {
  report(name, &drive(name, None)?)
}

fn names(chosen: Option<String>) -> anyhow::Result<Vec<String>> {
  Ok(match chosen {
    Some(name) => vec![store::pick(Some(name))?.unwrap_or_default()],
    None => {
      let mut names = store::started()?;
      names.sort();
      names
    }
  })
}

type Ran = (Vec<String>, Stop, Saga, State);

fn drive(name: &str, retrying: Option<usize>) -> anyhow::Result<Ran> {
  drive_as(&Real(None), name, retrying)
}

fn drive_owned(name: &str, session: &str) -> anyhow::Result<Option<Ran>> {
  owners::unclaimed(drive_as(&Real(Some(String::from(session))), name, None))
}

fn claim_unowned(session: &str) -> anyhow::Result<Vec<String>> {
  let _lock = store::lock()?;
  let mut mine = Vec::new();
  for name in names(None)? {
    if owners::owner(&name).is_none() {
      owners::set(&name, session)?;
    }
    if owners::drives(&name, session) {
      mine.push(name);
    }
  }
  Ok(mine)
}

fn drive_as(gates: &Real, name: &str, retrying: Option<usize>) -> anyhow::Result<Ran> {
  let mut live = Live::new(gates, name);
  let mut passes = Vec::new();
  let mut stopped = None;
  for step in run::Run::new(&mut live, retrying) {
    match step? {
      run::Step::Told(line) => message::print(&Message::Passed(line)),
      run::Step::Passed(pass) => passes.push(pass),
      run::Step::Stopped(stop) => stopped = Some(stop),
    }
  }
  let stop = stopped.ok_or_else(|| anyhow::Error::msg("the run ended without a stop"))?;
  let (saga, state) = live.settled().ok_or_else(|| anyhow::Error::msg("the run stopped without deciding"))?;
  Ok((passes, stop, saga, state))
}

struct Real(Option<String>);

impl Gates for Real {
  type Guard = fs::File;

  fn lock(&self) -> anyhow::Result<fs::File> {
    store::lock()
  }

  fn load(&self, name: &str) -> anyhow::Result<(Saga, State)> {
    owners::guard(self.0.as_ref().and_then(|_| owners::owner(name)).as_deref(), self.0.as_deref())?;
    store::load(name)
  }

  fn wait(&self, guard: fs::File) {
    let watch = Watch::project();
    drop(guard);
    wait_in_flight(watch, std::thread::sleep);
  }

  fn check(&self, guard: fs::File, name: &str, saga: &Saga, state: State, chained: bool) -> anyhow::Result<(String, Option<usize>)> {
    run_check(guard, name, saga, state, chained)
  }

  fn review(&self, guard: fs::File, name: &str, saga: &Saga, state: State) -> anyhow::Result<(String, Option<usize>)> {
    review::review(guard, name, saga, state)
  }

  fn hold(&self, guard: fs::File, name: &str, saga: &Saga, state: State) -> anyhow::Result<Vec<String>> {
    let (held, held_steps, published) = keys::hold_user_gates(name, saga, state);
    history::record(&keys::held_events(&held_steps));
    store::write_state(name, &held)?;
    drop(guard);
    published.then(|| keys::held_lines(&held_steps)).ok_or_else(|| anyhow::Error::msg(NO_KEY_FOLDER))
  }
}

fn run_check(guard: fs::File, name: &str, saga: &Saga, state: State, chained: bool) -> anyhow::Result<(String, Option<usize>)> {
  let chapter = &saga.chapter[state.at(saga)];
  let prepared = build::prepare(saga, &state)?;
  let working = match state.fixing() {
    Some(index) => &chapter.steps[index],
    None => chapter,
  };
  let target = target_of(saga, &state);
  let number = state.at(saga) + 1;
  let place = machine::place_of(saga, state.at(saga));
  let round = state.rejected() + 1;
  let gate = prepared.as_ref().map_or(Gate::Check, |_| Gate::Build);
  let (id, launched, _, held) = outcome::issue(name, saga, state, gate, target, &working.check, None)?;
  let commanded = matches!(working.check, Check::Command { .. } | Check::Build { .. });
  let log = match prepared {
    None if commanded => Log::begin(name, crate::state::agents::Head::of("check"), number, &working.goal, None, place.map(|(entry, inner)| (entry, inner, round)), chained),
    _ => Log::none(),
  };
  drop(guard);
  let pid = launched.pid();
  let answer = match prepared {
    Some(prepared) => build::build_then_check(prepared, name, &id, launched, &working.check, false)?,
    None => {
      let answer = check::run_runner(launched, &working.check, &log, false);
      if commanded {
        log.end(check_outcome(&answer));
      }
      answer
    }
  };
  let (told, passed) = settle(store::lock()?, name, &id, pid, answer)?;
  Ok((review::told_after(&held, told), passed))
}

pub(crate) fn check_outcome(answer: &Answer) -> &'static str {
  match answer {
    Answer::Approve => "check passed",
    Answer::Reject(why) if why == "check timed out" => "check timed out",
    _ => "check failed",
  }
}

pub(crate) fn target_of(saga: &Saga, state: &State) -> Target {
  Target {
    entry: state.entry().clone().unwrap_or_default(),
    inner: state.inner().unwrap_or_default(),
    fixing: state.fixing(),
    work: pin::step_work(saga, &state.entry().unwrap_or_default(), state.inner().unwrap_or_default()).unwrap_or_default(),
  }
}

fn settle(guard: fs::File, name: &str, id: &str, pid: Option<u32>, answer: Answer) -> anyhow::Result<(String, Option<usize>)> {
  if let Some(pid) = pid {
    runners::forget_runner(&guard, name, pid);
  }
  let receipt = attempt::settle(&guard, name, id, answer)?;
  drop(guard);
  if receipt.code == 2 {
    return Err(anyhow::Error::msg(receipt.outcome));
  }
  if receipt.keyless {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER));
  }
  Ok((receipt.outcome, receipt.passed))
}

fn report(name: &str, ran: &Ran) -> Outcome {
  let (passes, stop, saga, state) = ran;
  let form = session::Form::of(passes, stop);
  match (&form, stop) {
    (session::Form::Refused, Stop::Changed) => {
      for line in message::render(&Message::Refused {
        reason: format!("saga: {}", pin::SAGA_CHANGED),
        guide: print::refusal_guide(),
      }) {
        eprintln!("{}", line);
      }
      return Ok(form.code());
    }
    (session::Form::Complete { named }, _) => {
      let named = named.then(|| saga.name.clone());
      let guide = named.as_ref().map(|_| print::complete_guide());
      message::print(&Message::Complete { saga: named, guide });
      return Ok(form.code());
    }
    (session::Form::Saga, _) => {
      print::print_saga(saga, state, name)?;
      return Ok(form.code());
    }
    _ => {}
  }
  let reason = match stop {
    Stop::Failed(why) => Reason::Failed(why.clone()),
    _ => Reason::Rejected {
      round: state.rejected(),
      findings: state.findings().iter().enumerate().filter(|(_, finding)| !finding.closed()).map(|(index, finding)| (index + 1, finding.text.clone())).collect(),
    },
  };
  message::print(&Message::Stopped(StopBlock {
    saga: saga.name.clone(),
    step: state.at(saga) + 1,
    total: saga.chapter.len(),
    fix: state.fixing().map(|index| (index + 1, saga.chapter[state.at(saga)].steps.len())),
    passes: passes.clone(),
    reason,
    guide: print::step_guide(saga, state, name)?,
  }));
  Ok(form.code())
}

pub(crate) fn take(name: &str, session: &str) -> Outcome {
  let guard = store::lock()?;
  store::check_started(name)?;
  owners::set(name, session)?;
  drop(guard);
  let Some(ran) = drive_owned(name, session)? else { return Ok(0) };
  if ran.1 == Stop::Waiting {
    return Err(anyhow::anyhow!("{} waits for the user to begin it", name));
  }
  report(name, &ran)
}

pub(crate) fn go_session(session: &str) -> Outcome {
  let folder = request::project_state_folder().ok_or(NO_STATE_FOLDER).map_err(anyhow::Error::msg)?;
  fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  let owned = take_session(&folder, session)?;
  let mut watch = Watch::new(&folder)?;
  let stream = EventLog::in_folder(&folder);
  let cursor_path = folder.join("waits").join(format!("{}.cursor", session));
  let reported_path = folder.join("waits").join(format!("{}.reported", session));
  let mut cursor = match fs::read_to_string(&cursor_path) {
    Ok(text) => text.trim().parse::<u64>().map_err(|_| format!("{} holds no byte offset", cursor_path.display())).map_err(anyhow::Error::msg)?,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
      let end = stream.end();
      save_cursor(&cursor_path, end);
      end
    }
    Err(error) => return Err(anyhow::anyhow!("cannot read {}: {}", cursor_path.display(), error)),
  };
  let deadline = Instant::now() + WAIT_TIMEOUT;
  let mut presses = session::Presses::default();
  let mut first = true;
  loop {
    if !owned.still_ours() {
      return Ok(0);
    }
    for record in stream.read_from(&mut cursor) {
      match record {
        Ok(press) => presses.read_if(press, |saga| owners::drives(saga, session)),
        Err(line) => warn::warn(format!("skipped a press stream line without seven fields: {}", line)),
      }
    }
    save_cursor(&cursor_path, cursor);
    let names = claim_unowned(session)?;
    let mut blocks = Vec::new();
    for name in &names {
      let Some(ran) = drive_owned(name, session)? else { continue };
      let agent = ran.1.agent();
      blocks.push((name.clone(), ran));
      if agent {
        break;
      }
    }
    let deciding = store::lock()?;
    presses.forget_unless(|saga| owners::drives(saga, session));
    blocks.retain(|(name, _)| owners::drives(name, session));
    let woke = blocks.iter().any(|(_, ran)| session::woke(&ran.0, &ran.1));
    let ran: Vec<(&[String], &Stop)> = blocks.iter().map(|(_, ran)| (ran.0.as_slice(), &ran.1)).collect();
    if session::exits_at_first_look(first, &presses, names.len(), !store::started()?.is_empty(), &ran) {
      return Ok(0);
    }
    first = false;
    let marks: Vec<String> = blocks.iter().map(|(_, ran)| format!("{} {}", ran.3.run, ran.3.seq)).collect();
    let fingerprint = session::fingerprint(blocks.iter().zip(&marks).map(|((name, ran), mark)| (name.as_str(), mark.as_str(), ran.0.as_slice(), &ran.1)));
    let last = fs::read_to_string(&reported_path).ok();
    if session::wakes(woke, &presses) && !session::already_reported(presses.acted(), last.as_deref(), &fingerprint) {
      save_reported(&reported_path, &fingerprint);
      if let Some(press) = presses.take() {
        message::print(&Message::Woke(press));
      }
      for (index, (name, ran)) in blocks.iter().enumerate() {
        print!("{}", if index > 0 { "\n" } else { "" });
        report(name, ran)?;
      }
      return Ok(2);
    }
    drop(deciding);
    let Some(left) = deadline.checked_duration_since(Instant::now()) else { return Ok(0) };
    message::print(&Message::Sleeping);
    use std::io::Write;
    let _ = std::io::stdout().flush();
    watch.next_change(left);
  }
}

fn save_reported(path: &Path, fingerprint: &str) {
  let partial = path.with_extension("reported.partial");
  let saved = fs::write(&partial, fingerprint).and_then(|()| fs::rename(&partial, path));
  if let Err(error) = saved {
    warn::warn(format!("cannot write {}: {}", path.display(), error));
  }
}

fn save_cursor(path: &Path, cursor: u64) {
  if fs::read_to_string(path).is_ok_and(|saved| saved == cursor.to_string()) {
    return;
  }
  let partial = path.with_extension("cursor.partial");
  let saved = fs::write(&partial, cursor.to_string()).and_then(|()| fs::rename(&partial, path));
  if let Err(error) = saved {
    warn::warn(format!("cannot write {}: {}", path.display(), error));
  }
}

struct Owned {
  _lock: fs::File,
  owner: PathBuf,
  mine: String,
}

impl Owned {
  fn still_ours(&self) -> bool {
    fs::read_to_string(&self.owner).map_or(true, |owner| owner == self.mine)
  }
}

fn take_session(state: &Path, session: &str) -> anyhow::Result<Owned> {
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

struct Watch {
  fd: OwnedFd,
  project: bool,
}

pub(crate) trait Waiter {
  fn next_change(&mut self, left: Duration);
}

fn wait_in_flight(watch: Option<impl Waiter>, sleep: impl FnOnce(Duration)) {
  match watch {
    Some(mut watch) => watch.next_change(IN_FLIGHT_LIMIT),
    None => sleep(RUNNING_POLL),
  }
}

impl Waiter for Watch {
  fn next_change(&mut self, left: Duration) {
    Watch::next_change(self, left)
  }
}

impl Watch {
  fn new(state: &Path) -> anyhow::Result<Watch> {
    let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    let refused = format!("cannot watch {}", state.display());
    let fd = (raw >= 0).then(|| unsafe { OwnedFd::from_raw_fd(raw) }).ok_or(refused.clone()).map_err(anyhow::Error::msg)?;
    let mut watch = Watch { fd, project: false };
    watch.add(state).then_some(()).ok_or(refused).map_err(anyhow::Error::msg)?;
    watch.add(&state.join("waits"));
    watch.place_project();
    Ok(watch)
  }

  fn project() -> Option<Watch> {
    let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    let mut watch = (raw >= 0).then(|| Watch {
      fd: unsafe { OwnedFd::from_raw_fd(raw) },
      project: false,
    })?;
    watch.place_project();
    Some(watch)
  }

  fn add(&self, folder: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()) else { return false };
    let events = libc::IN_MODIFY | libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE;
    unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), path.as_ptr(), events) >= 0 }
  }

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

  fn next_change(&mut self, left: Duration) {
    let mut poll = libc::pollfd {
      fd: self.fd.as_raw_fd(),
      events: libc::POLLIN,
      revents: 0,
    };
    let millis = i32::try_from(left.as_millis()).unwrap_or(i32::MAX);
    unsafe { libc::poll(&mut poll, 1, millis) };
    std::thread::sleep(WAIT_SETTLE);
    let mut buffer = [0u8; 4096];
    while unsafe { libc::read(self.fd.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) } > 0 {}
    self.place_project();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  struct Silent(Vec<Duration>);

  impl Waiter for &mut Silent {
    fn next_change(&mut self, left: Duration) {
      self.0.push(left);
    }
  }

  #[test]
  fn saving_an_unmoved_cursor_leaves_its_file_alone_so_a_driver_never_wakes_itself() {
    use std::os::unix::fs::MetadataExt;
    let path = std::env::temp_dir().join(format!("saga-cursor-{}.cursor", std::process::id()));
    let inode = || fs::metadata(&path).unwrap().ino();
    save_cursor(&path, 7);
    let _held = fs::File::open(&path).unwrap();
    let first = inode();

    save_cursor(&path, 7);
    let unmoved = inode();
    save_cursor(&path, 8);
    let moved = inode();
    let text = fs::read_to_string(&path).unwrap();
    fs::remove_file(&path).unwrap();

    assert_eq!((unmoved == first, moved == first, text.as_str()), (true, false, "8"));
  }

  #[test]
  fn a_watch_that_never_fires_is_bounded_by_the_in_flight_limit() {
    let mut silent = Silent(Vec::new());
    let mut slept = Vec::new();

    wait_in_flight(Some(&mut silent), |left| slept.push(left));

    assert_eq!(silent.0, vec![IN_FLIGHT_LIMIT]);
    assert!(slept.is_empty());
  }

  #[test]
  fn without_a_watch_the_wait_sleeps_the_running_poll() {
    let mut slept = Vec::new();

    wait_in_flight(None::<&mut Silent>, |left| slept.push(left));

    assert_eq!(slept, vec![RUNNING_POLL]);
  }
}

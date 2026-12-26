use crate::Outcome;
use crate::commands::edit;
use crate::format::saga::{Check, Saga};
use crate::gates::drive::{Gates, Live, Manner};
use crate::gates::outcome::Answer;
use crate::gates::{attempt, build, check, outcome, review};
use crate::output::message::{self, Block, Message};
use crate::output::print::{self, Shown};
use crate::output::{texts, warn};
use crate::progression::machine::{self, Stop};
use crate::progression::run::{self, Mode};
use crate::progression::session::{self, Look, Reported};
use crate::progression::types::{Gate, State};
use crate::requests::request::NO_STATE_FOLDER;
use crate::requests::{question, request};
use crate::state::agents::Log;
use crate::state::{history, owners, runners, store};
use anyhow::Context;
use lib::process;
use saga_format::stream::{EventLog, Press};
use std::collections::HashMap;
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const WAIT_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);

const PRESS_GRACE: Duration = Duration::from_secs(1);

const WAIT_SETTLE: Duration = Duration::from_millis(50);

const RUNNING_POLL: Duration = Duration::from_millis(200);

const IN_FLIGHT_LIMIT: Duration = Duration::from_secs(5);

struct Ran {
  name: String,
  stop: Stop,
  refused: bool,
  passes: usize,
  mark: String,
  answers: usize,
  heading: Option<Message>,
  block: Block,
}

pub(crate) fn go(chosen: Option<String>) -> Outcome {
  if let Some(name) = chosen {
    store::check_started(&name)?;
    return report(&drive(&Real(None), &name, Mode::Named, true)?);
  }
  let names = store::started()?;
  if names.is_empty() {
    return Err(anyhow::Error::msg(texts::NO_SAGA));
  }
  let mode = if names.len() == 1 { Mode::Alone } else { Mode::Driving };
  let mut code = 0;
  for (index, name) in names.iter().enumerate() {
    if index > 0 {
      println!();
    }
    code = code.max(report(&drive(&Real(None), name, mode, true)?)?);
  }
  Ok(code)
}

pub(crate) fn carry_on(name: &str) -> Outcome {
  store::check_started(name)?;
  report(&drive(&Real(None), name, Mode::Driving, false)?)
}

fn report(ran: &Ran) -> Outcome {
  if ran.refused {
    return Err(anyhow::anyhow!("{} waits for the user: sign-off", ran.name));
  }
  print::print_block(ran.block.clone());
  Ok(if ran.stop.agent() { 2 } else { 0 })
}

fn claim_unowned(session: &str) -> anyhow::Result<Vec<String>> {
  if store::started()?.is_empty() {
    return Ok(Vec::new());
  }
  let _lock = store::lock()?;
  let mut mine = Vec::new();
  for name in store::started()? {
    if owners::owner(&name).is_none() {
      owners::set(&name, session)?;
    }
    if owners::drives(&name, session) {
      mine.push(name);
    }
  }
  Ok(mine)
}

fn drive(gates: &Real, name: &str, mode: Mode, watched: bool) -> anyhow::Result<Ran> {
  let mut live = Live::new(gates, name);
  let mut passes = Vec::new();
  let mut stopped = None;
  for step in run::Run::new(&mut live, mode) {
    match step? {
      run::Step::Told(line) => message::print(&Message::Line(line)),
      run::Step::Passed(pass) => passes.push(pass),
      run::Step::Stopped(stop) => stopped = Some((stop, false)),
      run::Step::Refused(stop) => stopped = Some((stop, true)),
    }
  }
  let (stop, refused) = stopped.ok_or_else(|| anyhow::Error::msg("the run ended without a stop"))?;
  let met = live.reviewed && matches!(stop, Stop::Rejected { by_user: false } | Stop::Stuck(_));
  let (_lock, saga, state) = live.settled().ok_or_else(|| anyhow::Error::msg("the run stopped without deciding"))?;
  let unshown = !watched && (state.unshown || met);
  if state.unshown != unshown {
    store::write_state(name, &State { unshown, ..state.clone() })?;
  }
  let shown = Shown { name, saga: &saga, state: &state };
  let seen = shown.seen();
  let heading = shown.refused(&seen).map(|refused| Message::Rejected {
    step: state.at(&saga) + 1,
    reason: refused.reason.clone(),
  });
  Ok(Ran {
    name: String::from(name),
    passes: passes.len(),
    mark: session::mark(&state, &stop),
    answers: state.answers,
    block: shown.left(&seen, passes)?,
    stop,
    refused,
    heading,
  })
}

struct Real(Option<String>);

impl Gates for Real {
  type Guard = fs::File;

  fn lock(&self) -> anyhow::Result<fs::File> {
    store::lock()
  }

  fn load(&self, name: &str) -> anyhow::Result<(Saga, State)> {
    owners::guard(self.0.as_ref().and_then(|_| owners::owner(name)).as_deref(), self.0.as_deref())?;
    edit::keep(name)?;
    store::load(name)
  }

  fn wait(&self, guard: fs::File, name: &str) {
    let watch = Watch::gate(name);
    drop(guard);
    wait_in_flight(watch, std::thread::sleep);
  }

  fn check(&self, guard: fs::File, name: &str, saga: &Saga, state: State, manner: Manner) -> anyhow::Result<(String, Option<usize>)> {
    run_check(guard, name, saga, state, manner)
  }

  fn review(&self, guard: fs::File, name: &str, saga: &Saga, state: State) -> anyhow::Result<review::Reviewed> {
    review::review(guard, name, saga, state)
  }

  fn write(&self, _guard: fs::File, name: &str, state: State, events: Vec<String>) -> anyhow::Result<()> {
    history::record(&events);
    store::write_state(name, &state).map(drop)
  }

  fn note(&self, events: Vec<String>) {
    history::record(&events);
  }
}

fn run_check(guard: fs::File, name: &str, saga: &Saga, state: State, manner: Manner) -> anyhow::Result<(String, Option<usize>)> {
  if let Some(when) = machine::pending(saga, &state) {
    return run_when(guard, name, saga, state, (&when.run, manner.answering));
  }
  let chapter = &saga.chapter[state.at(saga)];
  let prepared = build::prepare(saga, &state)?;
  let working = state.fixing().map_or(chapter, |index| &chapter.steps[index]);
  let number = state.at(saga) + 1;
  let place = machine::place_of(saga, state.at(saga));
  let round = state.rejected() + 1;
  let gate = prepared.as_ref().map_or(Gate::Check, |_| Gate::Build);
  let counted = manner.answering || prepared.is_some();
  let _lease = review::take_driver_lease(name)?;
  let (id, launched) = outcome::issue(name, saga, state, gate, &working.check, counted)?;
  let commanded = matches!(working.check, Check::Command { .. } | Check::Build { .. });
  let log = match prepared {
    None if commanded => Log::begin(name, "check", number, &working.title, None, place.map(|(entry, inner)| (entry, inner, round)), manner.chained),
    _ => Log::none(),
  };
  drop(guard);
  let pid = launched.pid();
  let answer = match prepared {
    Some(prepared) => build::build_then_check(prepared, name, &id, launched, &working.check)?,
    None => {
      let answer = check::run_runner(launched, &working.check, &log);
      if commanded {
        log.end(check_outcome(&answer));
      }
      answer
    }
  };
  settled(name, &id, pid, answer)
}

fn run_when(guard: fs::File, name: &str, saga: &Saga, state: State, (run, answering): (&String, bool)) -> anyhow::Result<(String, Option<usize>)> {
  let asked = Check::Command { run: run.clone(), output: None, cwd: None };
  let _lease = review::take_driver_lease(name)?;
  let (id, launched) = outcome::issue(name, saga, state, Gate::When, &asked, answering)?;
  drop(guard);
  let pid = launched.pid();
  settled(name, &id, pid, check::ask(launched, run))
}

fn settled(name: &str, id: &str, pid: Option<u32>, answer: Answer) -> anyhow::Result<(String, Option<usize>)> {
  let guard = store::lock()?;
  if let Some(pid) = pid {
    runners::forget_runner(&guard, name, pid);
  }
  let receipt = attempt::settle(&guard, name, id, answer)?;
  Ok((receipt.outcome, receipt.passed))
}

pub(crate) fn check_outcome(answer: &Answer) -> &'static str {
  match answer {
    Answer::Approve => "check passed",
    Answer::Reject(why) if why.lines().next() == Some("check timed out") => "check timed out",
    _ => "check failed",
  }
}

pub(crate) fn take(name: &str, session: &str) -> Outcome {
  let guard = store::lock()?;
  store::check_started(name)?;
  owners::set(name, session)?;
  drop(guard);
  let real = Real(Some(String::from(session)));
  let ran = owners::unclaimed(drive(&real, name, Mode::Named, true))?;
  ran.map_or(Ok(0), |ran| report(&ran))
}

struct Waiting<'a> {
  session: &'a str,
  stream: EventLog<Press>,
  cursor_path: PathBuf,
  cursor: u64,
  presses: session::Presses,
  answered: HashMap<String, usize>,
  asked: Vec<String>,
}

impl Waiting<'_> {
  fn read_presses(&mut self) {
    for record in self.stream.read_from(&mut self.cursor) {
      match record {
        Ok(press) => self.presses.read_if(press, |saga| owners::drives(saga, self.session)),
        Err(line) => warn::warn(format!("skipped a press stream line without seven fields: {}", line)),
      }
    }
    save_cursor(&self.cursor_path, self.cursor);
  }

  fn expect_press(&mut self, names: &[String], ran: &[Ran]) {
    let moved = ran.iter().any(|ran| self.answered.get(&ran.name).is_some_and(|before| *before != ran.answers));
    let gone = self.asked.iter().any(|name| !names.contains(name));
    let deadline = Instant::now() + PRESS_GRACE;
    while (moved || gone) && !self.presses.acted() && Instant::now() < deadline {
      std::thread::sleep(WAIT_SETTLE);
      self.read_presses();
    }
  }

  fn wakes(&self, ran: &Ran, reported: &Reported) -> bool {
    session::wakes(&Look {
      agent: ran.stop.agent() || ran.heading.is_some(),
      complete: ran.stop == Stop::Complete,
      passed: ran.passes > 0 || self.asked.contains(&ran.name),
      reported: reported.holds(&ran.name, &ran.mark),
    })
  }

  fn drive(&self, names: &[String], reported: &Reported) -> anyhow::Result<Vec<Ran>> {
    let real = Real(Some(String::from(self.session)));
    let mut all = Vec::new();
    for name in names {
      let Some(ran) = owners::unclaimed(drive(&real, name, Mode::Driving, true))? else { continue };
      let wakes = self.wakes(&ran, reported);
      all.push(ran);
      if wakes {
        break;
      }
    }
    Ok(all)
  }

  fn remember(&mut self, all: &[Ran]) {
    self.answered = all.iter().map(|ran| (ran.name.clone(), ran.answers)).collect();
    self.asked = all.iter().filter(|ran| ran.stop.asks()).map(|ran| ran.name.clone()).collect();
  }

  fn woken<'r>(&self, all: &'r [Ran], reported: &Reported) -> Option<Vec<&'r Ran>> {
    if let Some(ran) = all.iter().find(|ran| self.wakes(ran, reported)) {
      return Some(vec![ran]);
    }
    if !self.presses.acted() {
      return None;
    }
    let pressed = self.presses.saga();
    let about: Vec<&Ran> = all.iter().filter(|ran| pressed.is_none_or(|saga| saga == ran.name)).collect();
    let still = |ran: &Ran| self.answered.get(&ran.name) == Some(&ran.answers);
    about.iter().all(|ran| pressed.is_none() || !ran.stop.asks() || still(ran)).then_some(about)
  }

  fn tell(&mut self, woken: &[&Ran]) {
    let press = self.presses.take();
    let heading = woken.iter().find_map(|ran| ran.heading.clone());
    if let Some(line) = heading.or(press.map(Message::Woke)) {
      message::wake(&line);
    }
    for (index, ran) in woken.iter().enumerate() {
      if index > 0 {
        eprintln!();
      }
      message::wake(&Message::Block(Box::new(ran.block.clone())));
    }
  }
}

enum Turn {
  Woke,
  Waits,
  Done,
}

struct Place<'a> {
  project: PathBuf,
  here: bool,
  owned: Owned,
  reported_path: PathBuf,
  waiting: Waiting<'a>,
}

impl<'a> Place<'a> {
  fn take(project: PathBuf, here: bool, session: &'a str, watch: &mut Watch) -> anyhow::Result<Option<Place<'a>>> {
    owners::enter(&project)?;
    let folder = request::project_state_folder().ok_or(NO_STATE_FOLDER).map_err(anyhow::Error::msg)?;
    fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
    let Some(owned) = take_session(&folder, session)? else { return Ok(None) };
    watch.join(&folder)?;
    let stream = EventLog::in_folder(&folder);
    let cursor_path = folder.join("waits").join(format!("{}.cursor", session));
    let cursor = first_cursor(&cursor_path, &stream)?;
    let waiting = Waiting {
      session,
      stream,
      cursor_path,
      cursor,
      presses: session::Presses::default(),
      answered: HashMap::new(),
      asked: Vec::new(),
    };
    let reported_path = folder.join("waits").join(format!("{}.reported", session));
    Ok(Some(Place {
      project,
      here,
      owned,
      reported_path,
      waiting,
    }))
  }

  fn names(&self) -> anyhow::Result<Vec<String>> {
    if self.here {
      return claim_unowned(self.waiting.session);
    }
    Ok(store::started()?.into_iter().filter(|name| owners::owner(name).as_deref() == Some(self.waiting.session)).collect())
  }

  fn turn(&mut self) -> anyhow::Result<Turn> {
    owners::enter(&self.project)?;
    let session = self.waiting.session;
    self.waiting.read_presses();
    let names = self.names()?;
    let mut reported = Reported::parse(&fs::read_to_string(&self.reported_path).unwrap_or_default());
    let mut all = self.waiting.drive(&names, &reported)?;
    self.waiting.expect_press(&names, &all);
    self.waiting.presses.forget_unless(|saga| owners::drives(saga, session));
    all.retain(|ran| owners::drives(&ran.name, session));
    if let Some(woken) = self.waiting.woken(&all, &reported) {
      reported.keep(&names);
      woken.iter().for_each(|ran| reported.note(&ran.name, &ran.mark));
      save_reported(&self.reported_path, &reported.text());
      if !self.here {
        message::wake(&Message::Project(self.project.clone()));
      }
      self.waiting.tell(&woken);
      return Ok(Turn::Woke);
    }
    if !all.iter().any(|ran| ran.stop.waits()) {
      return Ok(Turn::Done);
    }
    self.waiting.remember(&all);
    question::file_all_locked();
    Ok(Turn::Waits)
  }
}

pub(crate) fn go_session(session: &str) -> Outcome {
  let found = owners::places(session)?;
  let mut projects: Vec<(PathBuf, bool)> = found.elsewhere.into_iter().map(|project| (project, false)).collect();
  projects.extend(found.here.map(|project| (project, true)));
  projects.sort();
  let mut watch = Watch::empty()?;
  let taken: Option<anyhow::Result<Vec<Place>>> = projects.into_iter().map(|(project, here)| Place::take(project, here, session, &mut watch).transpose()).collect();
  let Some(mut places) = taken.transpose()? else { return Ok(0) };
  let deadline = Instant::now() + WAIT_TIMEOUT;
  loop {
    let mut waits = false;
    for place in &mut places {
      if !place.owned.still_ours() {
        return Ok(0);
      }
      match place.turn() {
        Ok(Turn::Woke) => return Ok(2),
        Ok(Turn::Waits) => waits = true,
        Ok(Turn::Done) => {}
        Err(error) if place.here => return Err(error),
        Err(error) => warn::warn(format!("skipped {}: {:#}", place.project.display(), error)),
      }
    }
    let left = deadline.checked_duration_since(Instant::now()).filter(|_| waits);
    let Some(left) = left else { return Ok(0) };
    message::print(&Message::Sleeping);
    use std::io::Write;
    let _ = std::io::stdout().flush();
    watch.next_change(left);
  }
}

fn first_cursor(path: &Path, stream: &EventLog<Press>) -> anyhow::Result<u64> {
  match fs::read_to_string(path) {
    Ok(text) => text.trim().parse::<u64>().map_err(|_| anyhow::anyhow!("{} holds no byte offset", path.display())),
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
      let end = stream.end();
      save_cursor(path, end);
      Ok(end)
    }
    Err(error) => Err(anyhow::anyhow!("cannot read {}: {}", path.display(), error)),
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
  lock: fs::File,
  owner: PathBuf,
  mine: String,
}

impl Owned {
  fn locks(&self) -> std::io::Result<bool> {
    let taken = self.lock.try_lock().map_err(std::io::Error::from);
    taken.map(|()| true).or_else(|error| if error.kind() == std::io::ErrorKind::WouldBlock { Ok(false) } else { Err(error) })
  }

  fn still_ours(&self) -> bool {
    fs::read_to_string(&self.owner).map_or(true, |owner| owner == self.mine)
  }
}

fn take_session(state: &Path, session: &str) -> anyhow::Result<Option<Owned>> {
  let folder = state.join("waits");
  fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  let own = process::identity(std::process::id()).context("cannot read this process's start time from /proc")?;
  let mine = format!("{} {} {}", own.pid, own.start, own.boot);
  let owner = folder.join(format!("{}.owner", session));
  let partial = folder.join(format!("{}.owner.{}.partial", session, own.pid));
  let written = fs::write(&partial, &mine).and_then(|()| fs::rename(&partial, &owner));
  written.with_context(|| format!("cannot write {}", owner.display()))?;
  let path = folder.join(format!("{}.lock", session));
  let lock = fs::File::create(&path).with_context(|| format!("cannot open {}", path.display()))?;
  let owned = Owned { lock, owner, mine };
  let mut watch = Watch::empty()?;
  watch.add(&folder);
  while !owned.locks().with_context(|| format!("cannot lock {}", path.display()))? {
    if !owned.still_ours() {
      return Ok(None);
    }
    watch.next_change(IN_FLIGHT_LIMIT);
  }
  Ok(Some(owned))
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
  fn empty() -> anyhow::Result<Watch> {
    let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    let fd = (raw >= 0).then(|| unsafe { OwnedFd::from_raw_fd(raw) });
    Ok(Watch {
      fd: fd.ok_or_else(|| anyhow::Error::msg("cannot watch any folder"))?,
      project: false,
    })
  }

  fn join(&mut self, state: &Path) -> anyhow::Result<()> {
    self.add(state).then_some(()).ok_or_else(|| anyhow::anyhow!("cannot watch {}", state.display()))?;
    self.add(&state.join("waits"));
    self.project = false;
    self.place_project();
    Ok(())
  }

  fn gate(name: &str) -> Option<Watch> {
    let mut watch = Watch::empty().ok()?;
    watch.place_project();
    let _ = review::reviewing_folder(name).is_ok_and(|leases| watch.add_for(&leases, libc::IN_CLOSE_WRITE));
    Some(watch)
  }

  fn add(&self, folder: &Path) -> bool {
    self.add_for(folder, libc::IN_MODIFY | libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE)
  }

  fn add_for(&self, folder: &Path, events: u32) -> bool {
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()) else { return false };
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

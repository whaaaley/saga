use crate::Outcome;
use crate::commands::shape;
use crate::format::saga::{Check, Saga};
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::outcome::{Answer, Target};
use crate::gates::{build, check, keys, outcome, process, review};
use crate::output::{print, warn};
use crate::progression::machine;
use crate::progression::machine::{Mode, Progression};
use crate::progression::run::{self, Decision, Stop};
use crate::progression::types::{Gate, Lifecycle, State};
use crate::state::agents::Log;
use crate::state::{history, runners, store};
use crate::trust::pin;
use crate::trust::request;
use crate::trust::sign::NO_STATE_FOLDER;
use anyhow::Context;
use saga_format::stream::{EventLog, Press};
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const WAIT_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);

const WAIT_SETTLE: Duration = Duration::from_millis(50);

const RUNNING_POLL: Duration = Duration::from_millis(200);

const IN_FLIGHT_LIMIT: Duration = Duration::from_secs(5);

const SHOWN_PASSES: usize = 10;

const SHOWN_LINES: usize = 40;

pub(crate) fn go(chosen: Option<String>) -> Outcome {
  let mut code = 0;
  let chose = chosen.is_some();
  let names = names(chosen)?;
  if names.is_empty() {
    return Err(anyhow::Error::msg(crate::output::texts::NO_SAGA));
  }
  let waiting = |name: &String| store::load(name).is_ok_and(|(_, state)| state.waiting);
  if let Some(name) = names.iter().find(|name| waiting(name)).filter(|_| chose || names.iter().all(waiting)) {
    return Err(anyhow::anyhow!("{} waits for the user to begin it", name));
  }
  let names: Vec<String> = names.into_iter().filter(|name| !waiting(name)).collect();
  for (index, name) in names.iter().enumerate() {
    print!("{}", if index > 0 { "\n" } else { "" });
    let (passes, stop) = drive(name, false)?;
    code = code.max(report(name, &passes, &stop)?);
  }
  Ok(code)
}

pub(crate) fn retry(chosen: Option<String>) -> Outcome {
  let name = shape::pick(chosen)?.ok_or_else(|| anyhow::Error::msg("no saga is in progress"))?;
  let (saga, state) = store::load(&name)?;
  outcome::refuse_waiting(&name, &state)?;
  if state.failed().is_none() || state.complete() {
    return Err(anyhow::anyhow!("step {} has no failed check to retry", state.at(&saga) + 1));
  }
  let (passes, stop) = drive(&name, true)?;
  report(&name, &passes, &stop)
}

pub(crate) fn go_on(name: &str) -> Outcome {
  let (passes, stop) = drive(name, false)?;
  report(name, &passes, &stop)
}

fn names(chosen: Option<String>) -> anyhow::Result<Vec<String>> {
  Ok(match chosen {
    Some(name) => vec![shape::pick(Some(name))?.unwrap_or_default()],
    None => {
      let mut names = store::started()?;
      names.sort();
      names
    }
  })
}

fn drive(name: &str, retrying: bool) -> anyhow::Result<(Vec<String>, Stop)> {
  run::run(&mut Live { name, chained: false, decided: None }, retrying)
}

struct Live<'a> {
  name: &'a str,
  chained: bool,
  decided: Option<(fs::File, Saga, State)>,
}

impl Live<'_> {
  fn taken(&mut self) -> anyhow::Result<(fs::File, Saga, State)> {
    self.decided.take().ok_or_else(|| anyhow::Error::msg("the run acted without deciding"))
  }
}

impl run::Driver for Live<'_> {
  fn decide(&mut self) -> anyhow::Result<Decision> {
    let guard = store::lock()?;
    let (saga, state) = store::load(self.name)?;
    let next = Progression::new(&saga, state.clone()).next(Mode::Manual, false);
    let decision = run::decision(next, machine::lifecycle(&state) == Lifecycle::Complete, state.failed().cloned());
    self.decided = Some((guard, saga, state));
    Ok(decision)
  }

  fn config(&mut self) -> String {
    let state = self.decided.take().map(|(_, _, state)| state).unwrap_or_default();
    review::refuse_changed_config(&state).err().map_or_else(String::new, |problem| format!("{:#}", problem))
  }

  fn wait(&mut self) {
    let watch = Watch::project();
    self.decided = None;
    watch.map_or_else(|| std::thread::sleep(RUNNING_POLL), |mut watch| watch.next_change(IN_FLIGHT_LIMIT));
  }

  fn review(&mut self) -> anyhow::Result<Vec<String>> {
    let (guard, saga, state) = self.taken()?;
    let number = state.at(&saga) + 1;
    let rounds = state.rejected() + 1;
    let goal = saga.chapter[state.at(&saga)].goal.clone();
    let told = review::review(guard, self.name)?;
    let mut passes = Vec::new();
    for line in told.lines().take_while(|line| !line.starts_with("not yet: ")) {
      if line == format!("passed step {}", number) {
        println!("reviewed {}. {} (approved, {} rounds)", number, goal, rounds);
        passes.push(format!("reviewed {}. {}", number, goal));
      } else {
        println!("{}", line);
        passes.extend(passed_line(&saga, line));
      }
    }
    Ok(passes)
  }

  fn hold(&mut self) -> anyhow::Result<()> {
    let (guard, saga, state) = self.taken()?;
    let (held, held_steps, published) = keys::hold_user_gates(self.name, &saga, state);
    history::record(&keys::held_events(&held_steps));
    store::write_state(self.name, &held)?;
    drop(guard);
    keys::report_holds(&held_steps);
    published.then_some(()).ok_or_else(|| anyhow::Error::msg(NO_KEY_FOLDER))
  }

  fn check(&mut self) -> anyhow::Result<Vec<String>> {
    let (guard, saga, state) = self.taken()?;
    let told = run_check(guard, self.name, &saga, state, self.chained)?;
    self.chained = true;
    let mut passes = Vec::new();
    for line in told.lines().take_while(|line| !line.starts_with("not yet: ")) {
      println!("{}", line);
      passes.extend(passed_line(&saga, line));
    }
    Ok(passes)
  }
}

fn passed_line(saga: &Saga, line: &str) -> Option<String> {
  let number: usize = line.strip_prefix("passed step ")?.parse().ok()?;
  let goal = &saga.chapter.get(number.checked_sub(1)?)?.goal;
  Some(format!("passed {}. {}", number, goal))
}

fn run_check(guard: fs::File, name: &str, saga: &Saga, state: State, chained: bool) -> anyhow::Result<String> {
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
  let (id, launched, _) = outcome::issue(name, state, gate, target, &working.check, None, false)?;
  let commanded = matches!(working.check, Check::Command { .. } | Check::Build { .. });
  let log = match prepared {
    None if commanded => Log::begin(name, "check", number, &working.goal, None, place.map(|(entry, inner)| (entry, inner, round)), chained),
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
  settle(store::lock()?, name, &id, pid, answer)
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
    work: state.worked().clone().unwrap_or_default(),
    whole: pin::entry_whole(saga, &state.entry().clone().unwrap_or_default()),
  }
}

fn settle(guard: fs::File, name: &str, id: &str, pid: Option<u32>, answer: Answer) -> anyhow::Result<String> {
  if let Some(pid) = pid {
    runners::forget_runner(&guard, name, pid);
  }
  let receipt = keys::unlock_key(&guard, id, answer)?.applied()?;
  outcome::acknowledge(name, &receipt)?;
  drop(guard);
  if receipt.code == 2 {
    return Err(anyhow::Error::msg(receipt.outcome));
  }
  if receipt.keyless {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER));
  }
  Ok(receipt.outcome)
}

fn report(name: &str, passes: &[String], stop: &Stop) -> Outcome {
  let (saga, state) = store::load(name)?;
  if let Stop::Config(why) = stop {
    eprintln!("saga: {}", why);
    for line in print::hint_lines("run saga status to see every started saga and its steps") {
      eprintln!("{}", line);
    }
    return Ok(2);
  }
  if *stop == Stop::Complete && passes.is_empty() {
    println!("complete");
    return Ok(0);
  }
  if *stop == Stop::Complete {
    println!("{}: complete", saga.name);
    print::print_after(&saga, &state, name)?;
    return Ok(0);
  }
  if !stop.agent() {
    print::print_saga(&saga, &state, name)?;
    return Ok(0);
  }
  let fixing = state.fixing().map_or_else(String::new, |index| format!(", fix {} of {}", index + 1, saga.chapter[state.at(&saga)].steps.len()));
  println!("{}: stopped at step {} of {}{}", saga.name, state.at(&saga) + 1, saga.chapter.len(), fixing);
  if !passes.is_empty() {
    println!("since your last answer:");
    for line in passes.iter().take(SHOWN_PASSES) {
      println!("  {}", line);
    }
    if passes.len() > SHOWN_PASSES {
      println!("  and {} more", passes.len() - SHOWN_PASSES);
    }
  }
  match stop {
    Stop::Failed(why) => {
      let lines: Vec<&str> = why.lines().collect();
      println!("stop: check failed: {}", lines.first().copied().unwrap_or_default());
      for line in lines.iter().skip(1).skip(lines.len().saturating_sub(SHOWN_LINES + 1)) {
        println!("{}", line);
      }
    }
    _ => {
      println!("stop: review rejected (round {})", state.rejected());
      for (index, finding) in state.findings().iter().enumerate().filter(|(_, finding)| !finding.closed()) {
        println!("  {}. {}", index + 1, finding.text);
      }
    }
  }
  print::print_guide(&saga, &state, name)?;
  Ok(2)
}

pub(crate) fn go_session(session: &str) -> Outcome {
  let folder = request::project_state_folder().ok_or(NO_STATE_FOLDER).map_err(anyhow::Error::msg)?;
  fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  let owned = take_session(&folder, session)?;
  let mut watch = Watch::new(&folder)?;
  let stream = EventLog::in_folder(&folder);
  let cursor_path = folder.join("waits").join(format!("{}.cursor", session));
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
  let mut pressed: Option<String> = None;
  let mut acted = false;
  let mut first = true;
  loop {
    if !owned.still_ours() {
      return Ok(0);
    }
    for record in stream.read_from(&mut cursor) {
      match record {
        Ok(press) if press.acted() || !acted => {
          acted |= press.acted();
          pressed = Some(said(&press));
        }
        Ok(_) => {}
        Err(line) => warn::warn(format!("skipped a press stream line without seven fields: {}", line)),
      }
    }
    save_cursor(&cursor_path, cursor);
    let names = names(None)?;
    let done = |name: &String| store::load(name).is_ok_and(|(_, state)| machine::lifecycle(&state) == Lifecycle::Complete);
    if first && !names.is_empty() && names.iter().all(done) {
      return Ok(0);
    }
    first = false;
    let mut woke = false;
    let mut blocks = Vec::new();
    for name in &names {
      let (passes, stop) = drive(name, false)?;
      let agent = stop.agent();
      woke |= agent || (stop == Stop::Complete && !passes.is_empty());
      blocks.push((name.clone(), passes, stop));
      if agent {
        break;
      }
    }
    if woke || acted {
      if let Some(press) = pressed.take() {
        println!("{}", press);
      }
      for (index, (name, passes, stop)) in blocks.iter().enumerate() {
        print!("{}", if index > 0 { "\n" } else { "" });
        report(name, passes, stop)?;
      }
      return Ok(2);
    }
    pressed = None;
    acted = false;
    let Some(left) = deadline.checked_duration_since(Instant::now()) else { return Ok(0) };
    println!("waiting for the user");
    use std::io::Write;
    let _ = std::io::stdout().flush();
    watch.next_change(left);
  }
}

fn save_cursor(path: &Path, cursor: u64) {
  let partial = path.with_extension("cursor.partial");
  let saved = fs::write(&partial, cursor.to_string()).and_then(|()| fs::rename(&partial, path));
  if let Err(error) = saved {
    warn::warn(format!("cannot write {}: {}", path.display(), error));
  }
}

fn said(press: &Press) -> String {
  let pressed = format!("the user pressed {} on the {} request of {}: {}", press.answer, press.kind, press.tool, press.title);
  match press.outcome.as_str() {
    "acted" => pressed,
    "stale" => format!("{}, which was stale", pressed),
    "dismissed" => format!("{}, which was dismissed", pressed),
    failed => format!("{}, which {}", pressed, failed),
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

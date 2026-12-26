use crate::output::warn;
use crate::state::history;
use lib::process::Used;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const FOLDER: &str = ".saga/agents";

fn log_path(name: &str) -> PathBuf {
  PathBuf::from(FOLDER).join(format!("{}.log", name))
}

fn run_path(name: &str) -> PathBuf {
  PathBuf::from(FOLDER).join(format!("{}.run", name))
}

fn record_lock(record: &Path) -> Option<fs::File> {
  let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(record.with_extension("lock")).ok()?;
  file.lock().ok()?;
  Some(file)
}

fn kept_path(name: &str, entry: &str, inner: usize, kind: &str) -> PathBuf {
  PathBuf::from(FOLDER).join(name).join(format!("{}-{}.{}", entry, inner, kind))
}

fn tokens_path(name: &str) -> PathBuf {
  PathBuf::from(FOLDER).join(format!("{}.tokens", name))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenLine {
  tokens: Counts,
}

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Counts {
  new: u64,
  cached: u64,
  #[serde(default)]
  output: u64,
  #[serde(default)]
  calls: u64,
}

fn token_line(text: &str) -> Option<Counts> {
  serde_json::from_str::<TokenLine>(text).ok().map(|line| line.tokens)
}

#[derive(Clone)]
struct Session {
  id: String,
  begun: bool,
}

/// What `saga status --tokens` prints for an agent that nobody named.
pub(crate) const UNNAMED: &str = "unknown";

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct ModelLine {
  model: String,
}

fn model_line(text: &str) -> Option<String> {
  let named = serde_json::from_str::<ModelLine>(text).ok()?.model;
  let words: Vec<&str> = named.split_whitespace().collect();
  (!words.is_empty()).then(|| words.join(" "))
}

fn session_line(text: &str) -> Option<Session> {
  let words: Vec<&str> = text.trim_end().strip_prefix("session: ")?.split(' ').collect();
  let (id, turn) = match words[..] {
    [id] => (id, None),
    [id, "turn", turn] => (id, Some(turn.parse::<u64>().ok()?)),
    _ => return None,
  };
  let named = !id.is_empty() && !id.contains(char::is_whitespace);
  named.then(|| Session {
    id: String::from(id),
    begun: turn == Some(1),
  })
}

fn total_line(text: &str) -> Option<Counts> {
  let mut parts = text.trim_end().strip_prefix("tokens so far in this session: ")?.split(", ").peekable();
  let mut take = |unit: &str| {
    let number = parts.peek()?.strip_suffix(unit)?.strip_suffix(' ')?.parse::<u64>().ok()?;
    parts.next();
    Some(number)
  };
  let total = Counts {
    new: take("new")?,
    cached: take("cached")?,
    output: take("output").unwrap_or_default(),
    calls: take("calls").unwrap_or_default(),
  };
  parts.next().is_none().then_some(total)
}

fn totals_path() -> PathBuf {
  PathBuf::from(FOLDER).join("totals.sessions")
}

fn spent_since(session: &Session, total: Counts) -> std::io::Result<Option<Counts>> {
  let _held = locked(&totals_path().with_extension("sessions.lock"))?;
  let text = fs::read_to_string(totals_path()).unwrap_or_default();
  let (own, others): (Vec<&str>, Vec<&str>) = text.lines().partition(|line| line.split(' ').next() == Some(session.id.as_str()));
  let last = own.first().and_then(|line| {
    let mut numbers = line.split(' ').skip(1).map(str::parse::<u64>);
    let mut next = || numbers.next()?.ok();
    Some(Counts {
      new: next()?,
      cached: next()?,
      output: next()?,
      calls: next()?,
    })
  });
  let last = if session.begun { Some(Counts::default()) } else { last };
  let mut lines: Vec<String> = others.iter().map(|line| format!("{}\n", line)).collect();
  lines.push(format!("{} {} {} {} {}\n", session.id, total.new, total.cached, total.output, total.calls));
  fs::write(totals_path(), lines.concat())?;
  let since = |last: Counts| {
    Some(Counts {
      new: total.new.checked_sub(last.new)?,
      cached: total.cached.checked_sub(last.cached)?,
      output: total.output.saturating_sub(last.output),
      calls: total.calls.saturating_sub(last.calls),
    })
  };
  Ok(last.and_then(since))
}

pub(crate) const REVIEWER: &str = "reviewer";

pub(crate) const SECOND_OPINION: &str = "second-opinion";

#[derive(Clone, PartialEq)]
struct Run {
  entry: String,
  inner: usize,
  round: usize,
  agent: String,
}

/// What an agent's runs in one round of a step spent, and the model it said it is.
pub(crate) struct Spent {
  run: Run,
  pub(crate) new: u64,
  pub(crate) cached: u64,
  pub(crate) model: Option<String>,
}

impl Spent {
  pub(crate) fn place(&self) -> (&str, usize) {
    (&self.run.entry, self.run.inner)
  }

  pub(crate) fn round(&self) -> usize {
    self.run.round
  }

  pub(crate) fn agent(&self) -> &str {
    &self.run.agent
  }

  pub(crate) fn said_nothing(&self) -> bool {
    self.model.is_none() && self.new + self.cached == 0
  }

  fn line(&self) -> String {
    let Run { entry, inner, round, agent } = &self.run;
    let model = self.model.as_ref().map_or_else(String::new, |model| format!(" {}", model));
    format!("{} {} {} {} {} {}{}\n", entry, inner, round, agent, self.new, self.cached, model)
  }
}

fn spent(line: &str) -> Option<Spent> {
  let words: Vec<&str> = line.splitn(7, ' ').collect();
  let (place, agent, counts, model) = match words[..] {
    [entry, inner, round, new, cached] => ((entry, inner, round), REVIEWER, [new, cached], None),
    [entry, inner, round, agent, new, cached] => ((entry, inner, round), agent, [new, cached], None),
    [entry, inner, round, agent, new, cached, model] => ((entry, inner, round), agent, [new, cached], Some(String::from(model))),
    _ => return None,
  };
  let run = Run {
    entry: String::from(place.0),
    inner: place.1.parse().ok()?,
    round: place.2.parse().ok()?,
    agent: String::from(agent),
  };
  Some(Spent {
    run,
    new: counts[0].parse().ok()?,
    cached: counts[1].parse().ok()?,
    model,
  })
}

pub(crate) fn runs(name: &str) -> Vec<Spent> {
  fs::read_to_string(tokens_path(name)).unwrap_or_default().lines().filter_map(spent).collect()
}

fn locked(path: &Path) -> std::io::Result<fs::File> {
  let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
  file.lock()?;
  Ok(file)
}

fn add_run(name: &str, run: &Run, tokens: Counts, model: Option<String>) -> std::io::Result<()> {
  let _held = locked(&tokens_path(name).with_extension("tokens.lock"))?;
  let mut runs = runs(name);
  match runs.iter_mut().find(|had| had.run == *run) {
    Some(had) => {
      had.new += tokens.new;
      had.cached += tokens.cached;
      had.model = model.or(had.model.take());
    }
    None => runs.push(Spent {
      run: run.clone(),
      new: tokens.new,
      cached: tokens.cached,
      model,
    }),
  }
  fs::write(tokens_path(name), runs.iter().map(Spent::line).collect::<String>())
}

pub(crate) fn now_millis() -> u64 {
  std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
}

fn uncounted(kept: std::io::Result<()>) {
  if let Err(error) = kept {
    warn::warn(format!("cannot write the token counts in {}: {}", FOLDER, error));
  }
}

#[derive(Default)]
struct Told {
  session: Option<Session>,
  spent: Counts,
  used: Used,
}

#[derive(Clone)]
pub(crate) struct Log {
  path: PathBuf,
  record: Option<PathBuf>,
  file: Arc<Mutex<Option<fs::File>>>,
  mask: Option<String>,
  warned: Arc<AtomicBool>,
  counted: Option<(String, Run)>,
  named: bool,
  told: Arc<Mutex<Told>>,
  kept: Option<(PathBuf, PathBuf)>,
  started: Option<u64>,
  scored: Arc<Mutex<Option<(String, usize)>>>,
  printed: Arc<std::sync::atomic::AtomicUsize>,
}

impl Log {
  pub(crate) fn begin(name: &str, agent: &str, step: usize, title: &str, mask: Option<&str>, counted: Option<(String, usize, usize)>, chained: bool) -> Log {
    let place = counted.as_ref().map(|(entry, inner, _)| (entry.clone(), *inner));
    let round = counted.map_or(1, |(_, _, round)| round);
    let written = place.as_ref().map(|(entry, inner)| format!("place {} {}", entry, inner));
    let _ = fs::create_dir_all(FOLDER);
    let _held = record_lock(&run_path(name));
    let record = fs::read_to_string(run_path(name)).unwrap_or_default();
    let last = field(&record, "place").map(|place| format!("place {}", place));
    let placed_same = written.is_some() && last == written;
    let same_step = placed_same || chained;
    let started = now_millis();
    let opened = fs::create_dir_all(FOLDER).and_then(|()| {
      let (mut file, from) = if same_step {
        let mut kept = fs::OpenOptions::new().append(true).open(log_path(name))?;
        writeln!(kept)?;
        let from = if placed_same { from(&record) } else { kept.metadata()?.len() };
        (kept, from)
      } else {
        (fs::File::create(log_path(name))?, 0)
      };
      writeln!(file, "{} step {}: {}", agent, step, title)?;
      writeln!(file, "run: started {} {} round {}", started, agent, round)?;
      let placed = written.as_ref().map_or_else(String::new, |written| format!("{}\n", written));
      let heading = format!("head {} step {}: {}\n", agent, step, title);
      fs::write(run_path(name), format!("pid {}\nstarted {}\n{}{}from {}\n", std::process::id(), started, placed, heading, from))?;
      Ok(file)
    });
    let file = match opened {
      Ok(file) => Some(file),
      Err(error) => {
        warn::warn(format!("cannot write {}: {}", log_path(name).display(), error));
        None
      }
    };
    let mut log = Log::over(log_path(name), Some(run_path(name)), file, mask);
    log.kept = place.as_ref().map(|(entry, inner)| (kept_path(name, entry, *inner, "log"), kept_path(name, entry, *inner, "run")));
    log.counted = place.map(|(entry, inner)| {
      let agent = String::from(agent);
      (String::from(name), Run { entry, inner, round, agent })
    });
    if let Some((name, run)) = log.counted.as_ref().filter(|_| [REVIEWER, SECOND_OPINION].contains(&agent)) {
      uncounted(add_run(name, run, Counts::default(), None));
    }
    log.started = Some(started);
    log.scored = Arc::new(Mutex::new(Some((String::from(agent), step))));
    log
  }

  /// Shows the agent under the name its hook was given, whatever model it says it is.
  pub(crate) fn named(mut self, name: Option<String>) -> Log {
    if let Some(model) = name {
      if self.file.lock().is_ok_and(|file| file.is_some()) {
        let line = serde_json::to_string(&ModelLine { model }).expect("a line of one string");
        if let Some(problem) = self.append(line.as_bytes()) {
          warn::warn(problem);
        }
      } else if let Some((name, run)) = &self.counted {
        uncounted(add_run(name, run, Counts::default(), Some(model)));
      }
      self.named = true;
    }
    self
  }

  pub(crate) fn none() -> Log {
    Log::over(PathBuf::new(), None, None, None)
  }

  #[cfg(test)]
  pub(crate) fn into_file(path: PathBuf) -> Log {
    let file = fs::File::create(&path).ok();
    Log::over(path, None, file, None)
  }

  fn over(path: PathBuf, record: Option<PathBuf>, file: Option<fs::File>, mask: Option<&str>) -> Log {
    Log {
      path,
      record,
      file: Arc::new(Mutex::new(file)),
      mask: mask.map(String::from),
      warned: Arc::new(AtomicBool::new(false)),
      counted: None,
      named: false,
      told: Arc::new(Mutex::new(Told::default())),
      kept: None,
      started: None,
      scored: Arc::new(Mutex::new(None)),
      printed: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    }
  }

  fn append(&self, line: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(line);
    let text = match &self.mask {
      Some(id) if !id.is_empty() => text.replace(id.as_str(), "<id>"),
      _ => text.into_owned(),
    };
    if self.named && model_line(&text).is_some() {
      return None;
    }
    let Ok(mut file) = self.file.lock() else { return None };
    let file = file.as_mut()?;
    if let Some(counted) = &self.counted {
      uncounted(self.count(counted, &text));
    }
    let error = writeln!(file, "{}", text.trim_end_matches('\r')).err()?;
    let first = !self.warned.swap(true, Ordering::SeqCst);
    first.then(|| format!("cannot write {}: {}", self.path.display(), error))
  }

  fn count(&self, (name, run): &(String, Run), text: &str) -> std::io::Result<()> {
    if let Some(model) = model_line(text) {
      return add_run(name, run, Counts::default(), Some(model));
    }
    let Ok(mut told) = self.told.lock() else { return Ok(()) };
    if let Some(session) = session_line(text) {
      told.session = Some(session);
    }
    let spent = match (token_line(text), total_line(text), told.session.as_ref()) {
      (Some(spent), _, _) => Some(spent),
      (None, Some(total), Some(session)) => spent_since(session, total)?,
      _ => None,
    };
    let Some(spent) = spent else { return Ok(()) };
    let sum = told.spent;
    told.spent = Counts {
      new: sum.new + spent.new,
      cached: sum.cached + spent.cached,
      output: sum.output + spent.output,
      calls: sum.calls + spent.calls,
    };
    add_run(name, run, spent, None)
  }

  pub(crate) fn follow<R: std::io::Read + Send + 'static>(&self, mut stream: R, into: Option<Arc<Mutex<Vec<u8>>>>) -> std::thread::JoinHandle<()> {
    let log = self.clone();
    std::thread::spawn(move || {
      let write = |line: &[u8]| {
        log.printed.fetch_add(1, Ordering::SeqCst);
        if let Some(problem) = log.append(line) {
          warn::warn(problem);
        }
      };
      let mut pending = Vec::new();
      let mut chunk = [0u8; 4096];
      while let Ok(count) = stream.read(&mut chunk) {
        if count == 0 {
          break;
        }
        if let Some(into) = &into
          && let Ok(mut held) = into.lock()
        {
          held.extend_from_slice(&chunk[..count]);
        }
        pending.extend_from_slice(&chunk[..count]);
        while let Some(at) = pending.iter().position(|byte| *byte == b'\n') {
          let line: Vec<u8> = pending.drain(..=at).collect();
          write(&line[..line.len() - 1]);
        }
      }
      if !pending.is_empty() {
        write(&pending);
      }
    })
  }

  pub(crate) fn used(&self, used: Used) {
    let _ = self.told.lock().map(|mut told| told.used = used);
  }

  pub(crate) fn note(&self, line: &str) {
    if let Some(problem) = self.append(line.as_bytes()) {
      warn::warn(problem);
    }
  }

  pub(crate) fn follow_tool<R: std::io::Read + Send + 'static>(&self, mut stream: R, into: Option<Arc<Mutex<Vec<u8>>>>) -> std::thread::JoinHandle<()> {
    let log = self.clone();
    std::thread::spawn(move || {
      let write = |line: &[u8]| {
        log.printed.fetch_add(1, Ordering::SeqCst);
        let mut prefixed = b"tool+ ".to_vec();
        prefixed.extend_from_slice(line);
        if let Some(problem) = log.append(&prefixed) {
          warn::warn(problem);
        }
      };
      let mut pending = Vec::new();
      let mut chunk = [0u8; 4096];
      while let Ok(count) = stream.read(&mut chunk) {
        if count == 0 {
          break;
        }
        if let Some(into) = &into
          && let Ok(mut held) = into.lock()
        {
          held.extend_from_slice(&chunk[..count]);
        }
        pending.extend_from_slice(&chunk[..count]);
        while let Some(at) = pending.iter().position(|byte| *byte == b'\n') {
          let line: Vec<u8> = pending.drain(..=at).collect();
          write(&line[..line.len() - 1]);
        }
      }
      if !pending.is_empty() {
        write(&pending);
      }
    })
  }

  pub(crate) fn end(&self, outcome: &str) {
    self.close(outcome);
    let Some((log, record)) = &self.kept else { return };
    let made = log.parent().map_or(Ok(()), fs::create_dir_all);
    let start = self.record.as_ref().map_or(0, |from| from_path(from));
    let copied = made.and_then(|()| copy_from(&self.path, start, log)).and_then(|_| self.record.as_ref().map_or(Ok(0), |from| fs::copy(from, record)));
    if let Err(error) = copied {
      warn::warn(format!("cannot write {}: {}", log.display(), error));
    }
  }

  fn close(&self, outcome: &str) {
    let at = now_millis();
    let scored = self.scored.lock().ok().and_then(|mut scored| scored.take());
    if let (Some((agent, step)), Some(started)) = (scored, self.started) {
      let printed = self.printed.load(Ordering::SeqCst);
      let outcome = outcome.lines().next().unwrap_or_default();
      let (spent, used) = self.told.lock().map(|told| (told.spent, told.used)).unwrap_or_default();
      let took = at.saturating_sub(started);
      let numbers = [took, printed as u64, spent.new, spent.cached, spent.output, spent.calls, used.cpu, used.memory].map(|number| number.to_string());
      history::record(&[format!("Run ended on step {}: {} {} {}", step, agent, outcome, numbers.join(" "))]);
    }
    let Ok(mut file) = self.file.lock() else { return };
    let Some(mut closing) = file.take() else { return };
    let outcome = outcome.lines().next().unwrap_or_default();
    if let Err(error) = writeln!(closing, "run: ended {} {}", at, outcome) {
      warn::warn(format!("cannot write {}: {}", self.path.display(), error));
    }
    let Some(record) = &self.record else { return };
    let ended = format!("ended {}\noutcome {}\n", at, outcome);
    let appended = fs::OpenOptions::new().append(true).open(record).and_then(|mut file| file.write_all(ended.as_bytes()));
    if let Err(error) = appended {
      warn::warn(format!("cannot write {}: {}", record.display(), error));
    }
  }
}

pub(crate) fn remove(name: &str) {
  let _ = fs::remove_file(log_path(name));
  let _ = fs::remove_file(run_path(name));
  let _ = fs::remove_file(tokens_path(name));
  let _ = fs::remove_file(PathBuf::from(FOLDER).join(format!("{}.tokens.lock", name)));
  let _ = fs::remove_dir_all(PathBuf::from(FOLDER).join(name));
}

fn copy_from(path: &Path, start: u64, to: &Path) -> std::io::Result<u64> {
  use std::io::Seek;
  let mut source = fs::File::open(path)?;
  source.seek(std::io::SeekFrom::Start(start))?;
  std::io::copy(&mut source, &mut fs::File::create(to)?)
}

fn from(record: &str) -> u64 {
  field(record, "from").and_then(|at| at.parse().ok()).unwrap_or_default()
}

fn from_path(record: &Path) -> u64 {
  from(&fs::read_to_string(record).unwrap_or_default())
}

fn field<'a>(record: &'a str, key: &str) -> Option<&'a str> {
  record.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
}

fn state_line(record_path: &Path, log: &Path) -> String {
  let record = fs::read_to_string(record_path).unwrap_or_default();
  let started = field(&record, "started").and_then(|at| at.parse::<u64>().ok()).unwrap_or_default();
  if let Some(ended) = field(&record, "ended") {
    let outcome = field(&record, "outcome").unwrap_or_default();
    return format!("ended {} {} {}", started, ended, outcome).trim_end().to_string();
  }
  let alive = field(&record, "pid").and_then(|pid| pid.parse().ok()).is_some_and(lib::process::exists);
  if alive {
    return format!("running {}", started);
  }
  let written = fs::metadata(log).and_then(|found| found.modified()).ok();
  let ended = written.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(started, |since| since.as_millis() as u64);
  format!("ended {} {}", started, ended)
}

pub(crate) fn output(name: &str) -> String {
  printed(&log_path(name), &run_path(name))
}

pub(crate) fn kept_output(name: &str, entry: &str, inner: usize) -> String {
  printed(&kept_path(name, entry, inner, "log"), &kept_path(name, entry, inner, "run"))
}

fn printed(log: &Path, record_path: &Path) -> String {
  let Ok(text) = fs::read_to_string(log) else { return String::new() };
  let Some((first, rest)) = text.split_once('\n') else { return String::new() };
  let record = fs::read_to_string(record_path).unwrap_or_default();
  let head = field(&record, "head").unwrap_or(first);
  format!("{}\n{}\n{}", head, state_line(record_path, log), rest)
}

#[cfg(test)]
mod tests {
  use super::*;
  use lib::spawn::{Start, command, drain, wait};
  use std::process::Stdio;

  fn unwritable() -> Log {
    let file = fs::File::open("/dev/null").unwrap();
    Log::over(PathBuf::from("/dev/null"), None, Some(file), None)
  }

  #[test]
  fn the_first_failed_append_gives_its_warning() {
    let log = unwritable();

    let warned = log.append(b"a line");

    assert!(warned.is_some_and(|warning| warning.starts_with("cannot write /dev/null: ")));
  }

  #[test]
  fn a_failed_append_after_the_first_warns_no_more() {
    let log = unwritable();
    log.append(b"a line");

    assert_eq!(log.append(b"another line"), None);
  }

  #[test]
  fn an_ended_log_takes_no_more_lines() {
    let log = unwritable();
    log.end("approved");

    assert_eq!(log.append(b"a late line"), None);
  }

  #[test]
  fn each_line_reaches_the_log_as_the_command_prints_it() {
    let path = std::env::temp_dir().join(format!("spawn-log-{}", std::process::id()));
    let log = Log::into_file(path.clone());
    let mut child = command("echo one; sleep 1; echo two", Start::Now, &[], None).stdout(Stdio::piped()).spawn().unwrap();
    let readers = vec![log.follow(child.stdout.take().unwrap(), None)];
    std::thread::sleep(std::time::Duration::from_millis(500));
    let early = std::fs::read_to_string(&path).unwrap();

    wait(&mut child, std::time::Duration::from_secs(5), std::time::Duration::from_millis(10)).unwrap();
    assert!(drain(readers, std::time::Duration::from_secs(1)));
    let whole = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    assert!(early.contains("one") && !early.contains("two"), "{}", early);
    assert!(whole.contains("one") && whole.contains("two"), "{}", whole);
  }
}

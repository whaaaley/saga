use crate::output::warn;
use crate::state::history;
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Counts {
  new: u64,
  cached: u64,
}

pub(crate) fn token_line(text: &str) -> Option<(u64, u64)> {
  serde_json::from_str::<TokenLine>(text).ok().map(|line| (line.tokens.new, line.tokens.cached))
}

pub(crate) type Count = (String, usize, usize, u64, u64);

pub(crate) fn tokens(name: &str) -> Vec<Count> {
  let text = fs::read_to_string(tokens_path(name)).unwrap_or_default();
  let read = |line: &str| {
    let mut parts = line.split(' ');
    let entry = String::from(parts.next()?);
    Some((entry, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
  };
  text.lines().filter_map(read).collect()
}

fn stamps_path(name: &str) -> PathBuf {
  PathBuf::from(FOLDER).join(format!("{}.stamps", name))
}

fn counts_lock(name: &str) -> std::io::Result<fs::File> {
  let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(PathBuf::from(FOLDER).join(format!("{}.tokens.lock", name)))?;
  file.lock()?;
  Ok(file)
}

pub(crate) fn restamp_tokens(name: &str, stamped: &[(String, String)]) {
  if stamped.is_empty() || !Path::new(FOLDER).exists() {
    return;
  }
  let Ok(_held) = counts_lock(name) else { return };
  let renames: Vec<String> = stamped.iter().map(|(old, new)| format!("{} {}\n", old, new)).collect();
  let recorded = fs::OpenOptions::new().create(true).append(true).open(stamps_path(name)).and_then(|mut file| file.write_all(renames.concat().as_bytes()));
  if let Err(error) = recorded {
    warn::warn(format!("cannot write {}: {}", stamps_path(name).display(), error));
  }
  for (old, new) in stamped {
    let Ok(listed) = fs::read_dir(PathBuf::from(FOLDER).join(name)) else { break };
    for found in listed.flatten() {
      let file = found.file_name().to_string_lossy().into_owned();
      if let Some(rest) = file.strip_prefix(&format!("{}-", old)) {
        let _ = fs::rename(found.path(), found.path().with_file_name(format!("{}-{}", new, rest)));
      }
    }
  }
  let counts = tokens(name);
  let renamed = |entry: &String| stamped.iter().find(|(old, _)| old == entry).map_or_else(|| entry.clone(), |(_, new)| new.clone());
  let lines: Vec<String> = counts.iter().map(|(entry, inner, round, new, cached)| format!("{} {} {} {} {}\n", renamed(entry), inner, round, new, cached)).collect();
  if lines.is_empty() {
    return;
  }
  if let Err(error) = fs::write(tokens_path(name), lines.concat()) {
    warn::warn(format!("cannot write {}: {}", tokens_path(name).display(), error));
  }
}

fn restamped(name: &str, entry: &str) -> String {
  let stamps = fs::read_to_string(stamps_path(name)).unwrap_or_default();
  let renames = stamps.lines().filter_map(|line| line.split_once(' '));
  renames.fold(String::from(entry), |id, (old, new)| if id == old { String::from(new) } else { id })
}

fn add_tokens(name: &str, (entry, inner): &(String, usize), round: usize, new: u64, cached: u64) -> std::io::Result<()> {
  let _held = counts_lock(name)?;
  let entry = &restamped(name, entry);
  let mut counts = tokens(name);
  match counts.iter_mut().find(|count| &count.0 == entry && count.1 == *inner && count.2 == round) {
    Some(count) => {
      count.3 += new;
      count.4 += cached;
    }
    None => counts.push((entry.clone(), *inner, round, new, cached)),
  }
  let lines: Vec<String> = counts.iter().map(|(entry, inner, round, new, cached)| format!("{} {} {} {} {}\n", entry, inner, round, new, cached)).collect();
  fs::write(tokens_path(name), lines.concat())
}

fn now_millis() -> u64 {
  std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
}

#[derive(Clone)]
pub(crate) struct Log {
  path: PathBuf,
  record: Option<PathBuf>,
  file: Arc<Mutex<Option<fs::File>>>,
  mask: Option<String>,
  warned: Arc<AtomicBool>,
  counted: Option<(String, (String, usize), usize)>,
  counting: Arc<Mutex<()>>,
  kept: Option<(PathBuf, PathBuf)>,
  part: Option<Part>,
  started: Option<u64>,
  scored: Arc<Mutex<Option<(String, usize)>>>,
  printed: Arc<std::sync::atomic::AtomicUsize>,
}

pub(crate) struct Head<'a> {
  pub(crate) agent: &'a str,
  pub(crate) model: Option<&'a str>,
}

impl Head<'_> {
  pub(crate) fn of(agent: &str) -> Head<'_> {
    Head { agent, model: None }
  }

  fn line(&self, round: usize) -> String {
    let model = self.model.map_or_else(String::new, |model| format!(" model {}", model));
    format!("{} round {}{}", self.agent, round, model)
  }
}

#[derive(Clone)]
struct Part {
  name: String,
  written: Option<String>,
  heading: String,
  started: u64,
}

static APPENDING: Mutex<()> = Mutex::new(());

fn part_path(name: &str, k: usize) -> PathBuf {
  PathBuf::from(FOLDER).join(format!("{}.{}.part", name, k))
}

impl Log {
  pub(crate) fn begin(name: &str, head: Head, step: usize, goal: &str, mask: Option<&str>, counted: Option<(String, usize, usize)>, chained: bool) -> Log {
    let agent = head.agent.split(' ').next().unwrap_or(head.agent);
    let place = counted.as_ref().map(|(entry, inner, _)| (restamped(name, entry), *inner));
    let round = counted.map_or(1, |(_, _, round)| round);
    let written = place.as_ref().map(|(entry, inner)| format!("place {} {}", entry, inner));
    let _ = fs::create_dir_all(FOLDER);
    let _held = record_lock(&run_path(name));
    let record = fs::read_to_string(run_path(name)).unwrap_or_default();
    let last = field(&record, "place").map(|place| String::from(place).split_once(' ').map_or_else(String::new, |(entry, inner)| format!("place {} {}", restamped(name, entry), inner)));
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
      writeln!(file, "{} step {}: {}", agent, step, goal)?;
      writeln!(file, "run: started {} {}", started, head.line(round))?;
      let placed = written.as_ref().map_or_else(String::new, |written| format!("{}\n", written));
      let heading = format!("head {} step {}: {}\n", agent, step, goal);
      fs::write(run_path(name), format!("pid {}\nstarted {}\n{}{}from {}\n", std::process::id(), started, placed, heading, from))?;
      let _ = fs::remove_file(stamps_path(name));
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
    log.counted = place.map(|place| (String::from(name), place, round));
    log.started = Some(started);
    log.scored = Arc::new(Mutex::new(Some((String::from(agent), step))));
    log
  }

  pub(crate) fn begin_part(name: &str, (k, who, model): (usize, &str, Option<&str>), step: usize, goal: &str, mask: Option<&str>, counted: Option<(String, usize, usize)>) -> Log {
    let agent = format!("reviewer {}", k);
    let place = counted.as_ref().map(|(entry, inner, _)| (restamped(name, entry), *inner));
    let round = counted.map_or(1, |(_, _, round)| round);
    let started = now_millis();
    let opened = fs::create_dir_all(FOLDER).and_then(|()| {
      let mut file = fs::File::create(part_path(name, k))?;
      writeln!(file, "{} step {}: {}", agent, step, goal)?;
      let named = format!("reviewer {} {}", k, who);
      writeln!(file, "run: started {} {}", started, Head { agent: &named, model }.line(round))?;
      Ok(file)
    });
    let file = match opened {
      Ok(file) => Some(file),
      Err(error) => {
        warn::warn(format!("cannot write {}: {}", part_path(name, k).display(), error));
        None
      }
    };
    let mut log = Log::over(part_path(name, k), None, file, mask);
    log.kept = place.as_ref().map(|(entry, inner)| (kept_path(name, entry, *inner, "log"), kept_path(name, entry, *inner, "run")));
    log.part = Some(Part {
      name: String::from(name),
      written: place.as_ref().map(|(entry, inner)| format!("place {} {}", entry, inner)),
      heading: format!("head {} step {}: {}\n", agent, step, goal),
      started,
    });
    log.counted = place.map(|place| (String::from(name), place, round));
    log.started = Some(started);
    log.scored = Arc::new(Mutex::new(Some((String::from("reviewer"), step))));
    log
  }

  fn append_part(&self, part: &Part, outcome: &str, ended: u64) -> std::io::Result<()> {
    let _held = APPENDING.lock();
    let _record = record_lock(&run_path(&part.name));
    let text = fs::read_to_string(&self.path)?;
    let record = fs::read_to_string(run_path(&part.name)).unwrap_or_default();
    let last = field(&record, "place").map(|place| String::from(place).split_once(' ').map_or_else(String::new, |(entry, inner)| format!("place {} {}", restamped(&part.name, entry), inner)));
    let same_step = part.written.is_some() && last == part.written;
    let from = if same_step {
      fs::OpenOptions::new().append(true).open(log_path(&part.name))?.write_all(format!("\n{}", text).as_bytes())?;
      from(&record)
    } else {
      fs::write(log_path(&part.name), &text)?;
      0
    };
    let placed = part.written.as_ref().map_or_else(String::new, |written| format!("{}\n", written));
    let outcome = outcome.lines().next().unwrap_or_default();
    let run = format!("pid {}\nstarted {}\n{}{}from {}\nended {}\noutcome {}\n", std::process::id(), part.started, placed, part.heading, from, ended, outcome);
    fs::write(run_path(&part.name), run)?;
    fs::remove_file(&self.path)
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
      counting: Arc::new(Mutex::new(())),
      kept: None,
      part: None,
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
    let Ok(mut file) = self.file.lock() else { return None };
    let file = file.as_mut()?;
    if let (Some((name, place, round)), Some((new, cached))) = (&self.counted, token_line(&text))
      && let Ok(_held) = self.counting.lock()
      && let Err(error) = add_tokens(name, place, *round, new, cached)
    {
      warn::warn(format!("cannot write {}: {}", tokens_path(name).display(), error));
    }
    let error = writeln!(file, "{}", text.trim_end_matches('\r')).err()?;
    let first = !self.warned.swap(true, Ordering::SeqCst);
    first.then(|| format!("cannot write {}: {}", self.path.display(), error))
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
    let ended = self.close(outcome);
    let (path, record_from) = match &self.part {
      Some(part) => {
        if let Err(error) = self.append_part(part, outcome, ended) {
          warn::warn(format!("cannot write {}: {}", log_path(&part.name).display(), error));
          return;
        }
        (log_path(&part.name), Some(run_path(&part.name)))
      }
      None => (self.path.clone(), self.record.clone()),
    };
    let Some((log, record)) = &self.kept else { return };
    let made = log.parent().map_or(Ok(()), fs::create_dir_all);
    let start = record_from.as_ref().map_or(0, |from| from_path(from));
    let copied = made.and_then(|()| copy_from(&path, start, log)).and_then(|_| record_from.as_ref().map_or(Ok(0), |from| fs::copy(from, record)));
    if let Err(error) = copied {
      warn::warn(format!("cannot write {}: {}", log.display(), error));
    }
  }

  fn close(&self, outcome: &str) -> u64 {
    let at = now_millis();
    let scored = self.scored.lock().ok().and_then(|mut scored| scored.take());
    if let (Some((agent, step)), Some(started)) = (scored, self.started) {
      let printed = self.printed.load(Ordering::SeqCst);
      let outcome = outcome.lines().next().unwrap_or_default();
      history::record(&[format!("Run ended on step {}: {} {} {} {}", step, agent, outcome, at.saturating_sub(started), printed)]);
    }
    let Ok(mut file) = self.file.lock() else { return at };
    let Some(mut closing) = file.take() else { return at };
    let outcome = outcome.lines().next().unwrap_or_default();
    if let Err(error) = writeln!(closing, "run: ended {} {}", at, outcome) {
      warn::warn(format!("cannot write {}: {}", self.path.display(), error));
    }
    let Some(record) = &self.record else { return at };
    let ended = format!("ended {}\noutcome {}\n", at, outcome);
    let appended = fs::OpenOptions::new().append(true).open(record).and_then(|mut file| file.write_all(ended.as_bytes()));
    if let Err(error) = appended {
      warn::warn(format!("cannot write {}: {}", record.display(), error));
    }
    at
  }
}

pub(crate) fn remove(name: &str) {
  let _ = fs::remove_file(log_path(name));
  let _ = fs::remove_file(run_path(name));
  let _ = fs::remove_file(tokens_path(name));
  let _ = fs::remove_file(stamps_path(name));
  let _ = fs::remove_file(PathBuf::from(FOLDER).join(format!("{}.tokens.lock", name)));
  let parts = fs::read_dir(FOLDER).into_iter().flatten().flatten();
  for found in parts.filter(|found| found.file_name().to_string_lossy().strip_prefix(&format!("{}.", name)).is_some_and(|rest| rest.ends_with(".part"))) {
    let _ = fs::remove_file(found.path());
  }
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
  let alive = field(&record, "pid").is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit()) && PathBuf::from("/proc").join(pid).exists());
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

  fn full() -> Log {
    let file = fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
    Log::over(PathBuf::from("/dev/full"), None, Some(file), None)
  }

  #[test]
  fn the_first_failed_append_gives_its_warning() {
    let log = full();

    let warned = log.append(b"a line");

    assert!(warned.is_some_and(|warning| warning.starts_with("cannot write /dev/full: ")));
  }

  #[test]
  fn a_failed_append_after_the_first_warns_no_more() {
    let log = full();
    log.append(b"a line");

    assert_eq!(log.append(b"another line"), None);
  }

  #[test]
  fn an_ended_log_takes_no_more_lines() {
    let log = full();
    log.end("approved");

    assert_eq!(log.append(b"a late line"), None);
  }
}

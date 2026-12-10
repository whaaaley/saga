use crate::format::saga::{self, Saga};
use crate::progression::progress;
use crate::state::types::{Event, Lifecycle, STATE_FOLDER, State};
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn history_path(name: &str) -> String {
  format!("{}/history/{}.log", STATE_FOLDER, name)
}

// Events a command caused, held until its next state write numbers them and keeps them in that same signed write.
pub(crate) static STAGED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

// Whether this command recorded events, even none, so its history exists afterward as every recording leaves it.
static RECORDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// Stages the events a command causes, for the state write that records their cause to carry, so call it before that write.
pub(crate) fn record(events: &[String]) {
  RECORDED.store(true, std::sync::atomic::Ordering::Relaxed);
  if let Ok(mut staged) = STAGED.lock() {
    staged.extend(events.iter().map(|event| event.replace('\n', " ")));
  }
}

// Numbers the staged events after the run's last one and adds them to the state, dropping those the history already has.
pub(crate) fn with_events(name: &str, state: State) -> State {
  // A history that cannot be read keeps every event in the state, so none is dropped before it is appended.
  let logged = read_history(name).map_or(0, |history| logged_seq(&history, state.run));
  let mut next = state;
  next.events.retain(|event| event.seq > logged);
  let staged = STAGED.lock().map(|mut staged| std::mem::take(&mut *staged)).unwrap_or_default();
  for text in staged {
    next.seq += 1;
    next.events.push(Event { seq: next.seq, text });
  }
  next
}

// A history's whole lines, up to its last newline, so a line an append cut off partway, even inside a character, is left out.
fn read_history(name: &str) -> std::io::Result<String> {
  let bytes = match fs::read(history_path(name)) {
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
    read => read?,
  };
  let whole = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
  Ok(String::from_utf8_lossy(&bytes[..whole]).into_owned())
}

// A history line's run, number and event, for a line in the `<run> <seq> <epoch ms> <event>` shape.
pub(crate) fn history_line(line: &str) -> Option<(u64, usize, &str)> {
  let mut fields = line.splitn(4, ' ');
  let run = fields.next()?.parse().ok()?;
  let seq = fields.next()?.parse().ok()?;
  fields.next()?.parse::<u64>().ok()?;
  Some((run, seq, fields.next()?))
}

// The number of the run's last event in the whole lines of a history.
fn logged_seq(history: &str, run: u64) -> usize {
  whole_lines(history).filter_map(history_line).filter(|(found, _, _)| *found == run).map(|(_, seq, _)| seq).max().unwrap_or_default()
}

// A history's lines that end in a newline, leaving out a last line an append cut off partway.
fn whole_lines(history: &str) -> impl Iterator<Item = &str> {
  history.split_inclusive('\n').filter(|line| line.ends_with('\n')).map(|line| line.trim_end_matches('\n'))
}

// Appends the state's events the history lacks, each stamped with the time it is written, first dropping a last line an
// append cut off partway; a failure changes nothing else, the events staying in the state for the next command.
pub(crate) fn append_events(name: &str, state: &State) -> Result<(), String> {
  use std::io::Write;
  if state.events.is_empty() && !RECORDED.load(std::sync::atomic::Ordering::Relaxed) {
    return Ok(());
  }
  let append = || -> std::io::Result<()> {
    fs::create_dir_all(format!("{}/history", STATE_FOLDER))?;
    let history = read_history(name)?;
    let file = fs::OpenOptions::new().create(true).append(true).open(history_path(name))?;
    if (history.len() as u64) < file.metadata()?.len() {
      file.set_len(history.len() as u64)?;
    }
    let logged = logged_seq(&history, state.run);
    let mut lines = String::new();
    for event in state.events.iter().filter(|event| event.seq > logged) {
      let millis = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis()).unwrap_or_default();
      lines.push_str(&format!("{} {} {} {}\n", state.run, event.seq, millis, event.text));
    }
    let mut file = file;
    file.write_all(lines.as_bytes())
  };
  append().map_err(|error| format!("cannot write {}: {}", history_path(name), error))
}

// The run's events numbered above `after`, from its history and any its state holds that the history lacks.
pub(crate) fn events_after(name: &str, state: &State, after: usize) -> Result<Vec<(usize, String)>, String> {
  let history = read_history(name).map_err(|error| format!("cannot read {}: {}", history_path(name), error))?;
  let mut found: Vec<(usize, String)> = whole_lines(&history)
    .filter_map(history_line)
    .filter(|(run, seq, _)| *run == state.run && *seq > after)
    .map(|(_, seq, event)| (seq, String::from(event)))
    .collect();
  let logged = logged_seq(&history, state.run);
  found.extend(state.events.iter().filter(|event| event.seq > logged.max(after)).map(|event| (event.seq, event.text.clone())));
  Ok(found)
}

// The pass of one step, followed by its labeled chapter's pass when it was that chapter's last step to pass, then the
// completion it brings when no step is left.
pub(crate) fn passed_events(saga: &Saga, index: usize, after: &State) -> Vec<String> {
  let mut events = vec![format!("Step {} passed: {}", index + 1, saga.chapter[index].goal)];
  let place = saga.entries.iter().position(|entry| index >= entry.first && index < entry.first + entry.count);
  if let Some(place) = place
    && let Some(label) = &saga.entries[place].group
  {
    let entry = &saga.entries[place];
    let held = after.held.iter().any(|held| held.id == entry.id);
    if !held && after.passed.iter().any(|passed| passed.id == entry.id) {
      let number = saga.entries[..=place].iter().filter(|found| found.group.is_some()).count();
      events.push(format!("Chapter {} passed: {}", number, label));
    }
  }
  if let Some(place) = place
    && after.passed.iter().any(|passed| passed.id == saga.entries[place].id)
    && !after.held.iter().any(|held| held.id == saga.entries[place].id)
  {
    events.extend(milestone_passed(saga, place));
  }
  if progress::lifecycle(after) == Lifecycle::Complete {
    events.push(String::from("Saga complete"));
  }
  events
}

// The milestone line for entry `place` once it is the last entry of its milestone, which passes when that entry passes or
// is dropped.
pub(crate) fn milestone_passed(saga: &Saga, place: usize) -> Option<String> {
  let (number, label, last) = saga::milestone_of(saga, place)?;
  (place == last).then(|| format!("Milestone {} passed: {}", number, label))
}

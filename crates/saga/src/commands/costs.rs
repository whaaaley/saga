use crate::Outcome;
use crate::commands::registry;
use crate::format::projects;
use crate::progression::machine::APPROVED_FOR_THE_USER;
use crate::state::{history, store};
use lib::counts::compact;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default)]
struct Spent {
  new: u64,
  cached: u64,
  output: u64,
  calls: u64,
  carried: u64,
  cpu: u64,
  memory: u64,
  unmeasured: usize,
}

impl std::iter::Sum for Spent {
  fn sum<I: Iterator<Item = Spent>>(all: I) -> Spent {
    all.fold(Spent::default(), |sum, one| Spent {
      new: sum.new + one.new,
      cached: sum.cached + one.cached,
      output: sum.output + one.output,
      calls: sum.calls + one.calls,
      carried: sum.carried + one.carried,
      cpu: sum.cpu + one.cpu,
      memory: sum.memory.max(one.memory),
      unmeasured: sum.unmeasured + one.unmeasured,
    })
  }
}

struct Ended {
  step: usize,
  agent: String,
  outcome: String,
  time: u64,
  spent: Spent,
}

struct Step {
  number: usize,
  title: Option<String>,
  time: u64,
  waited: u64,
  runs: Vec<Ended>,
  skipped: Option<String>,
}

struct Chapter {
  title: String,
  steps: Vec<Step>,
}

#[derive(Default)]
struct Kind {
  time: u64,
  runs: usize,
  steps: usize,
  first: usize,
  spent: Spent,
}

type Events = Vec<(u64, String)>;

const HEADS: [&str; 11] = ["new", "cached", "output", "calls", "per call", "time", "cpu", "memory", "runs", "first", "what"];

type Row = [String; HEADS.len()];

fn ended(text: &str) -> Option<Ended> {
  let (step, rest) = text.strip_prefix("Run ended on step ")?.split_once(": ")?;
  let named = rest.trim_end_matches(|part: char| part.is_ascii_digit() || part == ' ');
  let numbers: Vec<u64> = rest[named.len()..].split_whitespace().filter_map(|number| number.parse().ok()).collect();
  let [time, _, new, cached, output, calls, ref measured @ ..] = numbers[..] else { return None };
  let (agent, outcome) = named.split_once(' ')?;
  let carried = if calls > 0 { new + cached } else { 0 };
  let spent = Spent {
    new,
    cached,
    output,
    calls,
    carried,
    cpu: measured.first().copied().unwrap_or_default(),
    memory: measured.get(1).copied().unwrap_or_default(),
    unmeasured: usize::from(matches!(agent, "check" | "builder") && measured.is_empty()),
  };
  Some(Ended {
    step: step.parse().ok()?,
    agent: String::from(agent),
    outcome: String::from(outcome),
    time,
    spent,
  })
}

fn passed<'a>(text: &'a str, what: &str) -> Option<(usize, &'a str)> {
  let (number, title) = text.strip_prefix(what)?.split_once(" passed: ")?;
  Some((number.parse().ok()?, title.strip_suffix(APPROVED_FOR_THE_USER).unwrap_or(title)))
}

fn skipped(text: &str) -> Option<Step> {
  let (number, rest) = text.strip_prefix("Step ")?.split_once(" skipped: ")?;
  let (title, _) = rest.split_once(": nothing from: ")?;
  Some(Step {
    number: number.parse().ok()?,
    title: Some(String::from(title)),
    time: 0,
    waited: 0,
    runs: Vec::new(),
    skipped: Some(String::from(&rest[title.len() + 2..])),
  })
}

fn chapter_title(text: &str) -> Option<String> {
  if let Some((number, label)) = passed(text, "Chapter ") {
    return Some(format!("chapter {}: {}", number, label));
  }
  let (number, label) = text.strip_prefix("Chapter ")?.split_once(" skipped: ")?;
  let number: usize = number.parse().ok()?;
  Some(format!("chapter {}: {}: skipped", number, label))
}

fn waits(text: &str) -> bool {
  ["Paused at step ", "Stopped by the user at step "].iter().any(|words| text.starts_with(words))
    || text
      .strip_prefix("Step ")
      .and_then(|rest| rest.split_once(' '))
      .is_some_and(|(_, rest)| rest.starts_with("waits for the user: ") || rest.starts_with("is stuck: "))
}

fn chapters(events: &[(u64, String)]) -> Vec<Chapter> {
  let mut chapters = Vec::new();
  let mut steps = Vec::new();
  let mut runs: Vec<Ended> = Vec::new();
  let (mut waited, mut waiting, mut last) = (0, None, 0);
  let mut since = None;
  for (at, text) in events {
    let run = ended(text);
    let begun = at.saturating_sub(run.as_ref().map_or(0, |run| run.time));
    let from = *since.get_or_insert(begun);
    waited += waiting.take().map_or(0, |asked| begun.saturating_sub(asked));
    waiting = waits(text).then_some(*at);
    last = *at;
    runs.extend(run);
    if let Some((number, title)) = passed(text, "Step ") {
      let time = at.saturating_sub(from).saturating_sub(waited);
      steps.push(Step {
        number,
        title: Some(String::from(title)),
        time,
        waited,
        runs: std::mem::take(&mut runs),
        skipped: None,
      });
      (since, waited) = (Some(*at), 0);
    }
    steps.extend(skipped(text));
    if let Some(title) = chapter_title(text) {
      chapters.push(Chapter { title, steps: std::mem::take(&mut steps) });
    }
  }
  if let Some(number) = runs.last().map(|run| run.step) {
    let time = last.saturating_sub(since.unwrap_or(last)).saturating_sub(waited);
    steps.push(Step {
      number,
      title: None,
      time,
      waited,
      runs,
      skipped: None,
    });
  }
  if !steps.is_empty() {
    chapters.push(Chapter { title: String::from("under way"), steps });
  }
  chapters
}

fn time(millis: u64) -> String {
  let seconds = millis / 1000;
  match (seconds / 3600, seconds / 60 % 60) {
    (0, 0) => format!("{}s", seconds),
    (0, minutes) => format!("{}m", minutes),
    (hours, minutes) => format!("{}h {}m", hours, minutes),
  }
}

fn size(kib: u64) -> String {
  let megabytes = (kib * 1024 + 500_000) / 1_000_000;
  if megabytes < 1000 { format!("{} MB", megabytes) } else { format!("{:.1} GB", megabytes as f64 / 1000.0) }
}

fn cpu(spent: &Spent) -> String {
  let more = if spent.unmeasured > 0 { "+" } else { "" };
  format!("{}{}", time(spent.cpu), more)
}

fn per_call(spent: &Spent) -> u64 {
  spent.carried.checked_div(spent.calls).unwrap_or_default()
}

fn line(title: &str, took: u64, waited: u64, spent: &Spent) -> String {
  let mut parts = vec![time(took)];
  let mut add = |count: u64, part: String| {
    if count > 0 {
      parts.push(part);
    }
  };
  add(waited, format!("waited {}", time(waited)));
  add(spent.cpu, format!("{} CPU", cpu(spent)));
  add(spent.memory, format!("{} at most", size(spent.memory)));
  add(spent.new, format!("{} new", compact(spent.new)));
  add(spent.cached, format!("{} cached", compact(spent.cached)));
  add(spent.output, format!("{} output", compact(spent.output)));
  add(spent.calls, format!("{} calls of {}", spent.calls, compact(per_call(spent))));
  format!("{}: {}", title, parts.join(", "))
}

fn step_spent(step: &Step) -> Spent {
  step.runs.iter().map(|run| run.spent).sum()
}

fn told(chapter: &Chapter) -> Vec<String> {
  let steps = &chapter.steps;
  let spent = steps.iter().map(step_spent).sum();
  let whole = steps.iter().all(|step| step.skipped.is_some());
  let took = |chapter: &Chapter| line(&chapter.title, steps.iter().map(|step| step.time).sum(), steps.iter().map(|step| step.waited).sum(), &spent);
  let mut lines = vec![if whole { chapter.title.clone() } else { took(chapter) }];
  for step in steps {
    let title = step.title.as_ref().map_or_else(|| format!("  step {}", step.number), |title| format!("  step {}: {}", step.number, title));
    if let Some(why) = &step.skipped {
      lines.push(format!("{}: skipped: {}", title, why));
      continue;
    }
    lines.push(line(&title, step.time, step.waited, &step_spent(step)));
    lines.extend(step.runs.iter().map(|run| line(&format!("    {} {}", run.agent, run.outcome), run.time, 0, &run.spent)));
  }
  lines
}

fn by_run(text: &str) -> BTreeMap<u64, Events> {
  let mut runs: BTreeMap<u64, Events> = BTreeMap::new();
  for (run, _, at, event) in history::whole_lines(text).filter_map(history::history_line) {
    runs.entry(run).or_default().push((at, String::from(event)));
  }
  runs
}

pub(crate) fn saga(name: &str) -> Outcome {
  store::check_started(name)?;
  let mut runs = by_run(&history::read_history(name)?);
  let events = runs.remove(&store::read_state(name)?.run).unwrap_or_default();
  for line in chapters(&events).iter().flat_map(told) {
    println!("{}", line);
  }
  Ok(0)
}

fn histories(project: &Path) -> Vec<PathBuf> {
  let entries = |folder: &str| fs::read_dir(project.join(folder)).into_iter().flatten().flatten().map(|entry| entry.path());
  let live = entries(".saga/history").filter(|path| path.extension().is_some_and(|extension| extension == "log"));
  live.chain(entries(".saga/completed").map(|kept| kept.join("history.log"))).collect()
}

fn project_runs(project: &Path) -> Vec<Events> {
  let mut found: BTreeMap<u64, Events> = BTreeMap::new();
  for path in histories(project) {
    let text = fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    for (run, events) in by_run(&text) {
      let kept = found.entry(run).or_default();
      if events.len() > kept.len() {
        *kept = events;
      }
    }
  }
  found.into_values().collect()
}

fn first_sentence(title: &str) -> &str {
  title.split_once(". ").map_or(title, |(first, _)| first).trim_end_matches('.')
}

fn add_step(kinds: &mut BTreeMap<String, Kind>, step: &Step) {
  let Some(title) = &step.title else { return };
  let mut agents: BTreeMap<&str, Vec<&Ended>> = BTreeMap::new();
  for run in &step.runs {
    agents.entry(&run.agent).or_default().push(run);
  }
  for (agent, runs) in agents {
    let kind = kinds.entry(format!("{}: {}", agent, first_sentence(title))).or_default();
    kind.steps += 1;
    kind.first += usize::from(runs.len() == 1);
    kind.runs += runs.len();
    kind.time += runs.iter().map(|run| run.time).sum::<u64>();
    kind.spent = std::iter::once(kind.spent).chain(runs.iter().map(|run| run.spent)).sum();
  }
}

fn row(what: &str, kind: &Kind) -> Row {
  let spent = &kind.spent;
  let unknown = || String::from("-");
  let (cpu, memory) = if spent.memory > 0 { (cpu(spent), size(spent.memory)) } else { (unknown(), unknown()) };
  let first = format!("{}%", kind.first * 100 / kind.steps.max(1));
  [
    compact(spent.new),
    compact(spent.cached),
    compact(spent.output),
    spent.calls.to_string(),
    compact(per_call(spent)),
    time(kind.time),
    cpu,
    memory,
    kind.runs.to_string(),
    first,
    String::from(what),
  ]
}

fn aligned(rows: &[Row]) -> Vec<String> {
  let width = |column: usize| rows.iter().map(|row| row[column].len()).max().unwrap_or_default();
  let widths: Vec<usize> = (0..HEADS.len() - 1).map(width).collect();
  let line = |row: &Row| {
    let mut cells: Vec<String> = widths.iter().zip(row).map(|(width, cell)| format!("{:>width$}", cell)).collect();
    cells.push(row[HEADS.len() - 1].clone());
    cells.join("  ")
  };
  rows.iter().map(line).collect()
}

pub(crate) fn everything() -> Outcome {
  let listed = registry::registry_path().and_then(|path| fs::read(path).ok()).map_or_else(Vec::new, |bytes| projects::listed_projects(&bytes));
  let mut kinds = BTreeMap::new();
  for events in listed.iter().flat_map(|project| project_runs(project)) {
    for step in chapters(&events).iter().flat_map(|chapter| &chapter.steps) {
      add_step(&mut kinds, step);
    }
  }
  if kinds.is_empty() {
    println!("no costs recorded yet");
    return Ok(0);
  }
  let mut ranked: Vec<(String, Kind)> = kinds.into_iter().collect();
  ranked.sort_by_key(|(_, kind)| std::cmp::Reverse((kind.spent.new, kind.time)));
  let heads = HEADS.map(String::from);
  let rows: Vec<Row> = std::iter::once(heads).chain(ranked.iter().map(|(what, kind)| row(what, kind))).collect();
  for line in aligned(&rows) {
    println!("{}", line);
  }
  Ok(0)
}

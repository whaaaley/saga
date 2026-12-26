use crate::Outcome;
use crate::commands::registry;
use crate::format::projects;
use crate::progression::machine::APPROVED_FOR_THE_USER;
use crate::state::{history, store};
use lib::counts::{compact, counted};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default)]
pub(super) struct Spent {
  pub(super) new: u128,
  cached: u128,
  output: u128,
  calls: u128,
  carried: u128,
  cpu: u128,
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

pub(super) struct Ended {
  step: usize,
  pub(super) agent: String,
  pub(super) outcome: String,
  time: u64,
  pub(super) tokens_logged: bool,
  pub(super) spent: Spent,
}

pub(super) struct Step {
  number: usize,
  pub(super) title: Option<String>,
  pub(super) time: u64,
  waited: u64,
  pub(super) runs: Vec<Ended>,
  skipped: Option<String>,
  pub(super) rejected: bool,
}

pub(super) struct Chapter {
  title: String,
  pub(super) steps: Vec<Step>,
  pub(super) passed_at: Option<u64>,
}

#[derive(Default)]
struct Kind {
  time: u128,
  runs: usize,
  logged: usize,
  steps: usize,
  first: usize,
  spent: Spent,
}

pub(super) type Events = Vec<(u64, String)>;

const HEADS: [&str; 11] = ["new", "cached", "output", "calls", "per call", "time", "cpu", "memory", "runs", "first", "what"];

fn ended(text: &str) -> Option<Ended> {
  let (step, rest) = text.strip_prefix("Run ended on step ")?.split_once(": ")?;
  let named = rest.trim_end_matches(|part: char| part.is_ascii_digit() || part == ' ');
  let numbers: Vec<u64> = rest[named.len()..].split_whitespace().filter_map(|number| number.parse().ok()).collect();
  let [time, _, ref counted @ ..] = numbers[..] else { return None };
  let count = |place: usize| counted.get(place).copied().map(u128::from).unwrap_or_default();
  let (new, cached, output, calls) = (count(0), count(1), count(2), count(3));
  let (agent, outcome) = named.split_once(' ')?;
  let carried = if calls > 0 { new + cached } else { 0 };
  let spent = Spent {
    new,
    cached,
    output,
    calls,
    carried,
    cpu: count(4),
    memory: counted.get(5).copied().unwrap_or_default(),
    unmeasured: usize::from(matches!(agent, "check" | "builder") && counted.len() <= 4),
  };
  Some(Ended {
    step: step.parse().ok()?,
    agent: String::from(agent),
    outcome: String::from(outcome),
    time,
    tokens_logged: if agent == "check" { !counted.is_empty() } else { new != 0 || cached != 0 },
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
    rejected: false,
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

fn went_on_past(text: &str) -> Option<usize> {
  let (_, rest) = text.strip_prefix("Went on to step ")?.split_once(" while step ")?;
  rest.split_once(' ')?.0.parse().ok()
}

#[derive(Default)]
struct Open {
  steps: Vec<Step>,
  runs: Vec<Ended>,
  since: Option<u64>,
  waited: u64,
  rejected: bool,
}

impl Open {
  fn close(&mut self, number: usize, title: Option<&str>, at: u64) {
    let took = at.saturating_sub(self.since.unwrap_or(at));
    self.steps.push(Step {
      number,
      title: title.map(String::from),
      time: took.saturating_sub(self.waited),
      waited: std::mem::take(&mut self.waited),
      runs: std::mem::take(&mut self.runs),
      skipped: None,
      rejected: std::mem::take(&mut self.rejected),
    });
    self.since = Some(at);
  }

  fn resumed(&mut self, kept: Open, waited: u64) {
    let meanwhile = std::mem::replace(self, kept);
    self.waited += waited;
    self.steps.extend(meanwhile.steps);
    self.runs.extend(meanwhile.runs);
  }
}

struct Aside {
  step: usize,
  at: u64,
  open: Open,
}

pub(super) fn chapters(events: &[(u64, String)]) -> Vec<Chapter> {
  let mut chapters = Vec::new();
  let mut open = Open::default();
  let mut asides: Vec<Aside> = Vec::new();
  let (mut waiting, mut last) = (None, 0);
  for (at, text) in events {
    let run = ended(text);
    let done = passed(text, "Step ");
    let begun = at.saturating_sub(run.as_ref().map_or(0, |run| run.time));
    let step = run.as_ref().map(|run| run.step).or(done.map(|(number, _)| number));
    if let Some(place) = asides.iter().position(|aside| Some(aside.step) == step) {
      let aside = asides.remove(place);
      open.resumed(aside.open, begun.saturating_sub(aside.at));
    }
    open.since.get_or_insert(begun);
    open.waited += waiting.take().map_or(0, |asked| begun.saturating_sub(asked));
    waiting = waits(text).then_some(*at);
    last = *at;
    open.rejected |= text.starts_with("Review rejected on step ");
    open.runs.extend(run);
    if let Some((number, title)) = done {
      open.close(number, Some(title), *at);
    }
    open.steps.extend(skipped(text));
    if let Some(title) = chapter_title(text) {
      chapters.push(Chapter {
        title,
        steps: std::mem::take(&mut open.steps),
        passed_at: passed(text, "Chapter ").map(|_| *at),
      });
    }
    let past = went_on_past(text).filter(|step| asides.iter().all(|aside| aside.step != *step));
    if let Some(step) = past {
      let fresh = Open { since: Some(*at), ..Open::default() };
      asides.push(Aside {
        step,
        at: *at,
        open: std::mem::replace(&mut open, fresh),
      });
    }
  }
  let mut steps = Vec::new();
  let unfinished = asides.into_iter().map(|aside| (aside.at, aside.open)).chain([(last, open)]);
  for (at, mut open) in unfinished {
    if let Some(number) = open.runs.last().map(|run| run.step) {
      open.close(number, None, at);
    }
    steps.extend(open.steps);
  }
  if !steps.is_empty() {
    chapters.push(Chapter {
      title: String::from("under way"),
      steps,
      passed_at: None,
    });
  }
  chapters
}

pub(super) fn time(millis: impl Into<u128>) -> String {
  let millis: u128 = millis.into();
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

fn per_call(spent: &Spent) -> u128 {
  spent.carried.checked_div(spent.calls).unwrap_or_default()
}

fn line(title: &str, took: u128, waited: u128, spent: &Spent) -> String {
  let mut parts = vec![time(took)];
  let mut add = |count: u128, part: String| {
    if count > 0 {
      parts.push(part);
    }
  };
  add(waited, format!("waited {}", time(waited)));
  add(spent.cpu, format!("{} CPU", cpu(spent)));
  add(u128::from(spent.memory), format!("{} at most", size(spent.memory)));
  add(spent.new, format!("{} new", compact(spent.new)));
  add(spent.cached, format!("{} cached", compact(spent.cached)));
  add(spent.output, format!("{} output", compact(spent.output)));
  add(spent.calls, format!("{} of {}", counted(spent.calls, "call", "calls"), compact(per_call(spent))));
  format!("{}: {}", title, parts.join(", "))
}

fn step_spent(step: &Step) -> Spent {
  step.runs.iter().map(|run| run.spent).sum()
}

fn told(chapter: &Chapter) -> Vec<String> {
  let steps = &chapter.steps;
  let spent = steps.iter().map(step_spent).sum();
  let whole = steps.iter().all(|step| step.skipped.is_some());
  let took = |chapter: &Chapter| line(&chapter.title, steps.iter().map(|step| u128::from(step.time)).sum(), steps.iter().map(|step| u128::from(step.waited)).sum(), &spent);
  let mut lines = vec![if whole { chapter.title.clone() } else { took(chapter) }];
  for step in steps {
    let title = step.title.as_ref().map_or_else(|| format!("  step {}", step.number), |title| format!("  step {}: {}", step.number, title));
    if let Some(why) = &step.skipped {
      lines.push(format!("{}: skipped: {}", title, why));
      continue;
    }
    lines.push(line(&title, step.time.into(), step.waited.into(), &step_spent(step)));
    lines.extend(step.runs.iter().map(|run| line(&format!("    {} {}", run.agent, run.outcome), run.time.into(), 0, &run.spent)));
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
    kind.logged += runs.iter().filter(|run| run.tokens_logged).count();
    kind.time += runs.iter().map(|run| u128::from(run.time)).sum::<u128>();
    kind.spent = std::iter::once(kind.spent).chain(runs.iter().map(|run| run.spent)).sum();
  }
}

fn row(what: &str, kind: &Kind) -> [String; HEADS.len()] {
  let spent = &kind.spent;
  let unknown = || String::from("-");
  let logged = |told: String| if kind.logged > 0 { told } else { unknown() };
  let more = if kind.logged < kind.runs { "+" } else { "" };
  let (cpu, memory) = if spent.memory > 0 { (cpu(spent), size(spent.memory)) } else { (unknown(), unknown()) };
  let first = format!("{}%", kind.first * 100 / kind.steps.max(1));
  [
    logged(format!("{}{}", compact(spent.new), more)),
    logged(compact(spent.cached)),
    logged(compact(spent.output)),
    logged(spent.calls.to_string()),
    logged(compact(per_call(spent))),
    time(kind.time),
    cpu,
    memory,
    kind.runs.to_string(),
    first,
    String::from(what),
  ]
}

pub(super) fn aligned<const N: usize>(rows: &[[String; N]]) -> Vec<String> {
  let width = |column: usize| rows.iter().map(|row| row[column].len()).max().unwrap_or_default();
  let widths: Vec<usize> = (0..N - 1).map(width).collect();
  let line = |row: &[String; N]| {
    let mut cells: Vec<String> = widths.iter().zip(row).map(|(width, cell)| format!("{:>width$}", cell)).collect();
    cells.push(row[N - 1].clone());
    cells.join("  ")
  };
  rows.iter().map(line).collect()
}

pub(super) fn every_run() -> Vec<Events> {
  let listed = registry::registry_path().and_then(|path| fs::read(path).ok()).map_or_else(Vec::new, |bytes| projects::listed_projects(&bytes));
  listed.iter().flat_map(|project| project_runs(project)).collect()
}

pub(crate) fn everything() -> Outcome {
  let mut kinds = BTreeMap::new();
  for events in every_run() {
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
  let rows: Vec<[String; HEADS.len()]> = std::iter::once(heads).chain(ranked.iter().map(|(what, kind)| row(what, kind))).collect();
  for line in aligned(&rows) {
    println!("{}", line);
  }
  Ok(0)
}

use crate::Outcome;
use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::router;
use crate::progression::progress;
use crate::state::history::history_path;
use crate::state::types::{STATE_FOLDER, State};
use crate::state::{agents, store};
use crate::trust::sign::{self, Sealed};
use anyhow::Context;
use std::fmt::Write;
use std::fs;

// One history event: when it happened and what it says.
type Event = (u64, String);

// A step's own numbers, counted from the events naming it and the state's rounds.
#[derive(Default)]
struct Step {
  first: Option<u64>,
  last: Option<u64>,
  before: u64,
  rounds: u64,
  failed: u64,
  holds: u64,
  passed: bool,
  lines: u64,
  new: u64,
  cached: u64,
  findings: u64,
  declined: u64,
}

pub(crate) fn stats(chosen: Option<String>, run: Option<&str>) -> Outcome {
  let Some(name) = chosen else { return Err(anyhow::Error::msg(crate::USAGE)) };
  let (saga, state, history, counted, file) = match run {
    None => {
      store::check_started(&name)?;
      let (saga, state) = store::load(&name)?;
      let history = fs::read_to_string(history_path(&name)).unwrap_or_default();
      let file = state.saga.clone();
      (saga, state, history, agents::tokens(&name), file)
    }
    Some(id) => {
      let folder = format!("{}/completed/{}-{}", STATE_FOLDER, name, id);
      if !std::path::Path::new(&folder).is_dir() {
        return Err(anyhow::anyhow!("{} has no kept run {}", name, id));
      }
      let bytes = fs::read(format!("{}/state.toml", folder)).with_context(|| format!("cannot read {}/state.toml", folder))?;
      let state: State = toml::from_str(&sign::unseal(Sealed::State, &name, &bytes)?).with_context(|| format!("{}/state.toml is not valid", folder))?;
      let file = format!("{}/saga.toml", folder);
      let saga = include::read_kept_saga(&file, std::path::Path::new(&folder).join("includes"))?;
      let history = fs::read_to_string(format!("{}/history.log", folder)).unwrap_or_default();
      (saga, state, history, Vec::new(), file)
    }
  };
  let run_id = state.run.to_string();
  let events: Vec<Event> = history
    .lines()
    .filter_map(|line| {
      let mut fields = line.splitn(4, ' ');
      let (run, _, at, text) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?);
      (run == run_id).then_some(())?;
      Some((at.parse().ok()?, String::from(text)))
    })
    .collect();
  let steps = count_steps(&saga, &state, &events, &counted);
  let text = render(&name, &saga, &state, &events, &steps, &includes(&saga, &file));
  let folder = format!("{}/scores", STATE_FOLDER);
  fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder))?;
  let path = format!("{}/{}-{}.toml", folder, name, run_id);
  fs::write(&path, text).with_context(|| format!("cannot write {}", path))?;
  println!("wrote {}", path);
  Ok(0)
}

// An event's header, the text before its first `: `, so a goal or reason after it never reads as the event's kind.
fn header(text: &str) -> &str {
  text.split_once(": ").map_or(text, |(head, _)| head)
}

// The step number an event's header names, as `Step <n> ...` or `... on step <n>`.
fn step_of(head: &str) -> Option<usize> {
  let rest = head.strip_prefix("Step ").or_else(|| head.split_once(" on step ").map(|(_, rest)| rest))?;
  rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

fn count_steps(saga: &Saga, state: &State, events: &[Event], counted: &[agents::Count]) -> Vec<Step> {
  let mut steps: Vec<Step> = saga.chapter.iter().map(|_| Step::default()).collect();
  let mut previous = events.first().map_or(0, |(at, _)| *at);
  for (at, text) in events {
    let head = header(text);
    if let Some(step) = step_of(head).and_then(|number| number.checked_sub(1)).and_then(|index| steps.get_mut(index)) {
      if step.first.is_none() {
        step.before = previous;
      }
      step.first.get_or_insert(*at);
      step.last = Some(*at);
      if head.starts_with("Review rejected on step ") {
        step.rounds += 1;
      } else if head.starts_with("Check failed on step ") {
        step.failed += 1;
      } else if head.starts_with("Step ") && head.ends_with(" held") {
        step.holds += 1;
      } else if head.starts_with("Step ") && head.ends_with(" passed") {
        step.passed = true;
      } else if let Some(ended) = text.strip_prefix("Run ended on step ") {
        step.lines += ended.rsplit(' ').next().and_then(|lines| lines.parse::<u64>().ok()).unwrap_or_default();
      }
    }
    previous = *at;
  }
  // A count or kept round of a place the saga file no longer holds belongs to no step, so it is left out.
  let place = |id: &str, inner: usize| saga.entries.iter().any(|entry| entry.id == id && inner < entry.count).then(|| progress::index_of(saga, id, inner)).flatten();
  let tokens = counted.iter().filter_map(|(entry, inner, _, new, cached)| Some((place(entry, *inner)?, new, cached)));
  for (index, new, cached) in tokens {
    steps[index].new += new;
    steps[index].cached += cached;
  }
  let rounds = state.kept.iter().filter_map(|kept| Some((place(&kept.id, kept.inner)?, &kept.findings)));
  for (index, findings) in rounds {
    steps[index].findings += findings.len() as u64;
    steps[index].declined += findings.iter().filter(|finding| finding.declined.is_some()).count() as u64;
  }
  let live = state.entry().as_ref().and_then(|entry| progress::index_of(saga, entry, state.inner().unwrap_or_default()));
  if let Some(step) = live.and_then(|index| steps.get_mut(index)) {
    step.findings += state.findings().len() as u64;
    step.declined += state.findings().iter().filter(|finding| finding.declined.is_some()).count() as u64;
  }
  steps
}

fn render(name: &str, saga: &Saga, state: &State, events: &[Event], steps: &[Step], includes: &[String]) -> String {
  // Each chapter's entries, chapter 0 holding the entries before the first labeled one.
  let mut chapters: Vec<(String, String, Vec<usize>)> = Vec::new();
  for (place, entry) in saga.entries.iter().enumerate() {
    if entry.group.is_some() || chapters.is_empty() {
      chapters.push((entry.group.clone().unwrap_or_default(), includes.get(place).cloned().unwrap_or_default(), Vec::new()));
    }
    let last = chapters.len() - 1;
    chapters[last].2.push(place);
  }
  let dropped = |place: &usize| state.dropped.iter().any(|dropped| dropped.id == saga.entries[*place].id);
  let first_number = usize::from(saga.entries.first().is_some_and(|entry| entry.group.is_none()));
  let chapters_dropped = chapters.iter().filter(|(_, _, places)| !places.is_empty() && places.iter().all(dropped)).count();
  let chapters_passed = events.iter().filter(|(_, text)| header(text).starts_with("Chapter ") && header(text).ends_with(" passed")).count();
  let mut out = String::from("version = 1\n\n[run]\n");
  let _ = writeln!(out, "saga = {}", quoted(name));
  let _ = writeln!(out, "run = {}", quoted(&state.run.to_string()));
  let _ = writeln!(out, "started = {}", events.first().map_or(0, |(at, _)| *at));
  let _ = writeln!(out, "ended = {}", events.last().map_or(0, |(at, _)| *at));
  let _ = writeln!(out, "steps = {}", saga.chapter.len());
  let _ = writeln!(out, "chapters_passed = {}", chapters_passed);
  let _ = writeln!(out, "chapters_dropped = {}", chapters_dropped);
  for (k, (label, include, places)) in chapters.iter().enumerate() {
    let indices: Vec<usize> = places.iter().flat_map(|place| saga.entries[*place].first..saga.entries[*place].first + saga.entries[*place].count).collect();
    let mine: Vec<&Step> = indices.iter().map(|index| &steps[*index]).collect();
    let reviews: Vec<usize> = indices.iter().copied().filter(|index| router::gate_name(&saga.chapter[*index]) == "agent_review").collect();
    let sum = |field: fn(&Step) -> u64| mine.iter().map(|step| field(step)).sum::<u64>();
    let began = mine.iter().filter_map(|step| step.first).min().unwrap_or_default();
    let ended = mine.iter().filter_map(|step| step.last).max().unwrap_or_default();
    let words: usize = indices.iter().map(|index| saga.chapter[*index].goal.split_whitespace().count()).sum();
    let _ = writeln!(out, "\n[[chapter]]");
    let _ = writeln!(out, "number = {}", k + 1 - first_number);
    let _ = writeln!(out, "label = {}", quoted(label));
    let _ = writeln!(out, "include = {}", quoted(include));
    let _ = writeln!(out, "\n[chapter.efficiency]");
    let _ = writeln!(out, "duration_ms = {}", ended.saturating_sub(began));
    let _ = writeln!(out, "steps = {}", indices.len());
    let _ = writeln!(out, "reviews = {}", reviews.len());
    let _ = writeln!(out, "first_pass_reviews = {}", reviews.iter().filter(|index| steps[**index].passed && steps[**index].rounds == 0).count());
    let _ = writeln!(out, "rounds = {}", sum(|step| step.rounds));
    let _ = writeln!(out, "failed_checks = {}", sum(|step| step.failed));
    let _ = writeln!(out, "holds = {}", sum(|step| step.holds));
    let _ = writeln!(out, "dropped = {}", !places.is_empty() && places.iter().all(dropped));
    let _ = writeln!(out, "\n[chapter.verbosity]");
    let _ = writeln!(out, "tokens_new = {}", sum(|step| step.new));
    let _ = writeln!(out, "tokens_cached = {}", sum(|step| step.cached));
    let _ = writeln!(out, "findings = {}", sum(|step| step.findings));
    let _ = writeln!(out, "findings_declined = {}", sum(|step| step.declined));
    let _ = writeln!(out, "goal_words = {}", words);
    let _ = writeln!(out, "agent_lines = {}", sum(|step| step.lines));
    for index in &indices {
      let step = &steps[*index];
      let _ = writeln!(out, "\n[[chapter.step]]");
      let _ = writeln!(out, "number = {}", index + 1);
      let _ = writeln!(out, "gate = {}", quoted(router::gate_name(&saga.chapter[*index])));
      let _ = writeln!(out, "duration_ms = {}", step.last.map_or(0, |last| last.saturating_sub(step.before)));
      let _ = writeln!(out, "rounds = {}", step.rounds);
      let _ = writeln!(out, "failed_checks = {}", step.failed);
      let _ = writeln!(out, "tokens_new = {}", step.new);
      let _ = writeln!(out, "tokens_cached = {}", step.cached);
      let _ = writeln!(out, "findings = {}", step.findings);
    }
  }
  out
}

// The chapter file each top-level entry of the saga file includes, or an empty string for a written step, in
// entry order; a milestone entry starts no entry of its own, so it is left out.
fn includes(saga: &Saga, file: &str) -> Vec<String> {
  let text = fs::read_to_string(file).unwrap_or_default();
  let table: toml::Table = toml::from_str(&text).unwrap_or_default();
  let written = table.get("step").and_then(toml::Value::as_array).cloned().unwrap_or_default();
  let named: Vec<String> = written
    .iter()
    .filter(|step| step.get("milestone").is_none())
    .map(|step| step.get("saga").and_then(toml::Value::as_str).map(String::from).unwrap_or_default())
    .collect();
  saga.entries.iter().enumerate().map(|(place, _)| named.get(place).cloned().unwrap_or_default()).collect()
}

fn quoted(text: &str) -> String {
  toml::Value::from(text).to_string()
}

use crate::Outcome;
use crate::gates::changes;
use crate::progression::types::STATE_FOLDER;
use crate::state::history;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;

struct Span {
  first: u64,
  last_pass: Option<u64>,
}

pub(crate) fn days() -> Outcome {
  let mut done: BTreeSet<(u64, String)> = BTreeSet::new();
  let mut spans = Vec::new();
  for log in logs() {
    let Ok(bytes) = fs::read(&log) else { continue };
    spans.extend(spans_of(&String::from_utf8_lossy(&bytes), &mut done));
  }
  for (at, word) in done.iter().filter_map(|(at, event)| Some((at, counted(event)?))) {
    println!("{} {}", at, word);
  }
  for (at, commit) in commits(&spans) {
    println!("{} commit {}", at, commit);
  }
  Ok(0)
}

fn logs() -> Vec<PathBuf> {
  let inside = |folder: &str| fs::read_dir(format!("{}/{}", STATE_FOLDER, folder)).into_iter().flatten().flatten().map(|entry| entry.path());
  inside("history").chain(inside("completed").map(|ended| ended.join("history.log"))).collect()
}

/// The time a run took, from its first event to the last step it passed. What a run did goes into `done`.
fn spans_of(log: &str, done: &mut BTreeSet<(u64, String)>) -> Vec<(u64, u64)> {
  let mut runs: HashMap<u64, Span> = HashMap::new();
  for (run, _, at, event) in log.lines().filter_map(history::history_line) {
    let span = runs.entry(run).or_insert(Span { first: at, last_pass: None });
    if counted(event) == Some("step") {
      span.last_pass = Some(at);
    }
    if counted(event).is_some() {
      done.insert((at, String::from(event)));
    }
  }
  runs.into_values().filter_map(|span| Some((span.first, span.last_pass?))).collect()
}

fn counted(event: &str) -> Option<&'static str> {
  if event == "Saga complete" {
    return Some("saga");
  }
  let passed = |rest: &str| rest.split_once(' ').is_some_and(|(number, rest)| number.parse::<usize>().is_ok() && rest.starts_with("passed: "));
  [("Step ", "step"), ("Chapter ", "chapter")]
    .into_iter()
    .find_map(|(what, word)| event.strip_prefix(what).filter(|rest| passed(rest)).map(|_| word))
}

/// Each commit made while a run went on, once: a copy a rebase or a cherry-pick left has the same author, time and subject.
fn commits(spans: &[(u64, u64)]) -> BTreeSet<(u64, String)> {
  let Some(since) = spans.iter().map(|(first, _)| first / 1000).min() else { return BTreeSet::new() };
  let mut made = BTreeSet::new();
  for folder in changes::folders().unwrap_or_default() {
    let found = changes::authored(&folder, since).unwrap_or_default();
    for (at, commit) in found.lines().filter_map(|line| line.split_once(' ')) {
      let Ok(at) = at.parse::<u64>() else { continue };
      if spans.iter().any(|(first, last)| (first / 1000..=last.div_ceil(1000)).contains(&at)) {
        made.insert((at * 1000, String::from(commit)));
      }
    }
  }
  made
}

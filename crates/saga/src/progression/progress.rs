use crate::format::saga::{Chapter, Entry, Saga};
use crate::progression::editing;
use crate::progression::types::{Active, Attempt, Began, Finding, Gate, Identity, Kept, KeptFix, Mark, Passed, Rounds, State, Stopped};
use crate::requests::pin;

pub(crate) fn split_findings(reason: &str) -> Vec<Finding> {
  let lines: Vec<String> = reason.lines().map(str::trim).filter(|line| !line.is_empty()).map(String::from).collect();
  let mut starts = Vec::new();
  for (index, line) in lines.iter().enumerate() {
    if line.starts_with(&format!("{}. ", starts.len() + 1)) {
      starts.push(index);
    }
  }
  if starts.is_empty() {
    return vec![Finding { text: lines.join(" "), answered: false }];
  }
  let ends = starts.iter().skip(1).copied().chain(std::iter::once(lines.len()));
  starts
    .iter()
    .zip(ends)
    .enumerate()
    .map(|(number, (start, end))| {
      let joined = lines[*start..end].join(" ");
      let prefix = format!("{}. ", number + 1);
      Finding {
        text: joined.strip_prefix(&prefix).unwrap_or(&joined).to_string(),
        answered: false,
      }
    })
    .collect()
}

pub(crate) fn record_rounds(state: State) -> State {
  if state.rejected() == 0 {
    return state;
  }
  let record = Rounds {
    id: state.entry().clone().unwrap_or_default(),
    inner: state.inner().unwrap_or_default(),
    rounds: state.rejected() + 1,
  };
  let rounds = state.rounds.iter().cloned().chain(std::iter::once(record)).collect();
  State { rounds, ..state }
}

pub(crate) fn keep_findings(state: State) -> State {
  let Some(active) = state.active.as_ref().filter(|active| !active.findings.is_empty() || !active.round_reviewers.is_empty()) else {
    return state;
  };
  let ran = active.fixing.unwrap_or(active.fixes.len());
  let round = Kept {
    id: active.entry.clone(),
    inner: active.inner,
    round: active.rejected.max(1),
    findings: active.findings.clone(),
    reviewers: active.round_reviewers.clone(),
    fixes: active.fixes.iter().enumerate().map(|(index, goal)| KeptFix { goal: goal.clone(), done: index < ran }).collect(),
  };
  let kept = state.kept.iter().cloned().chain(std::iter::once(round)).collect();
  let mut next = State { kept, ..state };
  next.active.iter_mut().for_each(|active| {
    active.findings = Vec::new();
    active.round_reviewers = Vec::new();
    active.fixes = Vec::new();
  });
  next
}

pub(crate) fn with_issued(mut state: State, reviewers: Vec<String>) -> State {
  state.active.iter_mut().for_each(|active| active.issued = reviewers.clone());
  state
}

pub(crate) fn keep_last_round(state: State) -> State {
  let Some(active) = state.active.as_ref().filter(|active| !active.issued.is_empty()) else {
    return state;
  };
  let round = Kept {
    id: active.entry.clone(),
    inner: active.inner,
    round: active.rejected + 1,
    findings: Vec::new(),
    reviewers: active.issued.clone(),
    fixes: Vec::new(),
  };
  let kept = state.kept.iter().cloned().chain(std::iter::once(round)).collect();
  State { kept, ..state }
}

pub(crate) fn with_phase(mut state: State, hash: &str, gate: Gate, runner: Option<Identity>) -> Option<State> {
  let found = state.active.as_mut().and_then(|active| active.running.as_mut()).filter(|attempt| attempt.hash == hash)?;
  found.gate = gate;
  found.runner = runner;
  Some(state)
}

pub(crate) fn with_attempt(mut state: State, hash: &str, change: impl FnOnce(&mut Attempt)) -> Option<State> {
  change(state.active.as_mut().and_then(|active| active.running.as_mut()).filter(|attempt| attempt.hash == hash)?);
  Some(state)
}

pub(crate) fn without_attempt(mut state: State, hash: &str) -> State {
  if let Some(active) = state.active.as_mut().filter(|active| active.running.as_ref().is_some_and(|attempt| attempt.hash == hash)) {
    active.running = None;
  }
  state
}

pub(crate) fn place_of(saga: &Saga, index: usize) -> Option<(String, usize)> {
  let entry = saga.entries.iter().find(|entry| entry.first <= index && index < entry.first + entry.count)?;
  Some((entry.id.clone(), index - entry.first))
}

pub(crate) fn index_of(saga: &Saga, id: &str, inner: usize) -> Option<usize> {
  saga.entries.iter().find(|entry| entry.id == id).map(|entry| entry.first + inner)
}

pub(crate) fn settle(saga: &Saga, stored: State) -> anyhow::Result<State> {
  settle_for(saga, editing::kept(saga, stored), None)
}

pub(crate) fn settle_for(saga: &Saga, stored: State, deciding: Option<&str>) -> anyhow::Result<State> {
  if let Some(problem) = stored.active.iter().find_map(|active| missing_active(saga, &stored, active)) {
    return Err(anyhow::Error::msg(problem));
  }

  let mut appended = None;
  for (position, passed) in stored.passed.iter().enumerate() {
    match passed_break(saga, &stored, passed) {
      Passing::Kept => continue,
      Passing::Gone(_) if deciding.is_some_and(|id| id != passed.id) => continue,
      Passing::Gone(problem) => return Err(anyhow::Error::msg(problem)),
      Passing::Appended(_) if deciding.is_some() => continue,
      Passing::Appended(entry) => match append_break(saga, &stored, entry) {
        Some(problem) => return Err(anyhow::Error::msg(problem)),
        None => appended = Some((position, entry)),
      },
    }
  }

  if let Some(problem) = order_break(saga, &stored) {
    return Err(anyhow::Error::msg(problem));
  }
  if let Some((position, entry)) = appended {
    return Ok(reopen(saga, stored, position, entry));
  }
  let deciding_on = |active: &&Active| deciding.is_none_or(|id| id == active.entry);
  if let Some(problem) = stored.active.iter().filter(deciding_on).find_map(|active| active_break(saga, &stored, active)) {
    return Err(anyhow::Error::msg(problem));
  }

  if stored.waiting || stored.active.is_some() {
    return Ok(stored);
  }
  Ok(open_next(saga, stored))
}

pub(crate) fn breaks(saga: &Saga, stored: &State) -> Vec<String> {
  let kept = editing::kept(saga, stored.clone());
  let stored = &kept;
  let mut found: Vec<String> = stored.active.iter().filter_map(|active| missing_active(saga, stored, active)).collect();
  for passed in &stored.passed {
    match passed_break(saga, stored, passed) {
      Passing::Kept => {}
      Passing::Gone(problem) => found.push(problem),
      Passing::Appended(entry) => found.extend(append_break(saga, stored, entry)),
    }
  }
  found.extend(order_break(saga, stored));
  found.extend(stored.active.iter().filter_map(|active| active_break(saga, stored, active)));
  found.extend(editing::disturbed(saga, stored));
  found
}

enum Passing {
  Kept,
  Gone(String),
  Appended(usize),
}

fn missing_active(saga: &Saga, stored: &State, active: &Active) -> Option<String> {
  let gone = !saga.entries.iter().any(|found| found.id == active.entry);
  gone.then(|| format!("{} no longer holds the active entry {}; restore it", stored.saga, active.entry))
}

fn passed_break(saga: &Saga, stored: &State, passed: &Passed) -> Passing {
  let Some(entry) = saga.entries.iter().position(|found| found.id == passed.id) else {
    return Passing::Gone(format!("{} no longer holds the passed entry {}; restore it in {}", stored.saga, passed.id, stored.saga));
  };
  if saga.entries[entry].count > passed.steps { Passing::Appended(entry) } else { Passing::Kept }
}

fn has_begun(stored: &State, id: &str) -> bool {
  is_worked_past(stored, id) || is_active(stored, id)
}

fn order_break(saga: &Saga, stored: &State) -> Option<String> {
  let unfinished = saga.entries.iter().position(|entry| !is_worked_past(stored, &entry.id))?;
  let begun = saga.entries[unfinished + 1..].iter().find(|entry| has_begun(stored, &entry.id))?;
  let name = &saga.entries[unfinished].id;
  Some(format!("entry {} has begun, so {} cannot go before it: put {} after it", begun.id, name, name))
}

fn active_break(saga: &Saga, stored: &State, active: &Active) -> Option<String> {
  let entry = saga.entries.iter().position(|found| found.id == active.entry)?;
  let number = saga.entries[entry].first + active.inner + 1;
  if active.inner >= saga.entries[entry].count {
    return Some(format!("{} now ends before step {}", stored.saga, number));
  }
  let fixes = saga.chapter[number - 1].steps.len();
  let gone = active.fixing.filter(|fix| *fix >= fixes)?;
  Some(format!("step {} of {} now ends before fix {}", number, stored.saga, gone + 1))
}

fn append_break(saga: &Saga, stored: &State, entry: usize) -> Option<String> {
  let begun = saga.entries[entry + 1..].iter().any(|later| has_begun(stored, &later.id));
  let last = if stored.active.is_some() { "the active one" } else { "the last one that passed" };
  begun.then(|| format!("entry {} has passed: put the new steps in an entry of their own after {}", saga.entries[entry].id, last))
}

fn reopen(saga: &Saga, stored: State, position: usize, entry: usize) -> State {
  let mut state = stored;
  let passed = state.passed.remove(position);
  place(saga, state, entry, passed.steps)
}

pub(crate) fn place(saga: &Saga, state: State, entry: usize, inner: usize) -> State {
  let id = &saga.entries[entry].id;
  let mut began = state.began.clone();
  if inner == 0 && !began.iter().any(|found| &found.id == id) {
    let at = crate::gates::process::now_millis();
    began.push(Began {
      id: id.clone(),
      at,
      title: title(saga, &saga.entries[entry]),
      steps: saga.entries[entry].count,
    });
  }
  State {
    began,
    active: Some(fresh_active(saga, entry, inner)),
    checkpoint: None,
    ..state
  }
}

pub(crate) fn finish(state: State) -> State {
  State { active: None, ..state }
}

pub(crate) fn passed_entry(saga: &Saga, entry: usize) -> Passed {
  Passed {
    id: saga.entries[entry].id.clone(),
    steps: saga.entries[entry].count,
  }
}

pub(crate) fn cleared(mut state: State) -> State {
  for active in state.active.iter_mut() {
    active.failures = 0;
    active.rejected = 0;
    active.fixing = None;
    active.stopped = None;
    active.findings = Vec::new();
  }
  state
}

pub(crate) fn step(saga: &Saga, state: State) -> State {
  let entry = saga.entries.iter().position(|found| Some(&found.id) == state.entry().as_ref()).unwrap_or_default();
  let inner = state.inner().unwrap_or_default() + 1;
  let cleared = cleared(state);
  if inner < saga.entries[entry].count {
    return place(saga, cleared, entry, inner);
  }
  let passed = cleared.passed.iter().cloned().chain(std::iter::once(passed_entry(saga, entry))).collect();
  open_next(saga, State { passed, ..cleared })
}

pub(crate) fn passed_by(saga: &Saga, before: &State, after: &State) -> Option<usize> {
  let at = before.at(saga);
  let moved = before.entry() != after.entry() || before.inner() != after.inner();
  (before.entry().is_some() && moved).then_some(at)
}

pub(crate) fn is_worked_past(state: &State, id: &str) -> bool {
  state.passed.iter().any(|passed| passed.id == id)
}

pub(crate) fn is_active(state: &State, id: &str) -> bool {
  state.active.as_ref().is_some_and(|active| active.entry == id)
}

pub(crate) fn unmet(saga: &Saga, state: &State) -> Option<String> {
  let entry = saga.entries.iter().find(|entry| is_active(state, &entry.id))?;
  let need = entry.needs.iter().find(|need| !is_worked_past(state, need))?;
  Some(format!("entry {} needs {}, which has not passed", entry.id, need))
}

pub(crate) fn open_next(saga: &Saga, state: State) -> State {
  match saga.entries.iter().position(|entry| !is_worked_past(&state, &entry.id)) {
    Some(entry) => place(saga, state, entry, 0),
    None => finish(state),
  }
}

pub(crate) fn title(saga: &Saga, entry: &Entry) -> String {
  entry.group.clone().unwrap_or_else(|| saga.chapter[entry.first].goal.clone())
}

pub(crate) fn steps<'a>(saga: &'a Saga, entry: &Entry) -> &'a [Chapter] {
  &saga.chapter[entry.first..entry.first + entry.count]
}

pub(crate) fn mark(saga: &Saga, id: &str, inner: usize, fixing: Option<usize>) -> Mark {
  let entry = saga.entries.iter().find(|entry| entry.id == id);
  entry.map(|entry| pin::mark(steps(saga, entry), inner, fixing)).unwrap_or_default()
}

pub(crate) fn on_fix(saga: &Saga, active: &mut Active, fixing: Option<usize>) {
  active.fixing = fixing;
  active.mark = mark(saga, &active.entry, active.inner, fixing);
}

pub(crate) fn asks_sign_off(saga: &Saga, id: &str, inner: usize) -> bool {
  index_of(saga, id, inner).and_then(|index| saga.chapter.get(index)).is_some_and(|chapter| chapter.by_user)
}

pub(crate) fn fresh_active(saga: &Saga, entry: usize, inner: usize) -> Active {
  let id = &saga.entries[entry].id;
  Active {
    entry: id.clone(),
    inner,
    mark: mark(saga, id, inner, None),
    failures: 0,
    rejected: 0,
    fixing: None,
    stopped: asks_sign_off(saga, id, inner).then_some(Stopped::SignOff),
    findings: Vec::new(),
    issued: Vec::new(),
    round_reviewers: Vec::new(),
    fixes: Vec::new(),
    running: None,
  }
}

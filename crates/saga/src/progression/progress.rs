use crate::format::saga::{Entry, Saga};
use crate::progression::types::{Active, Attempt, Began, Finding, Gate, Held, Identity, Kept, KeptFix, Lifecycle, Passed, Rounds, State};
use crate::trust::pin;

pub(crate) fn split_findings(reason: &str) -> Vec<Finding> {
  let lines: Vec<String> = reason.lines().map(str::trim).filter(|line| !line.is_empty()).map(String::from).collect();
  let mut starts = Vec::new();
  for (index, line) in lines.iter().enumerate() {
    if line.starts_with(&format!("{}. ", starts.len() + 1)) {
      starts.push(index);
    }
  }
  if starts.is_empty() {
    return vec![Finding {
      text: lines.join(" "),
      resolved: false,
      declined: None,
    }];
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
        resolved: false,
        declined: None,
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
    round: active.rejected,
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

pub(crate) fn all_attempts(state: &State) -> Vec<Attempt> {
  let carried = state.running().clone();
  carried.into_iter().chain(state.detached.iter().cloned()).collect()
}

pub(crate) fn with_phase(mut state: State, hash: &str, gate: Gate, runner: Option<Identity>) -> Option<State> {
  let found = state.active.as_mut().and_then(|active| active.running.as_mut()).filter(|attempt| attempt.hash == hash)?;
  found.gate = gate;
  found.runner = runner;
  found.token = None;
  Some(state)
}

pub(crate) fn with_attempt(mut state: State, hash: &str, change: impl FnOnce(&mut Attempt)) -> Option<State> {
  let carried = state.active.as_mut().and_then(|active| active.running.as_mut());
  change(carried.into_iter().chain(state.detached.iter_mut()).find(|attempt| attempt.hash == hash)?);
  Some(state)
}

pub(crate) fn without_attempt(mut state: State, hash: &str) -> State {
  if let Some(active) = state.active.as_mut().filter(|active| active.running.as_ref().is_some_and(|attempt| attempt.hash == hash)) {
    active.running = None;
  }
  state.detached.retain(|attempt| attempt.hash != hash);
  state
}

pub(crate) fn without(held: &[Held], target: usize) -> Vec<Held> {
  held.iter().enumerate().filter(|(index, _)| *index != target).map(|(_, each)| each.clone()).collect()
}

pub(crate) fn held_places(saga: &Saga, state: &State) -> Vec<(usize, Held)> {
  let mut places: Vec<(usize, Held)> = state.held.iter().map(|held| (held_index(saga, held), held.clone())).collect();
  places.sort_by_key(|(index, _)| *index);
  places
}

pub(crate) fn held_index(saga: &Saga, held: &Held) -> usize {
  index_of(saga, &held.id, held.inner).unwrap_or(held.inner)
}

pub(crate) fn lifecycle(state: &State) -> Lifecycle {
  if state.waiting {
    Lifecycle::Waiting
  } else if !state.complete() {
    Lifecycle::InProgress
  } else if !state.held.is_empty() {
    Lifecycle::Held
  } else {
    Lifecycle::Complete
  }
}

pub(crate) fn place_of(saga: &Saga, index: usize) -> Option<(String, usize)> {
  let entry = saga.entries.iter().find(|entry| entry.first <= index && index < entry.first + entry.count)?;
  Some((entry.id.clone(), index - entry.first))
}

pub(crate) fn index_of(saga: &Saga, id: &str, inner: usize) -> Option<usize> {
  saga.entries.iter().find(|entry| entry.id == id).map(|entry| entry.first + inner)
}

pub(crate) fn settle(saga: &Saga, stored: State) -> anyhow::Result<State> {
  settle_for(saga, stored, None)
}

pub(crate) fn settle_for(saga: &Saga, stored: State, deciding: Option<&str>) -> anyhow::Result<State> {
  let list: Vec<Active> = stored.active.iter().cloned().collect();
  if let Some(problem) = list.iter().find_map(|active| missing_active(saga, &stored, active)) {
    return Err(anyhow::Error::msg(problem));
  }
  if let Some(problem) = stored.held.iter().find_map(|held| held_break(saga, &stored, held)) {
    return Err(anyhow::Error::msg(problem));
  }

  for (position, passed) in stored.passed.iter().enumerate() {
    match passed_break(saga, &stored, passed) {
      Passing::Kept => continue,
      Passing::Changed(_) if deciding.is_some_and(|id| id != passed.id) => continue,
      Passing::Changed(problem) => return Err(anyhow::Error::msg(problem)),
      Passing::Appended(entry) => return reopen(saga, &stored, position, entry, deciding),
    }
  }

  if let Some(problem) = (0..saga.entries.len()).find_map(|place| dropped_need(saga, &stored, place)) {
    return Err(anyhow::Error::msg(problem));
  }

  if let Some(problem) = (0..saga.entries.len()).find_map(|place| open_break(saga, &stored, place)) {
    return Err(anyhow::Error::msg(problem));
  }
  let deciding_on = |active: &&Active| deciding.is_none_or(|id| id == active.entry);
  if let Some(problem) = list.iter().filter(deciding_on).find_map(|active| active_break(saga, &stored, active)) {
    return Err(anyhow::Error::msg(problem));
  }

  if stored.waiting {
    return Ok(stored);
  }
  let Some(first) = list.into_iter().next() else {
    let state = match next_met(saga, &stored).filter(|_| stored.held.is_empty()) {
      Some(entry) => place(saga, stored, entry, 0),
      None => finish(stored),
    };
    return Ok(state);
  };
  Ok(State { active: Some(first), ..stored })
}

pub(crate) fn breaks(saga: &Saga, stored: &State) -> Vec<String> {
  let list: Vec<Active> = stored.active.iter().cloned().collect();
  let mut found: Vec<String> = list.iter().filter_map(|active| missing_active(saga, stored, active)).collect();
  found.extend(stored.held.iter().filter_map(|held| held_break(saga, stored, held)));
  for (position, passed) in stored.passed.iter().enumerate() {
    match passed_break(saga, stored, passed) {
      Passing::Kept => {}
      Passing::Changed(problem) => found.push(problem),
      Passing::Appended(entry) => found.extend(reopen(saga, stored, position, entry, None).err().map(|error| format!("{:#}", error))),
    }
  }
  found.extend((0..saga.entries.len()).filter_map(|place| dropped_need(saga, stored, place)));
  found.extend((0..saga.entries.len()).filter_map(|place| open_break(saga, stored, place)));
  found.extend(list.iter().filter_map(|active| active_break(saga, stored, active)));
  found
}

enum Passing {
  Kept,
  Changed(String),
  Appended(usize),
}

fn missing_active(saga: &Saga, stored: &State, active: &Active) -> Option<String> {
  let gone = !saga.entries.iter().any(|found| found.id == active.entry);
  gone.then(|| format!("{} no longer holds the active entry {}; restore it", stored.saga, active.entry))
}

fn held_break(saga: &Saga, stored: &State, held: &Held) -> Option<String> {
  let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else {
    return Some(format!("{} no longer holds the held entry {}; restore it", stored.saga, held.id));
  };
  let before_active = stored.active.iter().chain(stored.paused.iter()).any(|active| active.entry == held.id && held.inner < active.inner);
  let stands = (is_worked_past(stored, &held.id) || before_active) && held.inner < saga.entries[entry].count;
  (!stands).then(|| format!("the held step {} of entry {} no longer stands in worked-past work in {}; restore it", held.inner + 1, held.id, stored.saga))
}

fn passed_break(saga: &Saga, stored: &State, passed: &Passed) -> Passing {
  let Some(entry) = saga.entries.iter().position(|found| found.id == passed.id) else {
    return Passing::Changed(format!("{} no longer holds the passed entry {}; restore it in {}", stored.saga, passed.id, stored.saga));
  };
  let count = saga.entries[entry].count;
  let now = pin::step_pins(saga, entry, count.min(passed.pins.len()));
  if now == passed.pins && count == passed.pins.len() {
    return Passing::Kept;
  }
  if count > passed.pins.len() && now == passed.pins {
    return Passing::Appended(entry);
  }
  let changed = (0..passed.pins.len()).find(|&inner| now.get(inner) != passed.pins.get(inner)).unwrap_or(now.len());
  let number = saga.entries[entry].first + changed + 1;
  Passing::Changed(format!("step {} of the passed entry {} changed in {}; restore it", number, passed.id, stored.saga))
}

fn dropped_need(saga: &Saga, stored: &State, place: usize) -> Option<String> {
  let entry = &saga.entries[place];
  let refused = entry.written && !is_dropped(stored, &entry.id) && entry.needs.iter().any(|need| is_dropped(stored, need));
  unmet(saga, stored, place).filter(|_| refused)
}

fn open_break(saga: &Saga, stored: &State, place: usize) -> Option<String> {
  let entry = &saga.entries[place];
  let open = is_worked_past(stored, &entry.id) || is_active(stored, &entry.id);
  if open && entry.written && !entry.needs.is_empty() {
    let untouched = |id: &str| {
      let started = is_worked_past(stored, id) || is_active(stored, id);
      let set_aside = || is_paused(stored, id) || is_dropped(stored, id);
      !started && !set_aside()
    };
    let skipped: Vec<&str> = saga.entries[..place].iter().map(|earlier| earlier.id.as_str()).filter(|id| untouched(id)).collect();
    if !skipped.is_empty() {
      return Some(format!(
        "entry {} needs {}, but opens ahead of earlier unfinished entries {}; put it after their work",
        entry.id,
        entry.needs.join(", "),
        skipped.join(", ")
      ));
    }
  }
  let problem = unmet(saga, stored, place).filter(|_| open)?;
  let reordered = !entry.written && is_worked_past(stored, &entry.id);
  let unfinished = entry.needs.iter().filter_map(|need| kept_need(saga, stored, need)).find(|need| !is_worked_past(stored, need));
  if let Some(after) = unfinished.filter(|_| reordered) {
    let moved = &entry.id;
    return Some(format!("entry {moved} passed but {} now puts it after {after}, which is not done; put {moved} back before {after} in the file", stored.saga));
  }
  Some(problem)
}

fn active_break(saga: &Saga, stored: &State, active: &Active) -> Option<String> {
  let entry = saga.entries.iter().position(|found| found.id == active.entry)?;
  if active.inner >= saga.entries[entry].count {
    return Some(format!("{} now ends before step {}", stored.saga, saga.entries[entry].first + active.inner + 1));
  }
  let changed = active.worked != pin::fingerprint(saga, entry, active.inner + 1);
  changed.then(|| format!("the active entry {} changed at or before its active step in {}; restore it", active.entry, stored.saga))
}

pub(crate) fn reopen(saga: &Saga, stored: &State, position: usize, entry: usize, deciding: Option<&str>) -> anyhow::Result<State> {
  let passed = &stored.passed[position];
  let id = &passed.id;
  for other in saga.entries.iter().filter(|other| other.needs.contains(id)) {
    let fixed = is_worked_past(stored, &other.id) || (other.written && is_active(stored, &other.id));
    if fixed {
      return Err(anyhow::anyhow!("entry {} needs {}, so {} cannot reopen for steps appended to it", other.id, id, id));
    }
  }
  let displaced: Vec<String> = saga.entries.iter().filter(|other| other.needs.contains(id) && is_active(stored, &other.id)).map(|other| other.id.clone()).collect();
  let is_displaced = |found: &String| displaced.contains(found);
  let mut detached = stored.detached.clone();
  let mut list = Vec::new();
  if let Some(active) = stored.active.clone() {
    if is_displaced(&active.entry) {
      detached.extend(active.running);
    } else {
      list.push(active);
    }
  }
  let reopened = fresh_active(saga, entry, passed.pins.len());
  let held_elsewhere = stored.held.iter().any(|held| !is_displaced(&held.id));
  let primary_gone = (stored.entry().as_ref().is_some_and(is_displaced) || stored.entry().is_none()) && !held_elsewhere;
  let mut paused: Vec<Active> = stored.paused.iter().filter(|active| !is_displaced(&active.entry)).cloned().collect();
  if primary_gone {
    list.insert(0, reopened);
  } else {
    paused.push(reopened);
  }
  let shrunk = State {
    passed: stored.passed.iter().enumerate().filter(|(index, _)| *index != position).map(|(_, kept)| kept.clone()).collect(),
    held: stored.held.iter().filter(|held| !is_displaced(&held.id)).cloned().collect(),
    rounds: stored.rounds.iter().filter(|record| !is_displaced(&record.id)).cloned().collect(),
    kept: stored.kept.iter().filter(|round| !is_displaced(&round.id)).cloned().collect(),
    paused,
    detached,
    active: None,
    ..stored.clone()
  };
  let reopened_state = State { active: list.into_iter().next(), ..shrunk };
  settle_for(saga, reopened_state, deciding)
}

pub(crate) fn place(saga: &Saga, state: State, entry: usize, inner: usize) -> State {
  let id = &saga.entries[entry].id;
  let mut began = state.began.clone();
  if inner == 0 && !began.iter().any(|found| &found.id == id) {
    let at = crate::gates::process::now_millis();
    began.push(Began { id: id.clone(), at });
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
    pins: pin::step_pins(saga, entry, saga.entries[entry].count),
  }
}

pub(crate) fn cleared(mut state: State) -> State {
  for active in state.active.iter_mut() {
    active.failures = 0;
    active.rejected = 0;
    active.fixing = None;
    active.failed = None;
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

pub(crate) fn with_active(state: State, list: Vec<Active>) -> State {
  State { active: list.into_iter().next(), ..state }
}

pub(crate) fn passed_by(saga: &Saga, before: &State, after: &State) -> Option<usize> {
  let at = before.at(saga);
  let moved = before.entry() != after.entry() || before.inner() != after.inner();
  let held = after.held.iter().any(|held| held_index(saga, held) == at);
  (before.entry().is_some() && moved && !held).then_some(at)
}

pub(crate) fn is_worked_past(state: &State, id: &str) -> bool {
  state.passed.iter().any(|passed| passed.id == id)
}

pub(crate) fn is_paused(state: &State, id: &str) -> bool {
  state.paused.iter().any(|paused| paused.entry == id)
}

pub(crate) fn pause(saga: &Saga, mut state: State, active: Active) -> State {
  state.paused.push(active);
  open_next(saga, State { active: None, ..state })
}

pub(crate) fn resume(state: State, id: &str, inner: usize) -> State {
  let Some(place) = state.paused.iter().position(|paused| paused.entry == id && paused.inner == inner + 1) else {
    return state;
  };
  if state.active.is_some() {
    return state;
  }
  let mut paused = state.paused.clone();
  let opened = paused.remove(place);
  State { paused, active: Some(opened), ..state }
}

pub(crate) fn is_dropped(state: &State, id: &str) -> bool {
  state.dropped.iter().any(|dropped| dropped.id == id)
}

fn kept_need(saga: &Saga, state: &State, need: &str) -> Option<String> {
  let place = saga.entries.iter().position(|found| found.id == need)?;
  saga.entries[..=place].iter().rev().map(|found| found.id.clone()).find(|id| !is_dropped(state, id))
}

pub(crate) fn is_active(state: &State, id: &str) -> bool {
  state.active.as_ref().is_some_and(|active| active.entry == id)
}

pub(crate) fn unmet(saga: &Saga, state: &State, entry: usize) -> Option<String> {
  let found = &saga.entries[entry];
  for written in &found.needs {
    if found.written && is_dropped(state, written) {
      return Some(format!("entry {} needs {}, which was dropped", found.id, written));
    }
    let Some(need) = (if found.written { Some(written.clone()) } else { kept_need(saga, state, written) }) else {
      continue;
    };
    let why = if !is_worked_past(state, &need) {
      "is not done yet"
    } else if found.written && state.held.iter().any(|held| held.id == need) {
      "holds a step waiting on the user"
    } else {
      continue;
    };
    return Some(format!("entry {} needs {}, which {}", found.id, need, why));
  }
  None
}

pub(crate) fn waiting(saga: &Saga, state: &State) -> Vec<Vec<usize>> {
  let held = held_places(saga, state);
  let mut waits: Vec<Vec<usize>> = Vec::new();
  for entry in &saga.entries {
    let mut found = Vec::new();
    for need in &entry.needs {
      let Some(place) = saga.entries.iter().position(|other| &other.id == need) else { continue };
      if entry.written {
        found.extend(held.iter().filter(|(_, record)| &record.id == need).map(|(index, _)| *index));
      }
      if !is_worked_past(state, need) {
        found.extend(waits[place].iter().copied());
      }
    }
    found.sort();
    found.dedup();
    waits.push(found);
  }
  waits
}

pub(crate) fn next_met(saga: &Saga, state: &State) -> Option<usize> {
  (0..saga.entries.len()).find(|&entry| {
    let id = &saga.entries[entry].id;
    !is_worked_past(state, id) && !is_active(state, id) && !is_dropped(state, id) && !is_paused(state, id) && unmet(saga, state, entry).is_none()
  })
}

pub(crate) fn open_next(saga: &Saga, state: State) -> State {
  let mut cleared = cleared(state);
  cleared.active.iter_mut().for_each(|active| active.running = None);
  open_earliest(saga, &cleared).unwrap_or_else(|| finish(cleared))
}

fn open_earliest(saga: &Saga, state: &State) -> Option<State> {
  if !state.held.is_empty() {
    return None;
  }
  let place_of = |id: &str| saga.entries.iter().position(|entry| entry.id == id).unwrap_or(usize::MAX);
  let ready = in_file_order(saga, state.paused.clone()).into_iter().next();
  let met = next_met(saga, state);
  match (ready, met) {
    (Some(ready), met) if met.is_none_or(|entry| place_of(&ready.entry) < entry) => {
      let paused = state.paused.iter().filter(|active| active.entry != ready.entry).cloned().collect();
      Some(State {
        paused,
        active: Some(ready),
        ..state.clone()
      })
    }
    (_, Some(entry)) => Some(place(saga, state.clone(), entry, 0)),
    (_, None) => None,
  }
}

pub(crate) fn wake(saga: &Saga, state: State) -> State {
  if state.active.is_some() {
    return state;
  }
  open_earliest(saga, &state).unwrap_or(state)
}

pub(crate) fn fresh_active(saga: &Saga, entry: usize, inner: usize) -> Active {
  Active {
    entry: saga.entries[entry].id.clone(),
    inner,
    worked: pin::fingerprint(saga, entry, inner + 1),
    failures: 0,
    rejected: 0,
    fixing: None,
    failed: None,
    findings: Vec::new(),
    issued: Vec::new(),
    round_reviewers: Vec::new(),
    fixes: Vec::new(),
    running: None,
  }
}

pub(crate) fn in_file_order(saga: &Saga, mut list: Vec<Active>) -> Vec<Active> {
  list.sort_by_key(|active| index_of(saga, &active.entry, active.inner).unwrap_or_default());
  list
}

pub(crate) fn is_blocked(state: &State, entry: &Entry, waits: &[usize]) -> bool {
  !waits.is_empty() && !is_worked_past(state, &entry.id) && !is_active(state, &entry.id)
}

pub(crate) fn needs_suffix(waits: &[usize]) -> String {
  let listed: Vec<String> = waits.iter().map(|index| (index + 1).to_string()).collect();
  format!(" (needs {})", listed.join(", "))
}

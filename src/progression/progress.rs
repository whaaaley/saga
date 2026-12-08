use crate::format::saga::{Entry, Saga};
use crate::state::types::{Active, Attempt, Finding, Gate, Held, Identity, Kept, Lifecycle, Passed, Rounds, State, Superseded};
use crate::trust::pin;

// A rejected review's reason as findings: one per line starting `<k>. `, counting up from 1, or the whole reason as one.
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
  // Each finding runs to the next numbered line, its own lines joined, so every finding stays one line.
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

// Saves the active chapter's round count once it took more than one round, before the chapter unlocks.
pub(crate) fn record_rounds(state: State) -> State {
  if state.rejected == 0 {
    return state;
  }
  let record = Rounds {
    id: state.entry.clone().unwrap_or_default(),
    inner: state.inner.unwrap_or_default(),
    rounds: state.rejected + 1,
  };
  let rounds = state.rounds.iter().cloned().chain(std::iter::once(record)).collect();
  State { rounds, ..state }
}

// Moves the live findings into the kept rounds under the active chapter, numbered by the round that found them.
pub(crate) fn keep_findings(state: State) -> State {
  if state.findings.is_empty() {
    return state;
  }
  let round = Kept {
    id: state.entry.clone().unwrap_or_default(),
    inner: state.inner.unwrap_or_default(),
    round: state.rejected,
    findings: state.findings.clone(),
  };
  let kept = state.kept.iter().cloned().chain(std::iter::once(round)).collect();
  State { kept, findings: Vec::new(), ..state }
}

// Every attempt a state carries: each active entry's, then the detached ones.
pub(crate) fn all_attempts(state: &State) -> Vec<Attempt> {
  let carried = actives(state).into_iter().filter_map(|active| active.running);
  carried.chain(state.detached.iter().cloned()).collect()
}

// The state with the attempt `hash` names moved to `gate` and run by `runner`, as a build turning to its check, or none
// once no attempt holds it.
pub(crate) fn with_phase(state: State, hash: &str, gate: Gate, runner: Option<Identity>) -> Option<State> {
  let mut list = actives(&state);
  let found = list.iter_mut().filter_map(|active| active.running.as_mut()).find(|attempt| attempt.hash == hash)?;
  found.gate = gate;
  found.runner = runner;
  found.token = None;
  Some(with_actives(state, list))
}

// Changes the attempt whose key hashes to `hash`, or gives None when no attempt carries it.
pub(crate) fn with_attempt(state: State, hash: &str, change: impl FnOnce(&mut Attempt)) -> Option<State> {
  let mut list = actives(&state);
  let mut detached = state.detached.clone();
  let carried = list.iter_mut().filter_map(|active| active.running.as_mut());
  change(carried.chain(detached.iter_mut()).find(|attempt| attempt.hash == hash)?);
  Some(with_actives(State { detached, ..state }, list))
}

pub(crate) fn without_attempt(state: State, hash: &str) -> State {
  let mut list = actives(&state);
  for active in list.iter_mut() {
    if active.running.as_ref().is_some_and(|attempt| attempt.hash == hash) {
      active.running = None;
    }
  }
  let detached = state.detached.iter().filter(|attempt| attempt.hash != hash).cloned().collect();
  with_actives(State { detached, ..state }, list)
}

pub(crate) fn without(held: &[Held], target: usize) -> Vec<Held> {
  held.iter().enumerate().filter(|(index, _)| *index != target).map(|(_, each)| each.clone()).collect()
}

// Each held chapter's place among the spliced chapters, in order.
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
  } else if !state.complete {
    Lifecycle::InProgress
  } else if !state.held.is_empty() {
    Lifecycle::Held
  } else {
    Lifecycle::Complete
  }
}

pub(crate) fn is_zero(count: &usize) -> bool {
  *count == 0
}

// A chapter's place among the spliced chapters from its entry's id and its place in that entry.
// The entry and place in it of the chapter at `index`, which stay the chapter's own as chapters are added or moved.
pub(crate) fn place_of(saga: &Saga, index: usize) -> Option<(String, usize)> {
  let entry = saga.entries.iter().find(|entry| entry.first <= index && index < entry.first + entry.count)?;
  Some((entry.id.clone(), index - entry.first))
}

pub(crate) fn index_of(saga: &Saga, id: &str, inner: usize) -> Option<usize> {
  saga.entries.iter().find(|entry| entry.id == id).map(|entry| entry.first + inner)
}

// Works out the active chapters of a stored state against a saga, as `load` does.
pub(crate) fn settle(saga: &Saga, stored: State) -> Result<State, String> {
  settle_for(saga, stored, None)
}

// Settles as `settle` does, except that an outcome for the entry `deciding` overlooks edits to other active entries'
// work, which stay unaccepted in the state for the next command to refuse.
pub(crate) fn settle_for(saga: &Saga, stored: State, deciding: Option<&str>) -> Result<State, String> {
  let list = actives(&stored);
  for active in &list {
    if !saga.entries.iter().any(|found| found.id == active.entry) {
      return Err(format!("{} no longer holds the active entry {}; restore it", stored.saga, active.entry));
    }
  }

  // A held chapter stands in an entry worked past, or in an active or paused entry before its next chapter.
  for held in &stored.held {
    let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else {
      return Err(format!("{} no longer holds the held entry {}; restore it", stored.saga, held.id));
    };
    let before_active = list.iter().chain(stored.paused.iter()).any(|active| active.entry == held.id && held.inner < active.inner);
    if !(is_worked_past(&stored, &held.id) || before_active) || held.inner >= saga.entries[entry].count {
      return Err(format!("the held step {} of entry {} no longer stands in worked-past work in {}; restore it", held.inner + 1, held.id, stored.saga));
    }
  }

  for superseded in &stored.superseded {
    for id in [&superseded.id, &superseded.by] {
      if !saga.entries.iter().any(|found| &found.id == id) {
        return Err(format!("{} no longer holds the entry {} a superseded step names; restore it", stored.saga, id));
      }
    }
  }

  // Each worked-past entry still holds the chapters that passed, or reopens for chapters appended to it.
  for (position, passed) in stored.passed.iter().enumerate() {
    let Some(entry) = saga.entries.iter().position(|found| found.id == passed.id) else {
      return Err(format!("{} no longer holds the passed entry {}; restore it in {}", stored.saga, passed.id, stored.saga));
    };
    let count = saga.entries[entry].count;
    let now = pin::step_pins(saga, entry, count.min(passed.pins.len()));
    if now == passed.pins && count == passed.pins.len() {
      continue;
    }
    let appended = count > passed.pins.len() && now == passed.pins;
    if !appended && deciding.is_some_and(|id| id != passed.id) {
      continue;
    }
    if !appended {
      let changed = (0..passed.pins.len()).find(|&inner| now.get(inner) != passed.pins.get(inner)).unwrap_or(now.len());
      let number = saga.entries[entry].first + changed + 1;
      return Err(format!("step {} of the passed entry {} changed in {}; restore it", number, passed.id, stored.saga));
    }
    return reopen(saga, &stored, position, entry, deciding);
  }

  for (place, entry) in saga.entries.iter().enumerate() {
    let refused = entry.written && !is_dropped(&stored, &entry.id) && entry.needs.iter().any(|need| is_dropped(&stored, need));
    if let Some(problem) = unmet(saga, &stored, place).filter(|_| refused) {
      return Err(problem);
    }
  }

  // An entry opened before its chapter's hold stopped it goes back to waiting, untouched, as the hold now requires.
  let stopped = |active: &Active| {
    let place = saga.entries.iter().position(|found| found.id == active.entry).unwrap_or_default();
    active.inner == 0 && active.fixing.is_none() && active.running.is_none() && unmet(saga, &stored, place).is_some_and(|why| why.ends_with("holds a sign-off of the same chapter"))
  };
  if list.iter().any(stopped) && !stored.waiting {
    let kept: Vec<Active> = list.iter().filter(|active| !stopped(active)).cloned().collect();
    return settle_for(saga, open_next(saga, with_actives(stored, kept)), deciding);
  }

  for (place, entry) in saga.entries.iter().enumerate() {
    let open = is_worked_past(&stored, &entry.id) || is_active(&stored, &entry.id);
    // Written needs cannot hide untouched work inserted before an entry already opened. Entries already being
    // worked, or set aside for the user, keep the parallel and held-work scheduling they opened under.
    if open && entry.written && !entry.needs.is_empty() {
      let skipped: Vec<&str> = saga.entries[..place]
        .iter()
        .filter(|earlier| !is_worked_past(&stored, &earlier.id) && !is_active(&stored, &earlier.id) && !is_paused(&stored, &earlier.id) && !is_dropped(&stored, &earlier.id) && !stored.parked.contains(&earlier.id))
        .map(|earlier| earlier.id.as_str())
        .collect();
      if !skipped.is_empty() {
        return Err(format!(
          "entry {} needs {}, but opens ahead of earlier unfinished entries {}; put it after their work",
          entry.id,
          entry.needs.join(", "),
          skipped.join(", ")
        ));
      }
    }
    let Some(problem) = unmet(saga, &stored, place).filter(|_| open) else { continue };
    // An implicit need is only the file's order, so a passed entry put after unfinished work is a reorder to undo.
    let reordered = !entry.written && is_worked_past(&stored, &entry.id);
    let unfinished = entry.needs.iter().filter_map(|need| kept_need(saga, &stored, need)).find(|need| !is_worked_past(&stored, need));
    if let Some(after) = unfinished.filter(|_| reordered) {
      let moved = &entry.id;
      return Err(format!("entry {moved} passed but {} now puts it after {after}, which is not done; put {moved} back before {after} in the file", stored.saga));
    }
    return Err(problem);
  }

  for active in list.iter().filter(|active| deciding.is_none_or(|id| id == active.entry)) {
    let entry = saga.entries.iter().position(|found| found.id == active.entry).unwrap_or_default();
    if active.inner >= saga.entries[entry].count {
      return Err(format!("{} now ends before step {}", stored.saga, saga.entries[entry].first + active.inner + 1));
    }
    if active.worked != pin::fingerprint(saga, entry, active.inner + 1) {
      return Err(format!("the active entry {} changed at or before its active step in {}; restore it", active.entry, stored.saga));
    }
  }

  if stored.waiting {
    return Ok(stored);
  }
  // A step that opened past a held user step of its own entry waits behind it, so the chapter stops for the sign-off.
  let behind = |active: &Active| {
    let held_before = |held: &Held| held.id == active.entry && held.inner + 1 == active.inner;
    active.fixing.is_none() && stored.held.iter().filter(|held| held_before(held)).any(|held| saga.chapter[held_index(saga, held)].by_user)
  };
  if let Some(waiting) = list.iter().find(|active| behind(active)).cloned() {
    return settle_for(saga, pause(saga, stored, waiting), deciding);
  }
  let Some(first) = list.into_iter().next() else {
    // With no entry active, the earliest met one opens, as when a hold an entry waited on passes or an entry is added.
    let state = match next_met(saga, &stored).filter(|_| stored.held.is_empty()) {
      Some(entry) => place(saga, stored, entry, 0),
      None => finish(stored),
    };
    return Ok(state);
  };
  Ok(with_primary(saga, stored, Some(first)))
}

// Reopens the worked-past entry at `position` for the chapters appended to it, unless an entry that cannot start over
// needs it; an active entry needing it only as the entry before it is displaced and starts over when reached.
pub(crate) fn reopen(saga: &Saga, stored: &State, position: usize, entry: usize, deciding: Option<&str>) -> Result<State, String> {
  let passed = &stored.passed[position];
  let id = &passed.id;
  for other in saga.entries.iter().filter(|other| other.needs.contains(id)) {
    let fixed = is_worked_past(stored, &other.id) || (other.written && is_active(stored, &other.id));
    if fixed {
      return Err(format!("entry {} needs {}, so {} cannot reopen for steps appended to it", other.id, id, id));
    }
  }
  let displaced: Vec<String> = saga.entries.iter().filter(|other| other.needs.contains(id) && is_active(stored, &other.id)).map(|other| other.id.clone()).collect();
  let is_displaced = |found: &String| displaced.contains(found);
  let mut detached = stored.detached.clone();
  let mut list = Vec::new();
  for active in actives(stored) {
    if is_displaced(&active.entry) {
      detached.extend(active.running);
    } else {
      list.push(active);
    }
  }
  let reopened = fresh_active(saga, entry, passed.pins.len());
  // The reopened entry takes the displaced one's place, or else waits behind the active one until it is worked past.
  let held_elsewhere = stored.held.iter().any(|held| !is_displaced(&held.id));
  let primary_gone = (stored.entry.as_ref().is_some_and(is_displaced) || stored.entry.is_none()) && !held_elsewhere;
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
    entry: None,
    others: Vec::new(),
    ..stored.clone()
  };
  let mut rest = list.into_iter();
  let first = rest.next();
  let reopened_state = set_primary(State { others: rest.collect(), ..shrunk }, first);
  settle_for(saga, reopened_state, deciding)
}

// Makes the chapter at `inner` within the entry active.
pub(crate) fn place(saga: &Saga, state: State, entry: usize, inner: usize) -> State {
  State {
    complete: false,
    entry: Some(saga.entries[entry].id.clone()),
    inner: Some(inner),
    worked: Some(pin::fingerprint(saga, entry, inner + 1)),
    at: saga.entries[entry].first + inner,
    // A newly placed chapter is new work, so it never inherits the checkpoint of the chapter before it.
    checkpoint: None,
    ..state
  }
}

pub(crate) fn finish(state: State) -> State {
  State {
    complete: true,
    entry: None,
    inner: None,
    worked: None,
    ..state
  }
}

pub(crate) fn passed_entry(saga: &Saga, entry: usize) -> Passed {
  Passed {
    id: saga.entries[entry].id.clone(),
    pins: pin::step_pins(saga, entry, saga.entries[entry].count),
  }
}

// The state with no failures, rejections, fix step or findings carried over from the chapter it leaves.
pub(crate) fn cleared(state: State) -> State {
  State {
    failures: 0,
    rejected: 0,
    fixing: None,
    findings: Vec::new(),
    ..state
  }
}

// Unlocks the chapter after the active one, clearing the failure count, the round and any fix step, so none carries over.
pub(crate) fn step(saga: &Saga, state: State) -> State {
  let entry = saga.entries.iter().position(|found| Some(&found.id) == state.entry.as_ref()).unwrap_or_default();
  let inner = state.inner.unwrap_or_default() + 1;
  let cleared = cleared(state);
  if inner < saga.entries[entry].count {
    return place(saga, cleared, entry, inner);
  }
  let passed = cleared.passed.iter().cloned().chain(std::iter::once(passed_entry(saga, entry))).collect();
  open_next(saga, State { passed, ..cleared })
}

// The state's own active entry as an Active, none once no entry is active.
pub(crate) fn primary(state: &State) -> Option<Active> {
  Some(Active {
    entry: state.entry.clone()?,
    inner: state.inner.unwrap_or_default(),
    worked: state.worked.clone().unwrap_or_default(),
    failures: state.failures,
    rejected: state.rejected,
    fixing: state.fixing,
    checkpoint: state.checkpoint.clone(),
    findings: state.findings.clone(),
    running: state.running.clone(),
  })
}

// The state with `active` as its own active entry, the one every command's logic works on.
pub(crate) fn with_primary(saga: &Saga, state: State, active: Option<Active>) -> State {
  let at = active.as_ref().and_then(|found| index_of(saga, &found.entry, found.inner)).unwrap_or(state.at);
  State { at, ..set_primary(state, active) }
}

// The state with `active` as its own active entry, its place among the chapters left for the caller to work out.
pub(crate) fn set_primary(state: State, active: Option<Active>) -> State {
  let Some(active) = active else {
    return State {
      entry: None,
      inner: None,
      worked: None,
      failures: 0,
      rejected: 0,
      fixing: None,
      findings: Vec::new(),
      running: None,
      complete: true,
      ..state
    };
  };
  State {
    complete: false,
    entry: Some(active.entry),
    inner: Some(active.inner),
    worked: Some(active.worked),
    failures: active.failures,
    rejected: active.rejected,
    fixing: active.fixing,
    checkpoint: active.checkpoint,
    findings: active.findings,
    running: active.running,
    ..state
  }
}

// The state with each active entry as listed, its own staying its own while listed, so no command's focus moves.
pub(crate) fn with_actives(state: State, list: Vec<Active>) -> State {
  let mut others = Vec::new();
  let mut own = None;
  for active in list {
    if own.is_none() && state.entry.as_ref() == Some(&active.entry) {
      own = Some(active);
    } else {
      others.push(active);
    }
  }
  if own.is_none() && !others.is_empty() {
    own = Some(others.remove(0));
  }
  set_primary(State { others, ..state }, own)
}

// Every active entry, the state's own first, then the others as stored.
pub(crate) fn actives(state: &State) -> Vec<Active> {
  primary(state).into_iter().chain(state.others.iter().cloned()).collect()
}

// The state turned to work on the active entry `id`, every other active entry kept as it was.
pub(crate) fn focus(saga: &Saga, state: State, id: &str) -> State {
  if state.entry.as_deref() == Some(id) {
    return state;
  }
  let Some(place) = state.others.iter().position(|other| other.entry == id) else { return state };
  let mut others = state.others.clone();
  let chosen = others.remove(place);
  others.extend(primary(&state));
  with_primary(saga, State { others, ..state }, Some(chosen))
}

pub(crate) fn is_worked_past(state: &State, id: &str) -> bool {
  state.passed.iter().any(|passed| passed.id == id)
}

pub(crate) fn is_paused(state: &State, id: &str) -> bool {
  state.paused.iter().any(|paused| paused.entry == id)
}

// Sets an active entry's next step aside behind its held user step, so the chapter waits on the user's sign-off.
pub(crate) fn pause(saga: &Saga, state: State, active: Active) -> State {
  let rest: Vec<Active> = actives(&state).into_iter().filter(|other| other.entry != active.entry).collect();
  let mut paused = state.paused.clone();
  paused.push(active);
  let kept = with_actives(State { paused, ..state }, rest);
  // Another entry still active becomes the one worked on, since `open_next` takes its primary as finished and drops it.
  let Some(worked) = primary(&kept) else { return open_next(saga, kept) };
  with_primary(saga, cleared(kept), Some(worked))
}

// Opens the step set aside behind the held step `id` passed at `inner`, if one waits on it, as the step worked on when
// no other is.
pub(crate) fn resume(saga: &Saga, state: State, id: &str, inner: usize) -> State {
  let Some(place) = state.paused.iter().position(|paused| paused.entry == id && paused.inner == inner + 1) else {
    return state;
  };
  let mut list = actives(&state);
  // With another entry active, the resumed step waits behind it, ready, until that entry is worked past.
  if !list.is_empty() {
    return state;
  }
  let mut paused = state.paused.clone();
  let opened = paused.remove(place);
  list.push(opened);
  let resumed = with_actives(State { paused, ..state }, list);
  if resumed.entry.is_none() {
    return focus(saga, resumed, id);
  }
  let worked = primary(&resumed);
  with_primary(saga, resumed, worked)
}

pub(crate) fn is_dropped(state: &State, id: &str) -> bool {
  state.dropped.iter().any(|dropped| dropped.id == id)
}

// The need an entry's implicit need on `need` stands for: the nearest entry before it the user did not drop.
fn kept_need(saga: &Saga, state: &State, need: &str) -> Option<String> {
  let place = saga.entries.iter().position(|found| found.id == need)?;
  saga.entries[..=place].iter().rev().map(|found| found.id.clone()).find(|id| !is_dropped(state, id))
}

pub(crate) fn is_active(state: &State, id: &str) -> bool {
  actives(state).iter().any(|active| active.entry == id)
}

// Why an entry's need is not met, naming the first such need, or none once every need is: a written need once its
// entry is worked past holding nothing for the user, the entry before it once that entry is worked past.
pub(crate) fn unmet(saga: &Saga, state: &State, entry: usize) -> Option<String> {
  let found = &saga.entries[entry];
  for written in &found.needs {
    if found.written && is_dropped(state, written) {
      return Some(format!("entry {} needs {}, which was dropped", found.id, written));
    }
    let Some(need) = (if found.written { Some(written.clone()) } else { kept_need(saga, state, written) }) else {
      continue;
    };
    let parked = !found.written && state.parked.contains(&need);
    let why = if !is_worked_past(state, &need) && !parked {
      "is not done yet"
    } else if found.written && state.held.iter().any(|held| held.id == need) {
      "holds a step waiting on the user"
    } else if state.held.iter().any(|held| held.id == need && saga.chapter[held_index(saga, held)].by_user) && same_chapter(saga, entry, &need) {
      "holds a sign-off of the same chapter"
    } else {
      continue;
    };
    return Some(format!("entry {} needs {}, which {}", found.id, need, why));
  }
  None
}

// Whether entry `entry` and the entry `id` sit under the same chapter label, the first entry carrying it.
fn same_chapter(saga: &Saga, entry: usize, id: &str) -> bool {
  let label = |place: usize| saga.entries[..=place].iter().rposition(|found| found.group.is_some());
  let Some(other) = saga.entries.iter().position(|found| found.id == id) else { return false };
  label(entry).is_some() && label(entry) == label(other)
}

// Each entry's held chapters it waits on, by a written need or through a need itself waiting, in chapter order.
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

// The earliest entry neither worked past nor active whose needs are all met.
pub(crate) fn next_met(saga: &Saga, state: &State) -> Option<usize> {
  (0..saga.entries.len()).find(|&entry| {
    let id = &saga.entries[entry].id;
    !is_worked_past(state, id) && !is_active(state, id) && !is_dropped(state, id) && !is_paused(state, id) && unmet(saga, state, entry).is_none()
  })
}

// Once the state's own active entry is worked past, turns to the earliest other active entry, or with none left makes
// the earliest met entry active, or else leaves none active.
pub(crate) fn open_next(saga: &Saga, state: State) -> State {
  let mut others = in_file_order(saga, state.others.clone());
  if !others.is_empty() {
    let promoted = others.remove(0);
    return with_primary(saga, State { others, ..state }, Some(promoted));
  }
  let cleared = State { running: None, ..cleared(state) };
  open_earliest(saga, &cleared).unwrap_or_else(|| finish(cleared))
}

// Makes active the earliest entry in file order that may go on: a paused entry no hold stops any longer, whose hold
// passed or that reopened for appended steps while another entry was active, or an untouched entry whose needs are met.
fn open_earliest(saga: &Saga, state: &State) -> Option<State> {
  if !state.held.is_empty() {
    return None;
  }
  let place_of = |id: &str| saga.entries.iter().position(|entry| entry.id == id).unwrap_or(usize::MAX);
  let stopped = |active: &Active| active.inner > 0 && state.held.iter().any(|held| held.id == active.entry && held.inner + 1 == active.inner);
  let ready = in_file_order(saga, state.paused.iter().filter(|active| !stopped(active)).cloned().collect()).into_iter().next();
  let met = next_met(saga, state);
  match (ready, met) {
    (Some(ready), met) if met.is_none_or(|entry| place_of(&ready.entry) < entry) => {
      let paused = state.paused.iter().filter(|active| active.entry != ready.entry).cloned().collect();
      Some(with_primary(saga, State { paused, others: Vec::new(), ..state.clone() }, Some(ready)))
    }
    (_, Some(entry)) => Some(place(saga, state.clone(), entry, 0)),
    (_, None) => None,
  }
}

// Makes the earliest met entry active once nothing is, as when the last hold a blocked entry waited on passes.
pub(crate) fn wake(saga: &Saga, state: State) -> State {
  if !actives(&state).is_empty() {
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
    checkpoint: None,
    findings: Vec::new(),
    running: None,
  }
}

pub(crate) fn in_file_order(saga: &Saga, mut list: Vec<Active>) -> Vec<Active> {
  list.sort_by_key(|active| index_of(saga, &active.entry, active.inner).unwrap_or_default());
  list
}

// Whether an entry neither worked past nor active waits on a hold.
pub(crate) fn is_blocked(state: &State, entry: &Entry, waits: &[usize]) -> bool {
  !waits.is_empty() && !is_worked_past(state, &entry.id) && !is_active(state, &entry.id)
}

// ` (needs <m>, <k>)` naming the held chapters an entry waits on.
pub(crate) fn needs_suffix(waits: &[usize]) -> String {
  let listed: Vec<String> = waits.iter().map(|index| (index + 1).to_string()).collect();
  format!(" (needs {})", listed.join(", "))
}

// Moves every held chapter of the entry the passed entry resolves into the superseded chapters.
// Only a pass supersedes, so it runs after the chapter at `index` passes, and only for its entry's last chapter.
pub(crate) fn supersede(saga: &Saga, index: usize, state: State) -> State {
  let Some(entry) = saga.entries.iter().position(|found| found.first + found.count == index + 1) else { return state };
  let Some(target) = saga.entries[entry].resolves.clone() else { return state };
  let by = saga.entries[entry].id.clone();
  let (resolved, held): (Vec<Held>, Vec<Held>) = state.held.iter().cloned().partition(|held| held.id == target);
  let replaced = resolved.into_iter().map(|held| Superseded {
    id: held.id,
    inner: held.inner,
    by: by.clone(),
  });
  // Steps waiting behind the target's held sign-off are resolved with it, so the target counts as worked past.
  let (waited, paused): (Vec<Active>, Vec<Active>) = state.paused.iter().cloned().partition(|paused| paused.entry == target);
  let mut superseded: Vec<Superseded> = state.superseded.iter().cloned().chain(replaced).collect();
  let mut passed = state.passed.clone();
  if let (Some(first), Some(place)) = (waited.first(), saga.entries.iter().position(|found| found.id == target)) {
    superseded.extend((first.inner..saga.entries[place].count).map(|inner| Superseded { id: target.clone(), inner, by: by.clone() }));
    if !is_worked_past(&state, &target) {
      passed.push(passed_entry(saga, place));
    }
  }
  State { held, superseded, paused, passed, ..state }
}

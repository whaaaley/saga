use crate::*;

// The answer an opener presents with a gate's key.
pub(crate) enum Answer {
  Approve,
  Reject(String),
  Escalate(String),
  SendBack,
}

// What presenting a key did: applied an outcome, replayed one a receipt kept, or consumed a held check's user key and
// started its retry, whose own key the caller presents once the check returns.
pub(crate) enum Unlocked {
  Applied { name: String, receipt: Receipt },
  Replayed { name: String, receipt: Receipt },
  Retry { name: String, id: String, launched: Launched, check: Check },
}

// The chapter or fix step an attempt decides, and the work fingerprint it was issued for.
pub(crate) struct Target {
  pub(crate) entry: String,
  pub(crate) inner: usize,
  pub(crate) fixing: Option<usize>,
  pub(crate) work: String,
  pub(crate) whole: String,
}

// Starts the check's runner blocked, then writes the attempt that owns it in one state write, returning the
// attempt's key, which only the caller holds.
pub(crate) fn issue(name: &str, state: State, gate: Gate, target: Target, check: &Check, consumed: Option<String>) -> Result<(String, Launched, State), String> {
  let state = with_checkpoint(name, state)?;
  let checkpoint = state.checkpoint.clone().unwrap_or_default();
  let id = fresh_id()?;
  let launched = launch(check, &checkpoint)?;
  let runner = match &launched {
    Launched::Command { child } => identity(child.id()),
    Launched::File => None,
  };
  if let Some(runner) = &runner {
    record_runner(name, runner)?;
  }
  let number = state.attempts + 1;
  let attempt = Attempt {
    number,
    gate,
    hash: hash_key(&id),
    entry: target.entry,
    inner: target.inner,
    fixing: target.fixing,
    work: target.work,
    whole: target.whole,
    // The fingerprint the user approved, never a fresh read, so a config changed after the caller's check cancels the
    // attempt at its outcome rather than being recorded as approved.
    config: state.config.clone(),
    started: now_millis(),
    supervisor: own_identity()?,
    runner,
    consumed,
  };
  let issued = match gate {
    Gate::Retry => {
      let mut detached = state.detached.clone();
      detached.push(attempt);
      State { attempts: number, detached, ..state }
    }
    Gate::Check | Gate::Review => State {
      attempts: number,
      running: Some(attempt),
      ..state
    },
  };
  let written = write_state(name, &issued)?;
  Ok((id, launched, written))
}

// Applies an answer to the running attempt, or cancels it when the work it was issued for changed meanwhile.
pub(crate) fn settle_attempt(name: &str, stored: State, attempt: Attempt, answer: Answer) -> Result<Receipt, String> {
  let mut hashes = vec![attempt.hash.clone()];
  hashes.extend(attempt.consumed.clone());
  let cleared = without_attempt(stored.clone(), &attempt.hash);
  let read = read_saga(&stored.saga);
  let standing = read.as_ref().ok().and_then(|saga| {
    let entry = saga.entries.iter().position(|found| found.id == attempt.entry)?;
    (attempt.inner < saga.entries[entry].count).then_some(entry)
  });
  if attempt.config != config_fingerprint() {
    let reason = format!("tools.config.json changed while the {} ran", gate_word(attempt.gate));
    return cancel_because(name, cleared, &attempt, hashes, reason);
  }
  let unchanged = matches!((&read, standing), (Ok(saga), Some(entry)) if fingerprint(saga, entry, attempt.inner + 1) == attempt.work);
  let (Ok(saga), true) = (read, unchanged) else {
    return cancel(name, cleared, &attempt, hashes);
  };
  // A file failing the needs refusal decides nothing, as an edit to the attempt's own work does not.
  let deciding = Some(attempt.entry.as_str());
  let Ok(settled) = settle_for(&saga, cleared.clone(), deciding) else {
    return cancel(name, cleared, &attempt, hashes);
  };
  // Appended chapters can displace the entry an attempt decides, which then decides nothing.
  // A retry stands while its hold does, and a check or review while its entry is active; displacement ends either.
  let standing_active = match attempt.gate {
    Gate::Retry => settled.held.iter().any(|held| held.id == attempt.entry && held.inner == attempt.inner),
    Gate::Check | Gate::Review => is_active(&settled, &attempt.entry),
  };
  if !standing_active {
    return cancel(name, cleared, &attempt, hashes);
  }
  let state = if attempt.gate == Gate::Retry { settled } else { focus(&saga, settled, &attempt.entry) };
  let moved = state.inner != Some(attempt.inner) || state.fixing != attempt.fixing;
  if attempt.gate != Gate::Retry && moved {
    return cancel(name, cleared, &attempt, hashes);
  }
  let number = attempt.number;
  let (state, outcome, events, code, waiter, keyless) = match attempt.gate {
    Gate::Check => check_outcome(name, &saga, state, answer, round_cap()?)?,
    Gate::Review => review_outcome(name, &saga, state, answer, round_cap()?)?,
    Gate::Retry => retry_outcome(name, &saga, state, &attempt, answer)?,
  };
  let (state, held_steps, published) = hold_user_gates(name, &saga, state);
  let outcome = with_held_lines(outcome, &held_steps);
  let events = [events, held_events(&held_steps)].concat();
  let keyless = keyless || !published;
  let receipt = Receipt {
    number,
    hashes,
    outcome,
    code,
    waiter,
    keyless,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  write_state(name, &State { receipts, ..state })?;
  record(name, &events);
  Ok(receipt)
}

// An attempt whose work changed while it ran counts nothing; a review's chapter starts over on its new wording, and a
// held check's retry keeps its hold under a fresh key.
pub(crate) fn cancel(name: &str, cleared: State, attempt: &Attempt, hashes: Vec<String>) -> Result<Receipt, String> {
  let reason = format!("{} changed during the {}", cleared.saga, gate_word(attempt.gate));
  cancel_because(name, cleared, attempt, hashes, reason)
}

pub(crate) fn cancel_because(name: &str, cleared: State, attempt: &Attempt, hashes: Vec<String>, reason: String) -> Result<Receipt, String> {
  let mut state = cleared;
  let mut keyless = false;
  if attempt.gate == Gate::Retry {
    let saga = read_saga(&state.saga).ok();
    if let Some(held) = state.held.iter_mut().find(|held| held.id == attempt.entry && held.inner == attempt.inner) {
      held.reason = reason.clone();
      keyless = !saga.as_ref().is_some_and(|saga| publish_key(name, saga, held));
    }
  } else if let Ok(saga) = read_saga(&state.saga)
    && let Some(entry) = saga.entries.iter().position(|found| found.id == attempt.entry)
    && attempt.inner < saga.entries[entry].count
    && is_active(&state, &attempt.entry)
  {
    let mut list = actives(&state);
    for active in list.iter_mut().filter(|active| active.entry == attempt.entry) {
      active.worked = fingerprint(&saga, entry, attempt.inner + 1);
    }
    state = with_actives(state, list);
  }
  let receipt = Receipt {
    number: attempt.number,
    hashes,
    outcome: format!("cancelled: {}", reason),
    code: 2,
    waiter: 1,
    keyless,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  write_state(name, &State { receipts, ..state })?;
  Ok(receipt)
}

// The state an outcome leaves, its printed outcome, its history events, the unlock's and the waiter's exit codes, and
// whether a hold it made has no published key.
pub(crate) type Applied = (State, String, Vec<String>, i32, i32, bool);

// A held check's retry: a pass passes the held chapter, and anything else keeps the hold under a fresh key, counting nothing.
pub(crate) fn retry_outcome(name: &str, saga: &Saga, state: State, attempt: &Attempt, answer: Answer) -> Result<Applied, String> {
  let Some(place) = state.held.iter().position(|held| held.id == attempt.entry && held.inner == attempt.inner) else {
    return Err(String::from("the held step this retry checks is no longer held"));
  };
  match answer {
    Answer::Approve => Ok(pass_held(saga, state, place)),
    Answer::Reject(why) | Answer::Escalate(why) => {
      let mut kept = state;
      kept.held[place].reason = why.clone();
      let published = publish_key(name, saga, &mut kept.held[place]);
      Ok((kept, format!("not yet: {}", why), Vec::new(), 1, 1, !published))
    }
    Answer::SendBack => Err(String::from("a check gate takes approve or reject")),
  }
}

// Passes the active chapter, unlocking the next one and superseding what its entry resolves.
pub(crate) fn pass_active(saga: &Saga, state: State) -> Applied {
  let number = state.at + 1;
  let worked = record_rounds(keep_findings(state));
  let index = worked.at;
  let passed = wake(saga, supersede(saga, index, step(saga, worked)));
  let events = passed_events(number, &saga.chapter[index].goal, &passed);
  (passed, format!("passed step {}", number), events, 0, 0, false)
}

pub(crate) fn pass_held(saga: &Saga, state: State, place: usize) -> Applied {
  let index = held_index(saga, &state.held[place]);
  let record = state.held[place].clone();
  let held = without(&state.held, place);
  let passed = wake(saga, resume(saga, supersede(saga, index, State { held, ..state }), &record.id, record.inner));
  let events = passed_events(index + 1, &saga.chapter[index].goal, &passed);
  (passed, format!("passed step {}", index + 1), events, 0, 0, false)
}

// A user key presented for a held chapter: approve passes it, or for a held check starts a fresh check attempt in the
// same write that consumes the key, and reject keeps the hold with the user's reason under a fresh key.
pub(crate) fn open_hold(name: &str, stored: State, hash: String, answer: Answer) -> Result<Unlocked, String> {
  let saga = read_saga(&stored.saga)?;
  let state = settle(&saga, stored)?;
  // Settling can displace an earlier hold, so the hold is found again by its key rather than by its old place.
  let Some(place) = state.held.iter().position(|held| held.key == hash) else {
    return Err(String::from("no gate waits on that key"));
  };
  let held = state.held[place].clone();
  let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else {
    return Err(format!("{} no longer holds the held entry {}; restore it", state.saga, held.id));
  };
  // An edit to any step this pin spans already exits 2 at every command as a passed step's change, so this check
  // catches only a key pressed from before the user accepted such a change, which re-keyed every held step.
  if fingerprint(&saga, entry, held.inner + 1) != held.work {
    return Err(format!("step {} changed since its key was issued; run saga accept", held_index(&saga, &held) + 1));
  }
  let index = held_index(&saga, &held);
  let number = state.attempts + 1;
  let (state, outcome, events, code, keyless) = match answer {
    Answer::Escalate(_) => return Err(String::from("a held step takes approve or reject")),
    Answer::SendBack if saga.chapter[index].by_user => return Err(String::from("a held user step takes approve or reject")),
    // Sending a held check back reopens it to the agent with a fresh count, its key retired with the hold.
    Answer::SendBack => {
      retire_slot(name, &held_slot(&held));
      let rest = without(&state.held, place);
      let mut list = actives(&state);
      list.push(fresh_active(&saga, entry, held.inner));
      // A hold counts its entry worked past so later work goes on, so reopening it takes that record back.
      let passed = state.passed.iter().filter(|record| record.id != held.id).cloned().collect();
      let reset = State {
        held: rest,
        passed,
        complete: false,
        ..state
      };
      let opened = with_actives(reset, list);
      let reopened = if opened.entry.is_none() { focus(&saga, opened, &held.id) } else { opened };
      let event = format!("Step {} sent back to the agent", index + 1);
      (reopened, format!("sent back step {}", index + 1), vec![event], 0, false)
    }
    Answer::Approve if !matches!(saga.chapter[index].check, Check::Verdict {}) => {
      let target = Target {
        entry: held.id.clone(),
        inner: held.inner,
        fixing: None,
        work: held.work.clone(),
        whole: entry_whole(&saga, &held.id),
      };
      let mut consumed = state;
      consumed.held[place].key = String::new();
      let check = saga.chapter[index].check.clone();
      let (id, launched, _) = issue(name, consumed, Gate::Retry, target, &check, Some(hash))?;
      return Ok(Unlocked::Retry {
        name: String::from(name),
        id,
        launched,
        check,
      });
    }
    Answer::Approve => {
      let (passed, outcome, events, code, _, keyless) = pass_held(&saga, state, place);
      (passed, outcome, events, code, keyless)
    }
    Answer::Reject(reason) => {
      let mut kept = state;
      kept.held[place].reason = reason.clone();
      let published = publish_key(name, &saga, &mut kept.held[place]);
      let event = format!("Sign-off rejected on step {}: {}", index + 1, reason);
      (kept, format!("rejected step {}: {}", index + 1, reason), vec![event], if published { 0 } else { 2 }, !published)
    }
  };
  let (state, held_steps, published) = hold_user_gates(name, &saga, state);
  let outcome = with_held_lines(outcome, &held_steps);
  let events = [events, held_events(&held_steps)].concat();
  let keyless = keyless || !published;
  let receipt = Receipt {
    number,
    hashes: vec![hash],
    outcome,
    code,
    waiter: code,
    keyless,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  write_state(name, &State { attempts: number, receipts, ..state })?;
  record(name, &events);
  Ok(Unlocked::Applied { name: String::from(name), receipt })
}

// Removes a receipt its waiter read, matching its attempt number and every key it consumed.
pub(crate) fn acknowledge(name: &str, receipt: &Receipt) -> Result<(), String> {
  let state = read_state(name)?;
  let receipts: Vec<Receipt> = state.receipts.iter().filter(|kept| kept.number != receipt.number || kept.hashes != receipt.hashes).cloned().collect();
  if receipts.len() == state.receipts.len() {
    return Err(String::from("the result was lost to a restart"));
  }
  write_state(name, &State { receipts, ..state })?;
  Ok(())
}

pub(crate) fn gate_word(gate: Gate) -> &'static str {
  match gate {
    Gate::Check | Gate::Retry => "check",
    Gate::Review => "review",
  }
}

// Refuses work on a run the user has not begun, since no step of it is active yet.
pub(crate) fn refuse_waiting(name: &str, state: &State) -> Result<(), String> {
  if state.waiting {
    return Err(format!("{} waits for the user to begin it", name));
  }
  Ok(())
}

// Refuses a write to the active chapter a state works on while its check or review runs, naming it.
pub(crate) fn refuse_running(state: &State) -> Result<(), String> {
  match &state.running {
    Some(attempt) => Err(running_message(state, attempt, "")),
    None => Ok(()),
  }
}

// Refuses a write to the whole saga while any check or review of it runs, naming the saga.
pub(crate) fn refuse_any(state: &State) -> Result<(), String> {
  match all_attempts(state).first() {
    Some(attempt) => Err(running_message(state, attempt, &format!(" of {}", state.saga))),
    None => Ok(()),
  }
}

pub(crate) fn running_message(state: &State, attempt: &Attempt, of: &str) -> String {
  let index = read_saga(&state.saga).ok().and_then(|saga| index_of(&saga, &attempt.entry, attempt.inner)).unwrap_or(attempt.inner);
  format!("a {} of step {}{} is running; wait for it to finish", gate_word(attempt.gate), index + 1, of)
}

// A `--chapter` naming any chapter where no chapter is active names one that is not.
pub(crate) fn refuse_selector(selector: Option<&str>) -> Result<(), String> {
  match selector {
    Some(number) => Err(format!("step {} is not active", number)),
    None => Ok(()),
  }
}

// The state turned to the active chapter `--chapter` names, or without it to the earliest one with nothing running.
pub(crate) fn select(saga: &Saga, state: State, selector: Option<&str>) -> Result<State, String> {
  let list = in_file_order(saga, actives(&state));
  let place = |active: &Active| index_of(saga, &active.entry, active.inner).unwrap_or_default();
  if let Some(number) = selector {
    let wanted: usize = number.parse().map_err(|_| format!("{} is not a step number", number))?;
    let Some(found) = list.iter().find(|active| place(active) + 1 == wanted) else {
      return Err(format!("step {} is not active", wanted));
    };
    return Ok(focus(saga, state.clone(), &found.entry));
  }
  if list.len() < 2 {
    return Ok(state);
  }
  if let Some(idle) = list.iter().find(|active| active.running.is_none()) {
    return Ok(focus(saga, state.clone(), &idle.entry));
  }
  let numbers: Vec<String> = list.iter().map(|active| (place(active) + 1).to_string()).collect();
  Err(format!("every active step's check or review runs: steps {}", numbers.join(", ")))
}

// Rejects an attempt whose supervising saga is gone, stopping its runner first, so a crashed check or review never
// leaves the saga locked; a live one is left alone.
pub(crate) fn recover(name: &str, stored: State) -> Result<State, String> {
  let mut state = stored;
  for attempt in all_attempts(&state) {
    if alive(&attempt.supervisor) {
      continue;
    }
    if let Some(runner) = &attempt.runner
      && alive(runner)
    {
      stop_group(runner.pid);
    }
    let reason = format!("{} interrupted", gate_word(attempt.gate));
    settle_attempt(name, state, attempt, Answer::Reject(reason))?;
    state = read_state(name)?;
  }
  Ok(state)
}

// The upkeep every command taking the lock runs first, for every started saga.
pub(crate) fn maintain() {
  finish_drops();
  let Ok(names) = started() else { return };
  for name in names {
    if let Err(problem) = refresh_accept_request(&name) {
      warn(problem);
    }
    let Ok(stored) = read_state(&name) else { continue };
    match recover(&name, stored) {
      Ok(recovered) => {
        if recovered.waiting
          && let Ok(saga) = read_saga(&recovered.saga)
          && let Err(problem) = refresh_begin_key(&name, &saga, &recovered)
        {
          warn(problem);
        }
        if let Err(problem) = repair_keys(&name, recovered) {
          warn(problem);
        }
      }
      Err(problem) => warn(problem),
    }
  }
}

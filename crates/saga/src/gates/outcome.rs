use crate::format::include;
use crate::format::saga::{Check, Saga};
use crate::gates::check::Launched;
use crate::gates::{check, drop, keys, process, review};
use crate::output::warn;
use crate::progression::{passing, progress};
use crate::state::types::{Attempt, Gate, Receipt, State};
use crate::state::{history, runners, store};
use crate::trust::stale::{self, Failure, Stale};
use crate::trust::{pin, request};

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
  // A listed reviewer's answer, recorded on its ballot for the combined outcome to settle.
  Recorded,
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
pub(crate) fn issue(name: &str, state: State, gate: Gate, target: Target, check: &Check, consumed: Option<String>, quiet: bool) -> anyhow::Result<(String, Launched, State)> {
  let state = store::with_checkpoint(name, state)?;
  let checkpoint = state.checkpoint.clone().unwrap_or_default();
  let id = keys::fresh_id()?;
  let launched = check::launch(check, &checkpoint, quiet)?;
  let runner = match &launched {
    Launched::Command { child } => process::identity(child.id()),
    Launched::Path { .. } => None,
  };
  if let Some(runner) = &runner {
    runners::record_runner(name, runner)?;
  }
  let number = state.attempts + 1;
  let attempt = Attempt {
    number,
    gate,
    hash: keys::hash_key(&id),
    entry: target.entry,
    inner: target.inner,
    fixing: target.fixing,
    work: target.work,
    whole: target.whole,
    // The fingerprint the user approved, never a fresh read, so a config changed after the caller's check cancels the
    // attempt at its outcome rather than being recorded as approved.
    config: state.config.clone(),
    started: process::now_millis(),
    supervisor: process::own_identity()?,
    runner,
    token: None,
    consumed,
    ballots: Vec::new(),
    auto: false,
  };
  let issued = match gate {
    Gate::Retry => {
      let mut detached = state.detached.clone();
      detached.push(attempt);
      State { attempts: number, detached, ..state }
    }
    Gate::Check | Gate::Build | Gate::Review => {
      let mut next = State { attempts: number, ..state };
      next.active.iter_mut().for_each(|active| active.running = Some(attempt.clone()));
      next
    }
  };
  let written = store::write_state(name, &issued)?;
  Ok((id, launched, written))
}

// Applies an answer to the running attempt, or cancels it when the work it was issued for changed meanwhile.
pub(crate) fn settle_attempt(name: &str, stored: State, attempt: Attempt, answer: Answer) -> anyhow::Result<Receipt> {
  let mut hashes = vec![attempt.hash.clone()];
  hashes.extend(attempt.consumed.clone());
  let cleared = progress::without_attempt(stored.clone(), &attempt.hash);
  let read = include::read_saga(&stored.saga);
  let standing = read.as_ref().ok().and_then(|saga| {
    let entry = saga.entries.iter().position(|found| found.id == attempt.entry)?;
    (attempt.inner < saga.entries[entry].count).then_some(entry)
  });
  if attempt.config != review::config_fingerprint() {
    let reason = format!("tools.config.json changed while the {} ran", gate_word(attempt.gate));
    return cancel_because(name, cleared, &attempt, hashes, reason);
  }
  let unchanged = matches!((&read, standing), (Ok(saga), Some(entry)) if pin::fingerprint(saga, entry, attempt.inner + 1) == attempt.work);
  let (Ok(saga), true) = (read, unchanged) else {
    return cancel(name, cleared, &attempt, hashes);
  };
  // A file failing the needs refusal decides nothing, as an edit to the attempt's own work does not.
  let deciding = Some(attempt.entry.as_str());
  let Ok(settled) = progress::settle_for(&saga, cleared.clone(), deciding) else {
    return cancel(name, cleared, &attempt, hashes);
  };
  // Appended chapters can displace the entry an attempt decides, which then decides nothing.
  // A retry stands while its hold does, and a check or review while its entry is active; displacement ends either.
  let standing_active = match attempt.gate {
    Gate::Retry => settled.held.iter().any(|held| held.id == attempt.entry && held.inner == attempt.inner),
    Gate::Check | Gate::Build | Gate::Review => progress::is_active(&settled, &attempt.entry),
  };
  if !standing_active {
    return cancel(name, cleared, &attempt, hashes);
  }
  let state = settled;
  let moved = state.inner() != Some(attempt.inner) || state.fixing() != attempt.fixing;
  if attempt.gate != Gate::Retry && moved {
    return cancel(name, cleared, &attempt, hashes);
  }
  let number = attempt.number;
  let answered = match (attempt.gate, &answer) {
    (Gate::Review, Answer::Approve) => "approved",
    (Gate::Review, Answer::Reject(_)) => "rejected",
    (Gate::Review, Answer::Escalate(_)) => "escalated",
    _ => "",
  };
  let (state, outcome, events, code, waiter, keyless) = match attempt.gate {
    Gate::Check | Gate::Build => check::check_outcome(name, &saga, state, answer, review::round_cap()?)?,
    Gate::Review => review::review_outcome(name, &saga, state, answer, review::round_cap()?)?,
    Gate::Retry => retry_outcome(name, &saga, state, &attempt, answer)?,
  };
  let (state, held_steps, published) = keys::hold_user_gates(name, &saga, state);
  let outcome = keys::with_held_lines(outcome, &held_steps);
  let events = [events, keys::held_events(&held_steps)].concat();
  let keyless = keyless || !published;
  let receipt = Receipt {
    number,
    hashes,
    outcome,
    answer: String::from(answered),
    code,
    waiter,
    keyless,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  history::record(&events);
  store::write_state(name, &State { receipts, ..state })?;
  Ok(receipt)
}

// An attempt whose work changed while it ran counts nothing; a review's chapter starts over on its new wording, and a
// held check's retry keeps its hold under a fresh key.
pub(crate) fn cancel(name: &str, cleared: State, attempt: &Attempt, hashes: Vec<String>) -> anyhow::Result<Receipt> {
  let reason = format!("{} changed during the {}", cleared.saga, gate_word(attempt.gate));
  cancel_because(name, cleared, attempt, hashes, reason)
}

pub(crate) fn cancel_because(name: &str, cleared: State, attempt: &Attempt, hashes: Vec<String>, reason: String) -> anyhow::Result<Receipt> {
  let mut state = cleared;
  let mut keyless = false;
  if attempt.gate == Gate::Retry {
    let saga = include::read_saga(&state.saga).ok();
    if let Some(held) = state.held.iter_mut().find(|held| held.id == attempt.entry && held.inner == attempt.inner) {
      held.reason = reason.clone();
      keyless = !saga.as_ref().is_some_and(|saga| keys::publish_key(name, saga, held));
    }
  } else if let Ok(saga) = include::read_saga(&state.saga)
    && let Some(entry) = saga.entries.iter().position(|found| found.id == attempt.entry)
    && attempt.inner < saga.entries[entry].count
    && progress::is_active(&state, &attempt.entry)
  {
    let mut list = state.active.iter().cloned().collect::<Vec<_>>();
    for active in list.iter_mut().filter(|active| active.entry == attempt.entry) {
      active.worked = pin::fingerprint(&saga, entry, attempt.inner + 1);
    }
    state = progress::with_active(state, list);
  }
  let receipt = Receipt {
    number: attempt.number,
    hashes,
    outcome: format!("cancelled: {}", reason),
    answer: String::from("cancelled"),
    code: 2,
    waiter: 1,
    keyless,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  store::write_state(name, &State { receipts, ..state })?;
  Ok(receipt)
}

// The state an outcome leaves, its printed outcome, its history events, the unlock's and the waiter's exit codes, and
// whether a hold it made has no published key.
pub(crate) type Applied = (State, String, Vec<String>, i32, i32, bool);

// A held check's retry: a pass passes the held chapter, and anything else keeps the hold under a fresh key, counting nothing.
pub(crate) fn retry_outcome(name: &str, saga: &Saga, state: State, attempt: &Attempt, answer: Answer) -> anyhow::Result<Applied> {
  let Some(place) = state.held.iter().position(|held| held.id == attempt.entry && held.inner == attempt.inner) else {
    return Err(anyhow::Error::msg("the held step this retry checks is no longer held"));
  };
  match answer {
    Answer::Approve => Ok(passing::pass_held(saga, state, place)),
    Answer::Reject(why) | Answer::Escalate(why) => {
      let mut kept = state;
      kept.held[place].reason = why.clone();
      let published = keys::publish_key(name, saga, &mut kept.held[place]);
      Ok((kept, format!("not yet: {}", why), Vec::new(), 1, 1, !published))
    }
    Answer::SendBack => Err(anyhow::Error::msg("a check gate takes approve or reject")),
  }
}

// A user key presented for a held chapter: approve passes it, or for a held check starts a fresh check attempt in the
// same write that consumes the key, and reject keeps the hold with the user's reason under a fresh key.
pub(crate) fn open_hold(name: &str, stored: State, hash: String, answer: Answer) -> Result<Unlocked, Failure> {
  let saga = include::read_saga(&stored.saga)?;
  let state = progress::settle(&saga, stored)?;
  // Settling can displace an earlier hold, so the hold is found again by its key rather than by its old place.
  let Some(place) = state.held.iter().position(|held| held.key == hash) else {
    return Err(stale::stale(Stale::Replaced, String::from("no gate waits on that key")));
  };
  let held = state.held[place].clone();
  let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else {
    return Err(Failure::from(format!("{} no longer holds the held entry {}; restore it", state.saga, held.id)));
  };
  // An edit to any step this pin spans already exits 2 at every command as a passed step's change, so this check
  // catches only a key pressed from before the user accepted such a change, which re-keyed every held step.
  if pin::fingerprint(&saga, entry, held.inner + 1) != held.work {
    return Err(stale::stale(Stale::Replaced, format!("step {} changed since its key was issued; run saga accept", progress::held_index(&saga, &held) + 1)));
  }
  let index = progress::held_index(&saga, &held);
  let number = state.attempts + 1;
  // A held command check's request can offer Reject, which sends it back as Send back does, so no rejected check holds
  // again and refiles its request.
  let command_check = !saga.chapter[index].by_user && !matches!(saga.chapter[index].check, Check::Verdict {});
  let answer = match answer {
    Answer::Reject(_) if command_check => Answer::SendBack,
    other => other,
  };
  let (state, outcome, events, code, keyless) = match answer {
    Answer::Escalate(_) => return Err(Failure::from("a held step takes approve or reject")),
    Answer::SendBack if saga.chapter[index].by_user => return Err(Failure::from("a held user step takes approve or reject")),
    // Sending a held check back reopens it to the agent with a fresh count, its key retired with the hold.
    Answer::SendBack => {
      request::retire_slot(name, &keys::held_slot(&held));
      let rest = progress::without(&state.held, place);
      // A hold counts its entry worked past so later work goes on, so reopening it takes that record back.
      let passed = state.passed.iter().filter(|record| record.id != held.id).cloned().collect();
      // No entry is active while a step is held, so the sent-back step becomes the one active entry.
      let reopened = State {
        held: rest,
        passed,
        active: Some(progress::fresh_active(&saga, entry, held.inner)),
        ..state
      };
      let event = format!("Step {} sent back to the agent", index + 1);
      (reopened, format!("sent back step {}", index + 1), vec![event], 0, false)
    }
    Answer::Approve if !matches!(saga.chapter[index].check, Check::Verdict {}) => {
      let target = Target {
        entry: held.id.clone(),
        inner: held.inner,
        fixing: None,
        work: held.work.clone(),
        whole: pin::entry_whole(&saga, &held.id),
      };
      let mut consumed = state;
      consumed.held[place].key = String::new();
      let check = saga.chapter[index].check.clone();
      let (id, launched, _) = issue(name, consumed, Gate::Retry, target, &check, Some(hash), false)?;
      return Ok(Unlocked::Retry {
        name: String::from(name),
        id,
        launched,
        check,
      });
    }
    Answer::Approve => {
      let (passed, outcome, events, code, _, keyless) = passing::pass_held(&saga, state, place);
      (passed, outcome, events, code, keyless)
    }
    Answer::Reject(reason) => {
      let mut kept = state;
      kept.held[place].reason = reason.clone();
      let published = keys::publish_key(name, &saga, &mut kept.held[place]);
      let event = format!("Sign-off rejected on step {}: {}", index + 1, reason);
      (kept, format!("rejected step {}: {}", index + 1, reason), vec![event], if published { 0 } else { 2 }, !published)
    }
  };
  let (state, held_steps, published) = keys::hold_user_gates(name, &saga, state);
  let outcome = keys::with_held_lines(outcome, &held_steps);
  let events = [events, keys::held_events(&held_steps)].concat();
  let keyless = keyless || !published;
  let receipt = Receipt {
    number,
    hashes: vec![hash],
    outcome,
    answer: String::new(),
    code,
    waiter: code,
    keyless,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  history::record(&events);
  store::write_state(name, &State { attempts: number, receipts, ..state })?;
  Ok(Unlocked::Applied { name: String::from(name), receipt })
}

// Removes a receipt its waiter read, matching its attempt number and every key it consumed.
pub(crate) fn acknowledge(name: &str, receipt: &Receipt) -> anyhow::Result<()> {
  let state = store::read_state(name)?;
  let receipts: Vec<Receipt> = state.receipts.iter().filter(|kept| kept.number != receipt.number || kept.hashes != receipt.hashes).cloned().collect();
  if receipts.len() == state.receipts.len() {
    return Err(anyhow::Error::msg("the result was lost to a restart"));
  }
  store::write_state(name, &State { receipts, ..state })?;
  Ok(())
}

pub(crate) fn gate_word(gate: Gate) -> &'static str {
  match gate {
    Gate::Check | Gate::Retry => "check",
    Gate::Build => "build",
    Gate::Review => "review",
  }
}

// Refuses work on a run the user has not begun, since no step of it is active yet.
pub(crate) fn refuse_waiting(name: &str, state: &State) -> anyhow::Result<()> {
  if state.waiting {
    return Err(anyhow::anyhow!("{} waits for the user to begin it", name));
  }
  Ok(())
}

// Refuses a write to the active chapter a state works on while its check or review runs, naming it.
pub(crate) fn refuse_running(state: &State) -> anyhow::Result<()> {
  match &state.running() {
    Some(attempt) => Err(anyhow::Error::msg(running_message(state, attempt, ""))),
    None => Ok(()),
  }
}

// Refuses a write to the whole saga while any check or review of it runs, naming the saga.
pub(crate) fn refuse_any(state: &State) -> anyhow::Result<()> {
  match progress::all_attempts(state).first() {
    Some(attempt) => Err(anyhow::Error::msg(running_message(state, attempt, &format!(" of {}", state.saga)))),
    None => Ok(()),
  }
}

pub(crate) fn running_message(state: &State, attempt: &Attempt, of: &str) -> String {
  let index = include::read_saga(&state.saga).ok().and_then(|saga| progress::index_of(&saga, &attempt.entry, attempt.inner)).unwrap_or(attempt.inner);
  format!("a {} of step {}{} is running; wait for it to finish", gate_word(attempt.gate), index + 1, of)
}

// Rejects an attempt whose supervising saga is gone, stopping its runner first, so a crashed check or review never
// leaves the saga locked; a live one is left alone.
pub(crate) fn recover(name: &str, stored: State) -> anyhow::Result<State> {
  let mut state = stored;
  for attempt in progress::all_attempts(&state) {
    if process::alive(&attempt.supervisor) {
      continue;
    }
    let runners = attempt.runner.iter().chain(attempt.ballots.iter().filter_map(|ballot| ballot.runner.as_ref()));
    for runner in runners.filter(|runner| process::alive(runner)) {
      process::stop_group(runner.pid);
    }
    let reason = format!("{} interrupted", gate_word(attempt.gate));
    settle_attempt(name, state, attempt, Answer::Reject(reason))?;
    state = store::read_state(name)?;
  }
  Ok(state)
}

// The upkeep every command taking the lock runs first, for every started saga.
pub(crate) fn maintain() {
  drop::finish_drops();
  let Ok(names) = store::started() else { return };
  for name in names {
    let read = store::read_state(&name);
    // A complete saga whose file is gone holds no step or request left to keep, as saga list leaves it out.
    if let Ok(stored) = &read
      && stored.complete()
      && !std::path::Path::new(&stored.saga).exists()
    {
      // The command that caused these events already warned that it could not append them.
      let _ = history::append_events(&name, stored);
      continue;
    }
    if let Err(problem) = keys::refresh_accept_request(&name) {
      warn::warn(format!("{:#}", problem));
    }
    let Ok(stored) = read else { continue };
    // The command that caused these events already warned that it could not append them.
    let _ = history::append_events(&name, &stored);
    match recover(&name, stored) {
      Ok(recovered) => {
        if recovered.waiting
          && let Ok(saga) = include::read_saga(&recovered.saga)
          && let Err(problem) = keys::refresh_begin_key(&name, &saga, &recovered)
        {
          warn::warn(format!("{:#}", problem));
        }
        if let Err(problem) = keys::repair_keys(&name, recovered) {
          warn::warn(format!("{:#}", problem));
        }
      }
      Err(problem) => warn::warn(format!("{:#}", problem)),
    }
  }
}

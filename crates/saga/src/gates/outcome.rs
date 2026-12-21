use crate::format::include;
use crate::format::saga::{Check, Saga};
use crate::gates::check::Launched;
use crate::gates::{check, drop, keys, process, review};
use crate::output::message::{self, Message, Said};
use crate::output::warn;
use crate::progression::machine::{self, Press};
use crate::progression::machine::{Event, Progression};
use crate::progression::types::{Attempt, Gate, Receipt, State};
use crate::state::{history, runners, store};
use crate::trust::stale::{self, Failure, Stale};
use crate::trust::{pin, request};

pub(crate) enum Answer {
  Approve,
  Reject(String),
  Escalate(String),
  SendBack,
}

pub(crate) enum Unlocked {
  Applied { name: String, receipt: Receipt },
  Replayed { name: String, receipt: Receipt },
  Retry { name: String, id: String, launched: Launched, check: Check },
  Recorded,
}

impl Unlocked {
  pub(crate) fn applied(self) -> anyhow::Result<Receipt> {
    match self {
      Unlocked::Applied { receipt, .. } => Ok(receipt),
      _ => Err(anyhow::Error::msg("the attempt's key opened no gate")),
    }
  }
}

pub(crate) struct Target {
  pub(crate) entry: String,
  pub(crate) inner: usize,
  pub(crate) fixing: Option<usize>,
  pub(crate) work: String,
  pub(crate) whole: String,
}

pub(crate) fn issue(name: &str, saga: &Saga, state: State, gate: Gate, target: Target, check: &Check, consumed: Option<String>) -> anyhow::Result<(String, Launched, State, Vec<String>)> {
  let state = store::with_checkpoint(name, state)?;
  let checkpoint = state.checkpoint.clone().unwrap_or_default();
  let id = keys::fresh_id()?;
  let launched = check::launch(check, &checkpoint, false)?;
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
    config: state.config.clone(),
    started: process::now_millis(),
    supervisor: process::own_identity()?,
    runner,
    token: None,
    consumed,
    ballots: Vec::new(),
    auto: false,
  };
  let (written, _, held) = crate::gates::attempt::open(name, saga, state, attempt)?;
  Ok((id, launched, written, held))
}

pub(crate) fn settle_attempt(name: &str, stored: State, attempt: Attempt, answer: Answer) -> anyhow::Result<Receipt> {
  let mut hashes = vec![attempt.hash.clone()];
  hashes.extend(attempt.consumed.clone());
  let cleared = machine::without_attempt(stored.clone(), &attempt.hash);
  let read = include::read_saga(&stored.saga);
  let standing = read.as_ref().ok().and_then(|saga| {
    let entry = saga.entries.iter().position(|found| found.id == attempt.entry)?;
    (attempt.inner < saga.entries[entry].count).then_some(entry)
  });
  if attempt.config != review::config_fingerprint() {
    let reason = format!("the saga config changed while the {} ran", gate_word(attempt.gate));
    return cancel_because(name, cleared, &attempt, hashes, reason);
  }
  let unchanged = matches!((&read, standing), (Ok(saga), Some(entry)) if pin::fingerprint(saga, entry, attempt.inner + 1) == attempt.work);
  let (Ok(saga), true) = (read, unchanged) else {
    return cancel(name, cleared, &attempt, hashes);
  };
  let deciding = Some(attempt.entry.as_str());
  let Ok(settled) = machine::settle_for(&saga, cleared.clone(), deciding) else {
    return cancel(name, cleared, &attempt, hashes);
  };
  let standing_active = match attempt.gate {
    Gate::Retry => settled.held.iter().any(|held| held.id == attempt.entry && held.inner == attempt.inner),
    Gate::Check | Gate::Build | Gate::Review => machine::is_active(&settled, &attempt.entry),
  };
  if !standing_active {
    return cancel(name, cleared, &attempt, hashes);
  }
  let state = settled;
  let before = state.clone();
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
    Gate::Retry => retry_outcome(name, &saga, state, &attempt, answer)?,
    gate => {
      let cap = review::round_cap()?;
      let event = if gate == Gate::Review { Event::Reviewed { answer, cap } } else { Event::Checked { answer, cap } };
      let applied = Progression::new(&saga, state).apply(event)?;
      let (state, published) = keys::publish_new_holds(name, &saga, applied.state, applied.holds_from);
      (state, applied.line, applied.events, applied.code, applied.failed, !published)
    }
  };
  let receipt = Receipt {
    number,
    hashes,
    outcome,
    answer: String::from(answered),
    code,
    waiter,
    keyless,
    passed: machine::passed_by(&saga, &before, &state),
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  history::record(&events);
  store::write_state(name, &State { receipts, ..state })?;
  Ok(receipt)
}

pub(crate) fn cancel(name: &str, cleared: State, attempt: &Attempt, hashes: Vec<String>) -> anyhow::Result<Receipt> {
  let reason = format!("{} changed during the {}", cleared.saga, gate_word(attempt.gate));
  cancel_because(name, cleared, attempt, hashes, reason)
}

pub(crate) fn cancel_because(name: &str, cleared: State, attempt: &Attempt, hashes: Vec<String>, reason: String) -> anyhow::Result<Receipt> {
  let mut state = cleared;
  let mut keyless = false;
  if attempt.gate == Gate::Retry {
    let saga = include::read_saga(&state.saga).ok();
    if let Some(held) = machine::retry_cancelled(&mut state, &attempt.entry, attempt.inner, &reason) {
      keyless = !saga.as_ref().is_some_and(|saga| keys::publish_key(name, saga, held));
    }
  } else if let Ok(saga) = include::read_saga(&state.saga)
    && let Some(entry) = saga.entries.iter().position(|found| found.id == attempt.entry)
    && attempt.inner < saga.entries[entry].count
    && machine::is_active(&state, &attempt.entry)
  {
    let mut list = state.active.iter().cloned().collect::<Vec<_>>();
    for active in list.iter_mut().filter(|active| active.entry == attempt.entry) {
      active.worked = pin::fingerprint(&saga, entry, attempt.inner + 1);
    }
    state = machine::with_active(state, list);
  }
  let receipt = Receipt {
    number: attempt.number,
    hashes,
    outcome: format!("cancelled: {}", reason),
    answer: String::from("cancelled"),
    code: 2,
    waiter: 1,
    keyless,
    passed: None,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  store::write_state(name, &State { receipts, ..state })?;
  Ok(receipt)
}

pub(crate) type Applied = (State, String, Vec<String>, i32, i32, bool);

pub(crate) fn retry_outcome(name: &str, saga: &Saga, state: State, attempt: &Attempt, answer: Answer) -> anyhow::Result<Applied> {
  let applied = Progression::new(saga, state).apply(Event::Retried {
    entry: attempt.entry.clone(),
    inner: attempt.inner,
    answer,
  })?;
  let (mut state, published) = keys::publish_new_holds(name, saga, applied.state, applied.holds_from);
  let rekeyed = applied.rekey.is_none_or(|place| machine::holds_mut(&mut state).nth(place).is_some_and(|held| keys::publish_key(name, saga, held)));
  Ok((state, applied.line, applied.events, applied.code, applied.failed, !published || !rekeyed))
}

pub(crate) fn open_hold(name: &str, stored: State, hash: String, answer: Answer) -> Result<Unlocked, Failure> {
  let saga = include::read_saga(&stored.saga)?;
  let state = machine::settle(&saga, stored)?;
  let Some(place) = state.held.iter().position(|held| held.key == hash) else {
    return Err(stale::stale(Stale::Replaced, String::from("no gate waits on that key")));
  };
  let held = state.held[place].clone();
  let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else {
    return Err(Failure::from(format!("{} no longer holds the held entry {}; restore it", state.saga, held.id)));
  };
  machine::stale_hold(&saga, &held, entry).map_or(Ok(()), |message| Err(stale::stale(Stale::Replaced, message)))?;
  let index = machine::held_index(&saga, &held);
  let number = state.attempts + 1;
  let (state, outcome, events, code, keyless) = match machine::route_press(&saga, &held, answer).map_err(Failure::from)? {
    Press::SendBack => {
      request::retire_slot(name, &keys::held_slot(&held));
      let reopened = machine::sent_back(&saga, state, place, entry);
      let event = format!("Step {} sent back to the agent", index + 1);
      (reopened, format!("sent back step {}", index + 1), vec![event], 0, false)
    }
    Press::Retry => {
      let fixing = held.resume.as_ref().and_then(|resume| resume.fixing);
      let target = Target {
        entry: held.id.clone(),
        inner: held.inner,
        fixing,
        work: held.work.clone(),
        whole: pin::entry_whole(&saga, &held.id),
      };
      let mut consumed = state;
      consumed.held[place].key = String::new();
      let chapter = &saga.chapter[index];
      let check = fixing.and_then(|fix| chapter.steps.get(fix)).map_or(chapter.check.clone(), |step| step.check.clone());
      let (id, launched, _, held) = issue(name, &saga, consumed, Gate::Retry, target, &check, Some(hash))?;
      held.into_iter().for_each(|line| message::print(&Message::Said(Said::Held(line))));
      return Ok(Unlocked::Retry {
        name: String::from(name),
        id,
        launched,
        check,
      });
    }
    Press::Pass => {
      let (passed, outcome, events, code, _, keyless) = machine::pass_held(&saga, state, place);
      crate::state::signed::keep(name, &saga, &passed, index);
      (passed, outcome, events, code, keyless)
    }
    Press::Reject(reason) => {
      let mut kept = if held.resume.is_some() { state } else { machine::rejected_hold(state, place, &reason) };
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
    passed: None,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  history::record(&events);
  store::write_state(name, &machine::with_attempts(State { receipts, ..state }, number))?;
  Ok(Unlocked::Applied { name: String::from(name), receipt })
}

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

pub(crate) fn refuse_waiting(name: &str, state: &State) -> anyhow::Result<()> {
  if state.waiting {
    return Err(anyhow::anyhow!("{} waits for the user to begin it", name));
  }
  Ok(())
}

pub(crate) fn refuse_running(state: &State) -> anyhow::Result<()> {
  match &state.running() {
    Some(attempt) => Err(anyhow::Error::msg(running_message(state, attempt, ""))),
    None => Ok(()),
  }
}

pub(crate) fn refuse_any(state: &State) -> anyhow::Result<()> {
  match machine::all_attempts(state).first() {
    Some(attempt) => Err(anyhow::Error::msg(running_message(state, attempt, &format!(" of {}", state.saga)))),
    None => Ok(()),
  }
}

pub(crate) fn running_message(state: &State, attempt: &Attempt, of: &str) -> String {
  let index = include::read_saga(&state.saga).ok().and_then(|saga| machine::index_of(&saga, &attempt.entry, attempt.inner)).unwrap_or(attempt.inner);
  format!("a {} of step {}{} is running; wait for it to finish", gate_word(attempt.gate), index + 1, of)
}

pub(crate) fn recover(name: &str, stored: State) -> anyhow::Result<State> {
  let mut state = stored;
  for attempt in machine::all_attempts(&state) {
    let answer = match attempt.gate {
      Gate::Review => match review::taken_over(name, &attempt) {
        Some(answer) => answer,
        None => continue,
      },
      _ => {
        if process::alive(&attempt.supervisor) {
          continue;
        }
        for runner in attempt.runner.iter().filter(|runner| process::alive(runner)) {
          process::stop_group(runner.pid);
        }
        Answer::Reject(format!("{} interrupted", gate_word(attempt.gate)))
      }
    };
    settle_attempt(name, state, attempt, answer)?;
    state = store::read_state(name)?;
  }
  Ok(state)
}

pub(crate) fn maintain(settle: bool) {
  drop::finish_drops();
  let Ok(names) = store::started() else { return };
  for name in names {
    let read = store::read_state(&name);
    if let Ok(stored) = &read
      && stored.complete()
      && !std::path::Path::new(&stored.saga).exists()
    {
      let _ = history::append_events(&name, stored);
      continue;
    }
    if let Ok(stored) = &read
      && let Some(recorded) = crate::features::record_config_at_once(stored)
    {
      let _ = store::write_state(&name, &recorded);
    }
    let read = store::read_state(&name);
    if let Err(problem) = keys::refresh_accept_request(&name) {
      warn::warn(format!("{:#}", problem));
    }
    let Ok(stored) = read else { continue };
    let _ = history::append_events(&name, &stored);
    let recovered = if settle { recover(&name, stored) } else { Ok(stored) };
    match recovered {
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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_an_applied_unlock_gives_its_receipt() {
    assert_eq!(Unlocked::Recorded.applied().err().map(|error| error.to_string()).as_deref(), Some("the attempt's key opened no gate"));
  }
}

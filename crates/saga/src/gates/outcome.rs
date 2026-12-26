use crate::format::include;
use crate::format::saga::{Check, Saga};
use crate::gates::check::Launched;
use crate::gates::{check, end, keys, review};
use crate::output::warn;
use crate::progression::machine::{self, Event, Progression};
use crate::progression::types::{Attempt, Gate, Judged, Receipt, State};
use crate::requests::pin;
use crate::state::{history, runners, store};
use lib::process;

pub(crate) enum Answer {
  Approve,
  Reject(String),
  Escalate(String),
  Nothing,
}

pub(crate) fn issue(name: &str, saga: &Saga, state: State, gate: Gate, check: &Check, counted: bool) -> anyhow::Result<(String, Launched)> {
  let state = store::with_checkpoint(name, state)?;
  let checkpoint = match gate {
    Gate::When => store::when_checkpoint(name, machine::since(saga, &state))?,
    _ => state.checkpoint.clone().unwrap_or_default(),
  };
  let id = keys::fresh_id()?;
  let launched = check::launch(check, &checkpoint, false)?;
  let runner = match &launched {
    Launched::Command { child } => process::identity(child.id()),
    Launched::Path { .. } => None,
  };
  if let Some(runner) = &runner {
    runners::record_runner(name, runner)?;
  }
  let attempt = Attempt {
    runner,
    counted,
    ..attempt(saga, &state, gate, &id)?
  };
  store::write_state(name, &machine::started(state, attempt))?;
  Ok((id, launched))
}

pub(crate) fn attempt(saga: &Saga, state: &State, gate: Gate, id: &str) -> anyhow::Result<Attempt> {
  let entry = state.entry().unwrap_or_default();
  let inner = state.inner().unwrap_or_default();
  Ok(Attempt {
    number: state.attempts + 1,
    gate,
    hash: keys::hash_key(id),
    work: pin::step_work(saga, &entry, inner).unwrap_or_default(),
    entry,
    inner,
    fixing: state.fixing(),
    reviewer: String::new(),
    started: process::now_millis(),
    runner: None,
    driver: process::identity(std::process::id()),
    answer: None,
    judged: Judged::default(),
    counted: false,
  })
}

pub(crate) fn settle_attempt(name: &str, stored: State, attempt: Attempt, answer: Answer, unshown: bool) -> anyhow::Result<Receipt> {
  let cleared = machine::without_attempt(stored.clone(), &attempt.hash);
  let read = include::read_saga(&stored.saga);
  if !attempt.reviewer.is_empty() && attempt.reviewer != review::reviewer_set() {
    return cancel(name, cleared, &attempt, String::from("the reviewer command changed while the review ran"));
  }
  let moved = match &read {
    Err(problem) => format!("{:#}", problem),
    Ok(_) => format!("{} changed during the {}", stored.saga, gate_word(attempt.gate)),
  };
  let Some((saga, settled)) = read.ok().and_then(|saga| {
    let unchanged = pin::step_work(&saga, &attempt.entry, attempt.inner).as_ref() == Some(&attempt.work);
    let settled = machine::settle_for(&saga, stored, Some(&attempt.entry)).ok().filter(|_| unchanged)?;
    let same = settled.running().as_ref().is_some_and(|running| running.hash == attempt.hash) && settled.fixing() == attempt.fixing;
    same.then_some((saga, settled))
  }) else {
    return cancel(name, cleared, &attempt, moved);
  };
  let answered = match (attempt.gate, &answer) {
    (Gate::Review, Answer::Approve) => "approved",
    (Gate::Review, Answer::Reject(_)) => "rejected",
    (Gate::Review, Answer::Escalate(_)) => "escalated",
    _ => "",
  };
  let cap = review::round_cap()?;
  let event = match attempt.gate {
    Gate::Review => Event::Reviewed { answer, cap },
    Gate::When => Event::Asked { answer, cap },
    Gate::Check | Gate::Build => Event::Checked { answer, cap },
  };
  let before = settled.clone();
  let applied = Progression::new(&saga, settled).apply(event)?;
  let state = State {
    unshown,
    ..machine::without_attempt(applied.state, &attempt.hash)
  };
  let receipt = Receipt {
    number: attempt.number,
    hash: attempt.hash,
    outcome: applied.line,
    answer: String::from(answered),
    cancelled: false,
    passed: machine::passed_by(&saga, &before, &state).filter(|_| attempt.gate != Gate::When),
    skipped: attempt.judged.counted(),
  };
  history::record(&applied.events);
  write_receipt(name, state, receipt)
}

fn write_receipt(name: &str, state: State, receipt: Receipt) -> anyhow::Result<Receipt> {
  let paused = include::read_saga(&state.saga).ok().and_then(|saga| machine::pause_event(&saga, &state));
  history::record(&paused.into_iter().collect::<Vec<_>>());
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  store::write_state(name, &State { receipts, ..state })?;
  Ok(receipt)
}

pub(crate) fn cancel(name: &str, cleared: State, attempt: &Attempt, reason: String) -> anyhow::Result<Receipt> {
  let receipt = Receipt {
    number: attempt.number,
    hash: attempt.hash.clone(),
    outcome: format!("cancelled: {}", reason),
    answer: String::from("cancelled"),
    cancelled: true,
    passed: None,
    skipped: None,
  };
  write_receipt(name, cleared, receipt)
}

pub(crate) fn acknowledge(name: &str, receipt: &Receipt) -> anyhow::Result<()> {
  let state = store::read_state(name)?;
  let receipts: Vec<Receipt> = state.receipts.iter().filter(|kept| kept.hash != receipt.hash).cloned().collect();
  if receipts.len() == state.receipts.len() {
    return Err(anyhow::Error::msg("the result was lost to a restart"));
  }
  store::write_state(name, &State { receipts, ..state })?;
  Ok(())
}

pub(crate) fn gate_word(gate: Gate) -> &'static str {
  match gate {
    Gate::Check => "check",
    Gate::Build => "build",
    Gate::Review => "review",
    Gate::When => "when",
  }
}

pub(crate) fn refuse_running(state: &State) -> anyhow::Result<()> {
  let Some(attempt) = state.running() else { return Ok(()) };
  let index = include::read_saga(&state.saga).ok().and_then(|saga| machine::index_of(&saga, &attempt.entry, attempt.inner)).unwrap_or(attempt.inner);
  Err(anyhow::anyhow!("a {} of step {} is running; wait for it to finish", gate_word(attempt.gate), index + 1))
}

pub(crate) fn as_it_stands(name: &str, state: State) -> State {
  let Some(attempt) = state.running() else { return state };
  let gone = match attempt.gate {
    Gate::Review => review::taken_over(name, attempt).is_some(),
    Gate::Check | Gate::Build | Gate::When => !review::runs(name, attempt),
  };
  let hash = attempt.hash.clone();
  if gone { machine::without_attempt(state, &hash) } else { state }
}

pub(crate) fn recover(name: &str, stored: State) -> anyhow::Result<()> {
  let mut stored = stored;
  let Some(mut attempt) = stored.running().clone() else { return Ok(()) };
  let (answer, unshown) = match attempt.gate {
    Gate::Review => match review::taken_over(name, &attempt) {
      Some((answer, judged)) => {
        attempt.judged = judged;
        stored = machine::with_attempt(stored, &attempt.hash, |running| running.judged = attempt.judged.clone())
          .ok_or(keys::NO_GATE)
          .map_err(anyhow::Error::msg)?;
        let unshown = matches!(&answer, Answer::Reject(reason) if reason != review::INTERRUPTED);
        (answer, unshown)
      }
      None => return Ok(()),
    },
    Gate::Check | Gate::Build | Gate::When => {
      if review::runs(name, &attempt) || include::read_saga(&stored.saga).is_err() {
        return Ok(());
      }
      for runner in attempt.runner.iter().filter(|runner| process::alive(runner)) {
        process::stop_tree(runner.pid);
      }
      (Answer::Reject(format!("{} interrupted", gate_word(attempt.gate))), false)
    }
  };
  settle_attempt(name, stored, attempt, answer, unshown).map(drop)
}

pub(crate) fn maintain(recovering: bool) {
  end::finish_ends();
  let Ok(names) = store::started() else { return };
  for name in names {
    let Ok(stored) = store::read_state(&name) else { continue };
    let _ = history::append_events(&name, &stored);
    if recovering {
      recover(&name, stored).unwrap_or_else(|problem| warn::warn(format!("{:#}", problem)));
    }
  }
}

use crate::Outcome;
use crate::commands::{current, shape};
use crate::format::saga::{Check, Saga};
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::outcome::{Answer, Target, Unlocked};
use crate::gates::{build, check, keys, outcome, review};
use crate::output::{print, warn};
use crate::progression::progress;
use crate::state::agents::Log;
use crate::state::types::{Gate, State};
use crate::state::{history, runners, store};
use crate::trust::pin;

pub(crate) fn advance(chosen: Option<String>, verbose: bool) -> Outcome {
  advance_locked(store::lock()?, chosen, verbose)
}

// Advance under a lock its caller already holds, so a caller that checked the step first acts on that same step.
pub(crate) fn advance_locked(guard: std::fs::File, chosen: Option<String>, verbose: bool) -> Outcome {
  let Some(name) = shape::pick(chosen)? else {
    drop(guard);
    current::print_waiting()?;
    return Ok(0);
  };
  let (saga, loaded) = store::load(&name)?;
  outcome::refuse_waiting(&name, &loaded)?;
  let state = loaded;
  if state.complete() {
    print::print_saga(&saga, &state, &name)?;
    return Ok(0);
  }
  outcome::refuse_running(&state)?;
  let open = state.findings().iter().filter(|finding| !finding.closed()).count();
  if state.fixing().is_none() && open > 0 {
    println!("not yet: {} findings open", open);
    print::print_guide(&saga, &state, &name)?;
    return Ok(1);
  }

  let chapter = &saga.chapter[state.at(&saga)];
  // Advance starts a review gate's review itself, so every gate moves through advance alone.
  if state.fixing().is_none() && !chapter.by_user && matches!(chapter.check, Check::Verdict {}) {
    drop(guard);
    return review::review(Some(name));
  }
  review::refuse_changed_config(&state)?;
  let prepared = build::prepare(&saga, &state)?;
  // A user step passes only on the user's press, so advance holds one it finds active rather than running a check.
  if state.fixing().is_none() && chapter.by_user {
    let (held, held_steps, published) = keys::hold_user_gates(&name, &saga, state);
    if !held_steps.is_empty() {
      history::record(&keys::held_events(&held_steps));
    }
    let written = store::write_state(&name, &held)?;
    keys::report_holds(&held_steps);
    print::print_saga(&saga, &written, &name)?;
    return if published { Ok(0) } else { Err(anyhow::Error::msg(NO_KEY_FOLDER)) };
  }
  let working = match state.fixing() {
    Some(index) => &chapter.steps[index],
    None => chapter,
  };
  let target = target_of(&saga, &state);
  let state_step = state.at(&saga) + 1;
  let place = progress::place_of(&saga, state.at(&saga));
  let round = state.rejected() + 1;
  let gate = prepared.as_ref().map_or(Gate::Check, |_| Gate::Build);
  let (id, launched, _) = outcome::issue(&name, state, gate, target, &working.check, None, false)?;
  // The check's log opens under the lock, as an auto check's does, so neither can replace the other's record unseen.
  let log = match prepared {
    None if matches!(working.check, Check::Command { .. } | Check::Build { .. }) => Log::begin(&name, "check", state_step, &working.goal, None, place.map(|(entry, inner)| (entry, inner, round))),
    _ => Log::none(),
  };
  drop(guard);
  let pid = launched.pid();
  let answer = match prepared {
    Some(prepared) => build::build_then_check(prepared, &name, &id, launched, &working.check, verbose)?,
    None if !matches!(working.check, Check::Command { .. } | Check::Build { .. }) => check::run_runner(launched, &working.check, &Log::none(), verbose),
    None => {
      let answer = check::run_runner(launched, &working.check, &log, verbose);
      log.end(check_outcome(&answer));
      answer
    }
  };
  settle(store::lock()?, &name, &id, pid, answer)
}

// The outcome a check's run ends its log with.
pub(crate) fn check_outcome(answer: &Answer) -> &'static str {
  match answer {
    Answer::Approve => "check passed",
    Answer::Reject(why) if why == "check timed out" => "check timed out",
    _ => "check failed",
  }
}

// The step a check's attempt was issued for, taken from the state the attempt is issued from.
pub(crate) fn target_of(saga: &Saga, state: &State) -> Target {
  Target {
    entry: state.entry().clone().unwrap_or_default(),
    inner: state.inner().unwrap_or_default(),
    fixing: state.fixing(),
    work: state.worked().clone().unwrap_or_default(),
    whole: pin::entry_whole(saga, &state.entry().clone().unwrap_or_default()),
  }
}

// Applies a finished check's answer to its attempt under `guard` and prints what the advance did.
pub(crate) fn settle(guard: std::fs::File, name: &str, id: &str, pid: Option<u32>, answer: Answer) -> Outcome {
  let name = String::from(name);
  if let Some(pid) = pid {
    runners::forget_runner(&guard, &name, pid);
  }
  let Unlocked::Applied { receipt, .. } = keys::unlock_key(&guard, id, answer)? else {
    return Err(anyhow::Error::msg("the check's key opened no gate"));
  };
  outcome::acknowledge(&name, &receipt)?;
  drop(guard);
  // A check whose work changed while it ran decided nothing, so the advance is refused rather than failed.
  if receipt.code == 2 {
    return Err(anyhow::Error::msg(receipt.outcome));
  }
  for line in receipt.outcome.lines().filter(|line| !line.starts_with("passed ")) {
    println!("{}", line);
  }
  // Another entry's unaccepted edit refuses the next command rather than this outcome, which already applied.
  match store::load(&name) {
    Ok((fresh, after)) if receipt.waiter == 1 => print::print_guide(&fresh, &after, &name)?,
    Ok((fresh, after)) => print::print_saga(&fresh, &after, &name)?,
    Err(problem) => warn::warn(format!("{:#}", problem)),
  }
  if receipt.keyless {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER));
  }
  Ok(receipt.waiter)
}

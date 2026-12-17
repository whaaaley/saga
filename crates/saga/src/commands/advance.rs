use crate::Outcome;
use crate::commands::{current, shape};
use crate::format::saga::{Check, Saga};
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::outcome::{Answer, Target, Unlocked};
use crate::gates::{build, check, keys, outcome, review};
use crate::output::{print, warn};
use crate::progression::machine;
use crate::progression::machine::Progression;
use crate::progression::machine::{Mode, Next};
use crate::progression::types::{Gate, State};
use crate::state::agents::Log;
use crate::state::{history, runners, store};
use crate::trust::pin;

pub(crate) fn advance(chosen: Option<String>, verbose: bool) -> Outcome {
  advance_locked(store::lock()?, chosen, verbose)
}

pub(crate) fn advance_locked(guard: std::fs::File, chosen: Option<String>, verbose: bool) -> Outcome {
  let mut next = None;
  let mut code = advance_from(guard, chosen, verbose, None, &mut next)?;
  while let Some((name, logged)) = next.take() {
    code = advance_from(store::lock()?, Some(name), verbose, Some(logged), &mut next)?;
  }
  Ok(code)
}

pub(crate) type Chained = Option<(String, bool)>;

fn advance_from(guard: std::fs::File, chosen: Option<String>, verbose: bool, chain: Option<bool>, next: &mut Chained) -> Outcome {
  let Some(name) = shape::pick(chosen)? else {
    drop(guard);
    current::print_waiting()?;
    return Ok(0);
  };
  let (saga, state) = store::load(&name)?;
  if chain.is_some() && !chainable(&saga, &state) {
    drop(guard);
    print::print_saga(&saga, &state, &name)?;
    return Ok(0);
  }
  let chapter = &saga.chapter[state.at(&saga)];
  let hold = match Progression::new(&saga, state.clone()).next(Mode::Manual, false) {
    Next::Waiting => return outcome::refuse_waiting(&name, &state).map(|()| 0),
    Next::Complete => {
      print::print_saga(&saga, &state, &name)?;
      return Ok(0);
    }
    Next::Running => return outcome::refuse_running(&state).map(|()| 0),
    Next::Open(open) => {
      println!("not yet: {} findings open", open);
      print::print_guide(&saga, &state, &name)?;
      return Ok(1);
    }
    Next::Review => {
      drop(guard);
      return review::review(Some(name));
    }
    Next::ConfigChanged => return review::refuse_changed_config(&state).map(|()| 0),
    Next::Hold => true,
    Next::Run | Next::Quiet => false,
  };
  let prepared = build::prepare(&saga, &state)?;
  if hold {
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
  let place = machine::place_of(&saga, state.at(&saga));
  let round = state.rejected() + 1;
  let gate = prepared.as_ref().map_or(Gate::Check, |_| Gate::Build);
  let (id, launched, _) = outcome::issue(&name, state, gate, target, &working.check, None, false)?;
  let log = match prepared {
    None if matches!(working.check, Check::Command { .. } | Check::Build { .. }) => Log::begin(&name, "check", state_step, &working.goal, None, place.map(|(entry, inner)| (entry, inner, round)), chain.unwrap_or(false)),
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
  let logged = chain.unwrap_or(false) || matches!(working.check, Check::Command { .. });
  let next = (!matches!(working.check, Check::Build { .. })).then_some(next);
  settle(store::lock()?, &name, &id, pid, answer, logged, next)
}

fn passed_without_hold(outcome: &str) -> bool {
  outcome.lines().any(|line| line.starts_with("passed ")) && !outcome.lines().any(|line| line.starts_with("held "))
}

fn chains(name: &str) -> bool {
  store::load(name).is_ok_and(|(saga, state)| chainable(&saga, &state))
}

fn chainable(saga: &Saga, state: &State) -> bool {
  if !matches!(Progression::new(saga, state.clone()).next(Mode::Manual, false), Next::Run) {
    return false;
  }
  let chapter = &saga.chapter[state.at(saga)];
  let working = state.fixing().map_or(chapter, |index| &chapter.steps[index]);
  matches!(working.check, Check::Command { .. } | Check::Exists { .. } | Check::Updated { .. } | Check::Sections { .. })
}

pub(crate) fn check_outcome(answer: &Answer) -> &'static str {
  match answer {
    Answer::Approve => "check passed",
    Answer::Reject(why) if why == "check timed out" => "check timed out",
    _ => "check failed",
  }
}

pub(crate) fn target_of(saga: &Saga, state: &State) -> Target {
  Target {
    entry: state.entry().clone().unwrap_or_default(),
    inner: state.inner().unwrap_or_default(),
    fixing: state.fixing(),
    work: state.worked().clone().unwrap_or_default(),
    whole: pin::entry_whole(saga, &state.entry().clone().unwrap_or_default()),
  }
}

pub(crate) fn settle(guard: std::fs::File, name: &str, id: &str, pid: Option<u32>, answer: Answer, logged: bool, next: Option<&mut Chained>) -> Outcome {
  let name = String::from(name);
  if let Some(pid) = pid {
    runners::forget_runner(&guard, &name, pid);
  }
  let Unlocked::Applied { receipt, .. } = keys::unlock_key(&guard, id, answer)? else {
    return Err(anyhow::Error::msg("the check's key opened no gate"));
  };
  outcome::acknowledge(&name, &receipt)?;
  drop(guard);
  if receipt.code == 2 {
    return Err(anyhow::Error::msg(receipt.outcome));
  }
  for line in receipt.outcome.lines() {
    println!("{}", line);
  }
  if let Some(next) = next.filter(|_| passed_without_hold(&receipt.outcome) && !receipt.keyless && chains(&name)) {
    *next = Some((name, logged));
    return Ok(0);
  }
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

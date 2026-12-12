use crate::Outcome;
use crate::commands::{advance, shape};
use crate::features;
use crate::format::saga::Check;
use crate::gates::outcome::Answer;
use crate::gates::{check, keys, outcome};
use crate::progression::progress;
use crate::state::agents::Log;
use crate::state::types::{Gate, State};
use crate::state::{runners, store};

// `saga advance --auto`, as a harness hook runs it after each tool call: each in-progress saga, or the one `--saga`
// names, whose active step is the agent's own command or file step and whose check passes now advances as
// `saga advance` does, and every other case prints nothing, so a failed check counts nothing toward a hold.
pub(crate) fn auto_advance(chosen: Option<String>) -> Outcome {
  if !features::enabled(features::AUTO_ADVANCE)? {
    return Ok(0);
  }
  let names = match chosen {
    Some(name) => vec![shape::pick(Some(name))?.unwrap_or_default()],
    None => store::started()?,
  };
  let named = names.into_iter().filter(|name| !name.is_empty());
  for name in named {
    advance_quietly(&name)?;
  }
  Ok(0)
}

// Runs the active step's check once, quietly, in an attempt issued under the store lock as `saga advance` issues one;
// a pass settles it as `saga advance` does, and anything else withdraws the attempt, recording no failure.
fn advance_quietly(name: &str) -> Outcome {
  let guard = store::lock()?;
  let Ok((saga, loaded)) = store::load(name) else { return Ok(0) };
  let state = loaded;
  // A config change waiting on the user's Accept would cancel the check and rewrite the state on every tool call,
  // reissuing the accept request under a new id each time, so the hook leaves the saga alone until the Accept.
  // A press stops the auto check before it acts, so a check started between the two would refuse the press.
  if crate::gates::review::refuse_changed_config(&state).is_err() || crate::commands::decide::press_in_progress() {
    return Ok(0);
  }
  // A review gate advances by its review, which `saga advance` starts.
  let open = state.findings().iter().any(|finding| !finding.closed());
  let review_gate = matches!(saga.chapter[state.at(&saga)].check, Check::Verdict {}) && !saga.chapter[state.at(&saga)].by_user;
  if review_gate && !state.complete() && state.fixing().is_none() && !open && state.running().is_none() && state.entry().is_some() {
    return advance::advance_locked(guard, Some(String::from(name)), false);
  }
  if !eligible(&saga.chapter[state.at(&saga)].check, saga.chapter[state.at(&saga)].by_user, &state) {
    return Ok(0);
  }
  let check = saga.chapter[state.at(&saga)].check.clone();
  let goal = saga.chapter[state.at(&saga)].goal.clone();
  let step = state.at(&saga) + 1;
  let counted = progress::place_of(&saga, state.at(&saga)).map(|(entry, inner)| (entry, inner, state.rejected() + 1));
  let target = advance::target_of(&saga, &state);
  let (id, launched, mut issued) = outcome::issue(name, state, Gate::Check, target, &check, None, true)?;
  if let Some(running) = issued.active.as_mut().and_then(|active| active.running.as_mut()) {
    running.auto = true;
  }
  store::write_state(name, &issued)?;
  // A command check logs its run as `saga advance` logs one, so the sidebar follows it, the log opened under the lock so
  // a press cannot drop the saga between the issue and the log's first write; a file check runs no command.
  let log = match check {
    Check::Command { .. } => Log::begin(name, "check", step, &goal, None, counted),
    _ => Log::none(),
  };
  drop(guard);
  let pid = launched.pid();
  let answer = check::run_runner(launched, &check, &log, false);

  let guard = store::lock()?;
  // A press may have stopped this check and withdrawn its attempt meanwhile, so only an attempt still standing settles.
  let standing = store::read_state(name).is_ok_and(|stored| stored.running().as_ref().is_some_and(|running| running.hash == keys::hash_key(&id)));
  // A press that withdrew the attempt may have dropped the saga or let another run start writing the same log, so only a
  // log whose record is still this run's closes.
  if !standing {
    log.end_if_owned("cancelled");
    return Ok(0);
  }
  log.end(advance::check_outcome(&answer));
  if matches!(answer, Answer::Approve) {
    return advance::settle(guard, name, &id, pid, answer);
  }
  if let Some(pid) = pid {
    runners::forget_runner(&guard, name, pid);
  }
  let stored = store::read_state(name)?;
  store::write_state(name, &progress::without_attempt(stored, &keys::hash_key(&id)))?;
  Ok(0)
}

// Whether a tool call may advance the step: a command or file check of the agent's own, outside any fix loop, with no
// finding open and no attempt running.
fn eligible(gate: &Check, by_user: bool, state: &State) -> bool {
  let open = state.findings().iter().any(|finding| !finding.closed());
  let agent_check = matches!(gate, Check::Command { .. } | Check::Exists { .. } | Check::Updated { .. } | Check::Sections { .. });
  agent_check && !by_user && !state.complete() && state.fixing().is_none() && !open && state.running().is_none() && state.entry().is_some()
}

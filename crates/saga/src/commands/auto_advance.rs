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

fn advance_quietly(name: &str) -> Outcome {
  let guard = store::lock()?;
  let Ok((saga, loaded)) = store::load(name) else { return Ok(0) };
  let state = loaded;
  if crate::gates::review::refuse_changed_config(&state).is_err() || crate::commands::decide::press_in_progress() {
    return Ok(0);
  }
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
  let log = match check {
    Check::Command { .. } => Log::begin(name, "check", step, &goal, None, counted),
    _ => Log::none(),
  };
  drop(guard);
  let pid = launched.pid();
  let answer = check::run_runner(launched, &check, &log, false);

  let guard = store::lock()?;
  let standing = store::read_state(name).is_ok_and(|stored| stored.running().as_ref().is_some_and(|running| running.hash == keys::hash_key(&id)));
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

fn eligible(gate: &Check, by_user: bool, state: &State) -> bool {
  let open = state.findings().iter().any(|finding| !finding.closed());
  let agent_check = matches!(gate, Check::Command { .. } | Check::Exists { .. } | Check::Updated { .. } | Check::Sections { .. });
  agent_check && !by_user && !state.complete() && state.fixing().is_none() && !open && state.running().is_none() && state.entry().is_some()
}

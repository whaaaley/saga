use crate::Outcome;
use crate::commands::{advance, shape};
use crate::features;
use crate::format::saga::Check;
use crate::gates::outcome::Answer;
use crate::gates::{check, keys, outcome};
use crate::progression::machine;
use crate::progression::machine::Progression;
use crate::progression::machine::{Mode, Next};
use crate::progression::types::Gate;
use crate::state::agents::Log;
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
    let mut next = None;
    advance_quietly(&name, None, &mut next)?;
    while let Some((name, logged)) = next.take() {
      advance_quietly(&name, Some(logged), &mut next)?;
    }
  }
  Ok(0)
}

fn advance_quietly(name: &str, chain: Option<bool>, next: &mut advance::Chained) -> Outcome {
  let guard = store::lock()?;
  let Ok((saga, loaded)) = store::load(name) else { return Ok(0) };
  let state = loaded;
  match Progression::new(&saga, state.clone()).next(Mode::Auto, crate::commands::decide::press_in_progress()) {
    Next::Review if chain.is_none() => return advance::advance_locked(guard, Some(String::from(name)), false),
    Next::Run => {}
    _ => return Ok(0),
  }
  let check = saga.chapter[state.at(&saga)].check.clone();
  let goal = saga.chapter[state.at(&saga)].goal.clone();
  let step = state.at(&saga) + 1;
  let counted = machine::place_of(&saga, state.at(&saga)).map(|(entry, inner)| (entry, inner, state.rejected() + 1));
  let target = advance::target_of(&saga, &state);
  let (id, launched, issued) = outcome::issue(name, state, Gate::Check, target, &check, None, true)?;
  store::write_state(name, &machine::marked_auto(issued))?;
  let log = match check {
    Check::Command { .. } => Log::begin(name, "check", step, &goal, None, counted, chain.unwrap_or(false)),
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
    return advance::settle(guard, name, &id, pid, answer, chain.unwrap_or(false) || matches!(check, Check::Command { .. }), Some(next));
  }
  if let Some(pid) = pid {
    runners::forget_runner(&guard, name, pid);
  }
  let stored = store::read_state(name)?;
  store::write_state(name, &crate::progression::machine::withdraw(stored))?;
  Ok(0)
}

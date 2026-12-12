use crate::Outcome;
use crate::commands::shape;
use crate::format::saga::Saga;
use crate::gates::outcome;
use crate::output::print;
use crate::state::types::{Finding, State};
use crate::state::{history, store};
use std::fs;

// The active step's open finding `number`, under the state lock the returned guard holds, for a resolve or a decline.
pub(crate) fn open_finding(chosen: Option<String>, number: &str) -> anyhow::Result<(fs::File, String, Saga, State, usize)> {
  let guard = store::lock()?;
  let Some(name) = shape::pick(chosen)? else {
    return Err(anyhow::Error::msg("no saga is in progress"));
  };
  let (saga, loaded) = store::load(&name)?;
  outcome::refuse_waiting(&name, &loaded)?;
  let state = loaded;
  outcome::refuse_running(&state)?;
  let wanted: usize = number.parse().map_err(|_| format!("{} is not a finding number", number)).map_err(anyhow::Error::msg)?;
  let Some(place) = wanted.checked_sub(1).filter(|place| *place < state.findings().len()) else {
    return Err(anyhow::anyhow!("the active step holds no finding {}", wanted));
  };
  if state.findings()[place].closed() {
    return Err(anyhow::anyhow!("finding {} is already closed", wanted));
  }
  Ok((guard, name, saga, state, place))
}

// Marks one of the active chapter's findings resolved, the worker's own record of fixing it.
pub(crate) fn resolve_finding(chosen: Option<String>, number: &str) -> Outcome {
  let (_guard, name, saga, state, place) = open_finding(chosen, number)?;
  let mut state = state;
  let Some(active) = state.active.as_mut() else { unreachable!("an open finding belongs to the active entry") };
  let findings = &mut active.findings;
  findings[place].resolved = true;
  let resolved = state;
  if resolved.findings().iter().all(Finding::closed) {
    history::record(&[format!("Findings cleared on step {}", resolved.at(&saga) + 1)]);
  }
  store::write_state(&name, &resolved)?;
  println!("resolved finding {}", place + 1);
  print::print_guide(&saga, &resolved, &name)?;
  Ok(0)
}

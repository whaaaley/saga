use crate::Outcome;
use crate::commands::shape;
use crate::format::saga::Saga;
use crate::gates::outcome;
use crate::output::message::{self, Message, Said};
use crate::output::print;
use crate::progression::machine;
use crate::progression::types::{Finding, State};
use crate::state::{history, store};
use std::fs;

pub(crate) fn open_finding(chosen: Option<String>, number: &str) -> anyhow::Result<(fs::File, String, Saga, State, usize)> {
  let guard = store::lock()?;
  let Some(name) = shape::pick(chosen)? else {
    return Err(anyhow::Error::msg("no saga is in progress"));
  };
  let (saga, loaded) = store::load_unchanged(&name)?;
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

pub(crate) fn resolve_finding(chosen: Option<String>, number: &str) -> Outcome {
  let (guard, name, saga, state, place) = open_finding(chosen, number)?;
  let resolved = machine::closed_finding(state, place, None);
  if resolved.findings().iter().all(Finding::closed) {
    history::record(&[format!("Findings cleared on step {}", resolved.at(&saga) + 1)]);
  }
  store::write_state(&name, &resolved)?;
  message::print(&Message::Said(Said::Resolved(place + 1)));
  if resolved.findings().iter().all(Finding::closed) {
    drop(guard);
    return crate::commands::go::go_on(&name);
  }
  print::print_guide(&saga, &resolved, &name)?;
  Ok(0)
}

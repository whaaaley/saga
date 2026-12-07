use crate::{Finding, Outcome, Saga, State, load, lock, pick, print_guide, record, refuse_running, refuse_selector, refuse_waiting, select, write_state};
use std::fs;

// The active step's open finding `number`, under the state lock the returned guard holds, for a resolve or a decline.
pub(crate) fn open_finding(chosen: Option<String>, selector: Option<&str>, number: &str) -> Result<(fs::File, String, Saga, State, usize), String> {
  let guard = lock()?;
  let Some(name) = pick(chosen)? else {
    refuse_selector(selector)?;
    return Err(String::from("no saga is in progress"));
  };
  let (saga, loaded) = load(&name)?;
  refuse_waiting(&name, &loaded)?;
  let state = select(&saga, loaded, selector)?;
  refuse_running(&state)?;
  let wanted: usize = number.parse().map_err(|_| format!("{} is not a finding number", number))?;
  let Some(place) = wanted.checked_sub(1).filter(|place| *place < state.findings.len()) else {
    return Err(format!("the active step holds no finding {}", wanted));
  };
  if state.findings[place].closed() {
    return Err(format!("finding {} is already closed", wanted));
  }
  Ok((guard, name, saga, state, place))
}

// Marks one of the active chapter's findings resolved, the worker's own record of fixing it.
pub(crate) fn resolve_finding(chosen: Option<String>, selector: Option<&str>, number: &str) -> Outcome {
  let (_guard, name, saga, state, place) = open_finding(chosen, selector, number)?;
  let mut findings = state.findings.clone();
  findings[place].resolved = true;
  let resolved = State { findings, ..state };
  if resolved.findings.iter().all(Finding::closed) {
    record(&[format!("Findings cleared on step {}", resolved.at + 1)]);
  }
  write_state(&name, &resolved)?;
  println!("resolved finding {}", place + 1);
  print_guide(&saga, &resolved, &name)?;
  Ok(0)
}

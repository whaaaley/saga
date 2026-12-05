use crate::*;

// Marks one of the active chapter's findings resolved, the worker's own record of fixing it.
pub(crate) fn resolve_finding(chosen: Option<String>, selector: Option<&str>, number: &str) -> Outcome {
  let _lock = lock()?;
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
  let findings = state
    .findings
    .iter()
    .enumerate()
    .map(|(index, finding)| Finding {
      resolved: finding.resolved || index == place,
      text: finding.text.clone(),
      declined: finding.declined.clone(),
    })
    .collect();
  let resolved = State { findings, ..state };
  write_state(&name, &resolved)?;
  println!("resolved finding {}", wanted);
  print_guide(&saga, &resolved, &name)?;
  Ok(0)
}

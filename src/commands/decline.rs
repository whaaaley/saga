use crate::*;

// Marks one of the active step's findings declined with the agent's reason, closing it unfixed.
pub(crate) fn decline_finding(chosen: Option<String>, selector: Option<&str>, number: &str, reason: &str) -> Outcome {
  let reason = reason.trim();
  if reason.is_empty() {
    return Err(String::from("a decline needs its reason"));
  }
  // The reason prints on the finding's own line, which the window reads one line at a time.
  if reason.chars().any(char::is_control) {
    return Err(String::from("a decline reason must be one line with no control characters"));
  }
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
  let mut findings = state.findings.clone();
  findings[place].declined = Some(String::from(reason));
  let declined = State { findings, ..state };
  write_state(&name, &declined)?;
  println!("declined finding {}", wanted);
  print_guide(&saga, &declined, &name)?;
  Ok(0)
}

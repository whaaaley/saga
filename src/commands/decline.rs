use crate::Outcome;
use crate::commands::resolve;
use crate::output::print;
use crate::state::types::{Finding, State};
use crate::state::{history, store};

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
  let (_guard, name, saga, state, place) = resolve::open_finding(chosen, selector, number)?;
  let mut findings = state.findings.clone();
  findings[place].declined = Some(String::from(reason));
  let declined = State { findings, ..state };
  if declined.findings.iter().all(Finding::closed) {
    history::record(&[format!("Findings cleared on step {}", declined.at + 1)]);
  }
  store::write_state(&name, &declined)?;
  println!("declined finding {}", place + 1);
  print::print_guide(&saga, &declined, &name)?;
  Ok(0)
}

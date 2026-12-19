use crate::Outcome;
use crate::commands::resolve;
use crate::output::message::{self, Message, Said};
use crate::output::print;
use crate::progression::machine;
use crate::progression::types::Finding;
use crate::state::{history, store};

pub(crate) fn decline_finding(chosen: Option<String>, number: &str, reason: &str) -> Outcome {
  let reason = reason.trim();
  if reason.is_empty() {
    return Err(anyhow::Error::msg("a decline needs its reason"));
  }
  if reason.chars().any(char::is_control) {
    return Err(anyhow::Error::msg("a decline reason must be one line with no control characters"));
  }
  let (guard, name, saga, state, place) = resolve::open_finding(chosen, number)?;
  let declined = machine::closed_finding(state, place, Some(reason));
  if declined.findings().iter().all(Finding::closed) {
    history::record(&[format!("Findings cleared on step {}", declined.at(&saga) + 1)]);
  }
  store::write_state(&name, &declined)?;
  message::print(&Message::Said(Said::Declined(place + 1)));
  if declined.findings().iter().all(Finding::closed) {
    drop(guard);
    return crate::commands::go::go_on(&name);
  }
  print::print_guide(&saga, &declined, &name)?;
  Ok(0)
}

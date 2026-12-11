use crate::Outcome;
use crate::gates::keys;
use crate::progression::progress;
use crate::state::store;
use crate::state::types::Attempt;

const NOT_STARTED_BY_SAGA: &str = "no saga run started this agent: saga starts builder and reviewer runs from agent_build and agent_review steps";

pub(crate) fn verify_run() -> Outcome {
  let token = std::env::var("SAGA_RUN_TOKEN").unwrap_or_default();
  let hash = keys::hash_key(&token);
  let issued = |name: &String| {
    let Ok(state) = store::read_state(name) else { return false };
    // A listed reviewer's token lives only until its answer is recorded, as a single run's ends with the attempt.
    let unanswered = |attempt: &Attempt| attempt.ballots.iter().filter(|ballot| ballot.answer.is_none()).filter_map(|ballot| ballot.token.clone()).collect::<Vec<String>>();
    let issued_to = |attempt: &Attempt| attempt.token.iter().cloned().chain(unanswered(attempt)).any(|token| token == hash);
    progress::actives(&state).iter().filter_map(|active| active.running.as_ref()).any(issued_to)
  };
  if !token.is_empty() && store::started()?.iter().any(issued) {
    return Ok(0);
  }
  eprintln!("{}", NOT_STARTED_BY_SAGA);
  Ok(2)
}

use crate::format::saga::Saga;
use crate::progression::{holding, progress};
use crate::state::types::{Active, Dropped, State};

// Drops a chapter's entries: a begun run makes active the earliest met entry, setting aside each user step it reaches, and
// finishes when nothing is left, while a run waiting to begin stays waiting; new holds are appended with no key.
pub(crate) fn drop_entries(saga: &Saga, state: State, ids: &[String], reason: &str) -> (State, Vec<(usize, String)>) {
  let waiting = state.waiting;
  let next = without_entries(state, ids, reason);
  if waiting {
    return (next, Vec::new());
  }
  let (held, held_steps) = holding::set_aside_user_steps(saga, progress::wake(saga, next));
  let finished = if held.active.iter().cloned().collect::<Vec<_>>().is_empty() && progress::next_met(saga, &held).is_none() {
    progress::finish(held)
  } else {
    held
  };
  (finished, held_steps)
}

// The state with a dropped chapter's entries recorded under the reason and every trace of their work removed.
fn without_entries(state: State, ids: &[String], reason: &str) -> State {
  let kept: Vec<Active> = state.active.iter().cloned().collect::<Vec<_>>().into_iter().filter(|active| !ids.contains(&active.entry)).collect();
  let mut dropped = state.dropped.clone();
  dropped.extend(ids.iter().map(|id| Dropped {
    id: id.clone(),
    reason: String::from(reason),
  }));
  let trimmed = State {
    passed: state.passed.iter().filter(|passed| !ids.contains(&passed.id)).cloned().collect(),
    held: state.held.iter().filter(|held| !ids.contains(&held.id)).cloned().collect(),
    rounds: state.rounds.iter().filter(|round| !ids.contains(&round.id)).cloned().collect(),
    kept: state.kept.iter().filter(|round| !ids.contains(&round.id)).cloned().collect(),
    paused: state.paused.iter().filter(|paused| !ids.contains(&paused.entry)).cloned().collect(),
    dropped,
    ..state
  };
  progress::with_active(trimmed, kept)
}

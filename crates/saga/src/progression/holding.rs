use crate::format::saga::Saga;
use crate::progression::progress;
use crate::state::types::{Held, State};
use crate::trust::pin;

// Sets the active chapter aside for the user, so advance moves past it rather than looping on it; the hold is appended
// last with no key, for the caller to file its request before writing the state.
pub(crate) fn set_aside(saga: &Saga, state: State, reason: String) -> State {
  let id = state.entry().clone().unwrap_or_default();
  let inner = state.inner().unwrap_or_default();
  let work = saga.entries.iter().position(|entry| entry.id == id).map(|entry| pin::fingerprint(saga, entry, inner + 1)).unwrap_or_default();
  let held = Held { id, inner, reason, work, ..Held::default() };
  let all = state.held.iter().cloned().chain(std::iter::once(held)).collect();
  State { held: all, ..state }
}

// Sets aside every user gate the state has made active, so its Accept and Reject show the moment it is reached and the
// agent only shows the user the work; it returns each held step's number and goal, each new hold appended with no key.
pub(crate) fn set_aside_user_steps(saga: &Saga, state: State) -> (State, Vec<(usize, String)>) {
  let mut state = state;
  let mut held_steps = Vec::new();
  while !state.complete() && state.fixing().is_none() && state.entry().is_some() && saga.chapter.get(state.at(saga)).is_some_and(|chapter| chapter.by_user) {
    held_steps.push((state.at(saga) + 1, saga.chapter[state.at(saga)].goal.clone()));
    let held = set_aside(saga, progress::record_rounds(progress::keep_findings(state)), String::from("by user"));
    let entry = saga.entries.iter().position(|found| Some(&found.id) == held.entry().as_ref()).unwrap_or_default();
    let inner = held.inner().unwrap_or_default();
    state = past_hold(saga, held, entry, inner);
  }
  (state, held_steps)
}

// Moves past a step just held at `inner` of entry `place`: the rest of its entry waits behind it, since the steps after a
// hold build on what it settles.
pub(crate) fn past_hold(saga: &Saga, held: State, place: usize, inner: usize) -> State {
  if inner + 1 >= saga.entries[place].count {
    return progress::step(saga, held);
  }
  progress::pause(saga, progress::cleared(held), progress::fresh_active(saga, place, inner + 1))
}

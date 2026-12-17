use crate::format::saga::Saga;
use crate::progression::progress;
use crate::progression::types::{Held, State};
use crate::trust::pin;

pub(crate) fn set_aside(saga: &Saga, state: State, reason: String) -> State {
  let id = state.entry().clone().unwrap_or_default();
  let inner = state.inner().unwrap_or_default();
  let work = saga.entries.iter().position(|entry| entry.id == id).map(|entry| pin::fingerprint(saga, entry, inner + 1)).unwrap_or_default();
  let held = Held { id, inner, reason, work, ..Held::default() };
  let all = state.held.iter().cloned().chain(std::iter::once(held)).collect();
  State { held: all, ..state }
}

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

pub(crate) fn past_hold(saga: &Saga, held: State, place: usize, inner: usize) -> State {
  if inner + 1 >= saga.entries[place].count {
    return progress::step(saga, held);
  }
  progress::pause(saga, progress::cleared(held), progress::fresh_active(saga, place, inner + 1))
}

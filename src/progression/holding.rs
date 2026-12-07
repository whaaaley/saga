use crate::format::saga::Saga;
use crate::progression::progress;
use crate::state::types::{Active, Held, State};
use crate::trust::pin;

// Sets the active chapter aside for the user, so advance moves past it rather than looping on it; the hold is appended
// last with no key, for the caller to file its request before writing the state.
pub(crate) fn set_aside(saga: &Saga, state: State, reason: String) -> State {
  let id = state.entry.clone().unwrap_or_default();
  let inner = state.inner.unwrap_or_default();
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
  while !state.complete && state.fixing.is_none() && state.entry.is_some() && saga.chapter.get(state.at).is_some_and(|chapter| chapter.by_user) {
    held_steps.push((state.at + 1, saga.chapter[state.at].goal.clone()));
    let held = set_aside(saga, progress::record_rounds(progress::keep_findings(state)), String::from("by user"));
    let entry = saga.entries.iter().position(|found| Some(&found.id) == held.entry.as_ref()).unwrap_or_default();
    let inner = held.inner.unwrap_or_default();
    state = past_hold(saga, held, entry, inner);
  }
  // A step opened beside a running review is held the same way, its entry's next step or the next met entry opening
  // in its place.
  let by_user = |other: &Active| other.fixing.is_none() && progress::index_of(saga, &other.entry, other.inner).is_some_and(|index| saga.chapter[index].by_user);
  let waiting = |state: &State| state.others.iter().position(by_user);
  while let Some(place) = waiting(&state) {
    let other = state.others.remove(place);
    let index = progress::index_of(saga, &other.entry, other.inner).unwrap_or_default();
    held_steps.push((index + 1, saga.chapter[index].goal.clone()));
    let held = Held {
      id: other.entry.clone(),
      inner: other.inner,
      reason: String::from("by user"),
      work: other.worked.clone(),
      ..Held::default()
    };
    state.held.push(held);
    let entry = saga.entries.iter().position(|found| found.id == other.entry).unwrap_or_default();
    if other.inner + 1 < saga.entries[entry].count {
      state.paused.push(progress::fresh_active(saga, entry, other.inner + 1));
      state.parked.push(other.entry.clone());
    } else {
      // A held entry counts as worked past, as `step` records it, so the next opening never picks it again.
      state.passed.push(progress::passed_entry(saga, entry));
    }
    state = progress::open_beside(saga, state);
  }
  (state, held_steps)
}

// Moves past a step just held at `inner` of entry `place`: the rest of its entry waits behind it, since the steps after a
// hold build on what it settles, while work needing the entry only by file order goes on past it, as past any held entry.
pub(crate) fn past_hold(saga: &Saga, held: State, place: usize, inner: usize) -> State {
  if inner + 1 >= saga.entries[place].count {
    return progress::step(saga, held);
  }
  let mut set_aside = progress::cleared(held);
  set_aside.parked.push(saga.entries[place].id.clone());
  progress::pause(saga, set_aside, progress::fresh_active(saga, place, inner + 1))
}

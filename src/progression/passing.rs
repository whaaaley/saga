use crate::*;

// Passes the active chapter, unlocking the next one and superseding what its entry resolves.
pub(crate) fn pass_active(saga: &Saga, state: State) -> Applied {
  let number = state.at + 1;
  let worked = record_rounds(keep_findings(state));
  let index = worked.at;
  let passed = wake(saga, supersede(saga, index, step(saga, worked)));
  let events = passed_events(number, &saga.chapter[index].goal, &passed);
  (passed, format!("passed step {}", number), events, 0, 0, false)
}

pub(crate) fn pass_held(saga: &Saga, state: State, place: usize) -> Applied {
  let index = held_index(saga, &state.held[place]);
  let record = state.held[place].clone();
  let held = without(&state.held, place);
  let passed = wake(saga, resume(saga, supersede(saga, index, State { held, ..state }), &record.id, record.inner));
  let events = passed_events(index + 1, &saga.chapter[index].goal, &passed);
  (passed, format!("passed step {}", index + 1), events, 0, 0, false)
}

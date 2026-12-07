use crate::{Applied, Saga, State, held_index, keep_findings, open_beside, passed_events, record_rounds, resume, step, supersede, wake, without};

// Passes the active chapter, unlocking the next one and superseding what its entry resolves.
pub(crate) fn pass_active(saga: &Saga, state: State) -> Applied {
  let number = state.at + 1;
  let worked = record_rounds(keep_findings(state));
  let index = worked.at;
  let passed = wake(saga, supersede(saga, index, step(saga, worked)));
  let events = passed_events(saga, index, &passed);
  (passed, format!("passed step {}", number), events, 0, 0, false)
}

pub(crate) fn pass_held(saga: &Saga, state: State, place: usize) -> Applied {
  let index = held_index(saga, &state.held[place]);
  let record = state.held[place].clone();
  let held = without(&state.held, place);
  let resumed = wake(saga, resume(saga, supersede(saga, index, State { held, ..state }), &record.id, record.inner));
  // An entry this pass newly unblocks opens beside the active work, up to the parallel limit, rather than waiting for it.
  let passed = open_beside(saga, resumed);
  let events = passed_events(saga, index, &passed);
  (passed, format!("passed step {}", index + 1), events, 0, 0, false)
}

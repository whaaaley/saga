use crate::format::saga::Saga;
use crate::gates::outcome::Applied;
use crate::progression::progress;
use crate::state::history;
use crate::state::types::State;

// Passes the active chapter, unlocking the next one and superseding what its entry resolves.
pub(crate) fn pass_active(saga: &Saga, state: State) -> Applied {
  let number = state.at + 1;
  let worked = progress::record_rounds(progress::keep_findings(state));
  let index = worked.at;
  let passed = progress::wake(saga, progress::supersede(saga, index, progress::step(saga, worked)));
  let events = history::passed_events(saga, index, &passed);
  (passed, format!("passed step {}", number), events, 0, 0, false)
}

pub(crate) fn pass_held(saga: &Saga, state: State, place: usize) -> Applied {
  let index = progress::held_index(saga, &state.held[place]);
  let record = state.held[place].clone();
  let held = progress::without(&state.held, place);
  let resumed = progress::wake(saga, progress::resume(saga, progress::supersede(saga, index, State { held, ..state }), &record.id, record.inner));
  // An entry this pass newly unblocks opens beside the active work, up to the parallel limit, rather than waiting for it.
  let passed = progress::open_beside(saga, resumed);
  let events = history::passed_events(saga, index, &passed);
  (passed, format!("passed step {}", index + 1), events, 0, 0, false)
}

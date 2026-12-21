use crate::format::saga::Saga;
use crate::gates::outcome::Applied;
use crate::progression::progress;
use crate::progression::types::{Signed, State};
use crate::state::history;

pub(crate) fn pass_active(saga: &Saga, state: State) -> Applied {
  let number = state.at(saga) + 1;
  let worked = progress::record_rounds(progress::keep_last_round(progress::keep_findings(state)));
  let index = worked.at(saga);
  let passed = progress::wake(saga, progress::step(saga, worked));
  let events = history::passed_events(saga, index, &passed);
  (passed, format!("passed step {}", number), events, 0, 0, false)
}

pub(crate) fn pass_held(saga: &Saga, state: State, place: usize) -> Applied {
  let index = progress::held_index(saga, &state.held[place]);
  let record = state.held[place].clone();
  let held = progress::without(&state.held, place);
  let mut signed: Vec<Signed> = state.signed.iter().filter(|kept| kept.id != record.id || kept.inner != record.inner).cloned().collect();
  signed.push(Signed {
    id: record.id.clone(),
    inner: record.inner,
    at: crate::gates::process::now_millis(),
  });
  let passed = progress::wake(saga, progress::resume(State { held, signed, ..state }, &record.id, record.inner));
  let events = history::passed_events(saga, index, &passed);
  (passed, format!("passed step {}", index + 1), events, 0, 0, false)
}

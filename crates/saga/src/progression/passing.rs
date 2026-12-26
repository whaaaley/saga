use crate::format::saga::Saga;
use crate::progression::machine::Applied;
use crate::progression::progress;
use crate::progression::types::{Signed, Skip, State};
use crate::state::history;

pub(crate) fn pass_active(saga: &Saga, state: State) -> Applied {
  let index = state.at(saga);
  let worked = progress::record_rounds(progress::keep_last_round(progress::keep_findings(state)));
  passed(saga, worked, index)
}

pub(crate) fn pass_answered(saga: &Saga, state: State) -> Applied {
  let index = state.at(saga);
  let (id, inner) = (state.entry().unwrap_or_default(), state.inner().unwrap_or_default());
  let mut worked = progress::record_rounds(progress::keep_findings(state));
  worked.signed.retain(|signed| signed.id != id || signed.inner != inner);
  worked.signed.push(Signed { id, inner, at: lib::process::now_millis() });
  passed(saga, worked, index)
}

pub(crate) fn skip_active(saga: &Saga, mut state: State) -> Applied {
  let index = state.at(saga);
  let (id, inner) = (state.entry().unwrap_or_default(), state.inner().unwrap_or_default());
  let (steps, run) = progress::pending(saga, &state).map_or((1, ""), |when| (when.steps, when.run.as_str()));
  let why = format!("nothing from: {}", run.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" "));
  state.skipped.extend((inner..inner + steps).map(|inner| Skip { id: id.clone(), inner, why: why.clone() }));
  let state = progress::past(saga, state, steps);
  let line = match steps {
    1 => format!("skipped step {}: {}", index + 1, why),
    _ => format!("skipped steps {} to {}: {}", index + 1, index + steps, why),
  };
  let events = history::skipped_events(saga, index..index + steps, &why, &state);
  Applied { state, line, events }
}

fn passed(saga: &Saga, worked: State, index: usize) -> Applied {
  let state = progress::past(saga, worked, 1);
  let events = history::passed_events(saga, index, &state);
  Applied {
    state,
    line: format!("passed step {}", index + 1),
    events,
  }
}

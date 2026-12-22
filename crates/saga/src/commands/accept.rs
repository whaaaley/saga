use crate::Outcome;
use crate::Pressed;
use crate::format::saga::Saga;
use crate::format::{ids, include};
use crate::gates::keys::Proposal;
use crate::gates::{keys, outcome};
use crate::output::message::{self, Message, Said};
use crate::output::print;
use crate::output::texts::{ACCEPT_HINT, NO_SAGA};
use crate::progression::machine;
use crate::progression::types::State;
use crate::requests::pin;
use crate::requests::stale::{self, Stale};
use crate::state::{agents, history, store};

struct Accepted {
  saga: Saga,
  state: State,
  written: Option<String>,
  removed: Vec<String>,
}

fn accepted(stored: State) -> anyhow::Result<Accepted> {
  let edited = include::read_saga(&stored.saga)?;
  if stored.shared.is_some() && ids::shared_text(&stored.saga)? != stored.shared {
    return Err(anyhow::anyhow!("{} is shared by every project: copy it into this project to edit it", stored.saga));
  }
  if let Some(refusal) = machine::disturbed(&edited, &stored).into_iter().next() {
    return Err(anyhow::Error::msg(refusal));
  }
  let removed = machine::removed(&edited, &stored);
  let written = ids::stamp(&stored.saga, &machine::known(&stored))?;
  let stamped = written.as_ref().map(|text| include::saga_from(&stored.saga, text)).transpose()?;
  let hash = pin::saga_hash(stamped.as_ref().unwrap_or(&edited));
  let kept = machine::accepted(&edited, stored, hash);
  machine::settle(&edited, kept.clone())?;
  let saga = stamped.unwrap_or(edited);
  let settled = machine::settle(&saga, kept)?;
  let state = machine::recorded(&saga, settled);
  Ok(Accepted { saga, state, written, removed })
}

pub(crate) fn accept(chosen: Option<String>) -> Outcome {
  let name = match chosen {
    Some(name) => {
      store::check_started(&name)?;
      name
    }
    None => match store::started()?.as_slice() {
      [only] => only.clone(),
      [] => return Err(anyhow::Error::msg(NO_SAGA)),
      several => return Err(anyhow::anyhow!("several sagas are started: {}; name one with --saga", several.join(", "))),
    },
  };
  let _lock = store::lock()?;
  let (said, code) = match keys::proposal(&name)? {
    Proposal::Changed { losses, .. } => accepted(store::read_state(&name)?).map(|_| (Said::ChangedSaga(losses), 1))?,
    Proposal::Broken { .. } => (Said::Broken(name.clone()), 1),
    Proposal::Clean => asked_end(&name).map_or((Said::NothingToAccept, 0), |said| (said, 1)),
  };
  message::print(&Message::Said(said));
  print::print_lines(print::hint_lines(ACCEPT_HINT));
  Ok(code)
}

fn asked_end(name: &str) -> Option<Said> {
  keys::pending_end_reason(name).map(Said::EndRequested)
}

pub(crate) fn decide_accept(name: &str, shown: &str, accept: bool) -> Pressed {
  let _lock = store::lock()?;
  store::check_started(name)?;
  let binding = match keys::proposal(name)? {
    Proposal::Clean => return Err(stale::stale(Stale::Shown, String::from("accept request is stale: nothing changed"))),
    Proposal::Changed { binding, .. } | Proposal::Broken { binding } => binding,
  };
  if binding != shown {
    return Err(stale::stale(Stale::Shown, String::from("accept request is stale: the saga changed again")));
  }
  if !accept {
    keys::retire_accept_request(name);
    message::print(&Message::Said(Said::KeptRefusal));
    return Ok(0);
  }
  let stored = store::read_state(name).map_err(|_| anyhow::anyhow!("state for {} is broken: the window's End removes it", name))?;
  outcome::refuse_any(&stored)?;
  let Accepted { saga, state, written, removed } = accepted(stored)?;
  if let Some(text) = written {
    store::write_file(&state.saga, &text)?;
  }
  let (state, held_steps, published) = keys::hold_user_gates(name, &saga, state);
  history::record(&keys::held_events(&held_steps));
  store::write_state(name, &state)?;
  agents::forget(name, &removed);
  keys::repair_or_warn(name, store::read_state(name)?);
  keys::retire_accept_request(name);
  message::print(&Message::Said(Said::AcceptedSaga));
  print::print_lines(keys::held_lines(&held_steps));
  print::print_lines(print::hint_lines(ACCEPT_HINT));
  published.then_some(0).ok_or_else(|| anyhow::Error::msg(keys::NO_KEY_FOLDER).into())
}

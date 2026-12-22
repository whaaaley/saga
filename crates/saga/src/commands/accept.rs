use crate::Outcome;
use crate::Pressed;
use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::keys::Proposal;
use crate::gates::{drop, keys, outcome};
use crate::output::message::{self, Message, Said};
use crate::output::print;
use crate::output::texts::{ACCEPT_HINT, NO_SAGA};
use crate::progression::machine;
use crate::progression::types::State;
use crate::state::store;
use crate::trust::pin;
use crate::trust::stale::{self, Stale};

pub(crate) fn accepted(saga: &Saga, stored: State) -> anyhow::Result<State> {
  let hash = pin::saga_hash(saga, &stored);
  let state = State { hash, ..machine::within(saga, stored) };
  machine::settle(saga, state.clone())?;
  Ok(state)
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
    Proposal::Changed { .. } => acceptable(&name).map(|_| (Said::ChangedSaga, 1))?,
    Proposal::Broken { .. } => (Said::Broken(name.clone()), 1),
    Proposal::Clean => asked_drop(&name)?.map_or((Said::NothingToAccept, 0), |said| (said, 1)),
  };
  message::print(&Message::Said(said));
  print::print_lines(print::hint_lines(ACCEPT_HINT));
  Ok(code)
}

fn acceptable(name: &str) -> anyhow::Result<State> {
  let stored = store::read_state(name)?;
  let saga = include::read_saga(&stored.saga)?;
  accepted(&saga, stored)
}

fn asked_drop(name: &str) -> anyhow::Result<Option<Said>> {
  let Some(reason) = keys::pending_drop_reason(name) else { return Ok(None) };
  Ok(Some(match drop::pending_drop_numbers(name).transpose()? {
    Some(mut chapters) => {
      chapters.sort_unstable();
      Said::ChapterDropRequested { chapters, reason }
    }
    None => Said::DropRequested(reason),
  }))
}

pub(crate) fn decide_accept(name: &str, shown: &str, accept: bool) -> Pressed {
  let _lock = store::lock()?;
  store::check_started(name)?;
  let binding = match keys::proposal(name)? {
    Proposal::Clean => return Err(stale::stale(Stale::Shown, String::from("accept request is stale: nothing changed"))),
    Proposal::Changed { binding } | Proposal::Broken { binding } => binding,
  };
  if binding != shown {
    return Err(stale::stale(Stale::Shown, String::from("accept request is stale: the saga changed again")));
  }
  if !accept {
    keys::retire_accept_request(name);
    message::print(&Message::Said(Said::KeptRefusal));
    return Ok(0);
  }
  let stored = store::read_state(name).map_err(|_| anyhow::anyhow!("state for {} is broken: the window's Drop removes it", name))?;
  outcome::refuse_any(&stored)?;
  let state = accepted(&include::read_saga(&stored.saga)?, stored)?;
  store::write_state(name, &state)?;
  keys::retire_accept_request(name);
  message::print(&Message::Said(Said::AcceptedSaga));
  print::print_lines(print::hint_lines(ACCEPT_HINT));
  Ok(0)
}

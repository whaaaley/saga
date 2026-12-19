use crate::Outcome;
use crate::Pressed;
use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::keys::{NO_KEY_FOLDER, Proposal};
use crate::gates::{drop, keys, outcome, review};
use crate::output::message::{self, Message, Said};
use crate::output::print;
use crate::output::texts::{ACCEPT_HINT, NO_SAGA};
use crate::progression::machine;
use crate::progression::types::State;
use crate::state::store;
use crate::trust::pin;
use crate::trust::stale::{self, Failure, Stale};

pub(crate) struct Accepted {
  pub(crate) state: State,
  pub(crate) changed: Vec<usize>,
  pub(crate) config: bool,
}

pub(crate) fn accepted(saga: &Saga, stored: &State, config: String) -> anyhow::Result<Accepted> {
  let mut changed = Vec::new();
  let mut passed = Vec::new();
  for record in &stored.passed {
    let Some(entry) = saga.entries.iter().position(|found| found.id == record.id) else {
      return Err(anyhow::anyhow!("{} no longer holds the passed entry {}; restore it", stored.saga, record.id));
    };
    let now = machine::passed_entry(saga, entry);
    if now.pins != record.pins {
      changed.push(entry);
    }
    passed.push(now);
  }
  let mut list = stored.active.iter().cloned().collect::<Vec<_>>();
  for active in list.iter_mut() {
    let Some(entry) = saga.entries.iter().position(|found| found.id == active.entry) else {
      return Err(anyhow::anyhow!("{} no longer holds the active entry {}; restore it", stored.saga, active.entry));
    };
    if active.inner >= saga.entries[entry].count {
      return Err(anyhow::anyhow!("{} now ends the active entry {} before its active step", stored.saga, active.entry));
    }
    let now = pin::fingerprint(saga, entry, active.inner + 1);
    if active.worked != now {
      changed.push(entry);
    }
    active.worked = now;
  }
  let config_changed = stored.config != config;
  let state = machine::with_active(
    machine::with_passed(
      State {
        config,
        reviewer: review::reviewer_command(),
        auto_accept: crate::features::auto_accept_always(),
        config_approval: crate::features::strict(),
        ..stored.clone()
      },
      passed,
    ),
    list,
  );
  machine::settle(saga, state.clone())?;
  Ok(Accepted { state, changed, config: config_changed })
}

pub(crate) fn proposal(name: &str) -> anyhow::Result<(Proposal, Option<(Saga, Accepted)>)> {
  let (own, snapshot) = own_proposal(name)?;
  let Proposal::Changed { binding } = own else { return Ok((own, snapshot)) };
  let peers = peer_proposals(name, &snapshot)?;
  Ok((Proposal::Changed { binding: group_binding(binding, &peers) }, snapshot))
}

pub(crate) type Peer = (String, String, String, State);

fn peer_proposals(name: &str, snapshot: &Option<(Saga, Accepted)>) -> anyhow::Result<Vec<Peer>> {
  let Some((_, found)) = snapshot else { return Ok(Vec::new()) };
  if !found.config {
    return Ok(Vec::new());
  }
  let mut peers = Vec::new();
  for peer in store::started().unwrap_or_default() {
    if peer == name {
      continue;
    }
    let Ok((Proposal::Changed { binding }, Some((_, shared)))) = own_proposal(&peer) else { continue };
    if !shared.config || shared.state.config != found.state.config {
      continue;
    }
    let state = config_part(&peer, shared)?;
    let run = state.run.to_string();
    peers.push((peer, run, binding, state));
  }
  Ok(peers)
}

fn config_part(name: &str, found: Accepted) -> anyhow::Result<State> {
  if found.changed.is_empty() {
    return Ok(found.state);
  }
  let stored = store::read_state(name)?;
  Ok(State {
    config: found.state.config,
    reviewer: found.state.reviewer,
    auto_accept: found.state.auto_accept,
    config_approval: found.state.config_approval,
    ..stored
  })
}

fn group_binding(binding: String, peers: &[Peer]) -> String {
  if peers.is_empty() {
    return binding;
  }
  let mut fields = vec![binding];
  for (peer, run, bound, _) in peers {
    fields.extend([peer.clone(), run.clone(), bound.clone()]);
  }
  pin::hash_fields(&fields)
}

fn own_proposal(name: &str) -> anyhow::Result<(Proposal, Option<(Saga, Accepted)>)> {
  own_proposal_under(name, review::config_fingerprint())
}

fn own_proposal_under(name: &str, config: String) -> anyhow::Result<(Proposal, Option<(Saga, Accepted)>)> {
  let Ok(stored) = store::read_state(name) else {
    return Ok((Proposal::Broken { binding: keys::broken_binding(name)? }, None));
  };
  let saga = include::read_saga(&stored.saga)?;
  if stored.waiting || (stored.config == config && machine::settle(&saga, stored.clone()).is_ok()) {
    return Ok((Proposal::Clean, None));
  }
  let found = accepted(&saga, &stored, config)?;
  let mut fields = vec![String::from("accept"), String::from(name), stored.run.to_string(), found.state.config.clone()];
  fields.extend(found.state.passed.iter().map(|record| format!("{} {}", record.id, record.pins.join(" "))));
  fields.extend(found.state.active.iter().cloned().collect::<Vec<_>>().iter().map(|active| format!("{} {}", active.entry, active.worked)));
  Ok((Proposal::Changed { binding: pin::hash_fields(&fields) }, Some((saga, found))))
}

pub(crate) fn config_target(name: &str) -> Option<String> {
  config_target_under(name, review::config_fingerprint())
}

fn config_target_under(name: &str, config: String) -> Option<String> {
  match own_proposal_under(name, config).ok()? {
    (Proposal::Changed { .. }, Some((_, found))) if found.config => Some(found.state.config),
    _ => None,
  }
}

pub(crate) fn config_owner(started: &[String], fingerprint: &str) -> anyhow::Result<Option<String>> {
  let _lock = store::lock()?;
  Ok(started.iter().find(|name| config_target_under(name, String::from(fingerprint)).as_deref() == Some(fingerprint)).cloned())
}

pub(crate) fn config_peers(name: &str, now: &str) -> Vec<String> {
  let started = store::started().unwrap_or_default();
  started.into_iter().filter(|other| other != name && config_target(other).as_deref() == Some(now)).collect()
}

pub(crate) fn authorize_discard(name: &str) -> anyhow::Result<()> {
  match proposal(name)?.0 {
    Proposal::Clean => Ok(()),
    Proposal::Changed { .. } | Proposal::Broken { .. } => Err(anyhow::anyhow!("{} changed outside saga: the user drops it in the window first", name)),
  }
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
  accept_with(&name, None).map_err(String::from).map_err(anyhow::Error::msg)
}

pub(crate) fn accept_change(name: &str, hash: &str) -> Pressed {
  store::check_started(name)?;
  accept_with(name, Some(hash))
}

fn accept_with(name: &str, key: Option<&str>) -> Pressed {
  let _lock = store::lock()?;
  let name = String::from(name);
  let yes = key.is_some();
  let (proposed, snapshot) = own_proposal(&name)?;
  let peers = peer_proposals(&name, &snapshot)?;
  let proposed = match proposed {
    Proposal::Changed { binding } => Proposal::Changed { binding: group_binding(binding, &peers) },
    other => other,
  };
  let binding = match proposed {
    Proposal::Clean => {
      if let Some(reason) = keys::pending_drop_reason(&name) {
        match drop::pending_drop_numbers(&name).transpose()? {
          Some(mut chapters) => {
            chapters.sort_unstable();
            message::print(&Message::Said(Said::ChapterDropRequested { chapters, reason }));
          }
          None => message::print(&Message::Said(Said::DropRequested(reason))),
        }
        print::print_lines(print::hint_lines(ACCEPT_HINT));
        return Ok(1);
      }
      if yes {
        return Err(stale::stale(Stale::Shown, String::from("accept request is stale: nothing changed")));
      }
      message::print(&Message::Said(Said::NothingToAccept));
      print::print_lines(print::hint_lines(ACCEPT_HINT));
      return Ok(0);
    }
    Proposal::Broken { binding } => {
      if yes {
        return Err(anyhow::anyhow!("state for {} is broken: the window's Accept drops it", name).into());
      }
      keys::publish_accept_key(&name, &binding)?;
      message::print(&Message::Said(Said::Broken(name.clone())));
      print::print_lines(print::hint_lines(ACCEPT_HINT));
      return Ok(1);
    }
    Proposal::Changed { binding } => binding,
  };
  let Some((saga, found)) = snapshot else { return Err(Failure::from("nothing to accept")) };
  for (_, _, _, state) in &peers {
    outcome::refuse_any(state)?;
  }
  outcome::refuse_any(&found.state)?;
  let stored = store::read_state(&name).ok();
  let stored_reviewer = stored.as_ref().map(|state| state.reviewer.clone()).unwrap_or_default();
  let stored_map = stored.map(|state| state.auto_accept).unwrap_or_default();
  let map = found.state.auto_accept.clone();
  let reviewer = found.state.reviewer.clone();
  let config_changed = found.config;
  let (changed, recorded) = if peers.is_empty() { (found.changed.clone(), found.state) } else { (Vec::new(), config_part(&name, found)?) };

  let word = if yes { "accepted" } else { "changed" };
  let mut keyless = false;
  match key {
    Some(key) => {
      keys::take_accept_key(&name, key, &binding)?;
      let mut rekeyed = recorded;
      let rekey = if peers.is_empty() { machine::holds_mut(&mut rekeyed).collect() } else { Vec::new() };
      for held in rekey {
        let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else { continue };
        let work = pin::fingerprint(&saga, entry, held.inner + 1);
        if work != held.work {
          held.work = work;
          keyless |= !keys::publish_key(&name, &saga, held);
        }
      }
      store::write_state(&name, &rekeyed)?;
      keys::retire_accept_key(&name);
      for (peer, _, _, state) in &peers {
        store::write_state(peer, state)?;
        keys::retire_accept_key(peer);
      }
    }
    None => keys::publish_accept_key(&name, &binding)?,
  }
  for entry in changed {
    let first = saga.entries[entry].first;
    message::print(&Message::Said(Said::Entry {
      word: String::from(word),
      number: first + 1,
      goal: saga.chapter[first].goal.clone(),
    }));
  }
  if config_changed && yes {
    message::print(&Message::Said(Said::AcceptedConfig));
  }
  let map_changed = stored_map != map;
  if config_changed && !yes && map_changed {
    let shown = |lines: &str| {
      if lines.is_empty() {
        String::from("none")
      } else {
        lines.lines().map(|line| line.escape_debug().to_string()).collect::<Vec<_>>().join(", ")
      }
    };
    message::print(&Message::Said(Said::ChangedConfig {
      key: String::from("saga-window.auto_accept"),
      was: shown(&stored_map),
      now: shown(&map),
    }));
  }
  if config_changed && !yes {
    message::print(&Message::Said(Said::ChangedConfig {
      key: String::from("saga.hooks.review"),
      was: stored_reviewer.escape_debug().to_string(),
      now: reviewer.escape_debug().to_string(),
    }));
  }
  print::print_lines(print::hint_lines(ACCEPT_HINT));
  if keyless {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER).into());
  }
  Ok(if yes { 0 } else { 1 })
}

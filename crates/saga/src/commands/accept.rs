use crate::Outcome;
use crate::Pressed;
use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::keys::{NO_KEY_FOLDER, Proposal};
use crate::gates::{drop, keys, outcome, review};
use crate::output::print;
use crate::output::texts::{ACCEPT_HINT, NO_SAGA};
use crate::progression::progress;
use crate::state::store;
use crate::state::types::State;
use crate::trust::pin;
use crate::trust::stale::{self, Failure, Stale};

// The state an Accept records for a saga whose work changed, the entries that changed, and whether the tools config
// changed, or the refusal an edit no Accept can record exits with.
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
    let now = progress::passed_entry(saga, entry);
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
  let state = progress::with_active(
    State {
      passed,
      config,
      reviewer: review::reviewer_command(),
      auto_accept: crate::features::auto_accept_always(),
      ..stored.clone()
    },
    list,
  );
  progress::settle(saga, state.clone())?;
  Ok(Accepted { state, changed, config: config_changed })
}

// What an Accept would approve for `name`, read without trusting a state that fails its seal, with the state it would
// record, both from one read of the state, the saga and the tools config, so a key binds exactly what it writes.
pub(crate) fn proposal(name: &str) -> anyhow::Result<(Proposal, Option<(Saga, Accepted)>)> {
  let (own, snapshot) = own_proposal(name)?;
  let Proposal::Changed { binding } = own else { return Ok((own, snapshot)) };
  let peers = peer_proposals(name, &snapshot)?;
  Ok((Proposal::Changed { binding: group_binding(binding, &peers) }, snapshot))
}

// Each other saga one config edit alone also changed, by name, run, binding and the state its Accept writes.
pub(crate) type Peer = (String, String, String, State);

fn peer_proposals(name: &str, snapshot: &Option<(Saga, Accepted)>) -> anyhow::Result<Vec<Peer>> {
  let Some((_, found)) = snapshot else { return Ok(Vec::new()) };
  if !found.config {
    return Ok(Vec::new());
  }
  let mut peers = Vec::new();
  // One read of each saga decides both whether it joins and what its Accept writes.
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

// The state a shared config Accept writes for `name`: the whole change when the config is all that moved, else only
// the config, so its step edits keep a request of their own once the config is recorded.
fn config_part(name: &str, found: Accepted) -> anyhow::Result<State> {
  if found.changed.is_empty() {
    return Ok(found.state);
  }
  let stored = store::read_state(name)?;
  Ok(State {
    config: found.state.config,
    reviewer: found.state.reviewer,
    auto_accept: found.state.auto_accept,
    ..stored
  })
}

// A request covering other sagas binds each by name, run and change, so a press opens only the group it showed.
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

// What an Accept would approve for `name` alone, leaving out any saga one config edit also changed.
fn own_proposal(name: &str) -> anyhow::Result<(Proposal, Option<(Saga, Accepted)>)> {
  let Ok(stored) = store::read_state(name) else {
    return Ok((Proposal::Broken { binding: keys::broken_binding(name)? }, None));
  };
  let saga = include::read_saga(&stored.saga)?;
  let config = review::config_fingerprint();
  // An edit the saga takes without an Accept, as steps appended to a worked-past entry are, leaves nothing to approve.
  // An unbegun run has worked nothing, and its Begin approves the saga and tools config as they then stand.
  if stored.waiting || (stored.config == config && progress::settle(&saga, stored.clone()).is_ok()) {
    return Ok((Proposal::Clean, None));
  }
  let found = accepted(&saga, &stored, config)?;
  let mut fields = vec![String::from("accept"), String::from(name), stored.run.to_string(), found.state.config.clone()];
  fields.extend(found.state.passed.iter().map(|record| format!("{} {}", record.id, record.pins.join(" "))));
  fields.extend(found.state.active.iter().cloned().collect::<Vec<_>>().iter().map(|active| format!("{} {}", active.entry, active.worked)));
  Ok((Proposal::Changed { binding: pin::hash_fields(&fields) }, Some((saga, found))))
}

// The tools config pin an Accept would record for `name` when the config moved, so every saga one config edit moved
// shares one request for it.
pub(crate) fn config_target(name: &str) -> Option<String> {
  match own_proposal(name).ok()? {
    (Proposal::Changed { .. }, Some((_, found))) if found.config => Some(found.state.config),
    _ => None,
  }
}

// Every other started saga whose tools config moved to the one pinned as `now`.
pub(crate) fn config_peers(name: &str, now: &str) -> Vec<String> {
  let started = store::started().unwrap_or_default();
  started.into_iter().filter(|other| other != name && config_target(other).as_deref() == Some(now)).collect()
}

// Refuses a restart of `name` that would discard a change the user has not accepted.
pub(crate) fn authorize_discard(name: &str) -> anyhow::Result<()> {
  match proposal(name)?.0 {
    Proposal::Clean => Ok(()),
    Proposal::Changed { .. } | Proposal::Broken { .. } => Err(anyhow::anyhow!("{} changed outside saga: the user drops it in the window first", name)),
  }
}

// The preview: lists what changed and files the accept request the window shows, writing no state.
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

// The window's Accept on `name`'s accept request, recording the change the request showed.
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
            println!("chapter drop requested: {}: {}", chapters.iter().map(usize::to_string).collect::<Vec<_>>().join(", "), reason);
          }
          None => println!("drop requested: {}", reason),
        }
        print::print_lines(print::hint_lines(ACCEPT_HINT));
        return Ok(1);
      }
      if yes {
        return Err(stale::stale(Stale::Shown, String::from("accept request is stale: nothing changed")));
      }
      println!("nothing to accept");
      print::print_lines(print::hint_lines(ACCEPT_HINT));
      return Ok(0);
    }
    Proposal::Broken { binding } => {
      if yes {
        return Err(anyhow::anyhow!("state for {} is broken: the window's Accept drops it", name).into());
      }
      keys::publish_accept_key(&name, &binding)?;
      println!("broken {}: drop and start again", name);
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
  // A config edit shared with other sagas is accepted alone, each saga's step edits keeping a request of their own.
  let (changed, recorded) = if peers.is_empty() { (found.changed.clone(), found.state) } else { (Vec::new(), config_part(&name, found)?) };

  let word = if yes { "accepted" } else { "changed" };
  let mut keyless = false;
  match key {
    Some(key) => {
      keys::take_accept_key(&name, key, &binding)?;
      // A held chapter whose own work changed gets a fresh key, so a press from an old window cannot pass the new work.
      let mut rekeyed = recorded;
      // A shared config write records no step work, so it leaves every sign-off on the work it was shown.
      let rekey = if peers.is_empty() { rekeyed.held.iter_mut().collect() } else { Vec::new() };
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
    println!("{} {}. {}", word, first + 1, saga.chapter[first].goal);
  }
  if config_changed && yes {
    println!("accepted tools.config.json");
  }
  let map_changed = stored_map != map;
  if config_changed && !yes && map_changed {
    // Escaped, so no character in a key can disguise the map the user approves.
    let shown = |lines: &str| {
      if lines.is_empty() {
        String::from("none")
      } else {
        lines.lines().map(|line| line.escape_debug().to_string()).collect::<Vec<_>>().join(", ")
      }
    };
    println!("changed tools.config.json: saga-window.auto_accept");
    println!("was: {}", shown(&stored_map));
    println!("now: {}", shown(&map));
  }
  // The reviewer lines show on every config change, since a changed reviewer script keeps its command text the same.
  if config_changed && !yes {
    println!("changed tools.config.json: saga.agent_review");
    // Escaped, so a newline in a command cannot split its line and hide the rest of it from the dialog.
    println!("was: {}", stored_reviewer.escape_debug());
    println!("now: {}", reviewer.escape_debug());
  }
  print::print_lines(print::hint_lines(ACCEPT_HINT));
  if keyless {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER).into());
  }
  Ok(if yes { 0 } else { 1 })
}

use crate::{
  ACCEPT_HINT, NO_KEY_FOLDER, NO_SAGA, Outcome, Proposal, Saga, State, actives, broken_binding, check_started, config_fingerprint, fingerprint, hash_fields, hint_lines, lock, passed_entry, pending_drop_number, pending_drop_reason,
  pending_park, print_lines, publish_accept_key, publish_key, read_saga, read_state, refuse_any, retire_accept_key, reviewer_command, settle, started, take_accept_key, with_actives, write_state,
};

// The state an Accept records for a saga whose work changed, the entries that changed, and whether the tools config
// changed, or the refusal an edit no Accept can record exits with.
pub(crate) struct Accepted {
  pub(crate) state: State,
  pub(crate) changed: Vec<usize>,
  pub(crate) config: bool,
}

pub(crate) fn accepted(saga: &Saga, stored: &State, config: String) -> Result<Accepted, String> {
  let mut changed = Vec::new();
  let mut passed = Vec::new();
  for record in &stored.passed {
    let Some(entry) = saga.entries.iter().position(|found| found.id == record.id) else {
      return Err(format!("{} no longer holds the passed entry {}; restore it", stored.saga, record.id));
    };
    let now = passed_entry(saga, entry);
    if now.pins != record.pins {
      changed.push(entry);
    }
    passed.push(now);
  }
  let mut list = actives(stored);
  for active in list.iter_mut() {
    let Some(entry) = saga.entries.iter().position(|found| found.id == active.entry) else {
      return Err(format!("{} no longer holds the active entry {}; restore it", stored.saga, active.entry));
    };
    if active.inner >= saga.entries[entry].count {
      return Err(format!("{} now ends the active entry {} before its active step", stored.saga, active.entry));
    }
    let now = fingerprint(saga, entry, active.inner + 1);
    if active.worked != now {
      changed.push(entry);
    }
    active.worked = now;
  }
  let config_changed = stored.config != config;
  let state = with_actives(
    State {
      passed,
      config,
      reviewer: reviewer_command(),
      ..stored.clone()
    },
    list,
  );
  settle(saga, state.clone())?;
  Ok(Accepted { state, changed, config: config_changed })
}

// What an Accept would approve for `name`, read without trusting a state that fails its seal, with the state it would
// record, both from one read of the state, the saga and the tools config, so a key binds exactly what it writes.
pub(crate) fn proposal(name: &str) -> Result<(Proposal, Option<(Saga, Accepted)>), String> {
  let Ok(stored) = read_state(name) else { return Ok((Proposal::Broken { binding: broken_binding(name)? }, None)) };
  let saga = read_saga(&stored.saga)?;
  let config = config_fingerprint();
  // An edit the saga takes without an Accept, as steps appended to a worked-past entry are, leaves nothing to approve.
  // An unbegun run has worked nothing, and its Begin approves the saga and tools config as they then stand.
  if stored.waiting || (stored.config == config && settle(&saga, stored.clone()).is_ok()) {
    return Ok((Proposal::Clean, None));
  }
  let found = accepted(&saga, &stored, config)?;
  let mut fields = vec![String::from("accept"), String::from(name), stored.run.to_string(), found.state.config.clone()];
  fields.extend(found.state.passed.iter().map(|record| format!("{} {}", record.id, record.pins.join(" "))));
  fields.extend(actives(&found.state).iter().map(|active| format!("{} {}", active.entry, active.worked)));
  Ok((Proposal::Changed { binding: hash_fields(&fields) }, Some((saga, found))))
}

// Refuses a restart of `name` that would discard a change the user has not accepted.
pub(crate) fn authorize_discard(name: &str) -> Result<(), String> {
  match proposal(name)?.0 {
    Proposal::Clean => Ok(()),
    Proposal::Changed { .. } | Proposal::Broken { .. } => Err(format!("{} changed outside saga: the user drops it in the window first", name)),
  }
}

// The preview: lists what changed and files the accept request the window shows, writing no state.
pub(crate) fn accept(chosen: Option<String>) -> Outcome {
  let name = match chosen {
    Some(name) => {
      check_started(&name)?;
      name
    }
    None => match started()?.as_slice() {
      [only] => only.clone(),
      [] => return Err(String::from(NO_SAGA)),
      several => return Err(format!("several sagas are started: {}; name one with --saga", several.join(", "))),
    },
  };
  accept_with(&name, None)
}

// The window's Accept on `name`'s accept request, recording the change the request showed.
pub(crate) fn accept_change(name: &str, hash: &str) -> Outcome {
  check_started(name)?;
  accept_with(name, Some(hash))
}

fn accept_with(name: &str, key: Option<&str>) -> Outcome {
  let _lock = lock()?;
  let name = String::from(name);
  let yes = key.is_some();
  let (proposed, snapshot) = proposal(&name)?;
  let binding = match proposed {
    Proposal::Clean => {
      if let Some(reason) = pending_drop_reason(&name) {
        match pending_drop_number(&name).transpose()? {
          Some(chapter) => println!("chapter drop requested: {}: {}", chapter, reason),
          None => println!("drop requested: {}", reason),
        }
        print_lines(hint_lines(ACCEPT_HINT, &[]));
        return Ok(1);
      }
      if let Some((number, reason)) = pending_park(&name) {
        println!("park requested: {}: {}", number, reason);
        print_lines(hint_lines(ACCEPT_HINT, &[]));
        return Ok(1);
      }
      if yes {
        return Err(String::from("accept request is stale: nothing changed"));
      }
      println!("nothing to accept");
      print_lines(hint_lines(ACCEPT_HINT, &[]));
      return Ok(0);
    }
    Proposal::Broken { binding } => {
      if yes {
        return Err(format!("state for {} is broken: the window's Accept drops it", name));
      }
      publish_accept_key(&name, &binding)?;
      println!("broken {}: drop and start again", name);
      print_lines(hint_lines(ACCEPT_HINT, &[]));
      return Ok(1);
    }
    Proposal::Changed { binding } => binding,
  };
  let Some((saga, found)) = snapshot else { return Err(String::from("nothing to accept")) };
  refuse_any(&found.state)?;
  let stored_reviewer = read_state(&name).map(|state| state.reviewer).unwrap_or_default();
  let reviewer = found.state.reviewer.clone();

  let word = if yes { "accepted" } else { "changed" };
  let mut keyless = false;
  match key {
    Some(key) => {
      take_accept_key(&name, key, &binding)?;
      // A held chapter whose own work changed gets a fresh key, so a press from an old window cannot pass the new work.
      let mut rekeyed = found.state;
      for held in rekeyed.held.iter_mut() {
        let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else { continue };
        let work = fingerprint(&saga, entry, held.inner + 1);
        if work != held.work {
          held.work = work;
          keyless |= !publish_key(&name, &saga, held);
        }
      }
      write_state(&name, &rekeyed)?;
      retire_accept_key(&name);
    }
    None => publish_accept_key(&name, &binding)?,
  }
  for entry in found.changed {
    let first = saga.entries[entry].first;
    println!("{} {}. {}", word, first + 1, saga.chapter[first].goal);
  }
  if found.config && yes {
    println!("accepted tools.config.json");
  }
  if found.config && !yes {
    println!("changed tools.config.json: saga.agent_review");
    // A run started before saga recorded the reviewer command has none to show.
    let was = if stored_reviewer.is_empty() { "not recorded when this run began" } else { &stored_reviewer };
    // Escaped, so a newline in a command cannot split its line and hide the rest of it from the dialog.
    println!("was: {}", was.escape_debug());
    println!("now: {}", reviewer.escape_debug());
  }
  print_lines(hint_lines(ACCEPT_HINT, &[]));
  if keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(if yes { 0 } else { 1 })
}

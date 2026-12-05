use crate::*;

// The flags `accept` takes after its command word and any `--saga`, in any order.
pub(crate) struct AcceptFlags {
  pub(crate) yes: bool,
  pub(crate) key: Option<String>,
  pub(crate) run: Option<String>,
}

pub(crate) fn accept_flags(words: &[&str]) -> Option<AcceptFlags> {
  let mut flags = AcceptFlags { yes: false, key: None, run: None };
  let mut rest = words.iter();
  while let Some(word) = rest.next() {
    match *word {
      "--yes" if !flags.yes => flags.yes = true,
      "--key" if flags.key.is_none() => flags.key = Some(rest.next()?.to_string()),
      "--run" if flags.run.is_none() => flags.run = Some(rest.next()?.to_string()),
      _ => return None,
    }
  }
  // A key or a run only says which change or run a `--yes` records.
  if !flags.yes && (flags.key.is_some() || flags.run.is_some()) {
    return None;
  }
  Some(flags)
}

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
    if now.fingerprint != record.fingerprint {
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
  let state = with_actives(State { passed, config, ..stored.clone() }, list);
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
  fields.extend(found.state.passed.iter().map(|record| format!("{} {}", record.id, record.fingerprint)));
  fields.extend(actives(&found.state).iter().map(|active| format!("{} {}", active.entry, active.worked)));
  Ok((Proposal::Changed { binding: hash_fields(&fields) }, Some((saga, found))))
}

// Refuses a drop or a restart of `name` that would discard a change the user has not accepted, unless `key` is the
// window's key for exactly that change.
pub(crate) fn authorize_discard(name: &str, key: Option<&str>) -> Result<(), String> {
  let binding = match proposal(name)?.0 {
    Proposal::Clean => return Ok(()),
    Proposal::Changed { binding } | Proposal::Broken { binding } => binding,
  };
  let Some(key) = key else {
    return Err(format!("{} changed since the user last accepted it: discarding it takes the window's Accept", name));
  };
  take_accept_key(name, key, &binding)
}

pub(crate) fn accept(chosen: Option<String>, flags: AcceptFlags) -> Outcome {
  let _lock = lock()?;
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
  if flags.yes && flags.key.is_none() {
    return Err(String::from(ACCEPT_TAKES_KEY));
  }
  let (proposed, snapshot) = proposal(&name)?;
  let binding = match proposed {
    Proposal::Clean => {
      check_run(&name, flags.run.as_deref())?;
      if let Some(reason) = pending_drop_reason(&name) {
        match pending_drop_chapter(&name) {
          Some(chapter) => println!("chapter drop requested: {}: {}", chapter, reason),
          None => println!("drop requested: {}", reason),
        }
        print_lines(hint_lines(ACCEPT_HINT, &[]));
        return Ok(1);
      }
      println!("nothing to accept");
      print_lines(hint_lines(ACCEPT_HINT, &[]));
      return Ok(0);
    }
    Proposal::Broken { binding } => {
      if flags.yes {
        return Err(format!("state for {} is broken: the window's Accept drops it", name));
      }
      publish_accept_key(&name, &binding)?;
      println!("broken {}: drop and start again", name);
      print_lines(hint_lines(ACCEPT_HINT, &[]));
      return Ok(1);
    }
    Proposal::Changed { binding } => binding,
  };
  check_run(&name, flags.run.as_deref())?;
  let Some((saga, found)) = snapshot else { return Err(String::from("nothing to accept")) };
  refuse_any(&found.state)?;

  let word = if flags.yes { "accepted" } else { "changed" };
  let mut keyless = false;
  match &flags.key {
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
    }
    None => publish_accept_key(&name, &binding)?,
  }
  for entry in found.changed {
    let first = saga.entries[entry].first;
    println!("{} {}. {}", word, first + 1, saga.chapter[first].goal);
  }
  if found.config {
    println!("{} tools.config.json", word);
  }
  print_lines(hint_lines(ACCEPT_HINT, &[]));
  if keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(if flags.yes { 0 } else { 1 })
}

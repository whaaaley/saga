use crate::*;

pub(crate) fn drop_saga(name: &str, force: bool, run: Option<&str>, key: Option<&str>) -> Outcome {
  let _lock = lock()?;
  check_started(name)?;
  // A broken state vouches for no run, so its recovery key's binding to its exact bytes stands in for the run id.
  if let Proposal::Broken { binding } = proposal(name)?.0 {
    if !force {
      return Err(format!("state for {} is broken: drop it with --force and the window's key", name));
    }
    let Some(key) = key else { return Err(format!("state for {} is broken: dropping it takes the window's Accept", name)) };
    take_accept_key(name, key, &binding)?;
  } else {
    check_run(name, run)?;
    refuse_any(&read_state(name)?)?;
    if !force && lifecycle(&load(name)?.1) != Lifecycle::Complete {
      return Err(format!("{} is not complete; finish it or drop it with --force", name));
    }
    authorize_discard(name, key)?;
  }
  stop_runners(name);
  fs::remove_file(state_path(name)).map_err(|error| format!("cannot remove {}: {}", state_path(name), error))?;
  retire_keys(name);
  retire_accept_key(name);
  match fs::remove_file(history_path(name)) {
    Err(error) if error.kind() != std::io::ErrorKind::NotFound => warn(format!("cannot remove {}: {}", history_path(name), error)),
    _ => {}
  }
  println!("dropped {}", name);
  print_lines(hint_lines("saga current prints the active step's goal and next step", &[]));
  Ok(0)
}

pub(crate) fn add(chosen: Option<String>, side: &str, number: &str, table: &str) -> Outcome {
  let after = side_of(side)?;
  let parsed: toml_edit::DocumentMut = format!("entry = {}", table).parse().map_err(|error| format!("`{}` is not a TOML inline table: {}", table, error))?;
  let Some(inline) = parsed["entry"].as_inline_table() else {
    return Err(format!("`{}` is not a TOML inline table, such as '{{ goal = \"...\", check = {{ kind = \"verdict\" }} }}'", table));
  };
  let added = inline.clone().into_table();
  let code = reshape(chosen, &[number], |saga, _, tables| {
    let target = entry_of(saga, number)?;
    let position = if after { target + 1 } else { target };
    let mut entry = added.clone();
    entry.insert("id", toml_edit::value(unused_id(&tables)));
    let mut reshaped = tables;
    reshaped.insert(position, entry);
    Ok(reshaped)
  })?;
  print_lines(hint_lines(EDITED, &[String::from(NO_DODGE)]));
  Ok(code)
}

pub(crate) fn move_entry(chosen: Option<String>, number: &str, side: &str, target: &str) -> Outcome {
  let after = side_of(side)?;
  let code = reshape(chosen, &[number, target], |saga, state, tables| {
    let source = entry_of(saga, number)?;
    let destination = entry_of(saga, target)?;
    if is_worked_past(state, &saga.entries[source].id) {
      return Err(format!("step {} has passed, so its entry stays where it was worked", number));
    }
    if is_active(state, &saga.entries[source].id) {
      return Err(format!("step {} is in an active entry, which stays where the agent is working", number));
    }
    let beside = if after { destination + 1 } else { destination };
    // Taking the entry out first shifts every later place down by one.
    let position = if source < beside { beside - 1 } else { beside };
    let mut reshaped = tables;
    let moved = reshaped.remove(source);
    reshaped.insert(position, moved);
    Ok(reshaped)
  })?;
  print_lines(hint_lines(EDITED, &[String::from(NO_DODGE)]));
  Ok(code)
}

pub(crate) fn label(chosen: Option<String>, number: &str, text: &str) -> Outcome {
  let code = reshape(chosen, &[number], |saga, _, tables| {
    let entry = entry_of(saga, number)?;
    let mut reshaped = tables;
    if text.is_empty() {
      reshaped[entry].remove("label");
    } else {
      reshaped[entry].insert("label", toml_edit::value(text));
    }
    Ok(reshaped)
  })?;
  print_lines(hint_lines(EDITED, &[]));
  Ok(code)
}

pub(crate) fn side_of(word: &str) -> Result<bool, String> {
  match word {
    "--before" => Ok(false),
    "--after" => Ok(true),
    _ => Err(String::from(USAGE)),
  }
}

// The top-level entry holding the chapter numbered `number` in saga status.
pub(crate) fn entry_of(saga: &Saga, number: &str) -> Result<usize, String> {
  let wanted: usize = number.parse().map_err(|_| format!("{} is not a step number", number))?;
  let found = saga.entries.iter().position(|entry| wanted > entry.first && wanted <= entry.first + entry.count);
  found.ok_or(format!("{} has no step {}", saga.name, number))
}

// The lowest `c<n>` no entry uses as its id.
pub(crate) fn unused_id(tables: &[toml_edit::Table]) -> String {
  let mut number = 1;
  loop {
    let id = format!("c{}", number);
    if !tables.iter().any(|table| table.get("id").and_then(|item| item.as_str()) == Some(id.as_str())) {
      return id;
    }
    number += 1;
  }
}

// Stamps an id on every top-level entry lacking one, applies `edit` to the entries, checks the result
// reads as a saga, then writes it with its comments, and the state with the stamped ids, under the lock.
// The edit waits out a running check or review of an entry it names or one that entry needs, never another entry's.
pub(crate) fn reshape(chosen: Option<String>, named: &[&str], edit: impl Fn(&Saga, &State, Vec<toml_edit::Table>) -> Result<Vec<toml_edit::Table>, String>) -> Outcome {
  let _lock = lock()?;
  let Some(name) = pick(chosen)? else {
    return Err(String::from("every started saga is complete; name one with --saga"));
  };
  let (saga, state) = load(&name)?;
  let named_ids: Vec<&str> = named.iter().filter_map(|number| entry_of(&saga, number).ok()).map(|entry| saga.entries[entry].id.as_str()).collect();
  for attempt in all_attempts(&state) {
    let Some(entry) = saga.entries.iter().find(|found| found.id == attempt.entry) else { continue };
    let touched = named_ids.iter().any(|id| *id == entry.id || entry.needs.iter().any(|need| need == id));
    if touched {
      return Err(running_message(&state, &attempt, ""));
    }
  }
  let text = fs::read_to_string(&state.saga).map_err(|error| format!("cannot read {}: {}", state.saga, error))?;
  let mut document: toml_edit::DocumentMut = text.parse().map_err(|error| format!("{} is not valid TOML: {}", state.saga, error))?;
  let Some(chapters) = document["step"].as_array_of_tables_mut() else {
    return Err(format!("{} holds no [[step]] tables", state.saga));
  };

  let mut tables: Vec<toml_edit::Table> = chapters.iter().cloned().collect();
  let mut stamped = Vec::new();
  for index in 0..tables.len() {
    if !tables[index].contains_key("id") {
      let id = unused_id(&tables);
      tables[index].insert("id", toml_edit::value(id.clone()));
      stamped.push((format!("@{}", index + 1), id));
    }
  }
  let reshaped = edit(&saga, &state, tables)?;

  // Each table keeps the place it was parsed at, and the writer sorts by that over the array's order.
  chapters.clear();
  for mut table in reshaped {
    table.set_position(None);
    chapters.push(table);
  }
  let written = document.to_string();
  let reshaped_saga = saga_from(&state.saga, &written)?;

  let renamed = |id: String| match stamped.iter().find(|(position, _)| position.clone() == id) {
    Some((_, stamp)) => stamp.clone(),
    None => id,
  };
  let passed = state.passed.iter().cloned().map(|entry| Passed { id: renamed(entry.id.clone()), ..entry }).collect();
  let held = state.held.iter().cloned().map(|chapter| Held { id: renamed(chapter.id.clone()), ..chapter }).collect();
  let rounds = state
    .rounds
    .iter()
    .map(|record| Rounds {
      id: renamed(record.id.clone()),
      ..record.clone()
    })
    .collect();
  let superseded = state
    .superseded
    .iter()
    .map(|record| Superseded {
      id: renamed(record.id.clone()),
      by: renamed(record.by.clone()),
      ..record.clone()
    })
    .collect();
  let kept = state
    .kept
    .iter()
    .map(|round| Kept {
      id: renamed(round.id.clone()),
      ..round.clone()
    })
    .collect();
  // A stamped id names the same work, so the attempt's own-entry fingerprint moves with it.
  let restamp_attempt = |attempt: Attempt| {
    let entry = renamed(attempt.entry.clone());
    if entry == attempt.entry {
      return attempt;
    }
    // Only work unchanged since the attempt was issued moves to the new id, so an edit made meanwhile still cancels it.
    let unchanged = attempt.whole == entry_whole(&saga, &attempt.entry);
    let whole = if unchanged { entry_whole(&reshaped_saga, &entry) } else { attempt.whole.clone() };
    Attempt { whole, entry, ..attempt }
  };
  let others = state
    .others
    .iter()
    .cloned()
    .map(|active| Active {
      entry: renamed(active.entry.clone()),
      running: active.running.map(restamp_attempt),
      ..active
    })
    .collect();
  let restamped = State {
    passed,
    held,
    rounds,
    kept,
    superseded,
    others,
    running: state.running.clone().map(restamp_attempt),
    detached: state.detached.iter().cloned().map(restamp_attempt).collect(),
    entry: state.entry.clone().map(renamed),
    ..state
  };
  settle(&reshaped_saga, restamped.clone())?;
  write_file(&restamped.saga, &written)?;
  // A held chapter's key file is named for its entry's id, so it moves with the id the stamp gave it.
  for (old, new) in state.held.iter().zip(&restamped.held) {
    if let (Some(from), Some(to)) = (key_file(&name, &saga, old), key_file(&name, &reshaped_saga, new))
      && from != to
    {
      let _ = fs::rename(from, to);
    }
  }
  write_state(&name, &restamped)?;
  Ok(0)
}

// The saga a command without --saga acts on: the one running saga, or none when every started saga is complete.
pub(crate) fn pick(chosen: Option<String>) -> Result<Option<String>, String> {
  if let Some(name) = chosen {
    check_started(&name)?;
    return Ok(Some(name));
  }
  if started()?.is_empty() {
    return Err(String::from(NO_SAGA));
  }
  let names = running_names()?;
  match names.as_slice() {
    [] => Ok(None),
    [only] => Ok(Some(only.clone())),
    _ => Err(format!("several sagas are running: {}; name one with --saga", names.join(", "))),
  }
}

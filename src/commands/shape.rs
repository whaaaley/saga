use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::{keys, outcome};
use crate::output::texts::{EDITED, NO_DODGE, NO_SAGA};
use crate::output::{print, warn};
use crate::progression::progress;
use crate::state::store;
use crate::state::types::{Active, Attempt, Dropped, Held, Kept, Passed, Rounds, State, Superseded};
use crate::trust::{pin, request};
use crate::{Outcome, USAGE};
use std::fs;

pub(crate) fn add(chosen: Option<String>, side: &str, number: &str, table: &str) -> Outcome {
  let after = side_of(side)?;
  let parsed: toml_edit::DocumentMut = format!("entry = {}", table).parse().map_err(|error| format!("`{}` is not a TOML inline table: {}", table, error))?;
  let Some(inline) = parsed["entry"].as_inline_table() else {
    return Err(format!("`{}` is not a TOML inline table, such as '{{ goal = \"...\", check = {{ kind = \"verdict\" }} }}'", table));
  };
  let added = inline.clone().into_table();
  // An entry added after another changes none of its steps, so only an insertion before one waits out its running check.
  let named: &[&str] = if after { &[] } else { &[number] };
  let code = reshape(chosen, named, |saga, _, tables| {
    let target = table_of(&tables, entry_of(saga, number)?);
    let position = if after { target + 1 } else { target };
    // An id the entry carries is kept, so a later entry's needs can name it, and saga refuses one another entry holds.
    let mut entry = added.clone();
    if !entry.contains_key("id") && !entry.contains_key("milestone") {
      entry.insert("id", toml_edit::value(unused_id(&tables)));
    }
    let mut reshaped = tables;
    reshaped.insert(position, entry);
    Ok(reshaped)
  })?;
  print::print_lines(print::hint_lines(EDITED, &[String::from(NO_DODGE)]));
  Ok(code)
}

pub(crate) fn move_entry(chosen: Option<String>, number: &str, side: &str, target: &str) -> Outcome {
  let after = side_of(side)?;
  let code = reshape(chosen, &[number, target], |saga, state, tables| {
    let source = entry_of(saga, number)?;
    let destination = entry_of(saga, target)?;
    if progress::is_worked_past(state, &saga.entries[source].id) {
      return Err(format!("step {} has passed, so its entry stays where it was worked", number));
    }
    if progress::is_active(state, &saga.entries[source].id) {
      return Err(format!("step {} is in an active entry, which stays where the agent is working", number));
    }
    let (source, destination) = (table_of(&tables, source), table_of(&tables, destination));
    let beside = if after { destination + 1 } else { destination };
    // Taking the entry out first shifts every later place down by one.
    let position = if source < beside { beside - 1 } else { beside };
    let mut reshaped = tables;
    let moved = reshaped.remove(source);
    reshaped.insert(position, moved);
    Ok(reshaped)
  })?;
  print::print_lines(print::hint_lines(EDITED, &[String::from(NO_DODGE)]));
  Ok(code)
}

pub(crate) fn label(chosen: Option<String>, number: &str, text: &str) -> Outcome {
  let code = reshape(chosen, &[number], |saga, _, tables| {
    let entry = table_of(&tables, entry_of(saga, number)?);
    let mut reshaped = tables;
    if text.is_empty() {
      reshaped[entry].remove("label");
    } else {
      reshaped[entry].insert("label", toml_edit::value(text));
    }
    Ok(reshaped)
  })?;
  print::print_lines(print::hint_lines(EDITED, &[]));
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

// The place among the file's tables of the saga's entry `entry`, since a milestone table is no entry.
fn table_of(tables: &[toml_edit::Table], entry: usize) -> usize {
  tables.iter().enumerate().filter(|(_, table)| !table.contains_key("milestone")).nth(entry).map_or(tables.len(), |(index, _)| index)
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
  let _lock = store::lock()?;
  let Some(name) = pick(chosen)? else {
    return Err(String::from("every started saga is complete; name one with --saga"));
  };
  let (saga, state) = store::load(&name)?;
  let named_ids: Vec<&str> = named.iter().filter_map(|number| entry_of(&saga, number).ok()).map(|entry| saga.entries[entry].id.as_str()).collect();
  for attempt in progress::all_attempts(&state) {
    let Some(entry) = saga.entries.iter().find(|found| found.id == attempt.entry) else { continue };
    let touched = named_ids.iter().any(|id| *id == entry.id || entry.needs.iter().any(|need| need == id));
    if touched {
      return Err(outcome::running_message(&state, &attempt, ""));
    }
  }
  let text = fs::read_to_string(&state.saga).map_err(|error| format!("cannot read {}: {}", state.saga, error))?;
  let mut document: toml_edit::DocumentMut = text.parse().map_err(|error| format!("{} is not valid TOML: {}", state.saga, error))?;
  let Some(chapters) = document["step"].as_array_of_tables_mut() else {
    return Err(format!("{} holds no [[step]] tables", state.saga));
  };

  let mut tables: Vec<toml_edit::Table> = chapters.iter().cloned().collect();
  let mut stamped = Vec::new();
  let mut position = 0;
  for index in 0..tables.len() {
    if tables[index].contains_key("milestone") {
      continue;
    }
    position += 1;
    if !tables[index].contains_key("id") {
      let id = unused_id(&tables);
      tables[index].insert("id", toml_edit::value(id.clone()));
      stamped.push((format!("@{}", position), id));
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
  let reshaped_saga = include::saga_from(&state.saga, &written)?;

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
    let unchanged = attempt.whole == pin::entry_whole(&saga, &attempt.entry);
    let whole = if unchanged { pin::entry_whole(&reshaped_saga, &entry) } else { attempt.whole.clone() };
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
    paused: state
      .paused
      .iter()
      .cloned()
      .map(|active| Active {
        entry: renamed(active.entry.clone()),
        ..active
      })
      .collect(),
    dropped: state.dropped.iter().cloned().map(|dropped| Dropped { id: renamed(dropped.id.clone()), ..dropped }).collect(),
    parked: state.parked.iter().cloned().map(renamed).collect(),
    running: state.running.clone().map(restamp_attempt),
    detached: state.detached.iter().cloned().map(restamp_attempt).collect(),
    entry: state.entry.clone().map(renamed),
    ..state
  };
  progress::settle(&reshaped_saga, restamped.clone())?;
  store::write_file(&restamped.saga, &written)?;
  keys::restamp_drop_chapter(&name, &stamped)?;
  // A held chapter's request is filed under its entry's id, so it moves with the id the stamp gave it.
  for (old, new) in state.held.iter().zip(&restamped.held) {
    request::move_slot(&name, &keys::held_slot(old), &keys::held_slot(new));
  }
  store::write_state(&name, &restamped)?;
  crate::state::agents::restamp_tokens(&name, &stamped);
  // A held step's request title names its number, which the edit may have moved.
  if let Err(problem) = keys::repair_keys(&name, restamped) {
    warn::warn(problem);
  }
  Ok(0)
}

// The saga a command without --saga acts on: the one running saga, or none when every started saga is complete.
pub(crate) fn pick(chosen: Option<String>) -> Result<Option<String>, String> {
  if let Some(name) = chosen {
    store::check_started(&name)?;
    return Ok(Some(name));
  }
  if store::started()?.is_empty() {
    return Err(String::from(NO_SAGA));
  }
  let names = store::running_names()?;
  match names.as_slice() {
    [] => Ok(None),
    [only] => Ok(Some(only.clone())),
    _ => Err(format!("several sagas are running: {}; name one with --saga", names.join(", "))),
  }
}

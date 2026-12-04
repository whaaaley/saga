use crate::*;

// Writes a temporary file and renames it over the target, so a killed process never leaves half a file.
pub(crate) fn write_file(path: &str, text: &str) -> Result<(), String> {
  let temporary = format!("{}.{}.tmp", path, std::process::id());
  fs::write(&temporary, text).map_err(|error| format!("cannot write {}: {}", temporary, error))?;
  fs::rename(&temporary, path).map_err(|error| format!("cannot write {}: {}", path, error))
}

pub(crate) fn check_started(name: &str) -> Result<(), String> {
  if started()?.contains(&String::from(name)) {
    return Ok(());
  }
  Err(format!("no saga named {} is started", name))
}

// Every started saga's name, sorted, read from the state files.
pub(crate) fn started() -> Result<Vec<String>, String> {
  let entries = match fs::read_dir(STATES) {
    Ok(entries) => entries,
    Err(_) => return Ok(Vec::new()),
  };
  let mut names = Vec::new();
  for entry in entries {
    let path = entry.map_err(|error| error.to_string())?.path();
    if path.extension().and_then(|extension| extension.to_str()) == Some("toml") {
      names.push(stem(&path.to_string_lossy()));
    }
  }
  names.sort();
  Ok(names)
}

pub(crate) fn running_names() -> Result<Vec<String>, String> {
  let mut names = Vec::new();
  for name in started()? {
    if !load(&name)?.1.complete {
      names.push(name);
    }
  }
  Ok(names)
}

// Moves a state from before many sagas under its saga's name, then rewrites every state from before ids
// with them, under the lock, so two commands never both move or rewrite one.
pub(crate) fn migrate() -> Result<(), String> {
  if !Path::new(OLD_STATE).exists() && numbered()?.is_empty() {
    return Ok(());
  }
  let _lock = lock()?;
  move_old_state()?;
  for name in numbered()? {
    let state = read_state(&name)?;
    // A saga that cannot be read, or now ends before its chapter, is left as it was, and `load` refuses it.
    if let Ok(converted) = read_saga(&state.saga).and_then(|saga| numbered_state(&saga, &state)) {
      write_state(&name, &converted)?;
    }
  }
  Ok(())
}

// The started sagas whose state still holds a chapter number from before ids.
pub(crate) fn numbered() -> Result<Vec<String>, String> {
  let mut names = Vec::new();
  for name in started()? {
    if matches!(read_state(&name), Ok(State { chapter: Some(_), .. })) {
      names.push(name);
    }
  }
  Ok(names)
}

// Reads a state from before ids against the saga's current chapters, as the binary before ids would.
pub(crate) fn numbered_state(saga: &Saga, state: &State) -> Result<State, String> {
  let index = state.chapter.unwrap_or_default();
  let passed_through = |count: usize| (0..count).map(|entry| passed_entry(saga, entry)).collect();
  if index >= saga.chapter.len() {
    if !state.complete {
      return Err(format!("{} now ends before step {}", state.saga, index + 1));
    }
    let converted = State {
      chapter: None,
      passed: passed_through(saga.entries.len()),
      ..state.clone()
    };
    return Ok(finish(converted));
  }
  let Some(entry) = saga.entries.iter().position(|found| index < found.first + found.count) else {
    return Err(format!("{} now ends before step {}", state.saga, index + 1));
  };
  let converted = State {
    chapter: None,
    passed: passed_through(entry),
    ..state.clone()
  };
  Ok(place(saga, converted, entry, index - saga.entries[entry].first))
}

pub(crate) fn move_old_state() -> Result<(), String> {
  if !Path::new(OLD_STATE).exists() {
    return Ok(());
  }
  let text = fs::read_to_string(OLD_STATE).map_err(|error| format!("cannot read {}: {}", OLD_STATE, error))?;
  let state: State = toml::from_str(&text).map_err(|error| format!("{} is not valid: {}", OLD_STATE, error))?;
  let target = state_path(&stem(&state.saga));
  if Path::new(&target).exists() {
    return Err(format!("cannot move {} to {}, which already exists; remove one of them", OLD_STATE, target));
  }
  fs::create_dir_all(STATES).map_err(|error| error.to_string())?;
  fs::rename(OLD_STATE, &target).map_err(|error| format!("cannot move {} to {}: {}", OLD_STATE, target, error))
}

pub(crate) fn state_path(name: &str) -> String {
  format!("{}/{}.toml", STATES, name)
}

pub(crate) fn read_state(name: &str) -> Result<State, String> {
  let path = state_path(name);
  let text = fs::read_to_string(&path).map_err(|error| match error.kind() {
    std::io::ErrorKind::NotFound => format!("no saga named {} is started", name),
    _ => format!("cannot read {}: {}", path, error),
  })?;
  toml::from_str(&text).map_err(|error| format!("{} is not valid: {}", path, error))
}

// Holds the project's state lock until the returned file drops, so one command at a time checks
// the state and writes it, and a start and an advance can never both publish.
pub(crate) fn lock() -> Result<fs::File, String> {
  if !Path::new(STATE_FOLDER).exists() {
    return Err(String::from(NO_SAGA));
  }
  let opened = fs::OpenOptions::new().create(true).truncate(false).write(true).open(LOCK_FILE);
  let file = opened.map_err(|error| format!("cannot open {}: {}", LOCK_FILE, error))?;
  file.lock().map_err(|error| format!("cannot lock {}: {}", LOCK_FILE, error))?;
  maintain();
  Ok(file)
}

// Writes a saga's state by rename, selecting a fresh work checkpoint first whenever the work it stands on changed.
pub(crate) fn write_state(name: &str, state: &State) -> Result<State, String> {
  let written = with_checkpoint(name, state.clone())?;
  let text = toml::to_string(&written).map_err(|error| error.to_string())?;
  write_file(&state_path(name), &text)?;
  Ok(written)
}

// Gives each active entry its work checkpoint: the stored one while its work stands, a fresh one once its chapter, fix
// step or round changes, and for a state from before checkpoints one dated to the state file's own time.
pub(crate) fn with_checkpoint(name: &str, state: State) -> Result<State, String> {
  let stored = read_state(name).ok().filter(|old| old.run == state.run);
  let modified = fs::metadata(state_path(name)).and_then(|found| found.modified()).ok();
  let mut list = actives(&state);
  if list.is_empty() {
    let same = stored.as_ref().is_some_and(|old| old.complete == state.complete && old.entry.is_none());
    let kept = stored.as_ref().and_then(|old| old.checkpoint.clone()).filter(|_| same);
    let checkpoint = checkpoint_for(name, kept, same, modified)?;
    return Ok(State { checkpoint: Some(checkpoint), ..state });
  }
  let before = stored.as_ref().map(actives).unwrap_or_default();
  for active in list.iter_mut() {
    // Stamping an id renames an entry without changing its work, so its stored checkpoint still matches it.
    let old = before.iter().find(|old| old.entry == active.entry || (old.checkpoint.is_some() && old.checkpoint == active.checkpoint));
    let same = old.is_some_and(|old| old.inner == active.inner && old.fixing == active.fixing && old.rejected == active.rejected);
    let kept = old.and_then(|old| old.checkpoint.clone()).filter(|_| same);
    active.checkpoint = Some(checkpoint_for(name, kept, same, modified)?);
  }
  Ok(with_actives(state, list))
}

// The kept checkpoint while its file stands, or else a fresh file, dated to the state file's time for unchanged work.
pub(crate) fn checkpoint_for(name: &str, kept: Option<String>, same: bool, modified: Option<SystemTime>) -> Result<String, String> {
  if let Some(checkpoint) = kept.filter(|path| Path::new(path).is_file()) {
    return Ok(checkpoint);
  }
  let dated = match (same, modified) {
    (true, Some(modified)) => modified,
    _ => SystemTime::now(),
  };
  fs::create_dir_all(CHECKPOINTS).map_err(|error| format!("cannot create {}: {}", CHECKPOINTS, error))?;
  let mut stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos();
  // Two entries can need a fresh checkpoint in one write, so each takes the next free name.
  while Path::new(&format!("{}/{}-{}", CHECKPOINTS, name, stamp)).exists() {
    stamp += 1;
  }
  let path = format!("{}/{}-{}", CHECKPOINTS, name, stamp);
  let file = fs::File::create(&path).map_err(|error| format!("cannot write {}: {}", path, error))?;
  file.set_modified(dated).map_err(|error| format!("cannot date {}: {}", path, error))?;
  Ok(path)
}

// Reads a saga and its state and works out the active chapter from the state's ids and fingerprints,
// refusing any edit to passed or active work, so no unworked chapter ever counts as passed.
pub(crate) fn load(name: &str) -> Result<(Saga, State), String> {
  let stored = read_state(name)?;
  let saga = read_saga(&stored.saga)?;
  let state = settle(&saga, stored)?;
  Ok((saga, state))
}

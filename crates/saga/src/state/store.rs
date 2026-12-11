use crate::commands::decide;
use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::outcome;
use crate::output::texts::NO_SAGA;
use crate::output::warn;
use crate::progression::progress;
use crate::state::history;
use crate::state::types::{CHECKPOINTS, LOCK_FILE, STATE_FOLDER, STATES, State};
use crate::trust::sign::Sealed;
use crate::trust::{request, sign};
use anyhow::Context;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

// Writes a temporary file and renames it over the target, so a killed process never leaves half a file.
pub(crate) fn write_file(path: &str, text: &str) -> anyhow::Result<()> {
  let temporary = format!("{}.{}.tmp", path, std::process::id());
  fs::write(&temporary, text).with_context(|| format!("cannot write {}", temporary))?;
  fs::rename(&temporary, path).with_context(|| format!("cannot write {}", path))
}

pub(crate) fn check_started(name: &str) -> anyhow::Result<()> {
  if started()?.contains(&String::from(name)) {
    return Ok(());
  }
  Err(anyhow::anyhow!("no saga named {} is started", name))
}

// Removes a file, a file already gone counting as removed.
pub(crate) fn remove_present(path: &Path) -> anyhow::Result<()> {
  match fs::remove_file(path) {
    Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(anyhow::anyhow!("cannot remove {}: {}", path.display(), error)),
    _ => Ok(()),
  }
}

// Every started saga's name, sorted, read from the state files.
pub(crate) fn started() -> anyhow::Result<Vec<String>> {
  let entries = match fs::read_dir(STATES) {
    Ok(entries) => entries,
    Err(_) => return Ok(Vec::new()),
  };
  let mut names = Vec::new();
  for entry in entries {
    let path = entry.map_err(anyhow::Error::from)?.path();
    if path.extension().and_then(|extension| extension.to_str()) == Some("toml") {
      names.push(include::stem(&path.to_string_lossy()));
    }
  }
  names.sort();
  Ok(names)
}

pub(crate) fn running_names() -> anyhow::Result<Vec<String>> {
  let mut names = Vec::new();
  for name in started()? {
    let (_, state) = load(&name)?;
    if !state.complete && !state.waiting {
      names.push(name);
    }
  }
  Ok(names)
}

pub(crate) fn state_path(name: &str) -> String {
  format!("{}/{}.toml", STATES, name)
}

// A state file's bytes as stored, trusting nothing in them, for a recovery that must not read a broken state.
pub(crate) fn state_bytes(name: &str) -> anyhow::Result<Vec<u8>> {
  let path = state_path(name);
  fs::read(&path).map_err(|error| match error.kind() {
    std::io::ErrorKind::NotFound => anyhow::anyhow!("no saga named {} is started", name),
    _ => anyhow::anyhow!("cannot read {}: {}", path, error),
  })
}

pub(crate) fn read_state(name: &str) -> anyhow::Result<State> {
  let path = state_path(name);
  let bytes = state_bytes(name)?;
  let body = sign::unseal(Sealed::State, name, &bytes)?;
  toml::from_str(&body).with_context(|| format!("{} is not valid", path))
}

// Holds the project's state lock until the returned file drops, so one command at a time checks
// the state and writes it, and a start and an advance can never both publish.
pub(crate) fn lock() -> anyhow::Result<fs::File> {
  if !Path::new(STATE_FOLDER).exists() {
    return Err(anyhow::Error::msg(NO_SAGA));
  }
  let opened = fs::OpenOptions::new().create(true).truncate(false).write(true).open(LOCK_FILE);
  let file = opened.with_context(|| format!("cannot open {}", LOCK_FILE))?;
  file.lock().with_context(|| format!("cannot lock {}", LOCK_FILE))?;
  outcome::maintain();
  Ok(file)
}

// Takes and releases the lock once a started saga waits to begin, so the upkeep it runs republishes that saga's begin
// key for the plan as it now stands before a read shows it.
pub(crate) fn refresh_waiting(names: &[String]) {
  let waits = names.iter().any(|name| read_state(name).is_ok_and(|state| state.waiting));
  if waits && let Err(problem) = lock() {
    warn::warn(format!("{:#}", problem));
  }
}

// Writes a saga's state by rename, selecting a fresh work checkpoint first whenever the work it stands on changed.
pub(crate) fn write_state(name: &str, state: &State) -> anyhow::Result<State> {
  let mut written = history::with_events(name, with_checkpoint(name, state.clone())?);
  written.decided.retain(|id| request::read_decision(id).is_some_and(|decision| !decision.done));
  if let Some(id) = decide::applying()
    && !written.decided.contains(&id)
  {
    written.decided.push(id);
  }
  let text = toml::to_string(&written).map_err(anyhow::Error::from)?;
  write_file(&state_path(name), &sign::sealed(Sealed::State, name, &text)?)?;
  if let Err(problem) = history::append_events(name, &written) {
    warn::warn(format!("{:#}", problem));
  }
  Ok(written)
}

// Gives each active entry its work checkpoint: the stored one while its work stands, a fresh one once its chapter, fix
// step or round changes, and for a state from before checkpoints one dated to the state file's own time.
pub(crate) fn with_checkpoint(name: &str, state: State) -> anyhow::Result<State> {
  let stored = read_state(name).ok().filter(|old| old.run == state.run);
  let modified = fs::metadata(state_path(name)).and_then(|found| found.modified()).ok();
  let mut list = progress::actives(&state);
  if list.is_empty() {
    let same = stored.as_ref().is_some_and(|old| old.complete == state.complete && old.entry.is_none());
    let kept = stored.as_ref().and_then(|old| old.checkpoint.clone()).filter(|_| same);
    let checkpoint = checkpoint_for(name, kept, same, modified)?;
    return Ok(State { checkpoint: Some(checkpoint), ..state });
  }
  let before = stored.as_ref().map(progress::actives).unwrap_or_default();
  for active in list.iter_mut() {
    // Stamping an id renames an entry without changing its work, so its stored checkpoint still matches it.
    let old = before.iter().find(|old| old.entry == active.entry || (old.checkpoint.is_some() && old.checkpoint == active.checkpoint));
    let same = old.is_some_and(|old| old.inner == active.inner && old.fixing == active.fixing && old.rejected == active.rejected);
    let kept = old.and_then(|old| old.checkpoint.clone()).filter(|_| same);
    active.checkpoint = Some(checkpoint_for(name, kept, same, modified)?);
  }
  Ok(progress::with_actives(state, list))
}

// The kept checkpoint while its file stands, or else a fresh file, dated to the state file's time for unchanged work.
pub(crate) fn checkpoint_for(name: &str, kept: Option<String>, same: bool, modified: Option<SystemTime>) -> anyhow::Result<String> {
  if let Some(checkpoint) = kept.filter(|path| Path::new(path).is_file()) {
    return Ok(checkpoint);
  }
  let dated = match (same, modified) {
    (true, Some(modified)) => modified,
    _ => SystemTime::now(),
  };
  fs::create_dir_all(CHECKPOINTS).with_context(|| format!("cannot create {}", CHECKPOINTS))?;
  let mut stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(anyhow::Error::from)?.as_nanos();
  // Two entries can need a fresh checkpoint in one write, so each takes the next free name.
  while Path::new(&format!("{}/{}-{}", CHECKPOINTS, name, stamp)).exists() {
    stamp += 1;
  }
  let path = format!("{}/{}-{}", CHECKPOINTS, name, stamp);
  let file = fs::File::create(&path).with_context(|| format!("cannot write {}", path))?;
  file.set_modified(dated).with_context(|| format!("cannot date {}", path))?;
  Ok(path)
}

// Reads a saga and its state and works out the active chapter from the state's ids and fingerprints,
// refusing any edit to passed or active work, so no unworked chapter ever counts as passed.
pub(crate) fn load(name: &str) -> anyhow::Result<(Saga, State)> {
  let stored = read_state(name)?;
  let saga = include::read_saga(&stored.saga)?;
  let state = progress::settle(&saga, stored)?;
  Ok((saga, state))
}

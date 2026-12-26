use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::outcome;
use crate::output::texts::NO_SAGA;
use crate::output::warn;
use crate::progression::machine;
use crate::progression::types::{CHECKPOINTS, LOCK_FILE, STATE_FOLDER, STATES, State};
use crate::requests::pin;
use crate::state::history;
use anyhow::Context;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn write_file(path: &str, text: &str) -> anyhow::Result<()> {
  let target = fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
  let mut temporary = target.clone().into_os_string();
  temporary.push(format!(".{}.tmp", std::process::id()));
  fs::write(&temporary, text).with_context(|| format!("cannot write {}", Path::new(&temporary).display()))?;
  fs::rename(&temporary, &target).with_context(|| format!("cannot write {}", path))
}

pub(crate) fn check_started(name: &str) -> anyhow::Result<()> {
  if started()?.contains(&String::from(name)) {
    return Ok(());
  }
  Err(anyhow::anyhow!("no saga named {} is started", name))
}

pub(crate) fn remove_present(path: &Path) -> anyhow::Result<()> {
  match fs::remove_file(path) {
    Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(anyhow::anyhow!("cannot remove {}: {}", path.display(), error)),
    _ => Ok(()),
  }
}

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

pub(crate) fn state_path(name: &str) -> String {
  format!("{}/{}.toml", STATES, name)
}

pub(crate) fn state_bytes(name: &str) -> anyhow::Result<Vec<u8>> {
  let path = state_path(name);
  fs::read(&path).map_err(|error| match error.kind() {
    std::io::ErrorKind::NotFound => anyhow::anyhow!("no saga named {} is started", name),
    _ => anyhow::anyhow!("cannot read {}: {}", path, error),
  })
}

pub(crate) fn unreadable(name: &str) -> anyhow::Error {
  anyhow::anyhow!("{} cannot be read: end it with saga end --reason <text> {} first", name, name)
}

pub(crate) fn read_state(name: &str) -> anyhow::Result<State> {
  let path = state_path(name);
  let bytes = state_bytes(name)?;
  let body = std::str::from_utf8(&bytes).map_err(|_| unreadable(name))?;
  toml::from_str(body).with_context(|| format!("{} is not valid", path))
}

pub(crate) fn lock() -> anyhow::Result<fs::File> {
  let file = lock_folder()?;
  outcome::maintain(true);
  Ok(file)
}

/// The same lock for a command that only reads a saga: it settles no check or review a dead run left.
pub(crate) fn lock_to_read() -> anyhow::Result<fs::File> {
  let file = lock_folder()?;
  outcome::maintain(false);
  Ok(file)
}

fn lock_folder() -> anyhow::Result<fs::File> {
  if !Path::new(STATE_FOLDER).exists() {
    return Err(anyhow::Error::msg(NO_SAGA));
  }
  let opened = fs::OpenOptions::new().create(true).truncate(false).write(true).open(LOCK_FILE);
  let file = opened.with_context(|| format!("cannot open {}", LOCK_FILE))?;
  file.lock().with_context(|| format!("cannot lock {}", LOCK_FILE))?;
  Ok(file)
}

pub(crate) fn write_state(name: &str, state: &State) -> anyhow::Result<State> {
  let stored = read_state(name).ok();
  let written = history::with_events(name, checkpointed(name, state.clone(), stored.as_ref())?);
  let text = toml::to_string(&written).map_err(anyhow::Error::from)?;
  write_file(&state_path(name), &text)?;
  if let Err(problem) = history::append_events(name, &written) {
    warn::warn(format!("{:#}", problem));
  }
  if let Some(replaced) = stored.and_then(|old| old.checkpoint).filter(|old| written.checkpoint.as_ref() != Some(old)) {
    let _ = fs::remove_file(replaced);
  }
  Ok(written)
}

pub(crate) fn with_checkpoint(name: &str, state: State) -> anyhow::Result<State> {
  let stored = read_state(name).ok();
  checkpointed(name, state, stored.as_ref())
}

fn checkpointed(name: &str, state: State, stored: Option<&State>) -> anyhow::Result<State> {
  let stored = stored.filter(|old| old.run == state.run);
  let modified = fs::metadata(state_path(name)).and_then(|found| found.modified()).ok();
  let same = match (&state.active, stored) {
    (None, Some(old)) => old.complete() == state.complete() && old.active.is_none(),
    (Some(active), Some(old)) => old
      .active
      .as_ref()
      .is_some_and(|before| before.entry == active.entry && before.inner == active.inner && before.fixing == active.fixing && before.rejected == active.rejected),
    (_, None) => false,
  };
  let kept = stored.and_then(|old| {
    if same {
      old.checkpoint.clone()
    } else {
      state.checkpoint.clone().filter(|chosen| old.checkpoint.as_ref() != Some(chosen))
    }
  });
  let checkpoint = checkpoint_for(name, kept, same, modified)?;
  Ok(State { checkpoint: Some(checkpoint), ..state })
}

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
  while Path::new(&format!("{}/{}-{}", CHECKPOINTS, name, stamp)).exists() {
    stamp += 1;
  }
  let path = format!("{}/{}-{}", CHECKPOINTS, name, stamp);
  let file = fs::File::create(&path).with_context(|| format!("cannot write {}", path))?;
  file.set_modified(dated).with_context(|| format!("cannot date {}", path))?;
  Ok(path)
}

pub(crate) fn when_path(name: &str) -> String {
  format!("{}/{}-when", CHECKPOINTS, name)
}

pub(crate) fn when_checkpoint(name: &str, since: u64) -> anyhow::Result<String> {
  fs::create_dir_all(CHECKPOINTS).with_context(|| format!("cannot create {}", CHECKPOINTS))?;
  let path = when_path(name);
  let file = fs::File::create(&path).with_context(|| format!("cannot write {}", path))?;
  file.set_modified(UNIX_EPOCH + std::time::Duration::from_millis(since)).with_context(|| format!("cannot date {}", path))?;
  Ok(path)
}

pub(crate) fn load(name: &str) -> anyhow::Result<(Saga, State)> {
  let stored = read_state(name)?;
  let saga = include::read_saga(&stored.saga)?;
  let edited = stored.running().is_none() && pin::saga_changed(&saga, &stored);
  let state = if edited { machine::taken(&saga, stored)? } else { machine::settle(&saga, stored)? };
  Ok((saga, state))
}

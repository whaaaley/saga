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

pub(crate) fn running_names() -> anyhow::Result<Vec<String>> {
  let mut names = Vec::new();
  for name in started()? {
    let (_, state) = load(&name)?;
    if !state.complete() && !state.waiting {
      names.push(name);
    }
  }
  Ok(names)
}

pub(crate) fn pick(chosen: Option<String>) -> anyhow::Result<Option<String>> {
  if let Some(name) = chosen {
    check_started(&name)?;
    return Ok(Some(name));
  }
  if started()?.is_empty() {
    return Err(anyhow::Error::msg(NO_SAGA));
  }
  let names = running_names()?;
  match names.as_slice() {
    [] => Ok(None),
    [only] => Ok(Some(only.clone())),
    _ => Err(anyhow::anyhow!("several sagas are running: {}; name one with --saga", names.join(", "))),
  }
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
  anyhow::anyhow!("{} cannot be read: the user ends it in the window first", name)
}

pub(crate) fn read_state(name: &str) -> anyhow::Result<State> {
  let path = state_path(name);
  let bytes = state_bytes(name)?;
  let body = std::str::from_utf8(&bytes).map_err(|_| unreadable(name))?;
  toml::from_str(body).with_context(|| format!("{} is not valid", path))
}

pub(crate) fn lock() -> anyhow::Result<fs::File> {
  lock_settling(true)
}

pub(crate) fn lock_reading() -> anyhow::Result<fs::File> {
  lock_settling(false)
}

fn lock_settling(settle: bool) -> anyhow::Result<fs::File> {
  if !Path::new(STATE_FOLDER).exists() {
    return Err(anyhow::Error::msg(NO_SAGA));
  }
  let opened = fs::OpenOptions::new().create(true).truncate(false).write(true).open(LOCK_FILE);
  let file = opened.with_context(|| format!("cannot open {}", LOCK_FILE))?;
  file.lock().with_context(|| format!("cannot lock {}", LOCK_FILE))?;
  outcome::maintain(settle);
  Ok(file)
}

pub(crate) fn refresh_waiting(names: &[String]) {
  let waits = names.iter().any(|name| read_state(name).is_ok_and(|state| state.waiting));
  if waits && let Err(problem) = lock_reading() {
    warn::warn(format!("{:#}", problem));
  }
}

pub(crate) fn write_state(name: &str, state: &State) -> anyhow::Result<State> {
  let written = history::with_events(name, with_checkpoint(name, state.clone())?);
  let text = toml::to_string(&written).map_err(anyhow::Error::from)?;
  write_file(&state_path(name), &text)?;
  if let Err(problem) = history::append_events(name, &written) {
    warn::warn(format!("{:#}", problem));
  }
  Ok(written)
}

pub(crate) fn with_checkpoint(name: &str, state: State) -> anyhow::Result<State> {
  let stored = read_state(name).ok().filter(|old| old.run == state.run);
  let modified = fs::metadata(state_path(name)).and_then(|found| found.modified()).ok();
  let same = match (&state.active, stored.as_ref()) {
    (None, Some(old)) => old.complete() == state.complete() && old.active.is_none(),
    (Some(active), Some(old)) => old
      .active
      .as_ref()
      .is_some_and(|before| before.entry == active.entry && before.inner == active.inner && before.fixing == active.fixing && before.rejected == active.rejected),
    (_, None) => false,
  };
  let kept = stored.as_ref().and_then(|old| old.checkpoint.clone()).filter(|_| same);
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

pub(crate) fn load(name: &str) -> anyhow::Result<(Saga, State)> {
  let stored = read_state(name)?;
  let saga = include::read_saga(&stored.saga)?;
  let state = machine::settle(&saga, stored)?;
  Ok((saga, state))
}

pub(crate) fn load_unchanged(name: &str) -> anyhow::Result<(Saga, State)> {
  let (saga, state) = load(name)?;
  pin::refuse_changed(&saga, &state)?;
  Ok((saga, state))
}

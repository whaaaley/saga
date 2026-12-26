use crate::features::APPROVE_FOR_ME;
use crate::gates::review;
use crate::state::agents::UNNAMED;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const LOCAL_CONFIG: &str = ".saga/config.toml";
pub(crate) const READ: &str = "hooks.read";
pub(crate) const WRITE: &str = "hooks.write";
pub(crate) const ISSUES: &str = "hooks.issues";
pub(crate) const READ_NAME: &str = "hooks.read.name";
pub(crate) const WRITE_NAME: &str = "hooks.write.name";
const COMMAND_KEYS: [&str; 3] = [READ, WRITE, ISSUES];
const HOOKS: [&str; 3] = ["read", "write", "issues"];

type Table = serde_json::Map<String, serde_json::Value>;
type Failure = (PathBuf, std::io::Result<String>);

pub(crate) fn global_dir() -> Option<PathBuf> {
  match std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
    Some(folder) => Some(PathBuf::from(folder).join("saga")),
    None => home().map(|home| home.join(".config/saga")),
  }
}

pub(crate) fn global_file() -> Option<PathBuf> {
  global_dir().map(|folder| folder.join("config.toml"))
}

fn home() -> Option<PathBuf> {
  std::env::var_os("HOME").filter(|value| !value.is_empty()).map(PathBuf::from)
}

fn project() -> PathBuf {
  fs::canonicalize(".").unwrap_or_else(|_| PathBuf::from("."))
}

pub(crate) fn local_file() -> PathBuf {
  project().join(LOCAL_CONFIG)
}

pub(crate) fn search_folders() -> Vec<PathBuf> {
  let mut folders = vec![project()];
  folders.extend(global_dir());
  folders
}

pub(crate) fn inputs() -> Vec<PathBuf> {
  let mut files: Vec<PathBuf> = global_file().into_iter().collect();
  files.push(local_file());
  files
}

pub(crate) fn sources() -> Vec<PathBuf> {
  inputs().into_iter().filter(|file| file.is_file()).collect()
}

fn refused(path: &Path, reason: String) -> Failure {
  (path.to_path_buf(), Err(std::io::Error::other(reason)))
}

fn rebase_commands(table: &mut Table, folder: &Path) {
  for key in COMMAND_KEYS {
    if let Some(serde_json::Value::String(command)) = table.get_mut(key) {
      *command = review::rebase_command(command, folder);
    }
  }
}

struct Layer {
  saga: Option<Table>,
  window: Option<Table>,
}

fn flatten_hooks(shown: &Path, saga: &mut Table) -> Result<(), Failure> {
  if let Some(key) = saga.keys().find(|key| key.contains('.')) {
    return Err(refused(shown, format!("saga.{} is not a saga setting", key)));
  }
  let Some(hooks) = saga.remove("hooks") else { return Ok(()) };
  let Some(hooks) = hooks.as_object() else { return Err(refused(shown, String::from("saga.hooks is not a table"))) };
  for (hook, set) in hooks {
    if !HOOKS.contains(&hook.as_str()) {
      return Err(refused(shown, format!("saga.hooks.{} is not a hook", hook)));
    }
    let key = format!("hooks.{}", hook);
    let (command, name) = if key == ISSUES {
      (set.clone(), None)
    } else {
      command_and_name(set).map_err(|reason| refused(shown, format!("saga.{} {}", key, reason)))?
    };
    if key != ISSUES {
      saga.insert(format!("{}.name", key), name.map_or(serde_json::Value::Null, serde_json::Value::String));
    }
    saga.insert(key, command);
  }
  Ok(())
}

/// A plain command names nobody, which also takes back the name another config gave the hook it replaces.
fn command_and_name(set: &serde_json::Value) -> Result<(serde_json::Value, Option<String>), String> {
  let Some(table) = set.as_object() else { return Ok((set.clone(), None)) };
  if let Some(key) = table.keys().find(|key| !["name", "run"].contains(&key.as_str())) {
    return Err(format!("holds {}, and takes only name and run", key));
  }
  let Some(run) = table.get("run") else { return Err(String::from("has no run")) };
  let named = table.get("name").map(|name| name.as_str().map(|name| name.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|name| !name.is_empty()));
  match named {
    Some(None) => Err(String::from("has a name that is not a nonempty string")),
    Some(Some(name)) if name == UNNAMED => Err(format!("has the name {}, which stands for no name", UNNAMED)),
    named => Ok((run.clone(), named.flatten())),
  }
}

fn layer_of(shown: &Path, tables: &Table, folder: Option<&Path>) -> Result<Layer, Failure> {
  let table = |name: &str| tables.get(name).and_then(serde_json::Value::as_object).cloned();
  let mut saga = table("saga");
  if let Some(saga) = saga.as_mut() {
    flatten_hooks(shown, saga)?;
  }
  if let (Some(saga), Some(folder)) = (saga.as_mut(), folder) {
    rebase_commands(saga, folder);
  }
  Ok(Layer { saga, window: table("saga-window") })
}

fn checked(shown: &Path, tables: &Table, layer: &Layer) -> Result<(), Failure> {
  let mut probe = Table::new();
  for (name, value) in tables {
    if name != "project" {
      probe.insert(name.clone(), value.clone());
    }
  }
  if let Some(saga) = &layer.saga {
    probe.insert(String::from("saga"), serde_json::Value::Object(saga.clone()));
  }
  if let Some(window) = &layer.window {
    probe.insert(String::from("saga-window"), serde_json::Value::Object(window.clone()));
  }
  let text = serde_json::Value::Object(probe).to_string();
  match review::tools_config_of(shown, &Ok(text.clone())) {
    Ok(_) => Ok(()),
    Err(_) => Err((shown.to_path_buf(), Ok(text))),
  }
}

fn parsed(path: &Path, shown: &Path) -> Result<Option<Table>, Failure> {
  let text = match fs::read_to_string(path) {
    Ok(text) => text,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
    Err(error) => return Err((shown.to_path_buf(), Err(error))),
  };
  toml::from_str::<Table>(&text).map(Some).map_err(|error| refused(shown, error.message().trim().to_string()))
}

const MACHINE_ONLY: [&str; 3] = ["sound_command", "subpixel_text", "shortcuts_on_start"];

fn sound_elsewhere(shown: &Path, window: &Option<Table>) -> Result<(), Failure> {
  if let Some(key) = MACHINE_ONLY.iter().find(|key| window.as_ref().is_some_and(|window| window.contains_key(**key))) {
    let global = global_file().map(|file| file.display().to_string()).unwrap_or_default();
    return Err(refused(shown, format!("saga-window.{} is allowed only in the top-level [saga-window] of {}", key, global)));
  }
  Ok(())
}

fn approval_elsewhere(shown: &Path, saga: &Option<Table>) -> Result<(), Failure> {
  if saga.as_ref().is_some_and(|saga| saga.contains_key(APPROVE_FOR_ME)) {
    let reason = format!("{} in {} belongs in the global config", APPROVE_FOR_ME, shown.display());
    return Err((shown.to_path_buf(), Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, reason))));
  }
  Ok(())
}

fn machine_settings_taken(shown: &Path, window: &mut Table) -> Result<(), Failure> {
  for key in ["subpixel_text", "shortcuts_on_start"] {
    if window.get(key).is_some_and(|value| !value.is_boolean()) {
      return Err(refused(shown, format!("saga-window.{} takes true or false", key)));
    }
  }
  for key in MACHINE_ONLY {
    window.remove(key);
  }
  Ok(())
}

fn expanded(key: &str) -> Option<PathBuf> {
  if let Some(rest) = key.strip_prefix("~/") {
    return home().map(|home| home.join(rest));
  }
  Path::new(key).is_absolute().then(|| PathBuf::from(key))
}

pub(crate) fn rank(key: &str, here: &Path) -> Option<(bool, usize)> {
  let (folder, every) = match key.strip_suffix("/**") {
    Some(folder) => (folder, true),
    None => (key.strip_suffix('/').filter(|folder| !folder.is_empty()).unwrap_or(key), false),
  };
  let folder = expanded(folder)?;
  let folder = fs::canonicalize(&folder).unwrap_or(folder);
  let matches = if every { here.starts_with(&folder) && here != folder } else { here == folder };
  matches.then(|| (!every, folder.as_os_str().len()))
}

fn project_layers(path: &Path, tables: &Table, folder: &Path) -> Result<Vec<Layer>, Failure> {
  let Some(projects) = tables.get("project") else { return Ok(Vec::new()) };
  let Some(projects) = projects.as_object() else { return Err(refused(path, String::from("project is not a table"))) };
  let here = project();
  let mut matched = Vec::new();
  for (key, value) in projects {
    let folder_key = key.strip_suffix("/**").unwrap_or(key);
    let (Some(value), Some(_)) = (value.as_object(), expanded(folder_key.strip_suffix('/').filter(|folder| !folder.is_empty()).unwrap_or(folder_key))) else {
      return Err(refused(path, format!("project.{} is not an absolute or ~/ path", key)));
    };
    let layer = layer_of(path, value, Some(folder))?;
    sound_elsewhere(path, &layer.window)?;
    checked(path, &Table::new(), &layer)?;
    if let Some(found) = rank(key, &here) {
      matched.push((found, layer));
    }
  }
  matched.sort_by_key(|(found, _)| *found);
  Ok(matched.into_iter().map(|(_, layer)| layer).collect())
}

fn layers() -> Result<Vec<Layer>, Failure> {
  let mut found = Vec::new();
  if let Some(path) = global_file()
    && let Some(tables) = parsed(&path, &path)?
  {
    let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut top = layer_of(&path, &tables, Some(&folder))?;
    if let Some(window) = top.window.as_mut() {
      machine_settings_taken(&path, window)?;
    }
    checked(&path, &tables, &top)?;
    found.push(top);
    found.extend(project_layers(&path, &tables, &folder)?);
  }
  let shown = PathBuf::from(LOCAL_CONFIG);
  if let Some(tables) = parsed(&local_file(), &shown)? {
    let local = layer_of(&shown, &tables, None)?;
    approval_elsewhere(&shown, &local.saga)?;
    sound_elsewhere(&shown, &local.window)?;
    checked(&shown, &tables, &local)?;
    found.push(local);
  }
  Ok(found)
}

pub(crate) fn load() -> Failure {
  let shown = PathBuf::from(LOCAL_CONFIG);
  let found = match layers() {
    Ok(found) => found,
    Err(failure) => return failure,
  };
  if found.is_empty() {
    return (shown, Err(std::io::Error::from(std::io::ErrorKind::NotFound)));
  }
  let mut saga: Option<Table> = None;
  let mut window: Option<Table> = None;
  for layer in found {
    for (slot, table) in [(&mut saga, layer.saga), (&mut window, layer.window)] {
      if let Some(table) = table {
        slot.get_or_insert_with(Table::new).extend(table);
      }
    }
  }
  let mut merged = Table::new();
  merged.extend(saga.map(|table| (String::from("saga"), serde_json::Value::Object(table))));
  merged.extend(window.map(|table| (String::from("saga-window"), serde_json::Value::Object(table))));
  (shown, Ok(serde_json::Value::Object(merged).to_string()))
}

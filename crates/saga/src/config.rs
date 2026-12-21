use crate::gates::review;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const LOCAL_CONFIG: &str = ".saga/config.toml";
pub(crate) const REVIEW: &str = "hooks.review";
pub(crate) const BUILD: &str = "hooks.build";
pub(crate) const ISSUES: &str = "hooks.issues";
const COMMAND_KEYS: [&str; 3] = [REVIEW, BUILD, ISSUES];
const HOOKS: [&str; 3] = ["review", "build", "issues"];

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

pub(crate) fn script_file(text: &str) -> Option<PathBuf> {
  let named = Path::new(text);
  let global = global_dir().filter(|folder| named.is_absolute() && (named.starts_with(folder) || fs::canonicalize(folder).is_ok_and(|real| named.starts_with(real))));
  let root = fs::canonicalize(global.unwrap_or_else(project)).ok()?;
  fs::canonicalize(text).ok().filter(|resolved| resolved.starts_with(&root) && resolved.is_file())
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

fn rebased(value: &serde_json::Value, folder: &Path) -> serde_json::Value {
  match value.as_array() {
    Some(items) => serde_json::Value::Array(items.iter().map(|item| rebased(item, folder)).collect()),
    None => value.as_str().map_or_else(|| value.clone(), |command| serde_json::Value::String(review::rebase_command(command, folder))),
  }
}

fn rebase_commands(table: &mut Table, folder: &Path) {
  for key in COMMAND_KEYS {
    if let Some(value) = table.get(key) {
      table.insert(String::from(key), rebased(value, folder));
    }
  }
  if let Some(serde_json::Value::Object(agents)) = table.get_mut("agents") {
    for value in agents.values_mut() {
      *value = rebased(value, folder);
    }
  }
}

struct Layer {
  saga: Option<Table>,
  window: Option<Table>,
}

fn commands_in(value: &serde_json::Value) -> Vec<String> {
  match value.as_array() {
    Some(items) => items.iter().flat_map(commands_in).collect(),
    None => value.as_str().map(String::from).into_iter().collect(),
  }
}

fn absolute_in(shown: &Path, saga: &Table, root: &Path) -> Result<(), Failure> {
  let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
  let outside = |script: &String| !fs::canonicalize(script).unwrap_or_else(|_| PathBuf::from(script)).starts_with(&root);
  let mut named: Vec<(String, String)> = Vec::new();
  for key in [REVIEW, ISSUES] {
    named.extend(saga.get(key).map(commands_in).unwrap_or_default().into_iter().map(|command| (String::from(key), command)));
  }
  for (name, value) in saga.get("agents").and_then(serde_json::Value::as_object).into_iter().flatten() {
    named.extend(commands_in(value).into_iter().map(|command| (format!("agents.{}", name), command)));
  }
  match named.iter().find_map(|(key, command)| review::absolute_scripts(command).into_iter().find(outside).map(|script| (key, script))) {
    Some((key, script)) => Err(refused(shown, format!("saga.{} uses {}, outside the folder of this file, which saga cannot read for the script it runs", key, script))),
    None => Ok(()),
  }
}

fn flatten_hooks(shown: &Path, saga: &mut Table) -> Result<(), Failure> {
  if let Some(key) = saga.keys().find(|key| key.contains('.')) {
    return Err(refused(shown, format!("saga.{} is not a saga setting", key)));
  }
  let Some(hooks) = saga.remove("hooks") else { return Ok(()) };
  let Some(hooks) = hooks.as_object() else { return Err(refused(shown, String::from("saga.hooks is not a table"))) };
  for (hook, command) in hooks {
    if !HOOKS.contains(&hook.as_str()) {
      return Err(refused(shown, format!("saga.hooks.{} is not a hook", hook)));
    }
    saga.insert(format!("hooks.{}", hook), command.clone());
  }
  Ok(())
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
  absolute_in(shown, saga.as_ref().unwrap_or(&Table::new()), &folder.map_or_else(project, Path::to_path_buf))?;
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

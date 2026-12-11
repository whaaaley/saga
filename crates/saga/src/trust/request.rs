use crate::commands::registry;
use crate::format::include;
use crate::gates::keys;
use crate::state::store;
use crate::trust::sign;
use crate::trust::sign::{NO_STATE_FOLDER, Sealed};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

// A request as saga files it: the contract's fields the window reads, then the saga and slot saga finds it by.
#[derive(Deserialize, Serialize, Clone)]
pub(crate) struct RequestFile {
  pub(crate) tool: String,
  pub(crate) project: String,
  pub(crate) kind: String,
  pub(crate) title: String,
  pub(crate) detail: String,
  pub(crate) binding: String,
  pub(crate) saga: String,
  pub(crate) slot: String,
}

// What a request asks, beside its saga and slot.
pub(crate) struct Asking<'a> {
  pub(crate) kind: &'a str,
  pub(crate) title: String,
  pub(crate) detail: String,
  pub(crate) binding: &'a str,
}

pub(crate) const NO_REQUEST_FOLDER: &str = "no folder for requests: set XDG_STATE_HOME";

// This project's path under a per-user folder, its leading `/` dropped.
fn project_relative() -> Option<PathBuf> {
  let project = fs::canonicalize(".").ok()?;
  Some(project.strip_prefix("/").unwrap_or(&project).to_path_buf())
}

// saga's own state folder for this project, holding the secret and the decided ledger.
pub(crate) fn project_state_folder() -> Option<PathBuf> {
  Some(registry::registry_path()?.with_file_name("").join(project_relative()?))
}

// The user's unlock folder, or none when neither XDG_STATE_HOME nor HOME is set.
pub(crate) fn key_folder() -> Option<PathBuf> {
  registry::registry_path().map(|registry| registry.with_file_name("unlock"))
}

// The folder holding this project's saga requests.
pub(crate) fn request_folder() -> Option<PathBuf> {
  Some(key_folder()?.join(project_relative()?).join("saga"))
}

// The request id for a key: the head of its hash, so the id names the request without carrying the key.
pub(crate) fn request_id(key: &str) -> String {
  keys::hash_key(key.trim())[..16].to_string()
}

fn read_request_file(path: &Path) -> Option<RequestFile> {
  toml::from_str(&fs::read_to_string(path).ok()?).ok()
}

// Every request file saga filed for this project, by its id.
pub(crate) fn filed_requests() -> Vec<(String, RequestFile)> {
  let Some(folder) = request_folder() else { return Vec::new() };
  let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
  let filed = |path: PathBuf| Some((include::stem(&path.to_string_lossy()), path.extension().is_some_and(|extension| extension == "toml").then(|| read_request_file(&path))??));
  entries.flatten().filter_map(|entry| filed(entry.path())).collect()
}

pub(crate) fn read_request(id: &str) -> Option<RequestFile> {
  if !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
    return None;
  }
  read_request_file(&request_folder()?.join(format!("{}.toml", id)))
}

// The id and key of the request filed for a saga's slot, none when no whole pair stands.
pub(crate) fn slot_key(name: &str, slot: &str) -> Option<(String, String)> {
  let (id, _) = filed_requests().into_iter().find(|(_, file)| file.saga == name && file.slot == slot)?;
  let key = fs::read_to_string(request_folder()?.join(format!("{}.key", id))).ok()?;
  Some((id, key.trim().to_string()))
}

// Removes a request's two files, the request first so the window never shows one without its key.
pub(crate) fn remove_request(id: &str) -> anyhow::Result<()> {
  let folder = request_folder().ok_or(NO_REQUEST_FOLDER).map_err(anyhow::Error::msg)?;
  store::remove_present(&folder.join(format!("{}.toml", id)))?;
  store::remove_present(&folder.join(format!("{}.key", id)))
}

pub(crate) fn retire_slot(name: &str, slot: &str) {
  for (id, file) in filed_requests() {
    if file.saga == name && file.slot == slot {
      let _ = remove_request(&id);
    }
  }
}

// Whether any request of a saga is still filed.
pub(crate) fn has_requests(name: &str) -> bool {
  filed_requests().iter().any(|(_, file)| file.saga == name)
}

fn write_private(folder: &Path, name: &str, text: &str) -> anyhow::Result<()> {
  use std::io::Write;
  use std::os::unix::fs::OpenOptionsExt;
  let temporary = folder.join(format!(".{}.{}.tmp", name, std::process::id()));
  // A file left at the temporary path keeps its own mode, so it goes first and the text lands in a new private file.
  let _ = fs::remove_file(&temporary);
  let cannot = |error: std::io::Error| format!("{}: {}", NO_REQUEST_FOLDER, error);
  let mut file = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&temporary).map_err(cannot).map_err(anyhow::Error::msg)?;
  file.write_all(text.as_bytes()).map_err(cannot).map_err(anyhow::Error::msg)?;
  file.sync_all().map_err(cannot).map_err(anyhow::Error::msg)?;
  fs::rename(&temporary, folder.join(name)).map_err(cannot).map_err(anyhow::Error::msg)
}

// Files a fresh request for a saga's slot, replacing the one standing there: the key first and the request second, each
// renamed into place, so the window never reads half a request or one without its key; it returns the new key.
pub(crate) fn file_request(name: &str, slot: &str, asking: Asking) -> anyhow::Result<String> {
  use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
  let folder = request_folder().ok_or(NO_REQUEST_FOLDER).map_err(anyhow::Error::msg)?;
  let cannot = |error: std::io::Error| format!("{}: {}", NO_REQUEST_FOLDER, error);
  fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).map_err(cannot).map_err(anyhow::Error::msg)?;
  fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).map_err(cannot).map_err(anyhow::Error::msg)?;
  retire_slot(name, slot);
  let key = keys::fresh_id()?;
  let id = request_id(&key);
  let file = RequestFile {
    tool: String::from("saga"),
    project: fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default(),
    kind: String::from(asking.kind),
    title: asking.title,
    detail: asking.detail,
    binding: String::from(asking.binding),
    saga: String::from(name),
    slot: String::from(slot),
  };
  let text = toml::to_string(&file).map_err(anyhow::Error::from)?;
  write_private(&folder, &format!("{}.key", id), &key)?;
  write_private(&folder, &format!("{}.toml", id), &text)?;
  Ok(key)
}

// Removes each key file no request names, so a key left by a cut-off write opens nothing and clutters nothing.
pub(crate) fn remove_orphan_keys() {
  let Some(folder) = request_folder() else { return };
  let Ok(entries) = fs::read_dir(&folder) else { return };
  for entry in entries.flatten() {
    let path = entry.path();
    if path.extension().is_some_and(|extension| extension == "key") && !path.with_extension("toml").exists() {
      let _ = fs::remove_file(path);
    }
  }
}

// A decision the user made in the window, signed into the ledger before saga acts on it, holding the key's hash so the
// key file stays the key's only copy.
#[derive(Deserialize, Serialize, Clone)]
pub(crate) struct Decision {
  pub(crate) id: String,
  pub(crate) answer: String,
  pub(crate) hash: String,
  pub(crate) saga: String,
  pub(crate) slot: String,
  pub(crate) kind: String,
  // The code the window gave the press on standard input, or empty for a press made anywhere else.
  #[serde(default)]
  pub(crate) window: String,
  pub(crate) done: bool,
  // Why the press changed nothing, as it printed, when it was refused as stale; empty for a press that acted.
  #[serde(default)]
  pub(crate) stale: String,
}

fn ledger_folder() -> Option<PathBuf> {
  Some(project_state_folder()?.join("decided"))
}

pub(crate) fn write_decision(decision: &Decision) -> anyhow::Result<()> {
  let folder = ledger_folder().ok_or(NO_STATE_FOLDER).map_err(anyhow::Error::msg)?;
  fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  let text = toml::to_string(decision).map_err(anyhow::Error::from)?;
  let path = folder.join(format!("{}.toml", decision.id));
  store::write_file(&path.to_string_lossy(), &sign::sealed(Sealed::Decided, &decision.id, &text)?)
}

pub(crate) fn read_decision(id: &str) -> Option<Decision> {
  let path = ledger_folder()?.join(format!("{}.toml", id));
  let body = sign::unseal(Sealed::Decided, id, &fs::read(path).ok()?).ok()?;
  toml::from_str(&body).ok()
}

// Every decision the ledger holds that has not finished.
pub(crate) fn unfinished_decisions() -> Vec<Decision> {
  let Some(folder) = ledger_folder() else { return Vec::new() };
  let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
  let ids: Vec<String> = entries.flatten().map(|entry| include::stem(&entry.path().to_string_lossy())).collect();
  ids.iter().filter_map(|id| read_decision(id)).filter(|decision| !decision.done).collect()
}

// Refiles a saga's request under a new slot, as when an entry gains an id, keeping its key.
pub(crate) fn move_slot(name: &str, from: &str, to: &str) {
  if from == to {
    return;
  }
  let Some(folder) = request_folder() else { return };
  for (id, mut file) in filed_requests() {
    if file.saga == name && file.slot == from {
      file.slot = String::from(to);
      if let Ok(text) = toml::to_string(&file) {
        let _ = write_private(&folder, &format!("{}.toml", id), &text);
      }
    }
  }
}

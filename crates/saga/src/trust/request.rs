use crate::commands::registry;
use crate::format::include;
use crate::gates::keys;
use crate::state::store;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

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
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) answered: String,
}

pub(crate) struct Asking<'a> {
  pub(crate) kind: &'a str,
  pub(crate) title: String,
  pub(crate) detail: String,
  pub(crate) binding: &'a str,
}

pub(crate) const NO_STATE_FOLDER: &str = "no state folder for saga: set XDG_STATE_HOME";

pub(crate) const NO_REQUEST_FOLDER: &str = "no folder for requests: set XDG_STATE_HOME";

fn project_relative() -> Option<PathBuf> {
  let project = fs::canonicalize(".").ok()?;
  Some(project.strip_prefix("/").unwrap_or(&project).to_path_buf())
}

pub(crate) fn project_state_folder() -> Option<PathBuf> {
  Some(registry::registry_path()?.with_file_name("").join(project_relative()?))
}

pub(crate) fn key_folder() -> Option<PathBuf> {
  registry::registry_path().map(|registry| registry.with_file_name("unlock"))
}

pub(crate) fn request_folder() -> Option<PathBuf> {
  Some(key_folder()?.join(project_relative()?).join("saga"))
}

fn read_request_file(path: &Path) -> Option<RequestFile> {
  toml::from_str(&fs::read_to_string(path).ok()?).ok()
}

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

pub(crate) fn slot_request(name: &str, slot: &str) -> Option<(String, RequestFile)> {
  filed_requests().into_iter().find(|(_, file)| file.saga == name && file.slot == slot)
}

pub(crate) fn file_once(name: &str, slot: &str, asking: Asking) -> anyhow::Result<()> {
  let filed = slot_request(name, slot).is_some_and(|(_, file)| file.binding == asking.binding && file.title == asking.title && file.detail == asking.detail);
  if filed {
    return Ok(());
  }
  file_request(name, slot, asking).map(drop)
}

pub(crate) fn remove_request(id: &str) -> anyhow::Result<()> {
  let folder = request_folder().ok_or(NO_REQUEST_FOLDER).map_err(anyhow::Error::msg)?;
  store::remove_present(&folder.join(format!("{}.toml", id)))
}

pub(crate) fn retire_slot(name: &str, slot: &str) {
  for (id, file) in filed_requests() {
    if file.saga == name && file.slot == slot {
      let _ = remove_request(&id);
    }
  }
}

pub(crate) fn has_requests(name: &str) -> bool {
  filed_requests().iter().any(|(_, file)| file.saga == name)
}

fn write_private(folder: &Path, name: &str, text: &str) -> anyhow::Result<()> {
  use std::io::Write;
  use std::os::unix::fs::OpenOptionsExt;
  let temporary = folder.join(format!(".{}.{}.tmp", name, std::process::id()));
  let _ = fs::remove_file(&temporary);
  let cannot = |error: std::io::Error| format!("{}: {}", NO_REQUEST_FOLDER, error);
  let mut file = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&temporary).map_err(cannot).map_err(anyhow::Error::msg)?;
  file.write_all(text.as_bytes()).map_err(cannot).map_err(anyhow::Error::msg)?;
  file.sync_all().map_err(cannot).map_err(anyhow::Error::msg)?;
  fs::rename(&temporary, folder.join(name)).map_err(cannot).map_err(anyhow::Error::msg)
}

pub(crate) fn file_request(name: &str, slot: &str, asking: Asking) -> anyhow::Result<String> {
  use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
  let folder = request_folder().ok_or(NO_REQUEST_FOLDER).map_err(anyhow::Error::msg)?;
  let cannot = |error: std::io::Error| format!("{}: {}", NO_REQUEST_FOLDER, error);
  fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).map_err(cannot).map_err(anyhow::Error::msg)?;
  fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).map_err(cannot).map_err(anyhow::Error::msg)?;
  retire_slot(name, slot);
  let id = keys::random_hex::<8>()?;
  let file = RequestFile {
    tool: String::from("saga"),
    project: fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default(),
    kind: String::from(asking.kind),
    title: asking.title,
    detail: asking.detail,
    binding: String::from(asking.binding),
    saga: String::from(name),
    slot: String::from(slot),
    answered: String::new(),
  };
  let text = toml::to_string(&file).map_err(anyhow::Error::from)?;
  write_private(&folder, &format!("{}.toml", id), &text)?;
  Ok(id)
}

pub(crate) fn mark_answered(id: &str, answer: &str) -> anyhow::Result<()> {
  let folder = request_folder().ok_or(NO_REQUEST_FOLDER).map_err(anyhow::Error::msg)?;
  let Some(file) = read_request(id) else { return Ok(()) };
  let answered = RequestFile { answered: String::from(answer), ..file };
  write_private(&folder, &format!("{}.toml", id), &toml::to_string(&answered).map_err(anyhow::Error::from)?)
}

pub(crate) fn unfinished() -> Vec<(String, String)> {
  filed_requests().into_iter().filter(|(_, file)| !file.answered.is_empty()).map(|(id, file)| (id, file.answered)).collect()
}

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

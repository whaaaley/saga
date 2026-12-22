use crate::commands::registry;
use crate::format::include;
use crate::state::store;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Serialize, Clone, PartialEq)]
pub(crate) struct RequestFile {
  pub(crate) tool: String,
  pub(crate) project: String,
  pub(crate) kind: String,
  pub(crate) title: String,
  pub(crate) detail: String,
}

impl RequestFile {
  pub(crate) fn new(kind: &str, title: String, detail: String) -> RequestFile {
    RequestFile {
      tool: String::from("saga"),
      project: fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default(),
      kind: String::from(kind),
      title,
      detail,
    }
  }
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

fn request_folder() -> Option<PathBuf> {
  let unlock = registry::registry_path()?.with_file_name("unlock");
  Some(unlock.join(project_relative()?).join("saga"))
}

pub(crate) fn filed() -> Vec<String> {
  let Some(folder) = request_folder() else { return Vec::new() };
  let paths = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
  paths.filter(|path| path.extension().is_some_and(|extension| extension == "toml")).map(|path| include::stem(&path.to_string_lossy())).collect()
}

pub(crate) fn remove(id: &str) -> anyhow::Result<()> {
  let folder = request_folder().ok_or(NO_REQUEST_FOLDER).map_err(anyhow::Error::msg)?;
  store::remove_present(&folder.join(format!("{}.toml", id)))
}

pub(crate) fn file(id: &str, file: &RequestFile) -> anyhow::Result<()> {
  use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
  let folder = request_folder().ok_or(NO_REQUEST_FOLDER).map_err(anyhow::Error::msg)?;
  let name = format!("{}.toml", id);
  let text = toml::to_string(file).map_err(anyhow::Error::from)?;
  if fs::read_to_string(folder.join(&name)).is_ok_and(|filed| filed == text) {
    return Ok(());
  }
  let cannot = |error: std::io::Error| anyhow::anyhow!("{}: {}", NO_REQUEST_FOLDER, error);
  fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).map_err(cannot)?;
  fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).map_err(cannot)?;
  write_private(&folder, &name, &text).map_err(cannot)
}

fn write_private(folder: &Path, name: &str, text: &str) -> std::io::Result<()> {
  use std::io::Write;
  use std::os::unix::fs::OpenOptionsExt;
  let temporary = folder.join(format!(".{}.{}.tmp", name, std::process::id()));
  let _ = fs::remove_file(&temporary);
  let mut file = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&temporary)?;
  file.write_all(text.as_bytes())?;
  file.sync_all()?;
  fs::rename(&temporary, folder.join(name))
}

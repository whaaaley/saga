use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub fn registry_under(state_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
  match state_home.filter(|folder| !folder.is_empty()) {
    Some(folder) => Some(Path::new(folder).join("saga/projects")),
    None => home.filter(|folder| !folder.is_empty()).map(|home| Path::new(home).join(".local/state/saga/projects")),
  }
}

#[cfg(unix)]
fn path_of(bytes: &[u8]) -> PathBuf {
  use std::os::unix::ffi::OsStrExt;
  PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(windows)]
fn path_of(bytes: &[u8]) -> PathBuf {
  PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

pub fn listed_projects(bytes: &[u8]) -> Vec<PathBuf> {
  bytes.split(|byte| *byte == 0).filter(|path| !path.is_empty()).map(path_of).collect()
}

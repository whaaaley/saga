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

/// Whether a path is in a folder for temporary files: the system's own, or any folder named `tmp`.
fn temporary(path: &Path, system: &Path) -> bool {
  path.starts_with(system) || path.iter().any(|part| part == "tmp")
}

/// The registered projects a window shows unasked, without those in a temporary folder.
/// A registry that is itself in one belongs to a test or a demo, which sees all of its own.
pub fn shown_projects(registry: &Path, bytes: &[u8], system: &Path) -> Vec<PathBuf> {
  let mut listed = listed_projects(bytes);
  if !temporary(registry, system) {
    listed.retain(|project| !temporary(project, system));
  }
  listed
}

#[cfg(test)]
mod tests {
  use super::*;

  const LISTED: &[u8] = b"/home/a/work/csv\0/tmp/demo\0/home/a/.agent/jobs/7/tmp/proj\0/scratch/x\0/home/a/work/tmpfiles\0";

  fn shown(registry: &str) -> Vec<String> {
    let found = shown_projects(Path::new(registry), LISTED, Path::new("/scratch"));
    found.into_iter().map(|project| project.display().to_string()).collect()
  }

  #[test]
  fn a_project_in_a_temporary_folder_is_not_shown_unasked() {
    assert_eq!(shown("/home/a/.local/state/saga/projects"), ["/home/a/work/csv", "/home/a/work/tmpfiles"]);
  }

  #[test]
  fn a_registry_in_a_temporary_folder_shows_all_of_its_own() {
    assert_eq!(shown("/tmp/test/state/saga/projects").len(), 5);
    assert_eq!(shown("/scratch/state/saga/projects").len(), 5);
  }
}

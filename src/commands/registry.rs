use crate::*;

// The per-user list of every project a saga was started in, or none with neither folder set.
pub(crate) fn registry_path() -> Option<PathBuf> {
  let state_home = std::env::var_os("XDG_STATE_HOME").filter(|folder| !folder.is_empty());
  match state_home {
    Some(folder) => Some(PathBuf::from(folder).join("saga/projects")),
    None => std::env::var_os("HOME").filter(|folder| !folder.is_empty()).map(|home| PathBuf::from(home).join(".local/state/saga/projects")),
  }
}

pub(crate) fn listed_projects(bytes: &[u8]) -> Vec<PathBuf> {
  bytes.split(|byte| *byte == 0).filter(|path| !path.is_empty()).map(|path| PathBuf::from(std::ffi::OsStr::from_bytes(path))).collect()
}

// Adds this project to the registry when it is not listed, dropping listed projects whose state folder is gone, and
// replaces the file whole so a reader never sees a half-written list.
pub(crate) fn enroll() -> Result<(), String> {
  let Some(registry) = registry_path() else { return Ok(()) };
  let project = fs::canonicalize(".").map_err(|error| format!("cannot resolve this project: {}", error))?;
  if fs::read(&registry).is_ok_and(|bytes| listed_projects(&bytes).contains(&project)) {
    return Ok(());
  }
  let folder = registry.with_file_name("");
  fs::create_dir_all(&folder).map_err(|error| format!("cannot create {}: {}", folder.display(), error))?;
  let lock_path = registry.with_file_name("projects.lock");
  let opened = fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path);
  let lock = opened.map_err(|error| format!("cannot open {}: {}", lock_path.display(), error))?;
  lock.lock().map_err(|error| format!("cannot lock {}: {}", lock_path.display(), error))?;
  let listed = match fs::read(&registry) {
    Ok(bytes) => listed_projects(&bytes),
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
    Err(error) => return Err(format!("cannot read {}: {}", registry.display(), error)),
  };
  let mut kept: Vec<PathBuf> = listed.into_iter().filter(|listed| listed.join(STATES).is_dir()).collect();
  if !kept.contains(&project) {
    kept.push(project);
  }
  let mut bytes = Vec::new();
  for listed in &kept {
    bytes.extend_from_slice(listed.as_os_str().as_bytes());
    bytes.push(0);
  }
  let temporary = registry.with_file_name(format!("projects.{}.tmp", std::process::id()));
  fs::write(&temporary, bytes).map_err(|error| format!("cannot write {}: {}", temporary.display(), error))?;
  fs::rename(&temporary, &registry).map_err(|error| format!("cannot replace {}: {}", registry.display(), error))
}

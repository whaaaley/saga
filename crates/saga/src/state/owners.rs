use std::fs;
use std::path::{Path, PathBuf};

use crate::commands::registry;
use crate::format::projects;
use crate::progression::types::STATES;
use crate::requests::request;

pub(crate) const BAD_ID: &str = "--session takes an id of letters, digits and dashes";

#[derive(Debug)]
pub(crate) struct Claimed;

impl std::fmt::Display for Claimed {
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    formatter.write_str("claimed by another session")
  }
}

impl std::error::Error for Claimed {}

pub(crate) fn checked(id: &str) -> anyhow::Result<&str> {
  if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
    return Ok(id);
  }
  Err(anyhow::Error::msg(BAD_ID))
}

fn path(name: &str) -> Option<PathBuf> {
  Some(request::project_state_folder()?.join("owners").join(name))
}

pub(crate) fn owner(name: &str) -> Option<String> {
  let text = fs::read_to_string(path(name)?).ok()?;
  Some(String::from(text.trim())).filter(|owner| !owner.is_empty())
}

/// Whether a driver of the saga's session runs, which would wake its agent.
pub(crate) fn listens(name: &str) -> bool {
  let lock = |session: String| fs::File::open(request::project_state_folder()?.join("waits").join(format!("{}.lock", session))).ok();
  owner(name).and_then(lock).is_some_and(|lock| lock.try_lock().is_err())
}

pub(crate) fn drives(name: &str, session: &str) -> bool {
  owner(name).is_none_or(|owner| owner == session)
}

pub(crate) fn guard(owner: Option<&str>, session: Option<&str>) -> anyhow::Result<()> {
  match (owner, session) {
    (Some(owner), Some(session)) if owner != session => Err(Claimed.into()),
    _ => Ok(()),
  }
}

pub(crate) fn unclaimed<T>(ran: anyhow::Result<T>) -> anyhow::Result<Option<T>> {
  match ran {
    Err(error) if error.is::<Claimed>() => Ok(None),
    ran => ran.map(Some),
  }
}

pub(crate) fn set(name: &str, session: &str) -> anyhow::Result<()> {
  let path = path(name).ok_or_else(|| anyhow::Error::msg(crate::requests::request::NO_STATE_FOLDER))?;
  let folder = path.parent().unwrap_or(&path);
  fs::create_dir_all(folder).map_err(|error| anyhow::anyhow!("cannot create {}: {}", folder.display(), error))?;
  let partial = path.with_extension(format!("{}.partial", std::process::id()));
  fs::write(&partial, format!("{}\n", session)).map_err(|error| anyhow::anyhow!("cannot write {}: {}", partial.display(), error))?;
  fs::rename(&partial, &path).map_err(|error| anyhow::anyhow!("cannot write {}: {}", path.display(), error))
}

pub(crate) fn clear(name: &str) {
  let _ = path(name).map(fs::remove_file);
}

pub(crate) struct Places {
  pub(crate) here: Option<PathBuf>,
  pub(crate) elsewhere: Vec<PathBuf>,
}

pub(crate) fn places(session: &str) -> anyhow::Result<Places> {
  let from = fs::canonicalize(".").map_err(|error| anyhow::anyhow!("cannot resolve this folder: {}", error))?;
  let here = from.ancestors().find(|folder| folder.join(STATES).is_dir()).map(Path::to_path_buf);
  let registry = registry::registry_path().ok_or_else(|| anyhow::Error::msg(request::NO_STATE_FOLDER))?;
  let listed = projects::listed_projects(&fs::read(&registry).unwrap_or_default());
  let root = registry.with_file_name("");
  let mut elsewhere: Vec<PathBuf> = listed.into_iter().filter(|project| Some(project) != here.as_ref() && owns_in(&root, project, session)).collect();
  elsewhere.sort();
  Ok(Places { here, elsewhere })
}

fn owns_in(root: &Path, project: &Path, session: &str) -> bool {
  let owners = root.join(project.strip_prefix("/").unwrap_or(project)).join("owners");
  fs::read_dir(owners).into_iter().flatten().flatten().any(|entry| {
    let state = project.join(STATES).join(entry.file_name()).with_added_extension("toml");
    state.is_file() && fs::read_to_string(entry.path()).is_ok_and(|owner| owner.trim() == session)
  })
}

pub(crate) fn enter(project: &Path) -> anyhow::Result<()> {
  std::env::set_current_dir(project).map_err(|error| anyhow::anyhow!("cannot enter {}: {}", project.display(), error))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_claimed_drive_reads_as_skipped() {
    assert!(unclaimed::<u8>(Err(Claimed.into())).unwrap().is_none());
    assert_eq!(unclaimed(Ok(3)).unwrap(), Some(3));
    assert!(unclaimed::<u8>(Err(anyhow::Error::msg("other"))).is_err());
  }

  #[test]
  fn only_another_sessions_ownership_stops_a_drive() {
    assert!(guard(Some("a"), Some("b")).unwrap_err().is::<Claimed>());
    assert!(guard(Some("a"), Some("a")).is_ok());
    assert!(guard(None, Some("b")).is_ok());
    assert!(guard(Some("a"), None).is_ok());
  }

  #[test]
  fn a_claim_names_why_it_stopped() {
    assert_eq!(Claimed.to_string(), "claimed by another session");
  }
}

use crate::format::saga::Saga;
use crate::output::warn;
use crate::progression::types::State;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const SHOWN: [&str; 2] = [".saga/design", ".saga/screens"];

pub(crate) fn place(saga: &Saga, index: usize) -> Option<(usize, usize)> {
  let at = saga.entries.iter().position(|entry| entry.first <= index && index < entry.first + entry.count)?;
  Some((at, index - saga.entries[at].first))
}

pub(crate) fn signed_at(saga: &Saga, state: &State, index: usize) -> Option<u64> {
  let (at, inner) = place(saga, index)?;
  state.signed.iter().find(|signed| signed.id == saga.entries[at].id && signed.inner == inner).map(|signed| signed.at)
}

pub(crate) fn listed(saga: &Saga, state: &State, index: usize) -> Vec<PathBuf> {
  let Some((at, _)) = place(saga, index) else { return Vec::new() };
  let chapter = saga.entries[..=at].iter().rev().find(|entry| entry.group.is_some());
  let Some(began) = chapter.and_then(|chapter| state.began.iter().find(|began| began.id == chapter.id)) else {
    return Vec::new();
  };
  let since = UNIX_EPOCH + Duration::from_millis(began.at);
  let opens = |id: &str| saga.entries.iter().any(|entry| entry.id == id && entry.group.is_some());
  let next = state.began.iter().filter(|other| opens(&other.id)).map(|other| other.at).filter(|at| *at > began.at).min();
  let until = signed_at(saga, state, index).into_iter().chain(next).min().map(|at| UNIX_EPOCH + Duration::from_millis(at));
  let shown = |written: std::time::SystemTime| written >= since && until.is_none_or(|until| written < until);
  let mut found: Vec<PathBuf> = SHOWN
    .into_iter()
    .filter_map(|folder| fs::read_dir(folder).ok())
    .flatten()
    .filter_map(Result::ok)
    .map(|file| file.path())
    .filter(|path| path.extension().is_some_and(|extension| extension == "png"))
    .filter(|path| fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.modified().is_ok_and(shown)))
    .collect();
  found.sort();
  found
}

fn saga_folder(name: &str) -> Option<PathBuf> {
  Some(crate::requests::request::project_state_folder()?.join("signed").join(name))
}

fn folder(name: &str, run: u64, at: u64) -> Option<PathBuf> {
  Some(saga_folder(name)?.join(run.to_string()).join(at.to_string()))
}

pub(crate) fn keep(name: &str, saga: &Saga, state: &State, index: usize) {
  let (Some(at), Some(kept)) = (signed_at(saga, state, index), saga_folder(name)) else { return };
  let into = kept.join(state.run.to_string()).join(at.to_string());
  for path in listed(saga, state, index) {
    let place = path.parent().and_then(Path::file_name).map(|parent| into.join(parent)).unwrap_or_else(|| into.clone());
    let name = path.file_name().unwrap_or_default();
    let partial = place.join(format!(".{}.partial", name.to_string_lossy()));
    let copied = fs::create_dir_all(&place).and_then(|()| fs::copy(&path, &partial)).and_then(|_| fs::rename(&partial, place.join(name)));
    if copied.is_err() {
      let _ = fs::remove_file(&partial);
    }
    if let Err(error) = copied {
      warn::warn(format!("cannot keep {} for its sign-off: {}", path.display(), error));
    }
  }
}

pub(crate) fn kept(name: &str, saga: &Saga, state: &State, index: usize) -> Option<Vec<PathBuf>> {
  let into = folder(name, state.run, signed_at(saga, state, index)?)?;
  let parts = fs::read_dir(&into).into_iter().flatten().filter_map(Result::ok);
  let files = parts.filter_map(|part| fs::read_dir(part.path()).ok()).flatten().filter_map(Result::ok).map(|file| file.path());
  let mut found: Vec<PathBuf> = files.filter(|path| path.extension().is_some_and(|extension| extension == "png")).collect();
  found.sort();
  Some(found)
}

pub(crate) fn forget(name: &str) {
  if let Some(kept) = saga_folder(name) {
    let _ = fs::remove_dir_all(kept);
  }
}

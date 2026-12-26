use crate::Outcome;
use crate::commands::status;
use crate::gates::changes;
use crate::requests::{question, request};
use crate::state::{owners, store};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const QUIET_AFTER: Duration = Duration::from_secs(15 * 60);

const TURN_LIMIT: Duration = Duration::from_secs(2 * 60 * 60);

pub(crate) fn worked() -> Outcome {
  let mut stopped = Vec::new();
  for name in status::listed()? {
    let Ok((saga, state)) = store::load(&name) else { continue };
    match (status::word(&question::decision(&saga, &state)), state.held) {
      ("agent", _) => stopped.push(name),
      ("held", Some(since)) => println!("{} worked {} until {}", name, since, since),
      _ => {}
    }
  }
  if stopped.is_empty() {
    return Ok(0);
  }
  let edited = edited();
  for name in &stopped {
    let turn = turn_began(name);
    let seen = [modified(Path::new(&store::state_path(name))), edited, turn].into_iter().flatten().max();
    let Some(seen) = seen else { continue };
    let until = turn.map(|turn| turn + TURN_LIMIT).into_iter().fold(seen + QUIET_AFTER, SystemTime::max);
    println!("{} worked {} until {}", name, millis(seen), millis(until));
  }
  Ok(0)
}

fn millis(at: SystemTime) -> u128 {
  at.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis()
}

fn modified(path: &Path) -> Option<SystemTime> {
  fs::metadata(path).ok()?.modified().ok()
}

fn turn_began(name: &str) -> Option<SystemTime> {
  let waits = request::project_state_folder()?.join("waits");
  let session = owners::owner(name)?;
  let woken = modified(&waits.join(format!("{}.reported", session)))?;
  let ended = modified(&waits.join(format!("{}.owner", session)))?;
  (woken >= ended).then_some(woken)
}

fn edited() -> Option<SystemTime> {
  let repositories = changes::folders().unwrap_or_default();
  let mut newest = newest_in(Path::new(".saga"));
  if repositories.is_empty() {
    newest = newest.max(newest_in(Path::new(".")));
  }
  repositories.iter().map(|folder| changes::last_edit(folder).ok().flatten()).fold(newest, Option::max)
}

fn newest_in(folder: &Path) -> Option<SystemTime> {
  let files = fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| entry.metadata().ok()).filter(fs::Metadata::is_file);
  files.filter_map(|file| file.modified().ok()).max()
}

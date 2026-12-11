use crate::Outcome;
use crate::Pressed;
use crate::gates::keys;
use crate::output::{print, warn};
use crate::state::types::State;
use crate::state::{history, store};
use crate::trust::sign::Sealed;
use crate::trust::stale::{self, Stale};
use crate::trust::{pin, sign};
use anyhow::Context;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

const KEPT: &str = ".saga/completed";

#[derive(Deserialize)]
struct Kept {
  saga: String,
  run: String,
  time: u64,
}

// A kept folder of `name` to restore: the newest by its record's time, of run `run` when one is given.
fn kept_run(name: &str, run: Option<&str>) -> anyhow::Result<(PathBuf, Kept)> {
  let read = |path: PathBuf| {
    let kept: Kept = toml::from_str(&fs::read_to_string(path.join("kept.toml")).ok()?).ok()?;
    (kept.saga == name && run.is_none_or(|run| run == kept.run)).then_some((path, kept))
  };
  // Copies of one run share a time to the second, so the later copy's number breaks the tie.
  let copy = |path: &Path, kept: &Kept| {
    let folder = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
    folder.strip_prefix(&format!("{}-{}-", name, kept.run)).and_then(|number| number.parse::<u64>().ok()).unwrap_or(1)
  };
  let candidates = fs::read_dir(KEPT).into_iter().flatten().flatten().filter_map(|entry| read(entry.path()));
  let found = candidates.max_by_key(|(path, kept)| (kept.time, copy(path, kept)));
  let missing = match run {
    Some(run) => format!("{} has no kept run {}", name, run),
    None => format!("{} has no kept run", name),
  };
  let (folder, kept) = found.ok_or(missing).map_err(anyhow::Error::msg)?;
  if kept.run == "unknown" {
    return Err(anyhow::anyhow!("run {} of {} was kept broken, so it cannot be restored", kept.run, name));
  }
  Ok((folder, kept))
}

// The binding a restore request carries: the project, saga, run and the kept state's bytes.
fn restore_binding(name: &str, folder: &Path, run: &str) -> anyhow::Result<String> {
  use sha2::Digest;
  let state = fs::read(folder.join("state.toml")).with_context(|| format!("cannot read {}", folder.display()))?;
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  let digest: String = sha2::Sha256::digest(&state).iter().map(|byte| format!("{:02x}", byte)).collect();
  Ok(pin::hash_fields(&[String::from("restore"), project, String::from(name), String::from(run), folder.display().to_string(), digest]))
}

fn refuse_started(name: &str) -> anyhow::Result<()> {
  if Path::new(&store::state_path(name)).exists() {
    return Err(anyhow::anyhow!("{} is started; drop or finish it before restoring a run", name));
  }
  Ok(())
}

// Files a restore request for the user, who alone brings back passed work they dropped.
pub(crate) fn request_restore(name: &str, run: Option<&str>) -> Outcome {
  let (folder, kept) = kept_run(name, run)?;
  let _lock = store::lock()?;
  refuse_started(name)?;
  let binding = restore_binding(name, &folder, &kept.run)?;
  keys::publish_restore_key(name, &binding, &kept.run, &folder.display().to_string())?;
  println!("restore of {} run {} waits for the user", name, kept.run);
  print::print_lines(print::hint_lines("the user restores it with the window's Restore or leaves it with Leave", &[]));
  Ok(3)
}

// The user's press on a restore request: Restore copies the kept state and history back, Leave restores nothing.
pub(crate) fn decide_restore(name: &str, hash: &str, restore: bool) -> Pressed {
  let _lock = store::lock()?;
  let (run, folder) = keys::pending_restore(name).ok_or(stale::stale(Stale::Replaced, String::from("stale")))?;
  let folder = PathBuf::from(folder);
  refuse_started(name).map_err(|_| stale::stale(Stale::Replaced, String::from("stale")))?;
  let binding = restore_binding(name, &folder, &run).map_err(|_| stale::stale(Stale::Replaced, String::from("stale")))?;
  keys::take_restore_key(name, hash, &binding)?;
  if !restore {
    keys::retire_restore_key(name);
    println!("left {} run {} kept", name, run);
    return Ok(0);
  }
  let history = folder.join("history.log");
  match fs::read(&history) {
    Ok(bytes) => store::write_file(&history::history_path(name), &String::from_utf8_lossy(&bytes))?,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
    Err(error) => return Err(anyhow::anyhow!("cannot read {}: {}", history.display(), error).into()),
  }
  // The kept state is written through the store, so the state records this press and a cut-off recovery finds it done.
  let kept = folder.join("state.toml");
  let bytes = fs::read(&kept).with_context(|| format!("cannot read {}", kept.display()))?;
  let body = sign::unseal(Sealed::State, name, &bytes)?;
  let state: State = toml::from_str(&body).with_context(|| format!("{} is not valid", kept.display()))?;
  store::write_state(name, &state)?;
  keys::retire_restore_key(name);
  if let Err(problem) = keys::repair_keys(name, store::read_state(name)?) {
    warn::warn(format!("{:#}", problem));
  }
  println!("restored {} run {}", name, run);
  print::print_lines(print::hint_lines("saga current prints the active step's goal and next step", &[]));
  Ok(0)
}

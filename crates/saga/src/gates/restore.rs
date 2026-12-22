use crate::Outcome;
use crate::gates::keys;
use crate::output::{print, texts};
use crate::progression::types::State;
use crate::requests::ask::{self, Ask, Asked};
use crate::requests::question::Question;
use crate::state::{history, store};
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

fn kept_run(name: &str, run: Option<&str>) -> anyhow::Result<(PathBuf, Kept)> {
  let read = |path: PathBuf| {
    let kept: Kept = toml::from_str(&fs::read_to_string(path.join("kept.toml")).ok()?).ok()?;
    (kept.saga == name && run.is_none_or(|run| run == kept.run)).then_some((path, kept))
  };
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

fn digest_of(folder: &Path) -> anyhow::Result<String> {
  let state = fs::read_to_string(folder.join("state.toml")).with_context(|| format!("cannot read {}", folder.display()))?;
  Ok(keys::hash_key(&state))
}

pub(crate) fn stands(ask: &Ask) -> bool {
  digest_of(Path::new(&ask.about)).is_ok_and(|digest| digest == ask.digest)
}

fn refuse_started(name: &str) -> anyhow::Result<()> {
  if Path::new(&store::state_path(name)).exists() {
    return Err(anyhow::anyhow!("{} is started; end it before restoring a run", name));
  }
  Ok(())
}

pub(crate) fn request_restore(name: &str, run: Option<&str>) -> Outcome {
  let (folder, kept) = kept_run(name, run)?;
  let _lock = store::lock()?;
  refuse_started(name)?;
  ask::write(name, Asked::Restore, [&kept.run, &folder.display().to_string(), &digest_of(&folder)?])?;
  println!("restore of {} run {} waits for the user", name, kept.run);
  print::print_lines(print::hint_lines(texts::ASKED_HINT));
  Ok(3)
}

pub(crate) fn leave(question: &Question) -> Outcome {
  let run = question.ask.as_ref().map(|ask| ask.run.clone()).unwrap_or_default();
  ask::forget(&question.name, Asked::Restore)?;
  println!("left {} run {}", question.name, run);
  print::print_lines(print::hint_lines(texts::ENDED_HINT));
  Ok(0)
}

pub(crate) fn accept(question: &Question) -> Outcome {
  let name = question.name.as_str();
  let ask = question.ask.as_ref().with_context(|| format!("request {} names no kept run", question.id))?;
  let folder = PathBuf::from(&ask.about);
  let kept = folder.join("state.toml");
  let body = fs::read_to_string(&kept).with_context(|| format!("cannot read {}", kept.display()))?;
  let state: State = toml::from_str(&body).with_context(|| format!("{} is not valid", kept.display()))?;
  let history = folder.join("history.log");
  if history.exists() {
    let bytes = fs::read(&history).with_context(|| format!("cannot read {}", history.display()))?;
    store::write_file(&history::history_path(name), &String::from_utf8_lossy(&bytes))?;
  }
  store::write_state(name, &state)?;
  ask::forget(name, Asked::Restore)?;
  println!("restored {} run {}", name, ask.run);
  let (saga, state) = store::load(name)?;
  print::print_answered(name, &saga, &state)?;
  Ok(0)
}

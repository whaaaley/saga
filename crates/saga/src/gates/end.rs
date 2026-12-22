use crate::format::include;
use crate::gates::{check, outcome};
use crate::output::{print, texts, warn};
use crate::requests::ask::{self, Asked};
use crate::requests::pin;
use crate::requests::question::Question;
use crate::state::{history, runners, store};
use crate::{Outcome, USAGE};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const ENDED: &str = ".saga/ended";
const KEPT: &str = ".saga/completed";

pub(crate) struct EndFlags {
  pub(crate) name: String,
  pub(crate) reason: Option<String>,
  pub(crate) run: Option<String>,
}

pub(crate) fn end_flags(chosen: Option<String>, words: &[&str]) -> Option<EndFlags> {
  let (name, flags) = match chosen {
    Some(chosen) => (chosen, words),
    None => words.split_last().map(|(name, flags)| (name.to_string(), flags))?,
  };
  let mut found = EndFlags { name, reason: None, run: None };
  let mut rest = flags.iter();
  while let Some(flag) = rest.next() {
    match *flag {
      "--reason" => found.reason = Some(rest.next()?.to_string()),
      "--run" => found.run = Some(rest.next()?.to_string()),
      _ => return None,
    }
  }
  (!found.name.starts_with("--") && found.reason.is_some()).then_some(found)
}

#[derive(Serialize, Deserialize)]
struct Record {
  saga: String,
  run: String,
  reason: String,
  time: u64,
  digest: String,
  #[serde(default)]
  ended: String,
  #[serde(default)]
  kept: String,
  #[serde(default)]
  folder: String,
  done: bool,
}

struct Discard {
  run: String,
  digest: String,
  free: bool,
}

fn refuse_live(name: &str) -> anyhow::Result<()> {
  if runners::has_live_runners(name) {
    return Err(anyhow::anyhow!("a check or review of {} is running; wait for it to finish", name));
  }
  Ok(())
}

fn discard(name: &str) -> anyhow::Result<Discard> {
  let Ok(stored) = store::read_state(name) else {
    refuse_live(name)?;
    return Ok(Discard {
      run: String::from("unknown"),
      digest: ask::broken_digest(name)?,
      free: false,
    });
  };
  outcome::refuse_running(&stored)?;
  let free = store::load(name).is_ok_and(|(saga, state)| state.complete() && !pin::saga_changed(&saga, &state));
  Ok(Discard {
    run: stored.run.to_string(),
    digest: String::new(),
    free,
  })
}

pub(crate) fn request_end(name: &str, reason: &str) -> anyhow::Result<()> {
  let found = discard(name)?;
  ask::write(name, Asked::End, [&found.run, reason, &found.digest])
}

pub(crate) fn forget(name: &str) -> anyhow::Result<()> {
  ask::forget(name, Asked::End)
}

pub(crate) fn end_saga(flags: EndFlags) -> Outcome {
  let name = flags.name.as_str();
  let _lock = store::lock()?;
  store::check_started(name)?;
  let Some(reason) = flags.reason else { return Err(anyhow::Error::msg(USAGE)) };
  if reason.chars().any(char::is_control) {
    return Err(anyhow::Error::msg("an end reason is one line: it holds no newline or other control character"));
  }
  if store::read_state(name).is_ok() {
    check::check_run(name, flags.run.as_deref())?;
  }
  let found = discard(name)?;
  if found.free {
    return finish(name, found, reason);
  }
  ask::write(name, Asked::End, [&found.run, &reason, &found.digest])?;
  println!("end of {} waits for the user", name);
  print::print_lines(print::hint_lines(texts::ASKED_HINT));
  Ok(3)
}

pub(crate) fn accept(question: &Question) -> Outcome {
  let name = question.name.as_str();
  finish(name, Discard { free: false, ..discard(name)? }, question.title.clone())
}

fn finish(name: &str, found: Discard, reason: String) -> Outcome {
  refuse_live(name)?;
  let now = SystemTime::now();
  let time = now.duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0);
  let unique = |word: &str| pin::hash_fields(&[String::from(word), String::from(name), format!("{:?}", now), std::process::id().to_string()]);
  let mut record = Record {
    saga: String::from(name),
    run: found.run,
    reason,
    time,
    digest: found.digest,
    ended: String::from(if found.free { "completed" } else { "stopped" }),
    kept: unique("kept").chars().take(16).collect(),
    folder: String::new(),
    done: false,
  };
  record.folder = free_folder(&kept_name(&record));
  let op = unique("end-op");
  write_record(&op, &record)?;
  keep_run(&record)?;
  remove_saga(name)?;
  record.done = true;
  write_record(&op, &record)?;
  println!("ended {}", name);
  print::print_lines(print::hint_lines(texts::ENDED_HINT));
  Ok(0)
}

fn record_path(op: &str) -> String {
  format!("{}/{}.toml", ENDED, op)
}

fn write_record(op: &str, record: &Record) -> anyhow::Result<()> {
  fs::create_dir_all(ENDED).with_context(|| format!("cannot create {}", ENDED))?;
  let text = toml::to_string(record).map_err(anyhow::Error::from)?;
  store::write_file(&record_path(op), &text)
}

fn remove_saga(name: &str) -> anyhow::Result<()> {
  runners::stop_runners(name);
  for path in [store::state_path(name), history::history_path(name)] {
    store::remove_present(Path::new(&path))?;
  }
  crate::state::agents::remove(name);
  crate::state::owners::clear(name);
  ask::forget(name, Asked::End)?;
  ask::forget(name, Asked::Restore)?;
  let runners = PathBuf::from(runners::runners_path(name));
  if runners.exists() {
    return Err(anyhow::anyhow!("cannot remove {}", runners.display()));
  }
  Ok(())
}

fn end_records() -> impl Iterator<Item = (String, Record)> {
  let read = |path: PathBuf| {
    let op = path.file_stem()?.to_str()?.to_string();
    let body = fs::read_to_string(&path).ok()?;
    Some((op, toml::from_str::<Record>(&body).ok()?))
  };
  fs::read_dir(ENDED).into_iter().flatten().flatten().filter_map(move |entry| read(entry.path()))
}

pub(crate) fn finish_ends() {
  for (op, mut record) in end_records() {
    if record.done {
      continue;
    }
    let same = match fs::read(store::state_path(&record.saga)) {
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
      Err(_) => continue,
      Ok(_) if record.run == "unknown" => ask::broken_digest(&record.saga).is_ok_and(|digest| digest == record.digest),
      Ok(_) => store::read_state(&record.saga).is_ok_and(|stored| stored.run.to_string() == record.run),
    };
    if same && let Err(problem) = keep_run(&record).and_then(|()| remove_saga(&record.saga)) {
      warn::warn(format!("{:#}", problem));
      continue;
    }
    record.done = true;
    if let Err(problem) = write_record(&op, &record) {
      warn::warn(format!("{:#}", problem));
    }
  }
}

fn free_folder(base: &str) -> String {
  let taken = |name: &String| PathBuf::from(KEPT).join(name).exists();
  std::iter::once(String::from(base)).chain((2..).map(|number| format!("{}-{}", base, number))).find(|name| !taken(name)).unwrap_or_default()
}

fn kept_name(record: &Record) -> String {
  if !record.folder.is_empty() {
    return record.folder.clone();
  }
  match record.run.as_str() {
    "unknown" => format!("{}-unknown-{}", record.saga, record.kept),
    run => format!("{}-{}", record.saga, run),
  }
}

fn keep_run(record: &Record) -> anyhow::Result<()> {
  let name = kept_name(record);
  let finished = PathBuf::from(KEPT).join(&name);
  let state = fs::read(store::state_path(&record.saga));
  if finished.exists() || state.as_ref().is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) {
    return Ok(());
  }
  let partial = PathBuf::from(KEPT).join(format!(".{}.partial", name));
  let failed = |error: std::io::Error| format!("cannot keep {} in {}: {}", record.saga, partial.display(), error);
  if partial.exists() {
    fs::remove_dir_all(&partial).map_err(failed).map_err(anyhow::Error::msg)?;
  }
  fs::create_dir_all(&partial).map_err(failed).map_err(anyhow::Error::msg)?;
  fs::write(partial.join("state.toml"), state.map_err(failed).map_err(anyhow::Error::msg)?).map_err(failed).map_err(anyhow::Error::msg)?;
  match fs::read(history::history_path(&record.saga)) {
    Ok(history) => fs::write(partial.join("history.log"), history).map_err(failed).map_err(anyhow::Error::msg)?,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
    Err(error) => return Err(anyhow::Error::msg(failed(error))),
  }
  let (missing, chapters) = keep_sources(&partial, store::read_state(&record.saga).ok().map(|stored| stored.saga)).map_err(failed).map_err(anyhow::Error::msg)?;
  let kept = KeptRecord {
    saga: record.saga.clone(),
    run: record.run.clone(),
    ended: record.ended.clone(),
    reason: record.reason.clone(),
    time: record.time,
    missing,
    chapters,
  };
  fs::write(partial.join("kept.toml"), toml::to_string(&kept).map_err(anyhow::Error::from)?).map_err(failed).map_err(anyhow::Error::msg)?;
  read_only_tree(&partial).map_err(failed).map_err(anyhow::Error::msg)?;
  fs::rename(&partial, &finished).map_err(failed).map_err(anyhow::Error::msg)
}

#[derive(Serialize)]
struct KeptRecord {
  saga: String,
  run: String,
  ended: String,
  reason: String,
  time: u64,
  missing: Vec<String>,
  chapters: std::collections::BTreeMap<String, String>,
}

type Kept = (Vec<String>, std::collections::BTreeMap<String, String>);

fn keep_sources(folder: &Path, source: Option<String>) -> std::io::Result<Kept> {
  let unread = || (vec![String::from("saga.toml")], std::collections::BTreeMap::new());
  let Some(source) = source else { return Ok(unread()) };
  let Ok(text) = fs::read_to_string(&source) else { return Ok(unread()) };
  fs::write(folder.join("saga.toml"), &text)?;
  let mut missing = Vec::new();
  let mut chapters = std::collections::BTreeMap::new();
  let mut seen: Vec<String> = Vec::new();
  let mut waiting = includes(&text);
  while let Some(chapter) = waiting.pop() {
    if seen.contains(&chapter) {
      continue;
    }
    seen.push(chapter.clone());
    let path = match include::chapter_place(&chapter) {
      Ok(path) => path,
      Err(unfound) => {
        missing.push(format!("{} ({})", chapter, unfound.reason()));
        continue;
      }
    };
    let Ok(body) = fs::read_to_string(&path) else {
      missing.push(path);
      continue;
    };
    let relative = Path::new("includes").join(kept_path(&path));
    if !chapter.contains('/') && !chapter.ends_with(".toml") {
      chapters.insert(chapter.clone(), relative.display().to_string());
    }
    let kept = folder.join(&relative);
    fs::create_dir_all(kept.parent().unwrap_or(folder))?;
    fs::write(kept, &body)?;
    waiting.extend(includes(&body));
  }
  missing.sort();
  Ok((missing, chapters))
}

fn kept_path(path: &str) -> PathBuf {
  let part = |component: std::path::Component| match component {
    std::path::Component::Normal(name) => {
      let name = name.to_string_lossy();
      if name.starts_with('@') { format!("@{}", name) } else { name.into_owned() }
    }
    std::path::Component::ParentDir => String::from("@up"),
    std::path::Component::CurDir => String::from("."),
    _ => String::from("@root"),
  };
  Path::new(path).components().map(part).collect()
}

fn includes(text: &str) -> Vec<String> {
  let Ok(table) = text.parse::<toml::Table>() else { return Vec::new() };
  let steps = table.get("step").and_then(|steps| steps.as_array()).cloned().unwrap_or_default();
  steps
    .iter()
    .flat_map(|step| ["saga", "on_dirty"].into_iter().filter_map(|key| step.get(key).and_then(|name| name.as_str()).map(String::from)))
    .collect()
}

fn read_only_tree(folder: &Path) -> std::io::Result<()> {
  for entry in fs::read_dir(folder)? {
    let path = entry?.path();
    if path.is_dir() {
      read_only_tree(&path)?;
      continue;
    }
    let mut permissions = fs::metadata(&path)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions)?;
  }
  Ok(())
}

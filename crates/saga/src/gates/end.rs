use crate::Pressed;
use crate::USAGE;
use crate::format::include;
use crate::gates::keys::Proposal;
use crate::gates::{check, keys, outcome};
use crate::output::{print, warn};
use crate::progression::machine;
use crate::progression::types::{Lifecycle, STATES};
use crate::requests::stale::{self, Failure, Stale};
use crate::requests::{pin, request};
use crate::state::{history, runners, store};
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
  pub(crate) hash: Option<String>,
  pub(crate) keep: bool,
}

pub(crate) fn end_flags(chosen: Option<String>, words: &[&str]) -> Option<EndFlags> {
  let (name, flags) = match chosen {
    Some(chosen) => (chosen, words),
    None => words.split_last().map(|(name, flags)| (name.to_string(), flags))?,
  };
  let mut found = EndFlags {
    name,
    reason: None,
    run: None,
    hash: None,
    keep: false,
  };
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
  binding: String,
  free: bool,
}

fn discard(name: &str, reason: &str) -> anyhow::Result<Discard> {
  let Ok(stored) = store::read_state(name) else {
    let digest = keys::broken_binding(name)?;
    let binding = pin::hash_fields(&[String::from("end"), String::from(name), String::from("unknown"), String::from(reason), digest.clone()]);
    return Ok(Discard {
      run: String::from("unknown"),
      digest,
      binding,
      free: false,
    });
  };
  outcome::refuse_any(&stored)?;
  let clean = matches!(keys::proposal(name), Ok(Proposal::Clean));
  let free = clean && store::load(name).is_ok_and(|(_, state)| machine::lifecycle(&state) == Lifecycle::Complete);
  let run = stored.run.to_string();
  Ok(Discard {
    digest: String::new(),
    binding: pin::hash_fields(&[String::from("end"), String::from(name), run.clone(), String::from(reason)]),
    run,
    free,
  })
}

pub(crate) fn request_end(name: &str, reason: &str) -> anyhow::Result<()> {
  let found = discard(name, reason)?;
  keys::publish_end_key(name, &found.binding, reason, &found.run)
}

pub(crate) fn end_saga(flags: EndFlags) -> Pressed {
  let _lock = store::lock()?;
  let name = flags.name.as_str();
  store::check_started(name)?;
  if flags.keep {
    let Some(key) = flags.hash else { return Err(Failure::from(USAGE)) };
    keys::take_end_key(name, &key, None)?;
    if store::read_state(name).is_ok_and(|stored| keys::pending_end_run(name).is_some_and(|run| run != stored.run.to_string())) {
      return Err(stale::stale(Stale::Replaced, format!("that end key is not {}'s current end request: ask again", name)));
    }
    keys::retire_end_key(name);
    println!("kept {}", name);
    print::print_lines(print::hint_lines("saga current prints the active step's goal and next step"));
    return Ok(0);
  }
  let Some(reason) = flags.reason else { return Err(Failure::from(USAGE)) };
  if reason.chars().any(char::is_control) {
    return Err(anyhow::Error::msg("an end reason is one line: it holds no newline or other control character").into());
  }
  crate::commands::decide::stop_auto_check_locked(&_lock, name)?;
  if runners::has_live_runners(name) {
    return Err(anyhow::anyhow!("a check or review of {} is running; wait for it to finish", name).into());
  }
  if store::read_state(name).is_ok() {
    check::check_run(name, flags.run.as_deref())?;
  }
  let found = discard(name, &reason)?;
  if let Some(key) = &flags.hash {
    if let Err(failure) = keys::take_end_key(name, key, Some(&found.binding)) {
      if keys::end_key_matches(name, key) && !found.free {
        keys::publish_end_key(name, &found.binding, &reason, &found.run)?;
      }
      return Err(failure);
    }
  } else if !found.free {
    keys::publish_end_key(name, &found.binding, &reason, &found.run)?;
    println!("end of {} waits for the user", name);
    print::print_lines(print::hint_lines("the user ends it with the window's End or keeps it with Keep"));
    return Ok(3);
  }
  let time = SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0);
  let mut record = Record {
    saga: String::from(name),
    run: found.run,
    reason,
    time,
    digest: found.digest,
    ended: String::from(if found.free { "completed" } else { "stopped" }),
    kept: pin::hash_fields(&[String::from("kept"), format!("{:?}", SystemTime::now()), std::process::id().to_string()]).chars().take(16).collect(),
    folder: String::new(),
    done: false,
  };
  record.folder = free_folder(&kept_name(&record));
  let op = pin::hash_fields(&[String::from("end-op"), found.binding]);
  write_record(&op, &record)?;
  keep_run(&record)?;
  remove_saga(name)?;
  record.done = true;
  write_record(&op, &record)?;
  println!("ended {}", name);
  print::print_lines(print::hint_lines("saga current prints the active step's goal and next step"));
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
  keys::retire_keys(name);
  keys::retire_accept_request(name);
  keys::retire_end_key(name);
  keys::retire_restore_key(name);
  keys::retire_begin_request(name);
  let records = [runners::runners_path(name), format!("{}/{}.end", STATES, name)];
  if let Some(path) = records.into_iter().map(PathBuf::from).find(|path| path.exists()) {
    return Err(anyhow::anyhow!("cannot remove {}", path.display()));
  }
  if request::has_requests(name) {
    return Err(anyhow::anyhow!("cannot remove the requests of {}", name));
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
      Ok(_) if record.run == "unknown" => keys::broken_binding(&record.saga).is_ok_and(|digest| digest == record.digest),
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

use crate::Pressed;
use crate::commands::{accept, decide};
use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::keys::{NO_KEY_FOLDER, Proposal};
use crate::gates::{check, keys, outcome, review};
use crate::output::{print, warn};
use crate::progression::{dropping, progress};
use crate::state::types::{Lifecycle, STATES};
use crate::state::{history, runners, store};
use crate::trust::sign::Sealed;
use crate::trust::stale::{self, Failure, Stale};
use crate::trust::{pin, request, sign};
use crate::{Outcome, USAGE};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DROPPED: &str = ".saga/dropped";
const KEPT: &str = ".saga/completed";

pub(crate) struct DropFlags {
  pub(crate) name: String,
  pub(crate) reason: Option<String>,
  pub(crate) run: Option<String>,
  // The hash of the drop request's key, set only by the window's press through `saga decide`.
  pub(crate) hash: Option<String>,
  pub(crate) keep: bool,
  // The `--chapter` list as written, read by `chapter_list` once the drop runs, so a malformed one gets its own refusal.
  pub(crate) chapter: Option<String>,
}

// The drop's flags, its saga named by `--saga` when `chosen` holds it, or else by the last word.
pub(crate) fn drop_flags(chosen: Option<String>, words: &[&str]) -> Option<DropFlags> {
  let (name, flags) = match chosen {
    Some(chosen) => (chosen, words),
    None => {
      let (name, flags) = words.split_last()?;
      (name.to_string(), flags)
    }
  };
  let mut found = DropFlags {
    name: name.clone(),
    reason: None,
    run: None,
    hash: None,
    keep: false,
    chapter: None,
  };
  let mut rest = flags.iter();
  while let Some(flag) = rest.next() {
    match *flag {
      "--reason" => found.reason = Some(rest.next()?.to_string()),
      "--run" => found.run = Some(rest.next()?.to_string()),
      "--chapter" => found.chapter = Some(rest.next()?.to_string()),
      _ => return None,
    }
  }
  if name.starts_with("--") {
    return None;
  }
  Some(found)
}

// One drop, written before anything is removed and marked done once everything is gone, so a drop cut off midway
// finishes at the next command.
#[derive(Serialize, Deserialize)]
struct Record {
  saga: String,
  run: String,
  reason: String,
  time: u64,
  // A broken state's byte digest, the only thing that names the state such a drop discards.
  digest: String,
  // How the run ended, `completed` or `dropped`, and the random id naming a broken run's kept folder.
  #[serde(default)]
  ended: String,
  #[serde(default)]
  kept: String,
  // The kept folder's name, chosen once before copying, so a restored run dropped again keeps beside its earlier copy.
  #[serde(default)]
  folder: String,
  // The window decision this drop carries out, so a recovery finds it done.
  #[serde(default)]
  decision: String,
  done: bool,
}

// What a drop of `name` discards, bound into its key: the run and work as they stand, or a broken state's bytes.
struct Discard {
  run: String,
  digest: String,
  binding: String,
  free: bool,
}

fn discard(name: &str, reason: &str) -> anyhow::Result<Discard> {
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  let Ok(stored) = store::read_state(name) else {
    let digest = keys::broken_binding(name)?;
    let binding = pin::hash_fields(&[String::from("drop"), project, String::from(name), String::from("unknown"), String::from(reason), digest.clone()]);
    return Ok(Discard {
      run: String::from("unknown"),
      digest,
      binding,
      free: false,
    });
  };
  outcome::refuse_any(&stored)?;
  // A changed saga binds the drop to the change on disk, so a key shown for one edit discards no later one; a saga
  // file or chapter that can no longer be read binds it to the state's bytes, as a broken state does.
  let proposed = match accept::proposal(name) {
    Ok((Proposal::Clean, _)) => String::from("clean"),
    Ok((Proposal::Changed { binding } | Proposal::Broken { binding }, _)) => binding,
    Err(_) => keys::broken_binding(name)?,
  };
  let free = proposed == "clean" && store::load(name).is_ok_and(|(_, state)| progress::lifecycle(&state) == Lifecycle::Complete);
  let run = stored.run.to_string();
  let mut fields = vec![String::from("drop"), project, String::from(name), run.clone(), String::from(reason), review::config_fingerprint(), proposed];
  fields.extend(stored.passed.iter().map(|record| format!("{} {}", record.id, record.pins.join(" "))));
  fields.extend(stored.active.iter().cloned().collect::<Vec<_>>().iter().map(|active| format!("{} {}", active.entry, active.worked)));
  Ok(Discard {
    run,
    digest: String::new(),
    binding: pin::hash_fields(&fields),
    free,
  })
}

// Files a drop request for `name` under its caller's lock, for a discard only the user may approve.
pub(crate) fn request_drop(name: &str, reason: &str) -> anyhow::Result<()> {
  let found = discard(name, reason)?;
  keys::publish_drop_key(name, &found.binding, reason, &found.run, None)
}

pub(crate) fn drop_saga(flags: DropFlags) -> Pressed {
  let _lock = store::lock()?;
  let name = flags.name.as_str();
  store::check_started(name)?;
  if flags.keep {
    let Some(key) = flags.hash else { return Err(Failure::from(USAGE)) };
    keys::take_drop_key(name, &key, None)?;
    if store::read_state(name).is_ok_and(|stored| keys::pending_drop_run(name).is_some_and(|run| run != stored.run.to_string())) {
      return Err(stale::stale(Stale::Replaced, format!("that drop key is not {}'s current drop request: ask again", name)));
    }
    keys::retire_drop_key(name);
    match flags.chapter {
      Some(list) => println!("kept {} of {}", chapters_named(&chapter_list(&list, name)?), name),
      None => println!("kept {}", name),
    }
    print::print_lines(print::hint_lines("saga current prints the active step's goal and next step"));
    return Ok(0);
  }
  let Some(reason) = flags.reason else {
    return Err(anyhow::Error::msg("saga drop takes --reason <text>: say why the saga is dropped").into());
  };
  if reason.chars().any(char::is_control) {
    return Err(anyhow::Error::msg("a drop reason is one line: it holds no newline or other control character").into());
  }
  // The store lock held from the top keeps every hook from starting another check before the drop acts.
  crate::commands::decide::stop_auto_check_locked(&_lock, name)?;
  if runners::has_live_runners(name) {
    return Err(anyhow::anyhow!("a check or review of {} is running; wait for it to finish", name).into());
  }
  if store::read_state(name).is_ok() {
    check::check_run(name, flags.run.as_deref())?;
  }
  if let Some(list) = flags.chapter {
    return Ok(drop_chapters(name, &chapter_list(&list, name)?, &reason, flags.hash.as_deref())?);
  }
  let found = discard(name, &reason)?;
  // A key given is always checked, so a stale press never drops a saga that has since become free to drop.
  if let Some(key) = &flags.hash {
    if let Err(failure) = keys::take_drop_key(name, key, Some(&found.binding)) {
      if keys::drop_key_matches(name, key) && !found.free {
        keys::publish_drop_key(name, &found.binding, &reason, &found.run, None)?;
      }
      return Err(failure);
    }
  } else if !found.free {
    keys::publish_drop_key(name, &found.binding, &reason, &found.run, None)?;
    println!("drop of {} waits for the user", name);
    print::print_lines(print::hint_lines("the user drops it with the window's Drop or keeps it with Keep"));
    return Ok(3);
  }
  let time = SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0);
  let mut record = Record {
    saga: String::from(name),
    run: found.run,
    reason,
    time,
    digest: found.digest,
    ended: String::from(if found.free { "completed" } else { "dropped" }),
    kept: pin::hash_fields(&[String::from("kept"), format!("{:?}", SystemTime::now()), std::process::id().to_string()]).chars().take(16).collect(),
    decision: decide::applying().unwrap_or_default(),
    folder: String::new(),
    done: false,
  };
  record.folder = free_folder(&kept_name(&record));
  let op = pin::hash_fields(&[String::from("drop-op"), found.binding]);
  write_record(&op, &record)?;
  keep_run(&record)?;
  remove_saga(name)?;
  record.done = true;
  write_record(&op, &record)?;
  println!("dropped {}", name);
  print::print_lines(print::hint_lines("saga current prints the active step's goal and next step"));
  Ok(0)
}

fn record_path(op: &str) -> String {
  format!("{}/{}.toml", DROPPED, op)
}

fn write_record(op: &str, record: &Record) -> anyhow::Result<()> {
  fs::create_dir_all(DROPPED).with_context(|| format!("cannot create {}", DROPPED))?;
  let text = toml::to_string(record).map_err(anyhow::Error::from)?;
  store::write_file(&record_path(op), &sign::sealed(Sealed::Drop, op, &text)?)
}

// Removes everything a run of `name` keeps; each part is gone already or goes now, so a second pass finishes the first.
fn remove_saga(name: &str) -> anyhow::Result<()> {
  runners::stop_runners(name);
  for path in [store::state_path(name), history::history_path(name)] {
    store::remove_present(Path::new(&path))?;
  }
  crate::state::agents::remove(name);
  keys::retire_keys(name);
  keys::retire_accept_key(name);
  keys::retire_drop_key(name);
  keys::retire_restore_key(name);
  keys::retire_begin_key(name);
  // Each retire ignores what it cannot remove, so whatever is left keeps the drop pending for the next command.
  let records = [runners::runners_path(name), format!("{}/{}.accept", STATES, name), format!("{}/{}.drop", STATES, name), format!("{}/{}.begin", STATES, name)];
  if let Some(path) = records.into_iter().map(PathBuf::from).find(|path| path.exists()) {
    return Err(anyhow::anyhow!("cannot remove {}", path.display()));
  }
  if request::has_requests(name) {
    return Err(anyhow::anyhow!("cannot remove the requests of {}", name));
  }
  Ok(())
}

// Each drop record that passes its seal, read as the caller asks for it, with the operation id its file is named for.
fn drop_records() -> impl Iterator<Item = (String, Record)> {
  let read = |path: PathBuf| {
    let op = path.file_stem()?.to_str()?.to_string();
    let body = sign::unseal(Sealed::Drop, &op, &fs::read(&path).ok()?).ok()?;
    Some((op, toml::from_str::<Record>(&body).ok()?))
  };
  fs::read_dir(DROPPED).into_iter().flatten().flatten().filter_map(move |entry| read(entry.path()))
}

// Whether a finished drop record carried out window decision `id`, so an unfinished one still finishes first.
pub(crate) fn drop_carries(id: &str) -> bool {
  drop_records().any(|(_, record)| record.done && record.decision == id)
}

// Finishes each drop cut off before it was done, only while the state it names is still there or already gone, so a
// new run of the same name is never touched; a record that fails its seal is ignored.
pub(crate) fn finish_drops() {
  for (op, mut record) in drop_records() {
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

// The kept folder's name: the run's id, or a broken run's random id, since its run is unknown.
// `base`, or `base-<n>` with the first free number from 2 once a restored run's earlier copy holds `base`.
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

// Copies the run into its kept folder, built aside and renamed into place whole, so a folder in place is a full copy;
// a run already kept, or one whose state a cut-off drop already removed, is left as it is.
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
  let missing = keep_sources(&partial, store::read_state(&record.saga).ok().map(|stored| stored.saga)).map_err(failed).map_err(anyhow::Error::msg)?;
  let kept = KeptRecord {
    saga: record.saga.clone(),
    run: record.run.clone(),
    ended: record.ended.clone(),
    reason: record.reason.clone(),
    time: record.time,
    missing,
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
}

// Copies the saga file and every chapter it includes, through nested includes, returning each path it could not read.
fn keep_sources(folder: &Path, source: Option<String>) -> std::io::Result<Vec<String>> {
  let Some(source) = source else { return Ok(vec![String::from("saga.toml")]) };
  let Ok(text) = fs::read_to_string(&source) else { return Ok(vec![String::from("saga.toml")]) };
  fs::write(folder.join("saga.toml"), &text)?;
  let mut missing = Vec::new();
  let mut seen: Vec<String> = Vec::new();
  let mut waiting = includes(&text);
  while let Some(chapter) = waiting.pop() {
    if seen.contains(&chapter) {
      continue;
    }
    seen.push(chapter.clone());
    let path = include::resolve("chapters", &chapter);
    let Ok(body) = fs::read_to_string(&path) else {
      missing.push(path);
      continue;
    };
    let kept = folder.join("includes").join(kept_path(&path));
    fs::create_dir_all(kept.parent().unwrap_or(folder))?;
    fs::write(kept, &body)?;
    waiting.extend(includes(&body));
  }
  missing.sort();
  Ok(missing)
}

// Where an included chapter's copy goes under the kept `includes/`: the path the loader read, with a root written `@root` and
// each `..` written `@up`, and a name of its own starting with `@` given one more, so every distinct path keeps its own
// copy inside the folder.
pub(crate) fn kept_path(path: &str) -> PathBuf {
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

// The chapter names a saga or chapter file includes with `saga = "<name>"`.
fn includes(text: &str) -> Vec<String> {
  let Ok(table) = text.parse::<toml::Table>() else { return Vec::new() };
  let steps = table.get("step").and_then(|steps| steps.as_array()).cloned().unwrap_or_default();
  steps.iter().filter_map(|step| step.get("saga").and_then(|name| name.as_str()).map(String::from)).collect()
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

// The chapters a `--chapter` list names, in rising order with each once: numbers and `<a>-<b>` ranges joined by commas.
// A range is checked against the chapters `name` holds before it is expanded, so a huge one refuses rather than fills memory.
pub(crate) fn chapter_list(text: &str, name: &str) -> anyhow::Result<Vec<usize>> {
  let held = store::load(name).map_or(0, |(saga, _)| saga.entries.iter().filter(|entry| entry.group.is_some()).count());
  let refused = || String::from("--chapter takes chapter numbers and ranges such as 3,5-7");
  let number = |word: &str| word.bytes().all(|byte| byte.is_ascii_digit()).then(|| word.parse::<usize>().ok()).flatten().filter(|&found| found > 0);
  let mut chapters = Vec::new();
  for item in text.split(',') {
    match item.split_once('-') {
      Some((low, high)) => {
        let (Some(low), Some(high)) = (number(low), number(high)) else { return Err(anyhow::Error::msg(refused())) };
        if low >= high {
          return Err(anyhow::Error::msg(refused()));
        }
        if high > held {
          return Err(anyhow::anyhow!("{} holds no chapter {}", name, low.max(held + 1)));
        }
        chapters.extend(low..=high);
      }
      None => chapters.push(number(item).ok_or_else(refused).map_err(anyhow::Error::msg)?),
    }
  }
  chapters.sort_unstable();
  chapters.dedup();
  Ok(chapters)
}

// `chapter 3`, or `chapters 2, 3` for several, as every chapter drop line names them.
pub(crate) fn chapters_named(numbers: &[usize]) -> String {
  let listed: Vec<String> = numbers.iter().map(usize::to_string).collect();
  match numbers {
    [_] => format!("chapter {}", listed[0]),
    _ => format!("chapters {}", listed.join(", ")),
  }
}

// The entries of chapter `number`, counted as `saga status` prints its `chapter <n>:` lines.
fn chapter_entries(saga: &Saga, number: usize) -> Option<Vec<usize>> {
  let starts: Vec<usize> = saga.entries.iter().enumerate().filter(|(_, entry)| entry.group.is_some()).map(|(place, _)| place).collect();
  let first = *starts.get(number.checked_sub(1)?)?;
  let end = starts.get(number).copied().unwrap_or(saga.entries.len());
  Some((first..end).collect())
}

// The number `saga status` prints for the chapter holding entry `id`, none once no entry carries it.
pub(crate) fn chapter_number(saga: &Saga, id: &str) -> Option<usize> {
  let place = saga.entries.iter().position(|entry| entry.id == id)?;
  Some(saga.entries[..=place].iter().filter(|entry| entry.group.is_some()).count())
}

// The numbers of the chapters a waiting chapter drop of `name` names, as the saga file now numbers them, in the order
// the request was asked in, which its binding follows.
pub(crate) fn pending_drop_numbers(name: &str) -> Option<Result<Vec<usize>, Failure>> {
  let ids = keys::pending_drop_chapters(name)?;
  let stale = || stale::stale(Stale::Replaced, format!("the chapter drop request of {} is stale: its chapter is gone from the saga", name));
  let Ok((saga, _)) = store::load(name) else { return Some(Err(stale())) };
  Some(ids.iter().map(|id| chapter_number(&saga, id).ok_or_else(stale)).collect())
}

fn drop_chapters(name: &str, numbers: &[usize], reason: &str, key: Option<&str>) -> Outcome {
  let (saga, state) = store::load(name)?;
  outcome::refuse_any(&state)?;
  let mut chapters = Vec::new();
  // A press binds the chapters in the order they were asked in, so each chapter's work stays tied to its own target
  // however a move has since renumbered them.
  let asked = match key {
    Some(_) => pending_drop_numbers(name).transpose()?.unwrap_or_else(|| numbers.to_vec()),
    None => numbers.to_vec(),
  };
  for &number in &asked {
    let Some(places) = chapter_entries(&saga, number) else {
      return Err(anyhow::anyhow!("{} holds no chapter {}", name, number));
    };
    let ids: Vec<String> = places.iter().map(|&place| saga.entries[place].id.clone()).collect();
    let done = ids.iter().all(|id| progress::is_worked_past(&state, id) && !state.held.iter().any(|held| &held.id == id));
    if done {
      return Err(anyhow::anyhow!("chapter {} of {} is already done", number, name));
    }
    chapters.push((number, places, ids));
  }
  let places: Vec<usize> = chapters.iter().flat_map(|(_, places, _)| places.iter().copied()).collect();
  let ids: Vec<String> = chapters.iter().flat_map(|(_, _, ids)| ids.iter().cloned()).collect();
  for (place, entry) in saga.entries.iter().enumerate() {
    if places.contains(&place) || !entry.written || progress::is_dropped(&state, &entry.id) {
      continue;
    }
    for need in &entry.needs {
      if let Some((number, ..)) = chapters.iter().find(|(_, _, held)| held.contains(need)) {
        return Err(anyhow::anyhow!("entry {} needs {}, which chapter {} holds", entry.id, need, number));
      }
    }
  }
  let firsts: Vec<String> = chapters.iter().map(|(_, _, ids)| ids[0].clone()).collect();
  let named = chapters_named(numbers);
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  // The chapter's work binds the drop, never its number, which an add or move before it changes.
  let mut fields = vec![String::from("drop-chapter"), project, String::from(name), state.run.to_string(), String::from(reason), review::config_fingerprint()];
  // Each entry's work binds it rather than its id, which a reshape stamps on an entry written without one, each chapter's
  // works in the order its target was asked in.
  let work = |&place: &usize| pin::fingerprint(&saga, place, saga.entries[place].count);
  fields.extend(chapters.iter().map(|(_, places, _)| places.iter().map(work).collect::<Vec<_>>().join(" ")));
  let binding = pin::hash_fields(&fields);
  let Some(key) = key else {
    keys::publish_drop_key(name, &binding, reason, &state.run.to_string(), Some((&named, &firsts)))?;
    println!("drop of {} of {} waits for the user", named, name);
    print::print_lines(print::hint_lines("the user drops it with the window's Drop or keeps it with Keep"));
    return Ok(3);
  };
  // A drop that moved on since it was asked is asked again as it now stands, so the window shows a Drop that works.
  if let Err(failure) = keys::take_drop_key(name, key, Some(&binding)) {
    if keys::drop_key_matches(name, key) {
      keys::publish_drop_key(name, &binding, reason, &state.run.to_string(), Some((&named, &firsts)))?;
    }
    return Err(failure.into());
  }
  for held in state.held.iter().filter(|held| ids.contains(&held.id)) {
    request::retire_slot(name, &keys::held_slot(held));
  }
  let before = state.held.iter().filter(|held| !ids.contains(&held.id)).count();
  // A milestone whose last entry already passed reported its pass then, so only a drop that finishes it reports one.
  let finished = |id: &str| progress::is_worked_past(&state, id) && !state.held.iter().any(|held| held.id == id) || progress::is_dropped(&state, id);
  let finishing: Vec<usize> = places.iter().copied().filter(|&place| !finished(&saga.entries[place].id)).collect();
  let (dropped, held_steps) = dropping::drop_entries(&saga, state, &ids, reason);
  let (next, published) = keys::publish_new_holds(name, &saga, dropped, before);
  let mut events: Vec<String> = numbers.iter().map(|number| format!("Chapter {} dropped: {}", number, reason)).collect();
  events.extend(finishing.iter().filter_map(|&place| history::milestone_passed(&saga, place)));
  events.extend(keys::held_events(&held_steps));
  history::record(&events);
  store::write_state(name, &next)?;
  keys::retire_drop_key(name);
  for number in numbers {
    println!("dropped chapter {} of {}", number, name);
  }
  print::print_lines(print::hint_lines("saga current prints the active step's goal and next step"));
  if !published {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER));
  }
  Ok(0)
}

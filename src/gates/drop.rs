use crate::*;

const DROPPED: &str = ".saga/dropped";
const KEPT: &str = ".saga/completed";

pub(crate) struct DropFlags {
  pub(crate) name: String,
  pub(crate) reason: Option<String>,
  pub(crate) run: Option<String>,
  // The hash of the drop request's key, set only by the window's press through `saga decide`.
  pub(crate) hash: Option<String>,
  pub(crate) keep: bool,
  pub(crate) chapter: Option<usize>,
}

pub(crate) fn drop_flags(words: &[&str]) -> Option<DropFlags> {
  let (name, flags) = words.split_last()?;
  let mut found = DropFlags {
    name: name.to_string(),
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
      "--chapter" => found.chapter = Some(rest.next()?.parse().ok()?),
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

fn discard(name: &str, reason: &str) -> Result<Discard, String> {
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  let Ok(stored) = read_state(name) else {
    let digest = broken_binding(name)?;
    let binding = hash_fields(&[String::from("drop"), project, String::from(name), String::from("unknown"), String::from(reason), digest.clone()]);
    return Ok(Discard {
      run: String::from("unknown"),
      digest,
      binding,
      free: false,
    });
  };
  refuse_any(&stored)?;
  // A changed saga binds the drop to the change on disk, so a key shown for one edit discards no later one; a saga
  // file or chapter that can no longer be read binds it to the state's bytes, as a broken state does.
  let proposed = match proposal(name) {
    Ok((Proposal::Clean, _)) => String::from("clean"),
    Ok((Proposal::Changed { binding } | Proposal::Broken { binding }, _)) => binding,
    Err(_) => broken_binding(name)?,
  };
  let free = proposed == "clean" && load(name).is_ok_and(|(_, state)| lifecycle(&state) == Lifecycle::Complete);
  let run = stored.run.to_string();
  let mut fields = vec![String::from("drop"), project, String::from(name), run.clone(), String::from(reason), config_fingerprint(), proposed];
  fields.extend(stored.passed.iter().map(|record| format!("{} {}", record.id, record.pins.join(" "))));
  fields.extend(actives(&stored).iter().map(|active| format!("{} {}", active.entry, active.worked)));
  Ok(Discard {
    run,
    digest: String::new(),
    binding: hash_fields(&fields),
    free,
  })
}

// Files a drop request for `name` under its caller's lock, for a discard only the user may approve.
pub(crate) fn request_drop(name: &str, reason: &str) -> Result<(), String> {
  let found = discard(name, reason)?;
  publish_drop_key(name, &found.binding, reason, &found.run)
}

pub(crate) fn drop_saga(flags: DropFlags) -> Outcome {
  let _lock = lock()?;
  let name = flags.name.as_str();
  check_started(name)?;
  if flags.keep {
    let Some(key) = flags.hash else { return Err(String::from(USAGE)) };
    take_drop_key(name, &key, None)?;
    if read_state(name).is_ok_and(|stored| pending_drop_run(name).is_some_and(|run| run != stored.run.to_string())) {
      return Err(format!("that drop key is not {}'s current drop request: ask again", name));
    }
    retire_drop_key(name);
    match flags.chapter {
      Some(chapter) => println!("kept chapter {} of {}", chapter, name),
      None => println!("kept {}", name),
    }
    print_lines(hint_lines("saga current prints the active step's goal and next step", &[]));
    return Ok(0);
  }
  let Some(reason) = flags.reason else {
    return Err(String::from("saga drop takes --reason <text>: say why the saga is dropped"));
  };
  if reason.chars().any(char::is_control) {
    return Err(String::from("a drop reason is one line: it holds no newline or other control character"));
  }
  if has_live_runners(name) {
    return Err(format!("a check or review of {} is running; wait for it to finish", name));
  }
  if read_state(name).is_ok() {
    check_run(name, flags.run.as_deref())?;
  }
  if let Some(chapter) = flags.chapter {
    return drop_chapter(name, chapter, &reason, flags.hash.as_deref());
  }
  let found = discard(name, &reason)?;
  // A key given is always checked, so a stale press never drops a saga that has since become free to drop.
  if let Some(key) = &flags.hash {
    take_drop_key(name, key, Some(&found.binding))?;
  } else if !found.free {
    {
      publish_drop_key(name, &found.binding, &reason, &found.run)?;
      println!("drop of {} waits for the user", name);
      print_lines(hint_lines("the user drops it with the window's Drop or keeps it with Keep", &[]));
      return Ok(3);
    }
  }
  let time = SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0);
  let mut record = Record {
    saga: String::from(name),
    run: found.run,
    reason,
    time,
    digest: found.digest,
    ended: String::from(if found.free { "completed" } else { "dropped" }),
    kept: hash_fields(&[String::from("kept"), format!("{:?}", SystemTime::now()), std::process::id().to_string()]).chars().take(16).collect(),
    decision: applying().unwrap_or_default(),
    done: false,
  };
  let op = hash_fields(&[String::from("drop-op"), found.binding]);
  write_record(&op, &record)?;
  keep_run(&record)?;
  remove_saga(name)?;
  record.done = true;
  write_record(&op, &record)?;
  println!("dropped {}", name);
  print_lines(hint_lines("saga current prints the active step's goal and next step", &[]));
  Ok(0)
}

fn record_path(op: &str) -> String {
  format!("{}/{}.toml", DROPPED, op)
}

fn write_record(op: &str, record: &Record) -> Result<(), String> {
  fs::create_dir_all(DROPPED).map_err(|error| format!("cannot create {}: {}", DROPPED, error))?;
  let text = toml::to_string(record).map_err(|error| error.to_string())?;
  write_file(&record_path(op), &sealed(Sealed::Drop, op, &text)?)
}

// Removes everything a run of `name` keeps; each part is gone already or goes now, so a second pass finishes the first.
fn remove_saga(name: &str) -> Result<(), String> {
  stop_runners(name);
  for path in [state_path(name), history_path(name)] {
    match fs::remove_file(&path) {
      Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(format!("cannot remove {}: {}", path, error)),
      _ => {}
    }
  }
  retire_keys(name);
  retire_accept_key(name);
  retire_drop_key(name);
  // Each retire ignores what it cannot remove, so whatever is left keeps the drop pending for the next command.
  let records = [runners_path(name), format!("{}/{}.accept", STATES, name), format!("{}/{}.drop", STATES, name)];
  if let Some(path) = records.into_iter().map(PathBuf::from).find(|path| path.exists()) {
    return Err(format!("cannot remove {}", path.display()));
  }
  if has_requests(name) {
    return Err(format!("cannot remove the requests of {}", name));
  }
  Ok(())
}

// Finishes each drop cut off before it was done, only while the state it names is still there or already gone, so a
// new run of the same name is never touched; a record that fails its seal is ignored.
// Whether a finished drop record carried out window decision `id`, so an unfinished one still finishes first.
pub(crate) fn drop_carries(id: &str) -> bool {
  let Ok(entries) = fs::read_dir(DROPPED) else { return false };
  entries.flatten().any(|entry| {
    let path = entry.path();
    let Some(op) = path.file_stem().and_then(|stem| stem.to_str()).map(String::from) else { return false };
    let Ok(bytes) = fs::read(&path) else { return false };
    let Ok(body) = unseal(Sealed::Drop, &op, &bytes) else { return false };
    toml::from_str::<Record>(&body).is_ok_and(|record| record.done && record.decision == id)
  })
}

pub(crate) fn finish_drops() {
  let Ok(entries) = fs::read_dir(DROPPED) else { return };
  for entry in entries.flatten() {
    let path = entry.path();
    let Some(op) = path.file_stem().and_then(|stem| stem.to_str()).map(String::from) else { continue };
    let Ok(bytes) = fs::read(&path) else { continue };
    let Ok(body) = unseal(Sealed::Drop, &op, &bytes) else { continue };
    let Ok(mut record) = toml::from_str::<Record>(&body) else { continue };
    if record.done {
      continue;
    }
    let same = match fs::read(state_path(&record.saga)) {
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
      Err(_) => continue,
      Ok(_) if record.run == "unknown" => broken_binding(&record.saga).is_ok_and(|digest| digest == record.digest),
      Ok(_) => read_state(&record.saga).is_ok_and(|stored| stored.run.to_string() == record.run),
    };
    if same && let Err(problem) = keep_run(&record).and_then(|()| remove_saga(&record.saga)) {
      warn(problem);
      continue;
    }
    record.done = true;
    if let Err(problem) = write_record(&op, &record) {
      warn(problem);
    }
  }
}

// The kept folder's name: the run's id, or a broken run's random id, since its run is unknown.
fn kept_name(record: &Record) -> String {
  match record.run.as_str() {
    "unknown" => format!("{}-unknown-{}", record.saga, record.kept),
    run => format!("{}-{}", record.saga, run),
  }
}

// Copies the run into its kept folder, built aside and renamed into place whole, so a folder in place is a full copy;
// a run already kept, or one whose state a cut-off drop already removed, is left as it is.
fn keep_run(record: &Record) -> Result<(), String> {
  let name = kept_name(record);
  let finished = PathBuf::from(KEPT).join(&name);
  let state = fs::read(state_path(&record.saga));
  if finished.exists() || state.as_ref().is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) {
    return Ok(());
  }
  let partial = PathBuf::from(KEPT).join(format!(".{}.partial", name));
  let failed = |error: std::io::Error| format!("cannot keep {} in {}: {}", record.saga, partial.display(), error);
  if partial.exists() {
    fs::remove_dir_all(&partial).map_err(failed)?;
  }
  fs::create_dir_all(&partial).map_err(failed)?;
  fs::write(partial.join("state.toml"), state.map_err(failed)?).map_err(failed)?;
  match fs::read(history_path(&record.saga)) {
    Ok(history) => fs::write(partial.join("history.log"), history).map_err(failed)?,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
    Err(error) => return Err(failed(error)),
  }
  let missing = keep_sources(&partial, read_state(&record.saga).ok().map(|stored| stored.saga)).map_err(failed)?;
  let kept = KeptRecord {
    saga: record.saga.clone(),
    run: record.run.clone(),
    ended: record.ended.clone(),
    reason: record.reason.clone(),
    time: record.time,
    missing,
  };
  fs::write(partial.join("kept.toml"), toml::to_string(&kept).map_err(|error| error.to_string())?).map_err(failed)?;
  read_only_tree(&partial).map_err(failed)?;
  fs::rename(&partial, &finished).map_err(failed)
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
    let path = resolve("chapters", &chapter);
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

// The entries of chapter `number`, counted as `saga status` prints its `chapter <n>:` lines.
fn chapter_entries(saga: &Saga, number: usize) -> Option<Vec<usize>> {
  let starts: Vec<usize> = saga.entries.iter().enumerate().filter(|(_, entry)| entry.group.is_some()).map(|(place, _)| place).collect();
  let first = *starts.get(number.checked_sub(1)?)?;
  let end = starts.get(number).copied().unwrap_or(saga.entries.len());
  Some((first..end).collect())
}

fn drop_chapter(name: &str, number: usize, reason: &str, key: Option<&str>) -> Outcome {
  let (saga, state) = load(name)?;
  refuse_any(&state)?;
  let Some(places) = chapter_entries(&saga, number) else {
    return Err(format!("{} holds no chapter {}", name, number));
  };
  let ids: Vec<String> = places.iter().map(|&place| saga.entries[place].id.clone()).collect();
  let done = ids.iter().all(|id| is_worked_past(&state, id) && !state.held.iter().any(|held| &held.id == id));
  if done {
    return Err(format!("chapter {} of {} is already done", number, name));
  }
  for (place, entry) in saga.entries.iter().enumerate() {
    if places.contains(&place) || !entry.written || is_dropped(&state, &entry.id) {
      continue;
    }
    if let Some(need) = entry.needs.iter().find(|need| ids.contains(need)) {
      return Err(format!("entry {} needs {}, which chapter {} holds", entry.id, need, number));
    }
  }
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  let mut fields = vec![String::from("drop-chapter"), project, String::from(name), state.run.to_string(), number.to_string(), String::from(reason), config_fingerprint()];
  fields.extend(places.iter().map(|&place| format!("{} {}", saga.entries[place].id, fingerprint(&saga, place, saga.entries[place].count))));
  let binding = hash_fields(&fields);
  let Some(key) = key else {
    publish_chapter_drop_key(name, &binding, reason, &state.run.to_string(), number)?;
    println!("drop of chapter {} of {} waits for the user", number, name);
    print_lines(hint_lines("the user drops it with the window's Drop or keeps it with Keep", &[]));
    return Ok(3);
  };
  take_drop_key(name, key, Some(&binding))?;
  for held in state.held.iter().filter(|held| ids.contains(&held.id)) {
    retire_slot(name, &held_slot(held));
  }
  let kept: Vec<Active> = actives(&state).into_iter().filter(|active| !ids.contains(&active.entry)).collect();
  let mut dropped = state.dropped.clone();
  dropped.extend(ids.iter().map(|id| Dropped {
    id: id.clone(),
    reason: String::from(reason),
  }));
  let trimmed = State {
    passed: state.passed.iter().filter(|passed| !ids.contains(&passed.id)).cloned().collect(),
    held: state.held.iter().filter(|held| !ids.contains(&held.id)).cloned().collect(),
    rounds: state.rounds.iter().filter(|round| !ids.contains(&round.id)).cloned().collect(),
    kept: state.kept.iter().filter(|round| !ids.contains(&round.id)).cloned().collect(),
    paused: state.paused.iter().filter(|paused| !ids.contains(&paused.entry)).cloned().collect(),
    dropped,
    ..state
  };
  let waiting = trimmed.waiting;
  let mut next = with_actives(trimmed, kept);
  let mut events = vec![format!("Chapter {} dropped: {}", number, reason)];
  let mut published = true;
  if !waiting {
    next.complete = false;
    let (held, held_steps, keyed) = hold_user_gates(name, &saga, wake(&saga, next));
    published = keyed;
    events.extend(held_events(&held_steps));
    next = if actives(&held).is_empty() && next_met(&saga, &held).is_none() { finish(held) } else { held };
  } else {
    next.complete = false;
  }
  write_state(name, &next)?;
  retire_drop_key(name);
  record(name, &events);
  println!("dropped chapter {} of {}", number, name);
  print_lines(hint_lines("saga current prints the active step's goal and next step", &[]));
  if !published {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(0)
}

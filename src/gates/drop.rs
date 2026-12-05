use crate::*;

const DROPPED: &str = ".saga/dropped";

pub(crate) struct DropFlags {
  pub(crate) name: String,
  pub(crate) reason: Option<String>,
  pub(crate) run: Option<String>,
  pub(crate) key: Option<String>,
  pub(crate) keep: bool,
  pub(crate) chapter: Option<usize>,
}

pub(crate) fn drop_flags(words: &[&str]) -> Option<DropFlags> {
  let (name, flags) = words.split_last()?;
  let mut found = DropFlags {
    name: name.to_string(),
    reason: None,
    run: None,
    key: None,
    keep: false,
    chapter: None,
  };
  let mut rest = flags.iter();
  while let Some(flag) = rest.next() {
    match *flag {
      "--keep" => found.keep = true,
      "--reason" => found.reason = Some(rest.next()?.to_string()),
      "--run" => found.run = Some(rest.next()?.to_string()),
      "--key" => found.key = Some(rest.next()?.to_string()),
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
  // A changed saga binds the drop to the change on disk, so a key shown for one edit discards no later one.
  let proposed = match proposal(name)?.0 {
    Proposal::Clean => String::from("clean"),
    Proposal::Changed { binding } | Proposal::Broken { binding } => binding,
  };
  let free = proposed == "clean" && lifecycle(&load(name)?.1) == Lifecycle::Complete;
  let run = stored.run.to_string();
  let mut fields = vec![String::from("drop"), project, String::from(name), run.clone(), String::from(reason), config_fingerprint(), proposed];
  fields.extend(stored.passed.iter().map(|record| format!("{} {}", record.id, record.fingerprint)));
  fields.extend(actives(&stored).iter().map(|active| format!("{} {}", active.entry, active.worked)));
  Ok(Discard {
    run,
    digest: String::new(),
    binding: hash_fields(&fields),
    free,
  })
}

pub(crate) fn drop_saga(flags: DropFlags) -> Outcome {
  let _lock = lock()?;
  let name = flags.name.as_str();
  check_started(name)?;
  if flags.keep {
    let Some(key) = flags.key else { return Err(String::from(USAGE)) };
    take_drop_key(name, &key, None)?;
    if read_state(name).is_ok_and(|stored| pending_drop_run(name).is_some_and(|run| run != stored.run.to_string())) {
      return Err(format!("that drop key is not {}'s current drop request: ask again", name));
    }
    retire_drop_key(name);
    println!("kept {}", name);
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
    return drop_chapter(name, chapter, &reason, flags.key.as_deref());
  }
  let found = discard(name, &reason)?;
  // A key given is always checked, so a stale press never drops a saga that has since become free to drop.
  if let Some(key) = &flags.key {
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
    done: false,
  };
  let op = hash_fields(&[String::from("drop-op"), found.binding]);
  write_record(&op, &record)?;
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
  let left = records.into_iter().map(PathBuf::from).chain(saga_key_folder(name)).find(|path| path.exists());
  if let Some(path) = left {
    return Err(format!("cannot remove {}", path.display()));
  }
  Ok(())
}

// Finishes each drop cut off before it was done, only while the state it names is still there or already gone, so a
// new run of the same name is never touched; a record that fails its seal is ignored.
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
    if same && let Err(problem) = remove_saga(&record.saga) {
      warn(problem);
      continue;
    }
    record.done = true;
    if let Err(problem) = write_record(&op, &record) {
      warn(problem);
    }
  }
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
    if let Some(path) = key_file(name, &saga, held) {
      let _ = fs::remove_file(path);
    }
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

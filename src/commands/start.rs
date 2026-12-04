use crate::*;

pub(crate) fn start(argument: &str, force: bool, key: Option<&str>) -> Outcome {
  let path = resolve("sagas", argument);
  let name = stem(&path);
  if name.chars().any(|letter| letter.is_whitespace()) {
    return Err(format!("the saga name `{}` holds whitespace; rename {}", name, path));
  }
  let saga = read_saga(&path)?;

  fs::create_dir_all(STATES).map_err(|error| error.to_string())?;
  let _lock = lock()?;
  let replacing = Path::new(&state_path(&name)).exists();
  if replacing && let Ok(old) = read_state(&name) {
    refuse_any(&old)?;
  }
  if replacing {
    authorize_discard(&name, key)?;
  }
  if !force
    && replacing
    && let Ok(old) = read_state(&name)
  {
    if old.saga != path {
      return Err(format!("{} was started from {}; drop it or start with --force", name, old.saga));
    }
    // A saga whose file is gone or broken since can no longer reopen it, so its saved flags decide.
    let unfinished = match load(&name) {
      Ok((_, loaded)) => lifecycle(&loaded) != Lifecycle::Complete,
      Err(_) => lifecycle(&old) != Lifecycle::Complete,
    };
    if unfinished {
      return Err(format!("{} is not complete; finish it or start with --force", name));
    }
  }

  let run = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos() as u64;
  let fresh = State {
    saga: path,
    run,
    complete: false,
    entry: None,
    inner: None,
    worked: None,
    failures: 0,
    rejected: 0,
    fixing: None,
    attempts: 0,
    checkpoint: None,
    config: config_fingerprint(),
    passed: Vec::new(),
    held: Vec::new(),
    rounds: Vec::new(),
    superseded: Vec::new(),
    findings: Vec::new(),
    kept: Vec::new(),
    running: None,
    receipts: Vec::new(),
    others: Vec::new(),
    detached: Vec::new(),
    at: 0,
  };
  fs::write(format!("{}/.gitignore", STATE_FOLDER), "*\n").map_err(|error| error.to_string())?;
  // The old run's keys open nothing now, so its key files go before the new run's holds publish theirs.
  if replacing {
    stop_runners(&name);
    retire_keys(&name);
    retire_accept_key(&name);
    retire_drop_key(&name);
  }
  // A saga opening on a user gate holds it in the one write that starts the run.
  let (state, held_steps, published) = hold_user_gates(&name, &saga, place(&saga, fresh, 0, 0));
  write_state(&name, &state)?;
  if replacing {
    record(&name, &[format!("Saga restarted: {}", name)]);
  }
  if !held_steps.is_empty() {
    record(&name, &held_events(&held_steps));
  }
  for (number, _) in &held_steps {
    println!("held step {}: by user", number);
  }

  print_chapter(&saga, &state, &name)?;
  if !published {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(0)
}

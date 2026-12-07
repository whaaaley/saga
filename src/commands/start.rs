use crate::{
  Lifecycle, NO_KEY_FOLDER, Outcome, STATE_FOLDER, STATES, State, authorize_discard, begin_binding, check_run, check_started, config_fingerprint, held_events, hold_user_gates, lifecycle, load, lock, open_next, print_chapter, print_saga,
  read_saga, read_state, record, refresh_begin_key, refuse_any, report_holds, request_drop, resolve, retire_accept_key, retire_begin_key, retire_drop_key, retire_keys, retire_park_key, retire_restore_key, reviewer_command, state_path,
  stem, stop_runners, take_begin_key, write_state,
};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn start(argument: &str, force: bool) -> Outcome {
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
  // A changed or broken state is the user's to discard, so starting again files its drop rather than going around it.
  if replacing && let Err(refusal) = authorize_discard(&name) {
    request_drop(&name, "changed outside saga")?;
    return Err(refusal);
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
    waiting: true,
    config: config_fingerprint(),
    reviewer: reviewer_command(),
    ..State::default()
  };
  fs::write(format!("{}/.gitignore", STATE_FOLDER), "*\n").map_err(|error| error.to_string())?;
  // The old run's keys open nothing now, so its key files go before the new run's holds publish theirs.
  if replacing {
    stop_runners(&name);
    retire_keys(&name);
    retire_accept_key(&name);
    retire_drop_key(&name);
    retire_park_key(&name);
    retire_begin_key(&name);
  }
  // A new run starts its reviewer on a fresh session.
  let _ = fs::remove_dir_all(Path::new(".saga/review").join(&name));
  // A new run supersedes any kept run's restore request, which could no longer restore over it.
  retire_restore_key(&name);
  // The begin key goes out before the state naming the run, so a waiting run always has a key the user can press.
  let keyed = refresh_begin_key(&name, &saga, &fresh);
  if replacing {
    record(&[format!("Saga restarted: {}", name)]);
  }
  write_state(&name, &fresh)?;
  print_saga(&saga, &fresh, &name)?;
  if keyed.is_err() {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(0)
}

// The user's Begin: makes a waiting run's first step active, recording the saga as the key was shown it.
pub(crate) fn begin(name: &str, hash: &str, run: &str) -> Outcome {
  let _lock = lock()?;
  check_started(name)?;
  check_run(name, Some(run))?;
  let stored = read_state(name)?;
  if !stored.waiting {
    return Err(format!("{} has already begun", name));
  }
  let saga = read_saga(&stored.saga)?;
  // One read of the tools config is both what the key is checked against and what the begun run records.
  let config = config_fingerprint();
  take_begin_key(name, hash, &begin_binding(name, &saga, &stored, &config))?;
  let begun = State {
    waiting: false,
    config,
    reviewer: reviewer_command(),
    ..stored
  };
  // A saga opening on a user gate holds it in the one write that begins the run.
  let (state, held_steps, published) = hold_user_gates(name, &saga, open_next(&saga, begun));
  if !held_steps.is_empty() {
    record(&held_events(&held_steps));
  }
  write_state(name, &state)?;
  retire_begin_key(name);
  println!("begun {}", name);
  report_holds(&held_steps);
  if lifecycle(&state) == Lifecycle::Complete {
    print_saga(&saga, &state, name)?;
  } else {
    print_chapter(&saga, &state, name)?;
  }
  if !published {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(0)
}

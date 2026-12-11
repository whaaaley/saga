use crate::Outcome;
use crate::Pressed;
use crate::commands::accept;
use crate::format::include;
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::{check, drop, keys, outcome, review};
use crate::output::print;
use crate::progression::progress;
use crate::state::types::{Lifecycle, STATE_FOLDER, STATES, State};
use crate::state::{history, runners, store};
use crate::trust::stale::{self, Stale};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn start(argument: &str, force: bool) -> Outcome {
  let path = include::resolve_saga(argument)?;
  let name = include::stem(&path);
  if name.chars().any(|letter| letter.is_whitespace()) {
    return Err(anyhow::anyhow!("the saga name `{}` holds whitespace; rename {}", name, path));
  }
  let saga = include::read_saga(&path)?;

  fs::create_dir_all(STATES).map_err(anyhow::Error::from)?;
  let _lock = store::lock()?;
  let replacing = Path::new(&store::state_path(&name)).exists();
  if replacing && let Ok(old) = store::read_state(&name) {
    outcome::refuse_any(&old)?;
  }
  // A changed or broken state is the user's to discard, so starting again files its drop rather than going around it.
  if replacing && let Err(refusal) = accept::authorize_discard(&name) {
    drop::request_drop(&name, "changed outside saga")?;
    return Err(refusal);
  }
  if !force
    && replacing
    && let Ok(old) = store::read_state(&name)
  {
    if old.saga != path {
      return Err(anyhow::anyhow!("{} was started from {}; drop it or start with --force", name, old.saga));
    }
    // A saga whose file is gone or broken since can no longer reopen it, so its saved flags decide.
    let unfinished = match store::load(&name) {
      Ok((_, loaded)) => progress::lifecycle(&loaded) != Lifecycle::Complete,
      Err(_) => progress::lifecycle(&old) != Lifecycle::Complete,
    };
    if unfinished {
      return Err(anyhow::anyhow!("{} is not complete; finish it or start with --force", name));
    }
  }

  let run = SystemTime::now().duration_since(UNIX_EPOCH).map_err(anyhow::Error::from)?.as_nanos() as u64;
  let fresh = State {
    saga: path,
    run,
    waiting: true,
    config: review::config_fingerprint(),
    reviewer: review::reviewer_command(),
    ..State::default()
  };
  fs::write(format!("{}/.gitignore", STATE_FOLDER), "*\n").map_err(anyhow::Error::from)?;
  // The old run's keys open nothing now, so its key files go before the new run's holds publish theirs.
  if replacing {
    runners::stop_runners(&name);
    keys::retire_keys(&name);
    keys::retire_accept_key(&name);
    keys::retire_drop_key(&name);
    keys::retire_begin_key(&name);
  }
  // A new run starts its reviewer on a fresh session.
  if let Some(session) = review::session_folder(&name) {
    let _ = fs::remove_dir_all(session);
  }
  let _ = fs::remove_dir_all(Path::new(".saga/build").join(&name));
  crate::state::agents::remove(&name);
  // A new run supersedes any kept run's restore request, which could no longer restore over it.
  keys::retire_restore_key(&name);
  // The begin key goes out before the state naming the run, so a waiting run always has a key the user can press.
  let keyed = keys::refresh_begin_key(&name, &saga, &fresh);
  if replacing {
    history::record(&[format!("Saga restarted: {}", name)]);
  }
  store::write_state(&name, &fresh)?;
  let project = std::env::current_dir().map_err(anyhow::Error::from)?;
  println!("{}: waits for the user to begin it", saga.name);
  println!("state: {}", project.join(store::state_path(&name)).display());
  println!("window: saga window {}", shell_word(&project.display().to_string()));
  print::print_waiting_guide(&name)?;
  if keyed.is_err() {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER));
  }
  Ok(0)
}

// The user's Begin: makes a waiting run's first step active, recording the saga as the key was shown it.
pub(crate) fn begin(name: &str, hash: &str, run: &str) -> Pressed {
  let _lock = store::lock()?;
  store::check_started(name)?;
  check::check_run(name, Some(run))?;
  let stored = store::read_state(name)?;
  if !stored.waiting {
    return Err(stale::stale(Stale::Replaced, format!("{} has already begun", name)));
  }
  let saga = include::read_saga(&stored.saga)?;
  // One read of the tools config is both what the key is checked against and what the begun run records.
  let config = review::config_fingerprint();
  keys::take_begin_key(name, hash, &keys::begin_binding(name, &saga, &stored, &config))?;
  let begun = State {
    waiting: false,
    config,
    reviewer: review::reviewer_command(),
    auto_accept: crate::features::auto_accept_always(),
    ..stored
  };
  // A saga opening on a user gate holds it in the one write that begins the run.
  let (state, held_steps, published) = keys::hold_user_gates(name, &saga, progress::open_next(&saga, begun));
  if !held_steps.is_empty() {
    history::record(&keys::held_events(&held_steps));
  }
  store::write_state(name, &state)?;
  keys::retire_begin_key(name);
  println!("begun {}", name);
  keys::report_holds(&held_steps);
  if progress::lifecycle(&state) == Lifecycle::Complete {
    print::print_saga(&saga, &state, name)?;
  } else {
    print::print_chapter(&saga, &state, name)?;
  }
  if !published {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER).into());
  }
  Ok(0)
}

// A path as the shell reads it back: bare when it holds only safe characters, else single-quoted with each `'` escaped.
fn shell_word(text: &str) -> String {
  let safe = !text.is_empty() && text.chars().all(|letter| letter.is_ascii_alphanumeric() || "/._-".contains(letter));
  if safe {
    return String::from(text);
  }
  format!("'{}'", text.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
  use super::shell_word;

  #[test]
  fn a_path_of_safe_characters_stays_bare() {
    assert_eq!(shell_word("/home/me/my_project-2.0"), "/home/me/my_project-2.0");
  }

  #[test]
  fn a_path_with_a_space_or_quote_is_single_quoted() {
    assert_eq!(shell_word("/home/me/it's here"), "'/home/me/it'\\''s here'");
  }
}

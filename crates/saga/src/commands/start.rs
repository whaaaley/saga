use crate::Outcome;
use crate::Pressed;
use crate::commands::accept;
use crate::format::include;
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::{check, drop, keys, outcome, review};
use crate::output::message::{self, Message, Said};
use crate::output::print;
use crate::progression::machine;
use crate::progression::machine::{Event, Progression};
use crate::progression::types::{Lifecycle, STATE_FOLDER, STATES, State};
use crate::state::{history, runners, store};
use crate::trust::stale::{self, Stale};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn start(argument: &str, force: bool, session: Option<&str>) -> Outcome {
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
    let unfinished = store::load(&name).map_or_else(|_| machine::lifecycle(&old), |(_, loaded)| machine::lifecycle(&loaded)) != Lifecycle::Complete;
    if unfinished {
      return Err(anyhow::anyhow!("{} is not complete; finish it or start with --force", name));
    }
  }

  let run = SystemTime::now().duration_since(UNIX_EPOCH).map_err(anyhow::Error::from)?.as_nanos() as u64;
  let fresh = State {
    saga: path,
    run,
    config: review::config_fingerprint(),
    reviewer: review::reviewer_command(),
    config_approval: crate::features::strict(),
    ..machine::fresh(true)
  };
  fs::write(format!("{}/.gitignore", STATE_FOLDER), "*\n").map_err(anyhow::Error::from)?;
  if replacing {
    runners::stop_runners(&name);
    keys::retire_keys(&name);
    keys::retire_accept_key(&name);
    keys::retire_drop_key(&name);
    keys::retire_begin_key(&name);
  }
  if let Some(session) = review::session_folder(&name) {
    let _ = fs::remove_dir_all(session);
  }
  let _ = fs::remove_dir_all(Path::new(".saga/build").join(&name));
  crate::state::agents::remove(&name);
  crate::state::signed::forget(&name);
  keys::retire_restore_key(&name);
  let keyed = keys::refresh_begin_key(&name, &saga, &fresh);
  if replacing {
    history::record(&[format!("Saga restarted: {}", name)]);
  }
  store::write_state(&name, &fresh)?;
  crate::state::owners::clear(&name);
  if let Some(session) = session {
    crate::state::owners::set(&name, session)?;
  }
  let project = std::env::current_dir().map_err(anyhow::Error::from)?;
  let mut found = include::tried_inputs();
  found.dedup();
  let here = fs::canonicalize(&project).unwrap_or_else(|_| project.clone());
  message::print(&Message::Said(Said::Started {
    saga: saga.name.clone(),
    state: project.join(store::state_path(&name)).display().to_string(),
    window: shell_word(&project.display().to_string()),
    configs: crate::config::sources().iter().map(|source| source.display().to_string()).collect(),
    found: found.into_iter().filter(|path| Path::new(path).is_absolute() && !Path::new(path).starts_with(&here)).collect(),
  }));
  print::print_waiting_guide(&name)?;
  if keyed.is_err() {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER));
  }
  Ok(0)
}

pub(crate) fn begin(name: &str, hash: &str, run: &str) -> Pressed {
  let _lock = store::lock()?;
  store::check_started(name)?;
  check::check_run(name, Some(run))?;
  let stored = store::read_state(name)?;
  if !stored.waiting {
    return Err(stale::stale(Stale::Replaced, format!("{} has already begun", name)));
  }
  let saga = include::read_saga(&stored.saga)?;
  let config = review::config_fingerprint();
  keys::take_begin_key(name, hash, &keys::begin_binding(name, &saga, &stored, &config))?;
  let begun = State {
    config,
    reviewer: review::reviewer_command(),
    auto_accept: crate::features::auto_accept_always(),
    config_approval: crate::features::strict(),
    ..stored
  };
  let applied = Progression::new(&saga, begun).apply(Event::Begin)?;
  let (state, published) = keys::publish_new_holds(name, &saga, applied.state, applied.holds_from);
  if !applied.events.is_empty() {
    history::record(&applied.events);
  }
  store::write_state(name, &state)?;
  keys::retire_begin_key(name);
  message::print(&Message::Said(Said::Begun(String::from(name))));
  print::print_lines(applied.line.lines().map(String::from).collect());
  if machine::lifecycle(&state) == Lifecycle::Complete {
    print::print_saga(&saga, &state, name)?;
  } else {
    print::print_chapter(&saga, &state, name)?;
  }
  if !published {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER).into());
  }
  Ok(0)
}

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

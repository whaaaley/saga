use crate::Outcome;
use crate::format::saga::Saga;
use crate::format::{ids, include};
use crate::gates::{end, outcome, review};
use crate::output::message::{self, Block, Message, Said};
use crate::output::print::{self, Shown};
use crate::progression::machine;
use crate::progression::machine::{Event, Progression};
use crate::progression::types::{STATE_FOLDER, STATES, State};
use crate::requests::ask::{self, Asked};
use crate::requests::{pin, request};
use crate::state::{history, runners, store};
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

  if request::project_state_folder().is_none() {
    return Err(anyhow::Error::msg(request::NO_REQUEST_FOLDER));
  }
  fs::create_dir_all(STATES).map_err(anyhow::Error::from)?;
  let _lock = store::lock()?;
  let replacing = Path::new(&store::state_path(&name)).exists();
  if replacing && let Ok(old) = store::read_state(&name) {
    outcome::refuse_running(&old)?;
  }
  if replacing && store::read_state(&name).is_err() {
    end::request_end(&name, "its state cannot be read")?;
    return Err(store::unreadable(&name));
  }
  if !force
    && replacing
    && let Ok(old) = store::read_state(&name)
  {
    if old.saga != path {
      return Err(anyhow::anyhow!("{} was started from {}; end it or start with --force", name, old.saga));
    }
    let complete = store::load(&name).map_or(old.complete(), |(_, loaded)| loaded.complete());
    if !complete {
      return Err(anyhow::anyhow!("{} is not complete; finish it or start with --force", name));
    }
  }

  let run = SystemTime::now().duration_since(UNIX_EPOCH).map_err(anyhow::Error::from)?.as_nanos() as u64;
  let saga = stamped(&path)?.unwrap_or(saga);
  let fresh = State {
    shared: ids::shared_text(&path)?,
    saga: path,
    run,
    hash: pin::saga_hash(&saga),
    ..machine::fresh()
  };
  fs::write(format!("{}/.gitignore", STATE_FOLDER), "*\n").map_err(anyhow::Error::from)?;
  if replacing {
    runners::stop_runners(&name);
    ask::forget(&name, Asked::End)?;
  }
  if let Some(session) = review::session_folder(&name) {
    let _ = fs::remove_dir_all(session);
  }
  let _ = fs::remove_dir_all(Path::new(".saga/build").join(&name));
  crate::state::agents::remove(&name);
  crate::state::signed::forget(&name);
  ask::forget(&name, Asked::Restore)?;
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
  let mut started = vec![
    format!("state: {}", project.join(store::state_path(&name)).display()),
    format!("window: saga window {}", shell_word(&project.display().to_string())),
  ];
  started.extend(crate::config::sources().iter().map(|source| format!("config: {}", source.display())));
  let elsewhere = |path: &String| Path::new(path).is_absolute() && !Path::new(path).starts_with(&here);
  started.extend(found.into_iter().filter(elsewhere).map(|path| format!("found: {}", path)));
  let shown = Shown { name: &name, saga: &saga, state: &fresh };
  let block = shown.block(&shown.seen())?;
  print::print_block(Block { started, ..block });
  Ok(0)
}

pub(crate) fn begin(name: &str) -> anyhow::Result<()> {
  let stored = store::read_state(name)?;
  let saga = stamped(&stored.saga)?.map_or_else(|| include::read_saga(&stored.saga), Ok)?;
  let begun = State {
    hash: pin::saga_hash(&saga),
    shared: ids::shared_text(&stored.saga)?,
    ..stored
  };
  let applied = Progression::new(&saga, begun).apply(Event::Begin)?;
  history::record(&applied.events);
  store::write_state(name, &applied.state)?;
  message::print(&Message::Said(Said::Begun(String::from(name))));
  print::print_answered(name, &saga, &applied.state)
}

fn stamped(path: &str) -> anyhow::Result<Option<Saga>> {
  let Some(text) = ids::stamp(path, &[])? else { return Ok(None) };
  let saga = include::saga_from(path, &text)?;
  store::write_file(path, &text)?;
  Ok(Some(saga))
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

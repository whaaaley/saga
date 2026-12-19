use crate::Outcome;
use crate::output::message::{self, Message, Said};
use crate::output::print;
use anyhow::Context;
use std::fs;
use std::io::Write;
use std::path::Path;

fn ask_agent_review() -> anyhow::Result<()> {
  let (shown, read) = crate::config::load();
  let saga = crate::gates::review::tools_config_of(&shown, &read)?.unwrap_or_default();
  let set = saga.get(crate::config::REVIEW).is_some_and(|value| value.is_array() || value.as_str().is_some_and(|command| !command.trim().is_empty()));
  if set {
    message::print(&Message::Said(Said::KeptConfig));
    return Ok(());
  }
  print!("{}", message::prompt(&Message::Said(Said::ReviewPrompt)));
  std::io::stdout().flush().map_err(anyhow::Error::from)?;
  let answer = std::io::stdin().lines().next().transpose().with_context(|| "cannot read the answer")?.unwrap_or_default();
  println!();
  let answer = answer.trim();
  if answer.is_empty() {
    message::print(&Message::Said(Said::ReviewUnset(String::from(crate::config::LOCAL_CONFIG))));
    return Ok(());
  }
  let path = crate::config::LOCAL_CONFIG;
  let text = fs::read_to_string(path).unwrap_or_default();
  let mut document: toml_edit::DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| anyhow::anyhow!("cannot read {}: {}", path, error.message()))?;
  if !document.contains_table("saga") {
    document.insert("saga", toml_edit::Item::Table(toml_edit::Table::new()));
  }
  document["saga"]["hooks"]["review"] = toml_edit::value(answer);
  if let Some(folder) = Path::new(path).parent() {
    fs::create_dir_all(folder).with_context(|| format!("cannot write {}", path))?;
  }
  fs::write(path, document.to_string()).with_context(|| format!("cannot write {}", path))?;
  message::print(&Message::Said(Said::Wrote(String::from(path))));
  Ok(())
}

pub(crate) fn init() -> Outcome {
  ask_agent_review()?;
  print::print_lines(print::hint_lines("get chapters and sagas from the saga-library repository into ~/.config/saga/ or the project, then saga start <name>"));
  Ok(0)
}

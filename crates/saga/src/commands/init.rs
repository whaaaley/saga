use crate::Outcome;
use crate::output::message::{self, Message, Said};
use crate::output::print;
use anyhow::Context;
use std::fs;
use std::io::Write;
use std::path::Path;

fn ask_read_hook() -> anyhow::Result<()> {
  let (shown, read) = crate::config::load();
  let set = crate::gates::review::hook_of(&shown, &read, crate::config::READ)?.is_some();
  if set {
    message::print(&Message::Said(Said::KeptConfig));
    return Ok(());
  }
  print!("{}", message::prompt(&Message::Said(Said::ReadPrompt)));
  std::io::stdout().flush().map_err(anyhow::Error::from)?;
  let answer = std::io::stdin().lines().next().transpose().with_context(|| "cannot read the answer")?.unwrap_or_default();
  println!();
  let answer = answer.trim();
  if answer.is_empty() {
    message::print(&Message::Said(Said::ReadUnset(String::from(crate::config::LOCAL_CONFIG))));
    return Ok(());
  }
  let path = crate::config::LOCAL_CONFIG;
  let text = fs::read_to_string(path).unwrap_or_default();
  let mut document: toml_edit::DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| anyhow::anyhow!("cannot read {}: {}", path, error.message()))?;
  if !document.contains_table("saga") {
    document.insert("saga", toml_edit::Item::Table(toml_edit::Table::new()));
  }
  document["saga"]["hooks"]["read"] = toml_edit::value(answer);
  if let Some(folder) = Path::new(path).parent() {
    fs::create_dir_all(folder).with_context(|| format!("cannot write {}", path))?;
  }
  fs::write(path, document.to_string()).with_context(|| format!("cannot write {}", path))?;
  message::print(&Message::Said(Said::Wrote(String::from(path))));
  Ok(())
}

pub(crate) fn init() -> Outcome {
  ask_read_hook()?;
  print::print_lines(print::hint_lines("copy the chapters in saga's library/ folder into ~/.config/saga/ or the project, then saga start <name>"));
  Ok(0)
}

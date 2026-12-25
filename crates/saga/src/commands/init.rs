use crate::Outcome;
use crate::output::message::{self, Message, Said};
use crate::output::print;
use anyhow::Context;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

const STOP_HOOK: [&str; 4] = [
  "",
  "stop hook: saga go --session <id>",
  "  set the program that runs your agent to run it in the background each time the agent stops, and to wake the agent when it exits 2",
  "  for Claude Code, copy the two hooks from https://github.com/whaaaley/saga/blob/main/docs/harness.md#claude-code-hooks",
];

fn hides_the_global(local: &str) -> bool {
  let document = fs::read_to_string(local).ok().and_then(|text| text.parse::<toml_edit::DocumentMut>().ok());
  document.is_some_and(|document| document.get("saga").and_then(|saga| saga.get("hooks")?.get("read")).is_some())
}

fn reviewer_file() -> PathBuf {
  let local = crate::config::LOCAL_CONFIG;
  crate::config::global_file().filter(|_| !hides_the_global(local)).unwrap_or_else(|| PathBuf::from(local))
}

fn ask_read_hook() -> anyhow::Result<()> {
  let (shown, read) = crate::config::load();
  let set = crate::gates::review::hook_of(&shown, &read, crate::config::READ)?.is_some();
  if set {
    message::print(&Message::Said(Said::KeptConfig));
    return Ok(());
  }
  let path = reviewer_file();
  print!("{}", message::prompt(&Message::Said(Said::ReadPrompt)));
  std::io::stdout().flush().map_err(anyhow::Error::from)?;
  let answer = std::io::stdin().lines().next().transpose().with_context(|| "cannot read the answer")?.unwrap_or_default();
  println!();
  let answer = answer.trim();
  if answer.is_empty() {
    message::print(&Message::Said(Said::ReadUnset(path.display().to_string())));
    return Ok(());
  }
  let text = fs::read_to_string(&path).unwrap_or_default();
  let mut document: toml_edit::DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| anyhow::anyhow!("cannot read {}: {}", path.display(), error.message()))?;
  if !document.contains_table("saga") {
    document.insert("saga", toml_edit::Item::Table(toml_edit::Table::new()));
  }
  document["saga"]["hooks"]["read"] = toml_edit::value(answer);
  if let Some(folder) = path.parent() {
    fs::create_dir_all(folder).with_context(|| format!("cannot write {}", path.display()))?;
  }
  fs::write(&path, document.to_string()).with_context(|| format!("cannot write {}", path.display()))?;
  message::print(&Message::Said(Said::Wrote(path.display().to_string())));
  Ok(())
}

pub(crate) fn init() -> Outcome {
  ask_read_hook()?;
  print::print_lines(STOP_HOOK.map(String::from).to_vec());
  print::print_lines(print::hint_lines("copy the chapters in saga's library/ folder into ~/.config/saga/ or the project, then saga start <name>"));
  Ok(0)
}

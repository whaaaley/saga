use crate::Outcome;
use crate::output::print;
use anyhow::Context;
use std::fs;
use std::io::Write;
use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/library.rs"));

const AGENT_REVIEW_PROMPT: &str = "agent review command (the reviewer saga advance runs on a review step, such as sh scripts/review --agent codex, which prints its progress for the window): ";

fn ask_agent_review() -> anyhow::Result<()> {
  let (shown, read) = crate::config::load();
  let saga = crate::gates::review::tools_config_of(&shown, &read)?.unwrap_or_default();
  let set = saga.get(crate::config::REVIEW).is_some_and(|value| value.is_array() || value.as_str().is_some_and(|command| !command.trim().is_empty()));
  if set {
    println!("kept the saga config");
    return Ok(());
  }
  print!("{}", AGENT_REVIEW_PROMPT);
  std::io::stdout().flush().map_err(anyhow::Error::from)?;
  let answer = std::io::stdin().lines().next().transpose().with_context(|| "cannot read the answer")?.unwrap_or_default();
  println!();
  let answer = answer.trim();
  if answer.is_empty() {
    println!("hint: set saga.hooks.review in {} or the global config before saga advance reaches a review", crate::config::LOCAL_CONFIG);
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
  println!("wrote {}", path);
  Ok(())
}

pub(crate) fn init() -> Outcome {
  for folder in ["chapters", "sagas", "scores"] {
    fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder))?;
  }
  for (path, text) in LIBRARY {
    if Path::new(path).exists() {
      println!("kept {}", path);
      continue;
    }
    fs::write(path, text).with_context(|| format!("cannot write {}", path))?;
    println!("wrote {}", path);
  }
  ask_agent_review()?;
  print::print_lines(print::hint_lines("saga start <name> begins one of the sagas in sagas/"));
  Ok(0)
}

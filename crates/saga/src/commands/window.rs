use crate::Outcome;
use std::path::PathBuf;
use std::process::Command;

pub(crate) fn window(projects: Vec<String>) -> Outcome {
  let mut found = Vec::new();
  if let Ok(executable) = std::env::current_exe() {
    found.push(executable.with_file_name("saga-window"));
  }
  found.push(PathBuf::from("saga-window"));
  for program in found {
    if let Ok(status) = Command::new(program).args(&projects).status() {
      return Ok(status.code().unwrap_or(1));
    }
  }
  Err(anyhow::Error::msg("saga-window not found; install it with cargo install --path . --features window"))
}

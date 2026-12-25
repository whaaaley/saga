use crate::Outcome;
use crate::commands::watch::{resolved, windows_socket};
use saga_format::launch::{all_bytes, launch_bytes, preview_bytes};
use saga_format::sockets::send_bytes;
use std::path::PathBuf;
use std::process::Command;

fn asking(args: &[String]) -> anyhow::Result<Option<Vec<u8>>> {
  let here = [String::from(".")];
  if let [flag, saga] = args
    && flag == "--preview"
  {
    return Ok(Some(preview_bytes(&resolved(&here)?[0], saga)));
  }
  let (mut all, mut projects) = (false, Vec::new());
  let mut words = args.iter();
  while let Some(word) = words.next() {
    match word.as_str() {
      "--all" => all = true,
      "-a" => {}
      "-C" => match words.next() {
        Some(folder) => projects.push(folder.clone()),
        None => return Ok(None),
      },
      flag if flag.starts_with('-') => return Ok(None),
      _ => projects.push(word.clone()),
    }
  }
  if all && projects.is_empty() {
    return Ok(Some(all_bytes()));
  }
  let named = if projects.is_empty() { &here[..] } else { &projects };
  Ok(Some(launch_bytes(&resolved(named)?, None)))
}

fn taken_by_windows(args: &[String]) -> anyhow::Result<bool> {
  let Some(socket) = windows_socket().filter(|path| path.exists()) else { return Ok(false) };
  Ok(asking(args)?.is_some_and(|bytes| send_bytes(&socket, &bytes)))
}

pub(crate) fn window(projects: Vec<String>) -> Outcome {
  if taken_by_windows(&projects)? {
    return Ok(0);
  }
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
  Err(anyhow::Error::msg("saga-window not found; install it with cargo install --path crates/saga_window"))
}

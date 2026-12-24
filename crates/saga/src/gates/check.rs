use crate::format::include::folder_of;
use crate::format::saga::Check;
use crate::gates;
use crate::gates::outcome::Answer;
use crate::state::agents::Log;
use crate::state::store;
use anyhow::Context;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

pub(crate) const RELEASE: &[u8] = b"go\n";

pub(crate) const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

pub(crate) const REVIEW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60 * 60);

pub(crate) const OUTPUT_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

pub(crate) enum Launched {
  Command { child: std::process::Child },
  Path { checkpoint: String },
}

impl Launched {
  pub(crate) fn pid(&self) -> Option<u32> {
    match self {
      Launched::Command { child } => Some(child.id()),
      Launched::Path { .. } => None,
    }
  }
}

pub(crate) fn launch(check: &Check, checkpoint: &str, quiet: bool) -> anyhow::Result<Launched> {
  let (Check::Command { run, output, cwd } | Check::Build { run, output, cwd }) = check else {
    return Ok(Launched::Path { checkpoint: checkpoint.to_string() });
  };
  if cwd.as_ref().is_some_and(|cwd| !Path::new(cwd).is_dir()) {
    return Ok(Launched::Path { checkpoint: checkpoint.to_string() });
  }
  let checkpoint = std::path::absolute(checkpoint).unwrap_or_else(|_| Path::new(checkpoint).to_path_buf());
  let mut command = gates::spawn::command(run, gates::spawn::Start::ReleasedWithNoInput, &[("SAGA_CHECK", OsStr::new("1")), ("SAGA_STATE", checkpoint.as_os_str())], cwd.as_deref());
  if quiet {
    command.stdout(if output.is_some() { Stdio::piped() } else { Stdio::null() }).stderr(Stdio::null());
  } else {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
  }
  let child = command.spawn().with_context(|| format!("could not start the runner for `{}`", run))?;
  Ok(Launched::Command { child })
}

pub(crate) fn discard(launched: Launched) {
  if let Launched::Command { mut child } = launched {
    gates::process::stop_group(child.id());
    let _ = child.wait();
  }
}

const KEPT_LINES: usize = 40;

pub(crate) type Printed = Arc<Mutex<Vec<u8>>>;

pub(crate) fn take(printed: &Printed) -> String {
  let bytes = printed.lock().map(|mut bytes| std::mem::take(&mut *bytes)).unwrap_or_default();
  String::from_utf8_lossy(&bytes).into_owned()
}

fn with_output(why: String, printed: &str) -> String {
  let lines: Vec<&str> = printed.lines().map(str::trim_end).collect();
  let last = &lines[lines.len().saturating_sub(KEPT_LINES)..];
  std::iter::once(why.as_str()).chain(last.iter().copied()).collect::<Vec<_>>().join("\n")
}

pub(crate) fn run_runner(launched: Launched, check: &Check, log: &Log) -> Answer {
  let shown = Printed::default();
  match run_held(launched, check, log, &shown) {
    Answer::Reject(why) => Answer::Reject(with_output(why, &take(&shown))),
    answer => answer,
  }
}

fn run_held(launched: Launched, check: &Check, log: &Log, shown: &Printed) -> Answer {
  use std::io::Write;
  if let Some(cwd) = folder_of(check).filter(|cwd| !Path::new(cwd).is_dir()) {
    return Answer::Reject(format!("working folder {} does not exist", cwd));
  }
  let within = |path: &String| folder_of(check).map_or_else(|| path.clone(), |cwd| Path::new(cwd).join(path).to_string_lossy().into_owned());
  let (mut child, run, output) = match (launched, check) {
    (Launched::Command { child }, Check::Command { run, output, .. } | Check::Build { run, output, .. }) => (child, run, output),
    (Launched::Path { .. }, Check::Exists { path, .. }) if Path::new(&within(path)).is_file() => return Answer::Approve,
    (Launched::Path { .. }, Check::Exists { path, .. }) => return Answer::Reject(format!("{} is not a file", path)),
    (Launched::Path { checkpoint }, Check::Updated { path, .. }) => return updated_answer(&within(path), &checkpoint),
    (Launched::Path { .. }, Check::Sections { path, sections, .. }) => return sections_answer(&within(path), path, sections),
    _ => return Answer::Reject(String::from("this step has no check saga runs")),
  };
  let mut lines = run.lines();
  log.note(&format!("tool: {}", lines.next().unwrap_or_default()));
  for line in lines {
    log.note(&format!("tool+ {}", line));
  }
  let printed = output.is_some().then(|| Arc::new(Mutex::new(Vec::new())));
  let kept = printed.clone().unwrap_or_else(|| Arc::clone(shown));
  let mut readers = Vec::new();
  if let Some(stream) = child.stdout.take() {
    readers.push(log.follow_tool(stream, Some(kept)));
  }
  if let Some(stream) = child.stderr.take() {
    readers.push(log.follow_tool(stream, Some(Arc::clone(shown))));
  }
  if let Some(mut released) = child.stdin.take() {
    let _ = released.write_all(RELEASE);
  }
  let waited = gates::spawn::wait(&mut child, CHECK_TIMEOUT, std::time::Duration::from_millis(20)).map_err(|error| format!("could not wait for `{}`: {}", run, error));
  let why = waited.as_ref().err().cloned();
  let Ok(waited) = waited else { return Answer::Reject(why.unwrap_or_default()) };
  log.used(waited.used);
  crate::gates::spawn::drain(readers, OUTPUT_GRACE);
  let printed = printed.and_then(|printed| printed.lock().map(|mut bytes| std::mem::take(&mut *bytes)).ok());
  let Some(status) = waited.exit else { return Answer::Reject(String::from("check timed out")) };
  let met = status.success();
  if !met {
    log.note(&format!("tool exit {}", status.code().map_or_else(|| String::from("signal"), |code| code.to_string())));
  }
  let exited = format!("`{}` exited with {}, expected 0", run, status);
  let (Some(wanted), Some(printed)) = (output, printed) else {
    return if met { Answer::Approve } else { Answer::Reject(exited) };
  };
  let actual = String::from_utf8_lossy(&printed);
  let actual = actual.trim_end();
  let compared = format!("expected output {}, got {}", wanted, actual);
  if !met {
    return Answer::Reject(format!("{}\n{}", exited, compared));
  }
  if actual == wanted { Answer::Approve } else { Answer::Reject(format!("`{}` printed other output\n{}", run, compared)) }
}

fn sections_answer(found: &str, path: &str, sections: &[String]) -> Answer {
  let regular = Path::new(found).is_file();
  let Some(text) = regular.then(|| std::fs::read_to_string(found).ok()).flatten() else {
    return Answer::Reject(format!("{} does not exist", path));
  };
  let lines: std::collections::HashSet<&str> = text.lines().map(str::trim_end).collect();
  let missing: Vec<&str> = sections.iter().map(String::as_str).filter(|section| !lines.contains(section.trim_end())).collect();
  if missing.is_empty() {
    return Answer::Approve;
  }
  Answer::Reject(format!("{} lacks {}", path, missing.join(", ")))
}

fn updated_answer(path: &str, checkpoint: &str) -> Answer {
  let Ok(since) = std::fs::metadata(checkpoint).and_then(|found| found.modified()) else {
    return Answer::Reject(format!("cannot read the step's checkpoint {}", checkpoint));
  };
  let fresh = |found: &std::fs::Metadata| found.is_file() && found.len() > 0 && found.modified().is_ok_and(|written| written > since);
  if let Some(folder) = path.strip_suffix('/') {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let written = entries.filter_map(|entry| entry.metadata().ok()).any(|found| fresh(&found));
    return if written { Answer::Approve } else { Answer::Reject(format!("no file in {} holds anything written this step", path)) };
  }
  match std::fs::metadata(path) {
    Ok(found) if fresh(&found) => Answer::Approve,
    Ok(found) if found.is_file() && found.len() == 0 => Answer::Reject(format!("{} is empty", path)),
    Ok(_) => Answer::Reject(format!("{} was not written this step", path)),
    Err(_) => Answer::Reject(format!("{} is not a file", path)),
  }
}

pub(crate) fn check_run(name: &str, run: Option<&str>) -> anyhow::Result<()> {
  let Some(run) = run else { return Ok(()) };
  if store::read_state(name)?.run.to_string() == run {
    return Ok(());
  }
  Err(anyhow::anyhow!("{} was restarted since run {}; it acts on no other run", name, run))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_failure_keeps_its_reason_first_and_the_last_lines_printed() {
    let printed: Vec<String> = (1..=45).map(|line| format!("line {}", line)).collect();

    let kept = with_output(String::from("exit 101"), &printed.join("\n"));
    let lines: Vec<&str> = kept.lines().collect();

    assert_eq!((lines.len(), lines[0], lines[1], lines[40]), (41, "exit 101", "line 6", "line 45"));
    assert_eq!(with_output(String::from("exit 1"), ""), "exit 1");
  }
}

use crate::format::include::folder_of;
use crate::format::saga::{Check, Saga};
use crate::gates;
use crate::gates::keys;
use crate::gates::outcome::{Answer, Applied};
use crate::progression::{holding, passing, progress};
use crate::state::agents::{self, Log};
use crate::state::store;
use crate::state::types::State;
use anyhow::Context;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

// A runner's shell waits for this line and runs nothing on any other line or at end of file.
pub(crate) const RELEASE: &[u8] = b"go\n";

pub(crate) const RELEASED_THEN: &str = "IFS= read -r released && [ \"$released\" = go ] || exit 125; {run}";

// The longest a check or a review may run before saga stops it and rejects the attempt.
pub(crate) const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

pub(crate) const REVIEW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60 * 60);

// How long a reviewer's printed output may stay open after it exits, held by a child it left, before its answer applies.
pub(crate) const OUTPUT_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

// A check's runner, started blocked so nothing runs before the attempt that owns it is written.
pub(crate) enum Launched {
  Command { child: std::process::Child },
  // A file gate runs nothing, so it carries the work checkpoint a `file_updated` gate compares against.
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

// A command check's runner: a shell leading its own process group that runs the check only on reading the line `go`,
// exiting without running it at end of file, as when saga dies before releasing it,
// with SAGA_CHECK set so the check cannot change a saga, and SAGA_STATE naming the work checkpoint; a quiet runner
// prints nothing, so a hook's failed check adds nothing to the agent's context.
pub(crate) fn launch(check: &Check, checkpoint: &str, quiet: bool) -> anyhow::Result<Launched> {
  use std::os::unix::process::CommandExt;
  let (Check::Command { run, output, cwd } | Check::Build { run, output, cwd }) = check else {
    return Ok(Launched::Path { checkpoint: checkpoint.to_string() });
  };
  // A folder that is gone runs nothing, so run_held fails the check naming it.
  if cwd.as_ref().is_some_and(|cwd| !Path::new(cwd).is_dir()) {
    return Ok(Launched::Path { checkpoint: checkpoint.to_string() });
  }
  let mut command = Command::new("sh");
  command.args(["-c", RELEASED_THEN.replace("{run}", "exec sh -c \"$1\" < /dev/null").as_str(), "sh", run]).process_group(0).stdin(Stdio::piped());
  // A check run in another folder still finds the checkpoint, so it is handed over absolute.
  let checkpoint = std::path::absolute(checkpoint).unwrap_or_else(|_| Path::new(checkpoint).to_path_buf());
  command.env("SAGA_CHECK", "1").env("SAGA_STATE", checkpoint);
  if let Some(cwd) = cwd {
    command.current_dir(cwd);
  }
  // A quiet check still pipes a compared output, which decides the check without reaching the terminal.
  if quiet {
    command.stdout(if output.is_some() { Stdio::piped() } else { Stdio::null() }).stderr(Stdio::null());
  } else {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
  }
  let child = command.spawn().with_context(|| format!("could not start the runner for `{}`", run))?;
  Ok(Launched::Command { child })
}

// Stops a check's runner without releasing it, so a check whose attempt is gone runs nothing.
pub(crate) fn discard(launched: Launched) {
  if let Launched::Command { mut child } = launched {
    gates::process::stop_group(child.id());
    let _ = child.wait();
  }
}

// Releases a check's runner and waits for it within CHECK_TIMEOUT, then answers its key with the result: approve on
// an exit of 0, reject with the reason otherwise, and `check timed out` on a stopped check.
// Runs the check, holding what it prints for the terminal until its answer is known, so a passing check stays quiet
// there unless `verbose`, while the log takes every line as it arrives.
pub(crate) fn run_runner(launched: Launched, check: &Check, log: &Log, verbose: bool) -> Answer {
  use std::io::Write;
  let shown = Held::default();
  let answer = run_held(launched, check, log, &shown);
  if verbose || matches!(answer, Answer::Reject(_)) {
    let _ = std::io::stdout().write_all(&take(&shown.out));
    let _ = std::io::stderr().write_all(&take(&shown.err));
  }
  answer
}

// The bytes a check printed to its standard output and error, kept for the terminal.
#[derive(Default)]
struct Held {
  out: Arc<Mutex<Vec<u8>>>,
  err: Arc<Mutex<Vec<u8>>>,
}

fn take(held: &Arc<Mutex<Vec<u8>>>) -> Vec<u8> {
  held.lock().map(|mut bytes| std::mem::take(&mut *bytes)).unwrap_or_default()
}

fn run_held(launched: Launched, check: &Check, log: &Log, shown: &Held) -> Answer {
  use std::io::Write;
  if let Some(cwd) = folder_of(check).filter(|cwd| !Path::new(cwd).is_dir()) {
    return Answer::Reject(format!("working folder {} does not exist", cwd));
  }
  // A file check reads its path from its folder, when it names one.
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
  // A check with `output` keeps its standard output to compare rather than show, and any other keeps it for the terminal.
  let printed = output.is_some().then(|| Arc::new(Mutex::new(Vec::new())));
  let kept = printed.clone().unwrap_or_else(|| shown.out.clone());
  let mut readers = Vec::new();
  if let Some(stream) = child.stdout.take() {
    readers.push(log.follow_tool(stream, Some(kept)));
  }
  if let Some(stream) = child.stderr.take() {
    readers.push(log.follow_tool(stream, Some(shown.err.clone())));
  }
  if let Some(mut released) = child.stdin.take() {
    let _ = released.write_all(RELEASE);
  }
  let started = gates::process::now_millis();
  let status = loop {
    // The check is over once its command exits, so processes it left behind in its group, which would hold its output
    // open, are stopped while the unreaped runner still holds the group's id, and only then is the runner reaped.
    if gates::process::exited_unreaped(child.id()) {
      gates::process::stop_group(child.id());
      match child.wait() {
        Ok(status) => break Some(status),
        Err(error) => return Answer::Reject(format!("could not wait for `{}`: {}", run, error)),
      }
    }
    if past_deadline(started, gates::process::now_millis(), CHECK_TIMEOUT) {
      gates::process::stop_group(child.id());
      let _ = child.wait();
      break None;
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
  };
  agents::drain(readers, OUTPUT_GRACE);
  let printed = printed.and_then(|printed| printed.lock().map(|mut bytes| std::mem::take(&mut *bytes)).ok());
  let Some(status) = status else { return Answer::Reject(String::from("check timed out")) };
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

// A `file_updated` gate opens on a file, or a file in a folder when `path` ends in `/`, that holds bytes and was
// written after the step's work checkpoint.
// A sections gate opens once every listed heading is a whole line of the file, trailing whitespace ignored, naming each
// one missing in list order otherwise.
fn sections_answer(found: &str, path: &str, sections: &[String]) -> Answer {
  // A fifo or device would block or stream forever, and a file gate runs under no timeout, so only a regular file is read.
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

pub(crate) fn past_deadline(started: u64, now: u64, limit: std::time::Duration) -> bool {
  now.saturating_sub(started) >= limit.as_millis() as u64
}

// A check gate's policy: approve passes the chapter or fix step, and a reject counts one failed advance, holding the
// step at the round cap.
pub(crate) fn check_outcome(name: &str, saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Applied> {
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  match (answer, state.fixing()) {
    (Answer::Approve, Some(index)) => {
      let fixing = if index + 1 < chapter.steps.len() { Some(index + 1) } else { None };
      let mut next = state;
      next.active.iter_mut().for_each(|active| active.fixing = fixing);
      Ok((next, format!("passed fix {}", index + 1), Vec::new(), 0, 0, false))
    }
    (Answer::Approve, None) => Ok(passing::pass_active(saga, state)),
    (Answer::Reject(why), _) if state.failures() + 1 >= cap => {
      let failed = state.failures() + 1;
      let place = saga.entries.iter().position(|found| Some(&found.id) == state.entry().as_ref()).unwrap_or_default();
      let inner = state.inner().unwrap_or_default();
      let (mut held, published) = keys::hold(name, saga, progress::record_rounds(progress::keep_findings(state)), why.clone());
      // The hold just made is the last record, and it alone carries the count of failed advances that held it.
      if let Some(newest) = held.held.last_mut() {
        newest.failed = failed;
      }
      let events = vec![format!("Check failed on step {}: {}", number, why), format!("Step {} held: {}", number, chapter.goal)];
      Ok((holding::past_hold(saga, held, place, inner), format!("held step {}: {}", number, why), events, 0, 0, !published))
    }
    (Answer::Reject(why), _) => {
      let failures = state.failures() + 1;
      let events = vec![format!("Check failed on step {}: {}", number, why)];
      let mut next = state;
      next.active.iter_mut().for_each(|active| active.failures = failures);
      Ok((next, format!("not yet: {}", why), events, 0, 1, false))
    }
    (Answer::Escalate(_) | Answer::SendBack, _) => Err(anyhow::Error::msg("a check gate takes approve or reject")),
  }
}

// A command the window queued for one run refuses once the saga was restarted, so it never acts on the new run.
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
  use std::time::Duration;

  #[test]
  fn a_deadline_is_past_once_the_limit_has_elapsed() {
    assert!(past_deadline(1_000, 2_000, Duration::from_millis(1_000)));
  }

  #[test]
  fn a_deadline_is_not_past_one_millisecond_before_the_limit() {
    assert!(!past_deadline(1_000, 1_999, Duration::from_millis(1_000)));
  }

  #[test]
  fn a_clock_behind_the_start_is_not_past_the_deadline() {
    assert!(!past_deadline(2_000, 1_000, Duration::from_millis(1)));
  }
}

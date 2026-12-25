use crate::format::include::folder_of;
use crate::format::saga::Check;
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
  let mut command = lib::spawn::command(run, lib::spawn::Start::ReleasedWithNoInput, &[("SAGA_CHECK", OsStr::new("1")), ("SAGA_STATE", checkpoint.as_os_str())], cwd.as_deref());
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
    lib::process::stop_group(child.id());
    let _ = child.wait();
  }
}

const KEPT_LINES: usize = 40;

pub(crate) const EXPECTED: &str = ", expected 0";

pub(crate) const OTHER_OUTPUT: &str = "printed other output";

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
  let ended = ran(&mut child, log, (&kept, shown));
  if let Ok(Some(status)) = &ended
    && !status.success()
  {
    log.note(&format!("tool exit {}", status.code().map_or_else(|| String::from("signal"), |code| code.to_string())));
  }
  judged(run, output.as_deref().zip(printed.map(|printed| take(&printed))), ended)
}

type Ended = std::io::Result<Option<std::process::ExitStatus>>;

fn judged(run: &str, output: Option<(&str, String)>, ended: Ended) -> Answer {
  let status = match ended {
    Ok(Some(status)) => status,
    Ok(None) => return Answer::Reject(String::from("check timed out")),
    Err(error) => return Answer::Reject(unwaited(run, &error)),
  };
  let (met, exited) = (status.success(), exited(status));
  let Some((wanted, printed)) = output else {
    return if met { Answer::Approve } else { Answer::Reject(exited) };
  };
  let actual = printed.trim_end();
  let compared = format!("expected output {}, got {}", wanted, actual);
  if !met {
    return Answer::Reject(format!("{}\n{}", exited, compared));
  }
  if actual == wanted { Answer::Approve } else { Answer::Reject(format!("{}\n{}", OTHER_OUTPUT, compared)) }
}

fn unwaited(run: &str, error: &std::io::Error) -> String {
  format!("could not wait for `{}`: {}", run, error)
}

fn ran(child: &mut std::process::Child, log: &Log, (out, err): (&Printed, &Printed)) -> Ended {
  use std::io::Write;
  let output = child.stdout.take().map(|stream| log.follow_tool(stream, Some(Arc::clone(out))));
  let error_output = child.stderr.take().map(|stream| log.follow_tool(stream, Some(Arc::clone(err))));
  let _ = child.stdin.take().map(|mut released| released.write_all(RELEASE));
  let waited = lib::spawn::wait(child, CHECK_TIMEOUT, std::time::Duration::from_millis(20))?;
  log.used(waited.used);
  lib::spawn::drain(output.into_iter().chain(error_output).collect(), OUTPUT_GRACE);
  Ok(waited.exit)
}

fn exited(status: std::process::ExitStatus) -> String {
  format!("{}{}", status, EXPECTED)
}

pub(crate) fn ask(launched: Launched, run: &str) -> Answer {
  let Launched::Command { mut child } = launched else { return Answer::Approve };
  let (printed, errors) = (Printed::default(), Printed::default());
  let ended = ran(&mut child, &Log::none(), (&printed, &errors));
  asked(run, ended, &take(&printed), &take(&errors))
}

fn asked(run: &str, ended: Ended, printed: &str, errors: &str) -> Answer {
  let why = match ended {
    Ok(Some(status)) if status.success() => return if printed.trim().is_empty() { Answer::Nothing } else { Answer::Approve },
    Ok(Some(status)) => format!("`{}` exited with {}", run, exited(status)),
    Ok(None) => String::from("timed out"),
    Err(error) => unwaited(run, &error),
  };
  let shown: Vec<&str> = printed.lines().chain(errors.lines()).collect();
  Answer::Reject(with_output(why, &shown.join("\n")))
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
  fn a_discarded_check_is_stopped_before_its_command_runs() {
    let marker = std::env::temp_dir().join(format!("check-discarded-{}", std::process::id()));
    let check = Check::Command {
      run: format!("touch '{}'", marker.display()),
      output: None,
      cwd: None,
    };
    let launched = launch(&check, "checkpoint", false).unwrap();
    let started = lib::process::identity(launched.pid().unwrap()).unwrap();

    discard(launched);

    assert!(!lib::process::alive(&started));
    assert!(!marker.exists());
  }

  #[test]
  fn a_failure_keeps_its_reason_first_and_the_last_lines_printed() {
    let printed: Vec<String> = (1..=45).map(|line| format!("line {}", line)).collect();

    let kept = with_output(String::from("exit 101"), &printed.join("\n"));
    let lines: Vec<&str> = kept.lines().collect();

    assert_eq!((lines.len(), lines[0], lines[1], lines[40]), (41, "exit 101", "line 6", "line 45"));
    assert_eq!(with_output(String::from("exit 1"), ""), "exit 1");
  }

  #[test]
  fn a_run_past_its_time_or_that_cannot_be_waited_for_fails_a_check_and_a_when() {
    let lost = || Err(std::io::Error::other("no such process"));
    let why = |answer: Answer| {
      let Answer::Reject(why) = answer else { return String::new() };
      why
    };

    assert_eq!([Ok(None), lost()].map(|ended| why(judged("make", None, ended))), ["check timed out", "could not wait for `make`: no such process"]);
    assert_eq!([Ok(None), lost()].map(|ended| why(asked("make", ended, "a", "b\n"))), ["timed out\na\nb", "could not wait for `make`: no such process\na\nb"]);
  }
}

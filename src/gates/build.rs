use crate::format::saga::{Chapter, Saga};
use crate::gates::check::{OUTPUT_GRACE, RELEASE, RELEASED_THEN};
use crate::gates::{process, review, router};
use crate::progression::progress;
use crate::state::agents::Log;
use crate::state::{agents, runners, store};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

// The longest a builder may run before saga stops it with its process group and fails the attempt without a check.
pub(crate) const BUILD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

// The builder command the tools config names, refused when it names none, as `saga review` refuses a missing reviewer.
pub(crate) fn builder_of(path: &Path, read: &std::io::Result<String>) -> Result<String, String> {
  let unset = format!("no agent build set: add saga.agent_build to {}", path.display());
  let Some(tools) = review::tools_config_of(path, read)? else { return Err(unset) };
  let Some(builder) = tools.get("agent_build") else { return Err(unset) };
  let Some(builder) = builder.as_str() else {
    return Err(format!("cannot read {}: saga.agent_build is not a string", path.display()));
  };
  if builder.trim().is_empty() {
    return Err(unset);
  }
  Ok(builder.to_string())
}

// The brief the builder reads: the step's goal, its chapter's label, its check as the `check:` line words it, each
// settled decision, the findings a fix step answers by their own numbers, and the working agent's context.
pub(crate) fn brief(saga: &Saga, at: usize, working: &Chapter, fixed: &[String], context: Option<&str>) -> String {
  let mut lines = vec![format!("Build step {} of the saga {}: {}", at + 1, saga.name, working.goal)];
  let entry = saga.entries.iter().find(|entry| entry.first <= at && at < entry.first + entry.count);
  if let Some(label) = entry.and_then(|entry| entry.group.as_deref()) {
    lines.push(format!("Its chapter: {}", label));
  }
  lines.push(format!("It passes once this check holds: {}", router::describe(&working.check)));
  if let Ok(decisions) = std::fs::read_to_string(".saga/decisions.md") {
    lines.push(String::from("Settled decisions the work follows:"));
    lines.extend(decisions.lines().map(String::from));
  }
  if !fixed.is_empty() {
    lines.push(String::from("Findings to fix:"));
    lines.extend(fixed.iter().cloned());
  }
  if let Some(context) = context {
    lines.push(String::from(CONTEXT_HEADING));
    lines.extend(context.lines().map(String::from));
  }
  format!("{}\n", lines.join("\n"))
}

pub(crate) const CONTEXT_HEADING: &str = "Context from the working agent:";

// The failure a builder past BUILD_TIMEOUT counts, and its agent log's outcome.
pub(crate) const BUILDER_TIMED_OUT: &str = "builder timed out";

// How the builder's run ended: it exited, it ran past BUILD_TIMEOUT, or its attempt was gone before it could start.
pub(crate) enum Built {
  Exited,
  TimedOut,
  Moved,
}

// Runs the builder through `sh -c` in its own process group with SAGA_BUILD_DIR set and its brief on standard input,
// SAGA_RUN_TOKEN set to `token`, blocked until the attempt `hash` names it as its runner, so a recovery after saga dies stops the builder; once it
// exits, anything it left in its group is stopped before it is reaped, so nothing edits while the check runs. Its output
// goes to `log`, which the caller ends once the check after it decides.
pub(crate) fn run_builder(builder: &str, brief: String, name: &str, hash: &str, token: &str, log: &Log) -> Result<Built, String> {
  let folder = std::env::current_dir().map_err(|error| error.to_string())?.join(".saga/build").join(name);
  std::fs::create_dir_all(&folder).map_err(|error| format!("cannot create {}: {}", folder.display(), error))?;
  let blocked = RELEASED_THEN.replace("{run}", "exec sh -c \"$1\"");
  let mut command = Command::new("sh");
  let build_dir = format!("{}/", folder.display());
  command.args(["-c", blocked.as_str(), "sh", builder]).env("SAGA_BUILD_DIR", build_dir).env("SAGA_RUN_TOKEN", token).process_group(0);
  command.stdin(Stdio::piped());
  command.stdout(Stdio::piped()).stderr(Stdio::piped());
  let mut child = command.spawn().map_err(|error| format!("could not start the builder `{}`: {}", builder, error))?;
  let readers: Vec<_> = [child.stdout.take().map(|out| log.follow(out, None)), child.stderr.take().map(|err| log.follow(err, None))].into_iter().flatten().collect();
  let identity = process::identity(child.id());
  let guard = store::lock()?;
  let named = store::read_state(name).ok().and_then(|state| progress::with_runner(state, hash, identity.clone()));
  let Some(named) = named else {
    process::stop_group(child.id());
    let _ = child.wait();
    return Ok(Built::Moved);
  };
  store::write_state(name, &named)?;
  if let Some(identity) = &identity {
    runners::record_runner(name, identity)?;
  }
  drop(guard);
  // A builder that never reads its input must not hold the build past its timeout, so the brief goes from its own thread.
  if let Some(mut input) = child.stdin.take() {
    std::thread::spawn(move || input.write_all(&[RELEASE, brief.as_bytes()].concat()));
  }
  let started = process::now_millis();
  let built = loop {
    if process::exited_unreaped(child.id()) {
      break Built::Exited;
    }
    if timed_out(started, process::now_millis()) {
      break Built::TimedOut;
    }
    std::thread::sleep(Duration::from_millis(100));
  };
  process::stop_group(child.id());
  let _ = child.wait();
  // The group is stopped, so its output ends and its lines land before the run reads as ended, unless a descendant that
  // left the group still holds it, which is waited on no longer than OUTPUT_GRACE.
  agents::drain(readers, OUTPUT_GRACE);
  Ok(built)
}

fn timed_out(started: u64, now: u64) -> bool {
  now.saturating_sub(started) >= BUILD_TIMEOUT.as_millis() as u64
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_build_times_out_once_the_limit_has_elapsed() {
    assert!(timed_out(1_000, 1_000 + BUILD_TIMEOUT.as_millis() as u64));
  }

  #[test]
  fn a_build_has_not_timed_out_one_millisecond_before_the_limit() {
    assert!(!timed_out(1_000, 999 + BUILD_TIMEOUT.as_millis() as u64));
  }
}

use crate::features;
use crate::format::include::folder_of;
use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::check::{Launched, OUTPUT_GRACE, RELEASE, RELEASED_THEN};
use crate::gates::outcome::Answer;
use crate::gates::{check, keys, process, review, router};
use crate::progression::progress;
use crate::state::agents::Log;
use crate::state::types::{Attempt, Gate, State};
use crate::state::{agents, runners, store};
use anyhow::Context;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

// The longest a builder may run before saga stops it with its process group and fails the attempt without a check.
pub(crate) const BUILD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

// The builder command the tools config names, refused when it names none, as a review refuses a missing reviewer.
pub(crate) fn builder_of(path: &Path, read: &std::io::Result<String>) -> anyhow::Result<String> {
  let unset = format!("no agent build set: add saga.agent_build to {}", path.display());
  let Some(tools) = review::tools_config_of(path, read)? else { return Err(anyhow::Error::msg(unset)) };
  let Some(builder) = tools.get("agent_build") else { return Err(anyhow::Error::msg(unset)) };
  let Some(builder) = builder.as_str() else {
    return Err(anyhow::anyhow!("cannot read {}: saga.agent_build is not a string", path.display()));
  };
  if builder.trim().is_empty() {
    return Err(anyhow::Error::msg(unset));
  }
  Ok(builder.to_string())
}

// The brief the builder reads: the step's goal, its chapter's label, its check as the `check:` line words it, each
// settled decision, and the findings a fix step answers by their own numbers.
pub(crate) fn brief(saga: &Saga, at: usize, working: &Chapter, fixed: &[String]) -> String {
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
  format!("{}\n", lines.join("\n"))
}

// A builder run made ready before its attempt is issued: the command, its brief, and what its log heads with.
pub(crate) struct Prepared {
  builder: String,
  brief: String,
  step: usize,
  // The step's entry, its place in that entry and its round under way, which the builder's tokens count toward.
  counted: Option<(String, usize, usize)>,
  goal: String,
}

// The one switch for the builder: a builder run when the builder feature is on and the active step or its running fix
// is an agent builder gate, and none otherwise.
pub(crate) fn prepare(saga: &Saga, state: &State) -> anyhow::Result<Option<Prepared>> {
  let building = features::enabled(features::BUILDER)?;
  let chapter = &saga.chapter[state.at(saga)];
  let working = state.fixing().map_or(chapter, |index| &chapter.steps[index]);
  if !building || !matches!(working.check, Check::Build { .. }) {
    return Ok(None);
  }
  let path = Path::new("tools.config.json");
  let read = std::fs::read_to_string(path);
  let builder = match &working.agent {
    // A named builder runs from the copy the pin hashed, as a reviewer does.
    Some(agent) => {
      let mut pinned = review::pin_config(path, &read, Some(&review::copy_folder()?));
      // The command and its check against the approved pin come from one read, so an edit between them never runs.
      if pinned.fingerprint != state.config {
        return Err(anyhow::Error::msg(review::CONFIG_CHANGED));
      }
      let runs = pinned.agents.remove(agent).flatten().unwrap_or_default();
      let copied = runs.into_iter().next();
      copied.ok_or_else(|| anyhow::Error::msg("cannot copy the builder's scripts into saga's state"))?
    }
    None => builder_of(path, &read)?,
  };
  let numbered = state.findings().iter().enumerate().filter(|(_, finding)| state.fixing().is_some() && !finding.closed());
  let fixed: Vec<String> = numbered.map(|(index, finding)| format!("{}. {}", index + 1, finding.text)).collect();
  let brief = brief(saga, state.at(saga), working, &fixed);
  let prepared = Prepared {
    builder,
    brief,
    step: state.at(saga) + 1,
    counted: progress::place_of(saga, state.at(saga)).map(|(entry, inner)| (entry, inner, state.rejected() + 1)),
    goal: working.goal.clone(),
  };
  Ok(Some(prepared))
}

// Runs the prepared builder inside the attempt `id` names, then its check, logging the run until the check decides; a
// step that moved while the builder ran is refused, deciding nothing.
pub(crate) fn build_then_check(prepared: Prepared, name: &str, id: &str, launched: Launched, check: &Check, verbose: bool) -> anyhow::Result<Answer> {
  // A folder that is gone fails the check before the builder runs, so neither builder nor check runs in it.
  if let Some(cwd) = folder_of(check).filter(|cwd| !std::path::Path::new(cwd).is_dir()) {
    check::discard(launched);
    return Ok(Answer::Reject(format!("working folder {} does not exist", cwd)));
  }
  let hash = keys::hash_key(id);
  let pid = launched.pid();
  let log = Log::begin(name, "builder", prepared.step, &prepared.goal, None, prepared.counted.clone());
  let moved = format!("step {} changed while the builder ran", prepared.step);
  let answer = match run_builder(&prepared.builder, prepared.brief, name, &hash, &log) {
    Ok(Built::Exited) => {
      // The attempt reads as a check and names the check's runner again before that runner is released.
      let guard = store::lock()?;
      let checking = store::read_state(name).ok().and_then(|now| progress::with_phase(now, &hash, Gate::Check, pid.and_then(process::identity)));
      let Some(checking) = checking else {
        drop(guard);
        check::discard(launched);
        log.end("cancelled");
        return Err(anyhow::Error::msg(moved));
      };
      store::write_state(name, &checking)?;
      drop(guard);
      check::run_runner(launched, check, &log, verbose)
    }
    Ok(Built::Moved) => {
      check::discard(launched);
      log.end("cancelled");
      return Err(anyhow::Error::msg(moved));
    }
    Ok(Built::TimedOut) => Answer::Reject(String::from(BUILDER_TIMED_OUT)),
    Err(problem) => Answer::Reject(format!("{:#}", problem)),
  };
  log.end(match &answer {
    Answer::Approve => "check passed",
    Answer::Reject(why) if why == BUILDER_TIMED_OUT => BUILDER_TIMED_OUT,
    _ => "check failed",
  });
  Ok(answer)
}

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
fn run_builder(builder: &str, brief: String, name: &str, hash: &str, log: &Log) -> anyhow::Result<Built> {
  let folder = std::env::current_dir().map_err(anyhow::Error::from)?.join(".saga/build").join(name);
  std::fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  let blocked = RELEASED_THEN.replace("{run}", "exec sh -c \"$1\"");
  let token = keys::fresh_id()?;
  let mut command = Command::new("sh");
  let build_dir = format!("{}/", folder.display());
  let expanded = crate::gates::placeholders::expand(builder, "build_dir", std::path::Path::new(&build_dir));
  command.args(["-c", blocked.as_str(), "sh", expanded.as_str()]).env("SAGA_BUILD_DIR", build_dir).env("SAGA_RUN_TOKEN", &token).process_group(0);
  command.stdin(Stdio::piped());
  command.stdout(Stdio::piped()).stderr(Stdio::piped());
  let mut child = command.spawn().with_context(|| format!("could not start the builder `{}`", builder))?;
  let readers: Vec<_> = [child.stdout.take().map(|out| log.follow(out, None)), child.stderr.take().map(|err| log.follow(err, None))].into_iter().flatten().collect();
  let identity = process::identity(child.id());
  let guard = store::lock()?;
  let start = |attempt: &mut Attempt| {
    attempt.runner = identity.clone();
    attempt.token = Some(keys::hash_key(&token));
  };
  let named = store::read_state(name).ok().and_then(|state| progress::with_attempt(state, hash, start));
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

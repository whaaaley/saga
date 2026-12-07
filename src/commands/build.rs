use crate::Outcome;
use crate::commands::{advance, shape};
use crate::format::saga::Check;
use crate::gates::{outcome, review};
use crate::output::print;
use crate::progression::progress;
use crate::state::store;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) const BUILD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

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

// Hands the active command step, or its running fix, to the builder, then lets the step's own check decide as advance does.
pub(crate) fn build(chosen: Option<String>, selector: Option<&str>) -> Outcome {
  let path = Path::new("tools.config.json");
  let builder = builder_of(path, &std::fs::read_to_string(path))?;
  let guard = store::lock()?;
  let Some(name) = shape::pick(chosen.clone())? else { return Err(String::from("no saga is running to build")) };
  let (saga, loaded) = store::load(&name)?;
  outcome::refuse_waiting(&name, &loaded)?;
  let state = outcome::select(&saga, loaded, selector)?;
  if state.complete {
    return Err(format!("{} is complete, so no builder takes a step", name));
  }
  outcome::refuse_running(&state)?;
  let (run, checkpoint, fixing) = (state.run, state.checkpoint.clone(), state.fixing);
  let number = state.at + 1;
  let chapter = &saga.chapter[state.at];
  let working = match state.fixing {
    Some(index) => &chapter.steps[index],
    None if chapter.by_user || matches!(chapter.check, Check::Verdict {}) => {
      return Err(format!("step {} is a review or sign-off, so no builder takes it", number));
    }
    None if state.findings.iter().any(|finding| !finding.closed()) => {
      return Err(format!("step {} has open findings: fix and resolve them first", number));
    }
    None => chapter,
  };
  let mut brief = vec![
    format!("Build step {} of the saga {}: {}", number, saga.name, working.goal),
    format!("It passes once this check holds: {}", print::describe_check(&working.check)),
  ];
  if let Ok(decisions) = std::fs::read_to_string(".saga/decisions.md") {
    brief.push(String::from("Settled decisions the work follows:"));
    brief.extend(decisions.lines().map(String::from));
  }
  drop(guard);

  let folder = std::env::current_dir().map_err(|error| error.to_string())?.join(".saga/build").join(&name);
  std::fs::create_dir_all(&folder).map_err(|error| format!("cannot create {}: {}", folder.display(), error))?;
  let spawned = Command::new("sh").args(["-c", &builder]).env("SAGA_BUILD_DIR", format!("{}/", folder.display())).process_group(0).stdin(Stdio::piped()).spawn();
  let mut child = spawned.map_err(|error| format!("could not start the builder `{}`: {}", builder, error))?;
  // A builder that never reads its input must not hold the build past its timeout, so the brief goes from its own thread.
  if let Some(mut input) = child.stdin.take() {
    let text = format!("{}\n", brief.join("\n"));
    std::thread::spawn(move || input.write_all(text.as_bytes()));
  }
  let started = Instant::now();
  while child.try_wait().map_err(|error| error.to_string())?.is_none() {
    if started.elapsed() > BUILD_TIMEOUT {
      let group = format!("-{}", child.id());
      let _ = Command::new("kill").args(["-KILL", "--", &group]).status();
      let _ = child.wait();
      println!("not yet: builder timed out");
      return Ok(1);
    }
    std::thread::sleep(Duration::from_millis(100));
  }
  // The builder ran without the lock, so work that moved on meanwhile is not what it built; the checkpoint saga picks
  // afresh for each step, fix and round names that work, while an add or move may renumber it.
  let guard = store::lock()?;
  let (fresh, reloaded) = store::load(&name)?;
  let same: Vec<_> = progress::actives(&reloaded)
    .into_iter()
    .filter(|active| reloaded.run == run && active.checkpoint == checkpoint && active.fixing == fixing)
    .collect();
  let [active] = same.as_slice() else {
    println!("not yet: step {} changed while the builder ran", number);
    return Ok(1);
  };
  let Some(at) = progress::index_of(&fresh, &active.entry, active.inner) else {
    println!("not yet: step {} changed while the builder ran", number);
    return Ok(1);
  };
  advance::advance_locked(guard, Some(name), Some(&(at + 1).to_string()))
}

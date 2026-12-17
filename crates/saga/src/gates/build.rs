use crate::features;
use crate::format::include::folder_of;
use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::check::{Launched, OUTPUT_GRACE, RELEASE};
use crate::gates::outcome::Answer;
use crate::gates::{check, keys, process, review, router};
use crate::progression::machine;
use crate::progression::types::{Attempt, Gate, State};
use crate::state::agents::Log;
use crate::state::{runners, store};
use anyhow::Context;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

pub(crate) const BUILD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

pub(crate) fn builder_of(path: &Path, read: &std::io::Result<String>) -> anyhow::Result<String> {
  let unset = format!("no agent build set: add saga.hooks.build to {}", path.display());
  let Some(tools) = review::tools_config_of(path, read)? else { return Err(anyhow::Error::msg(unset)) };
  let Some(builder) = tools.get(crate::config::BUILD) else { return Err(anyhow::Error::msg(unset)) };
  let Some(builder) = builder.as_str() else {
    return Err(anyhow::anyhow!("cannot read {}: saga.hooks.build is not a string", path.display()));
  };
  if builder.trim().is_empty() {
    return Err(anyhow::Error::msg(unset));
  }
  Ok(builder.to_string())
}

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

pub(crate) struct Prepared {
  builder: String,
  brief: String,
  step: usize,
  counted: Option<(String, usize, usize)>,
  goal: String,
}

pub(crate) fn prepare(saga: &Saga, state: &State) -> anyhow::Result<Option<Prepared>> {
  let building = features::enabled(features::BUILDER)?;
  let chapter = &saga.chapter[state.at(saga)];
  let working = state.fixing().map_or(chapter, |index| &chapter.steps[index]);
  if !building || !matches!(working.check, Check::Build { .. }) {
    return Ok(None);
  }
  let (path, read) = crate::config::load();
  let path = path.as_path();
  let builder = match &working.agent {
    Some(agent) => {
      let mut pinned = review::pin_config(path, &read, Some(&review::copy_folder()?));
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
    counted: machine::place_of(saga, state.at(saga)).map(|(entry, inner)| (entry, inner, state.rejected() + 1)),
    goal: working.goal.clone(),
  };
  Ok(Some(prepared))
}

pub(crate) fn build_then_check(prepared: Prepared, name: &str, id: &str, launched: Launched, check: &Check, verbose: bool) -> anyhow::Result<Answer> {
  if let Some(cwd) = folder_of(check).filter(|cwd| !std::path::Path::new(cwd).is_dir()) {
    check::discard(launched);
    return Ok(Answer::Reject(format!("working folder {} does not exist", cwd)));
  }
  let hash = keys::hash_key(id);
  let pid = launched.pid();
  let log = Log::begin(name, "builder", prepared.step, &prepared.goal, None, prepared.counted.clone(), false);
  let moved = format!("step {} changed while the builder ran", prepared.step);
  let answer = match run_builder(&prepared.builder, prepared.brief, name, &hash, &log) {
    Ok(Built::Exited) => {
      let guard = store::lock()?;
      let checking = store::read_state(name).ok().and_then(|now| machine::with_phase(now, &hash, Gate::Check, pid.and_then(process::identity)));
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

pub(crate) const BUILDER_TIMED_OUT: &str = "builder timed out";

pub(crate) enum Built {
  Exited,
  TimedOut,
  Moved,
}

fn run_builder(builder: &str, brief: String, name: &str, hash: &str, log: &Log) -> anyhow::Result<Built> {
  let folder = std::env::current_dir().map_err(anyhow::Error::from)?.join(".saga/build").join(name);
  std::fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  let token = keys::fresh_id()?;
  let build_dir = format!("{}/", folder.display());
  let expanded = crate::gates::placeholders::expand(builder, "build_dir", std::path::Path::new(&build_dir));
  let mut command = crate::gates::spawn::command(
    &expanded,
    crate::gates::spawn::Start::Released,
    &[("SAGA_BUILD_DIR", std::ffi::OsStr::new(&build_dir)), ("SAGA_RUN_TOKEN", std::ffi::OsStr::new(&token))],
    None,
  );
  command.stdout(Stdio::piped()).stderr(Stdio::piped());
  let mut child = command.spawn().with_context(|| format!("could not start the builder `{}`", builder))?;
  let readers: Vec<_> = [child.stdout.take().map(|out| log.follow(out, None)), child.stderr.take().map(|err| log.follow(err, None))].into_iter().flatten().collect();
  let identity = process::identity(child.id());
  let guard = store::lock()?;
  let start = |attempt: &mut Attempt| {
    attempt.runner = identity.clone();
    attempt.token = Some(keys::hash_key(&token));
  };
  let named = store::read_state(name).ok().and_then(|state| machine::with_attempt(state, hash, start));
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
  if let Some(mut input) = child.stdin.take() {
    std::thread::spawn(move || input.write_all(&[RELEASE, brief.as_bytes()].concat()));
  }
  let waited = crate::gates::spawn::wait(&mut child, BUILD_TIMEOUT, Duration::from_millis(100));
  let built = if waited.is_ok_and(|waited| waited.exit().is_none()) { Built::TimedOut } else { Built::Exited };
  crate::gates::spawn::drain(readers, OUTPUT_GRACE);
  Ok(built)
}

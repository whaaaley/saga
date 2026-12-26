use crate::features;
use crate::format::include::folder_of;
use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::check::{Launched, OUTPUT_GRACE, Printed, RELEASE};
use crate::gates::findings::last_words;
use crate::gates::outcome::Answer;
use crate::gates::{check, keys, review, router};
use crate::output::message::{self, BuildBrief, Message};
use crate::progression::machine;
use crate::progression::types::{Attempt, Gate, State};
use crate::state::agents::Log;
use crate::state::{runners, store};
use anyhow::Context;
use lib::process;
use std::io::Write;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;

pub(crate) const BUILD_TIMEOUT: Duration = Duration::from_secs(60 * 60);

pub(crate) fn builder_of(path: &Path, read: &std::io::Result<String>) -> anyhow::Result<review::Hook> {
  review::hook_of(path, read, crate::config::WRITE)?.ok_or_else(|| anyhow::anyhow!("no write hook set: add saga.hooks.write to {}", path.display()))
}

pub(crate) fn brief(saga: &Saga, at: usize, working: &Chapter, fixed: &[String]) -> String {
  let entry = saga.entries.iter().find(|entry| entry.first <= at && at < entry.first + entry.count);
  message::text(&Message::BuildBrief(BuildBrief {
    step: at + 1,
    saga: saga.name.clone(),
    prompt: working.prompt.clone(),
    chapter: entry.and_then(|entry| entry.group.clone()),
    check: router::describe(&working.check, false),
    decisions: std::fs::read_to_string(".saga/decisions.md").ok().map(|decisions| decisions.lines().map(String::from).collect()),
    fixes: fixed.to_vec(),
  }))
}

pub(crate) struct Prepared {
  builder: review::Hook,
  brief: String,
  step: usize,
  counted: Option<(String, usize, usize)>,
  title: String,
}

pub(crate) fn prepare(saga: &Saga, state: &State) -> anyhow::Result<Option<Prepared>> {
  let building = features::enabled(features::BUILDER)?;
  let chapter = &saga.chapter[state.at(saga)];
  let working = state.fixing().map_or(chapter, |index| &chapter.steps[index]);
  if !building || !matches!(working.check, Check::Build { .. }) {
    return Ok(None);
  }
  let (path, read) = crate::config::load();
  let builder = builder_of(&path, &read)?;
  let numbered = state.findings().iter().enumerate().filter(|(_, finding)| state.fixing().is_some() && !finding.answered);
  let fixed: Vec<String> = numbered.map(|(index, finding)| format!("{}. {}", index + 1, finding.text)).collect();
  let brief = brief(saga, state.at(saga), working, &fixed);
  let prepared = Prepared {
    builder,
    brief,
    step: state.at(saga) + 1,
    counted: machine::place_of(saga, state.at(saga)).map(|(entry, inner)| (entry, inner, state.rejected() + 1)),
    title: working.title.clone(),
  };
  Ok(Some(prepared))
}

pub(crate) fn build_then_check(prepared: Prepared, name: &str, id: &str, launched: Launched, check: &Check) -> anyhow::Result<Answer> {
  if let Some(cwd) = folder_of(check).filter(|cwd| !std::path::Path::new(cwd).is_dir()) {
    check::discard(launched);
    return Ok(Answer::Reject(format!("working folder {} does not exist", cwd)));
  }
  let hash = keys::hash_key(id);
  let pid = launched.pid();
  let log = Log::begin(name, "builder", prepared.step, &prepared.title, None, prepared.counted.clone(), false).named(prepared.builder.name);
  let moved = format!("step {} changed while the builder ran", prepared.step);
  let answer = match run_builder(&prepared.builder.command, prepared.brief, name, &hash, &log) {
    Ok(Built::Exited { failed }) => {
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
      match (check::run_runner(launched, check, &log), failed) {
        (Answer::Reject(why), Some(said)) => Answer::Reject(format!("the builder failed: {}\n{}", said, why)),
        (answer, _) => answer,
      }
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

#[derive(PartialEq, Debug)]
pub(crate) enum Built {
  Exited { failed: Option<String> },
  TimedOut,
  Moved,
}

fn built(exit: Option<Option<ExitStatus>>, printed: &str, errors: &str) -> Built {
  match exit {
    Some(None) => Built::TimedOut,
    Some(Some(status)) if !status.success() => Built::Exited {
      failed: Some(String::from(last_words(printed, errors))),
    },
    _ => Built::Exited { failed: None },
  }
}

fn run_builder(builder: &str, brief: String, name: &str, hash: &str, log: &Log) -> anyhow::Result<Built> {
  let folder = std::env::current_dir().map_err(anyhow::Error::from)?.join(".saga/build").join(name);
  std::fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  let build_dir = format!("{}/", folder.display());
  let expanded = crate::gates::placeholders::expand(builder, "build_dir", std::path::Path::new(&build_dir));
  let mut command = lib::spawn::command(&expanded, lib::spawn::Start::Released, &[("SAGA_BUILD_DIR", std::ffi::OsStr::new(&build_dir))], None);
  command.stdout(Stdio::piped()).stderr(Stdio::piped());
  let mut child = command.spawn().with_context(|| format!("could not start the builder `{}`", builder))?;
  let (printed, errors) = (Printed::default(), Printed::default());
  let output = child.stdout.take().map(|out| log.follow(out, Some(Arc::clone(&printed))));
  let error_output = child.stderr.take().map(|err| log.follow(err, Some(Arc::clone(&errors))));
  let readers: Vec<_> = output.into_iter().chain(error_output).collect();
  let identity = process::identity(child.id());
  let guard = store::lock()?;
  let start = |attempt: &mut Attempt| attempt.runner = identity.clone();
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
  let waited = lib::spawn::wait(&mut child, BUILD_TIMEOUT, Duration::from_millis(100));
  lib::spawn::drain(readers, OUTPUT_GRACE);
  Ok(built(waited.ok().map(|waited| waited.exit), &check::take(&printed), &check::take(&errors)))
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::os::unix::process::ExitStatusExt;

  #[test]
  fn a_builder_past_its_time_is_timed_out_and_only_one_that_exits_non_zero_failed() {
    let ended = |code: i32| built(Some(Some(ExitStatus::from_raw(code << 8))), "no such model\n", "debug\n");

    assert_eq!(built(Some(None), "still writing\n", ""), Built::TimedOut);
    assert_eq!(ended(0), Built::Exited { failed: None });
    assert_eq!(ended(1), Built::Exited { failed: Some(String::from("no such model")) });
    assert_eq!(built(None, "", ""), Built::Exited { failed: None });
  }
}

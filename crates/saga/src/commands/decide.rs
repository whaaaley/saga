use crate::Pressed;
use crate::commands::{accept, start};
use crate::format::include;
use crate::gates::drop::DropFlags;
use crate::gates::outcome::Answer;
use crate::gates::{drop, keys, process, restore};
use crate::output::message::{self, Message, Said};
use crate::output::texts::NO_SAGA;
use crate::output::warn;
use crate::progression::machine;
use crate::progression::types::STATE_FOLDER;
use crate::state::{runners, store};
use crate::trust::request::{self, RequestFile};
use crate::trust::stale::{self, Stale};
use crate::{Outcome, USAGE};
use anyhow::Context;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const RECOVERING: &str = "SAGA_RECOVERING";
const DECIDING: &str = ".saga/deciding";

fn stale(id: &str) -> String {
  format!("request {} is stale: the window shows the current one", id)
}

fn refused(message: &str) -> bool {
  !message.starts_with("cannot ")
}

fn holds_user_step(name: &str, slot: &str) -> bool {
  let Ok(stored) = store::read_state(name) else { return false };
  let Ok(saga) = include::read_saga(&stored.saga) else { return false };
  stored
    .held
    .iter()
    .find(|held| keys::held_slot(held) == slot)
    .is_some_and(|held| saga.chapter.get(machine::held_index(&saga, held)).is_some_and(|chapter| chapter.by_user))
}

fn decide_lock(id: &str) -> anyhow::Result<fs::File> {
  if !Path::new(STATE_FOLDER).exists() {
    return Err(anyhow::Error::msg(NO_SAGA));
  }
  let path = format!("{}/{}.lock", DECIDING, id);
  fs::create_dir_all(DECIDING).with_context(|| format!("cannot create {}", DECIDING))?;
  let opened = fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path);
  let file = opened.with_context(|| format!("cannot open {}", path))?;
  match file.try_lock() {
    Ok(()) => Ok(file),
    Err(fs::TryLockError::WouldBlock) => Err(anyhow::anyhow!("request {} is already being decided: wait for that press to finish", id)),
    Err(fs::TryLockError::Error(error)) => Err(anyhow::anyhow!("cannot lock {}: {}", path, error)),
  }
}

fn stop_auto_check(name: &str) -> anyhow::Result<()> {
  stop_auto_check_locked(&store::lock()?, name)
}

pub(crate) fn stop_auto_check_locked(guard: &fs::File, name: &str) -> anyhow::Result<()> {
  let Ok(state) = store::read_state(name) else { return Ok(()) };
  let Some(running) = state.running().clone().filter(|running| running.auto) else { return Ok(()) };
  if let Some(runner) = running.runner.as_ref().filter(|runner| process::alive(runner)) {
    process::stop_group(runner.pid);
    runners::forget_runner(guard, name, runner.pid);
  }
  store::write_state(name, &machine::without_attempt(state, &running.hash))?;
  Ok(())
}

pub(crate) fn decide(id: &str, answer: &str) -> Outcome {
  if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
    return Err(anyhow::Error::msg(stale(id)));
  }
  let recovering = std::env::var_os(RECOVERING).is_some();
  let _decide = decide_lock(id)?;
  let Some(request) = request::read_request(id) else { return Err(anyhow::Error::msg(stale(id))) };
  let allowed = match answer {
    "accept" | "reject" => true,
    "send-back" => request.kind == "sign-off" && !holds_user_step(&request.saga, &request.slot),
    _ => false,
  };
  if !allowed {
    return Err(anyhow::Error::msg(USAGE));
  }
  request::mark_answered(id, answer)?;
  stop_auto_check(&request.saga)?;
  if waits_for_run(&request, answer) {
    if !recovering {
      message::print(&Message::Said(Said::DropAfterRun(request.saga.clone())));
    }
    return Ok(0);
  }
  let outcome = act(id, &request, answer);
  let spent = match &outcome {
    Ok(_) => true,
    Err(failure) => failure.stale.is_some(),
  };
  if spent && let Err(problem) = request::remove_request(id) {
    warn::warn(format!("{:#}", problem));
  }
  if !spent && outcome.as_ref().is_err_and(|failure| refused(&failure.message)) {
    request::mark_answered(id, "")?;
  }
  match outcome {
    Err(failure) if failure.stale == Some(Stale::Replaced) => Err(anyhow::Error::msg(stale(id))),
    other => other.map_err(String::from).map_err(anyhow::Error::msg),
  }
}

fn waits_for_run(request: &RequestFile, answer: &str) -> bool {
  let drops = matches!(request.kind.as_str(), "drop" | "drop-chapter") && answer == "accept";
  drops && (store::read_state(&request.saga).is_ok_and(|state| state.running().is_some()) || runners::has_live_runners(&request.saga))
}

fn act(id: &str, request: &RequestFile, answer: &str) -> Pressed {
  let name = request.saga.as_str();
  let hash = keys::hash_key(id);
  match (request.kind.as_str(), answer) {
    ("begin", "accept") => {
      let run = store::read_state(name).map(|state| state.run.to_string()).map_err(|_| stale::stale(Stale::Replaced, String::from("stale")))?;
      start::begin(name, &request.binding, &run)
    }
    ("begin", _) => {
      let _lock = store::lock()?;
      let stored = store::read_state(name).map_err(|_| stale::stale(Stale::Replaced, String::from("stale")))?;
      let saga = include::read_saga(&stored.saga)?;
      keys::refuse_stale_begin(name, &request.binding, &keys::begin_binding(name, &saga, &stored))?;
      message::print(&Message::Said(Said::NotBegun(String::from(name))));
      Ok(0)
    }
    ("sign-off", "accept") => keys::unlock_held(&hash, Answer::Approve),
    ("sign-off", "reject") => keys::unlock_held(&hash, Answer::Reject(String::from("by the user"))),
    ("sign-off", _) => keys::unlock_held(&hash, Answer::SendBack),
    ("accept", answer) => accept::decide_accept(name, &request.binding, answer == "accept"),
    ("restore", answer) => restore::decide_restore(name, &hash, answer == "accept"),
    (_, answer) => {
      let numbers = drop::pending_drop_numbers(name).transpose()?;
      let chapter = numbers.map(|numbers| numbers.iter().map(usize::to_string).collect::<Vec<_>>().join(","));
      let flags = DropFlags {
        name: String::from(name),
        reason: keys::pending_drop_reason(name),
        run: None,
        hash: Some(hash),
        keep: answer != "accept",
        chapter,
      };
      drop::drop_saga(flags)
    }
  }
}

pub(crate) fn finish_decisions() {
  if std::env::var_os(RECOVERING).is_some() {
    return;
  }
  for (id, answer) in request::unfinished() {
    let Ok(program) = std::env::current_exe() else { return };
    let _ = Command::new(program)
      .args(["decide", &id, &answer])
      .env(RECOVERING, "1")
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .status();
  }
}

use crate::Pressed;
use crate::commands::{accept, start};
use crate::format::include;
use crate::gates::drop::DropFlags;
use crate::gates::keys::Proposal;
use crate::gates::outcome::Answer;
use crate::gates::{drop, keys, process, restore, review};
use crate::output::texts::NO_SAGA;
use crate::output::warn;
use crate::progression::machine;
use crate::progression::types::STATE_FOLDER;
use crate::state::{runners, store};
use crate::trust::request;
use crate::trust::request::Decision;
use crate::trust::stale::{self, Stale};
use crate::{Outcome, USAGE};
use anyhow::Context;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const RECOVERING: &str = "SAGA_RECOVERING";
const DECIDING: &str = ".saga/deciding";

static APPLYING: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(crate) fn applying() -> Option<String> {
  APPLYING.get().cloned()
}

fn applied(decision: &Decision) -> bool {
  let in_state = store::read_state(&decision.saga).is_ok_and(|state| state.decided.contains(&decision.id));
  in_state || drop::drop_carries(&decision.id)
}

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

const WINDOW_CODE: &str = "the window code must be one line of at most 128 hex digits";

fn window_code() -> anyhow::Result<String> {
  use std::io::{IsTerminal, Read};
  let stdin = std::io::stdin();
  if stdin.is_terminal() {
    return Ok(String::new());
  }
  let mut line = Vec::new();
  for byte in stdin.lock().bytes() {
    let Ok(byte) = byte else { break };
    if byte == b'\n' {
      break;
    }
    line.push(byte);
    if line.len() > 128 {
      return Err(anyhow::Error::msg(WINDOW_CODE));
    }
  }
  if !line.iter().all(u8::is_ascii_hexdigit) {
    return Err(anyhow::Error::msg(WINDOW_CODE));
  }
  Ok(String::from_utf8_lossy(&line).into_owned())
}

pub(crate) fn press_in_progress() -> bool {
  let Ok(entries) = fs::read_dir(DECIDING) else { return false };
  entries.flatten().any(|entry| fs::File::open(entry.path()).is_ok_and(|file| matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock))))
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

pub(crate) fn decide(id: &str, answer: &str, key: &str) -> Outcome {
  if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
    return Err(anyhow::Error::msg(stale(id)));
  }
  let recovering = std::env::var_os(RECOVERING).is_some();
  let window = if recovering { String::new() } else { window_code()? };
  let _decide = decide_lock(id)?;
  let decision = match request::read_decision(id).filter(|decision| !decision.done) {
    Some(decision) => decision,
    None => {
      if recovering {
        return Ok(0);
      }
      let Some(request) = request::read_request(id) else { return Err(anyhow::Error::msg(stale(id))) };
      if request::request_id(key) != id {
        return Err(anyhow::anyhow!("that key is not request {}'s", id));
      }
      let allowed = match answer {
        "accept" | "reject" => true,
        "send-back" => request.kind == "sign-off" && !holds_user_step(&request.saga, &request.slot),
        _ => false,
      };
      if !allowed {
        return Err(anyhow::Error::msg(USAGE));
      }
      let decision = Decision {
        id: String::from(id),
        answer: String::from(answer),
        hash: keys::hash_key(key.trim()),
        saga: request.saga,
        slot: request.slot,
        kind: request.kind,
        window,
        done: false,
        stale: String::new(),
      };
      request::write_decision(&decision)?;
      decision
    }
  };
  stop_auto_check(&decision.saga)?;
  if waits_for_run(&decision) {
    if !recovering {
      println!("the drop of {} takes effect once the running check or review finishes", decision.saga);
    }
    return Ok(0);
  }
  let _ = APPLYING.set(decision.id.clone());
  let outcome = if applied(&decision) { Ok(0) } else { act(&decision) };
  let spent = match &outcome {
    Ok(_) => true,
    Err(failure) => failure.stale.is_some(),
  };
  let ended = spent || outcome.as_ref().is_err_and(|failure| refused(&failure.message));
  if ended {
    let stale = match &outcome {
      Err(failure) if failure.stale.is_some() => failure.message.clone(),
      _ => String::new(),
    };
    request::write_decision(&Decision { done: true, stale, ..decision.clone() })?;
  }
  if spent && let Err(problem) = request::remove_request(id) {
    warn::warn(format!("{:#}", problem));
  }
  match outcome {
    Err(failure) if failure.stale == Some(Stale::Replaced) => Err(anyhow::Error::msg(stale(&decision.id))),
    other => other.map_err(String::from).map_err(anyhow::Error::msg),
  }
}

fn waits_for_run(decision: &Decision) -> bool {
  let drops = matches!(decision.kind.as_str(), "drop" | "drop-chapter") && decision.answer == "accept";
  let running = store::read_state(&decision.saga).is_ok_and(|state| state.running().is_some()) || runners::has_live_runners(&decision.saga);
  drops && !applied(decision) && running
}

fn act(decision: &Decision) -> Pressed {
  let name = decision.saga.as_str();
  let hash = decision.hash.as_str();
  match (decision.kind.as_str(), decision.answer.as_str()) {
    ("begin", "accept") => {
      let run = store::read_state(name).map(|state| state.run.to_string()).map_err(|_| stale::stale(Stale::Replaced, String::from("stale")))?;
      start::begin(name, hash, &run)
    }
    ("begin", _) => {
      let _lock = store::lock()?;
      let stored = store::read_state(name).map_err(|_| stale::stale(Stale::Replaced, String::from("stale")))?;
      let saga = include::read_saga(&stored.saga)?;
      keys::take_begin_key(name, hash, &keys::begin_binding(name, &saga, &stored, &review::config_fingerprint()))?;
      keys::retire_begin_key(name);
      println!("not begun {}", name);
      Ok(0)
    }
    ("sign-off", "accept") => keys::unlock_held(hash, Answer::Approve),
    ("sign-off", "reject") => keys::unlock_held(hash, Answer::Reject(String::from("by the user"))),
    ("sign-off", _) => keys::unlock_held(hash, Answer::SendBack),
    ("accept", "accept") => accept::accept_change(name, hash),
    ("accept", _) => {
      let _lock = store::lock()?;
      let binding = match accept::proposal(name)?.0 {
        Proposal::Clean => return Err(stale::stale(Stale::Replaced, String::from("stale"))),
        Proposal::Changed { binding } | Proposal::Broken { binding } => binding,
      };
      keys::take_accept_key(name, hash, &binding)?;
      keys::retire_accept_key(name);
      println!("kept the refusal");
      Ok(0)
    }
    ("restore", answer) => restore::decide_restore(name, hash, answer == "accept"),
    (_, answer) => {
      let numbers = drop::pending_drop_numbers(name).transpose()?;
      let chapter = numbers.map(|numbers| numbers.iter().map(usize::to_string).collect::<Vec<_>>().join(","));
      let flags = DropFlags {
        name: String::from(name),
        reason: keys::pending_drop_reason(name),
        run: None,
        hash: Some(String::from(hash)),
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
  for decision in request::unfinished_decisions() {
    let Ok(program) = std::env::current_exe() else { return };
    let _ = Command::new(program)
      .args(["decide", &decision.id, &decision.answer, "--key", "-"])
      .env(RECOVERING, "1")
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .status();
  }
}

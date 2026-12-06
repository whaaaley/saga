pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use std::fs;
pub(crate) use std::os::unix::ffi::OsStrExt;
pub(crate) use std::path::{Path, PathBuf};
pub(crate) use std::process::{Command, Stdio, exit};
pub(crate) use std::time::{SystemTime, UNIX_EPOCH};

mod commands {
  pub(crate) mod accept;
  pub(crate) mod advance;
  pub(crate) mod current;
  pub(crate) mod decide;
  pub(crate) mod decline;
  pub(crate) mod init;
  pub(crate) mod list;
  pub(crate) mod registry;
  pub(crate) mod resolve;
  pub(crate) mod shape;
  pub(crate) mod start;
  pub(crate) mod status;
  pub(crate) mod wait;
  pub(crate) mod window;
}
mod format {
  pub(crate) mod include;
  pub(crate) mod lint;
  pub(crate) mod projects;
  pub(crate) mod saga;
  pub(crate) mod version;
}
mod trust {
  pub(crate) mod pin;
  pub(crate) mod request;
  pub(crate) mod sign;
}
mod gates {
  pub(crate) mod check;
  pub(crate) mod drop;
  pub(crate) mod keys;
  pub(crate) mod outcome;
  pub(crate) mod park;
  pub(crate) mod process;
  pub(crate) mod restore;
  pub(crate) mod review;
}
mod output {
  pub(crate) mod print;
  pub(crate) mod texts;
  pub(crate) mod warn;
}
mod progression {
  pub(crate) mod dropping;
  pub(crate) mod holding;
  pub(crate) mod passing;
  pub(crate) mod progress;
}
mod state {
  pub(crate) mod history;
  pub(crate) mod runners;
  pub(crate) mod store;
  pub(crate) mod types;
}

pub(crate) use commands::accept::*;
pub(crate) use commands::advance::*;
pub(crate) use commands::current::*;
pub(crate) use commands::decide::*;
pub(crate) use commands::decline::*;
pub(crate) use commands::init::*;
pub(crate) use commands::list::*;
pub(crate) use commands::registry::*;
pub(crate) use commands::resolve::*;
pub(crate) use commands::shape::*;
pub(crate) use commands::start::*;
pub(crate) use commands::status::*;
pub(crate) use commands::wait::*;
pub(crate) use commands::window::*;
pub(crate) use format::include::*;
pub(crate) use format::lint::*;
pub(crate) use format::projects::*;
pub(crate) use format::saga::*;
pub(crate) use format::version::*;
pub(crate) use gates::check::*;
pub(crate) use gates::drop::*;
pub(crate) use gates::keys::*;
pub(crate) use gates::outcome::*;
pub(crate) use gates::park::*;
pub(crate) use gates::process::*;
pub(crate) use gates::restore::*;
pub(crate) use gates::review::*;
pub(crate) use output::print::*;
pub(crate) use output::texts::*;
pub(crate) use output::warn::*;
pub(crate) use progression::dropping::*;
pub(crate) use progression::holding::*;
pub(crate) use progression::passing::*;
pub(crate) use progression::progress::*;
pub(crate) use state::history::*;
pub(crate) use state::runners::*;
pub(crate) use state::store::*;
pub(crate) use state::types::*;
pub(crate) use trust::pin::*;
pub(crate) use trust::request::*;
pub(crate) use trust::sign::*;

const USAGE: &str = "usage: saga init | lint <saga> | start [--force] <saga> | current [--saga <name>] | advance [--saga <name>] [--step <n>] | review [--saga <name>] [--step <n>] | unlock <id> approve | unlock <id> reject <findings> | unlock <id> escalate <reason> | decide <id> accept|reject|send-back --key <k> | status [--saga <name>] [--marks] | resolve [--saga <name>] [--step <n>] <k> | decline [--saga <name>] [--step <n>] <k> <reason> | list | drop [--saga <name>] [--chapter <n>] --reason <text> [--run <id>] [<name>] | park [--saga <name>] --reason <text> | restore [--run <id>] <name> | add [--saga <name>] (--before | --after) <n> '<table>' | move [--saga <name>] <n> (--before | --after) <m> | label [--saga <name>] <n> '<text>' | accept [--saga <name>] | wait | window [<project>...]";

// Every command either finishes with an exit code, or fails with a message and exit 2.
type Outcome = Result<i32, String>;

fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  let words: Vec<&str> = args.iter().map(|arg| arg.as_str()).collect();

  let is_window = matches!(words.as_slice(), ["window", ..]);
  // The window and hooks read list and status, so their refusals stay one line.
  let is_read = matches!(words.as_slice(), ["window", ..] | ["list", ..] | ["status", ..]);
  let outcome = match words.as_slice() {
    ["window", ..] => window(args[1..].to_vec()),
    // Copying the library needs no started saga, so it skips the layout check every other command runs first.
    ["init"] if std::env::var_os("SAGA_CHECK").is_some() => Err(String::from(IN_CHECK)),
    ["init"] => init(),
    ["init", ..] => Err(String::from(USAGE)),
    // Linting reads only the saga file, so it skips the layout check too.
    ["lint", saga] => lint(saga),
    ["lint", ..] => Err(String::from(USAGE)),
    _ => refuse_old_layout().and_then(|()| run(words)),
  };

  let code = match outcome {
    Ok(code) => code,
    Err(message) => {
      eprintln!("saga: {}", message);
      if !is_read {
        for line in hint_lines("run saga status to see every started saga and its steps", &[String::from("edit the state under .saga/state to get past a refusal")]) {
          eprintln!("{}", line);
        }
      }
      2
    }
  };
  // Enrolling comes after the command's own output, so its one warning line never interrupts it.
  let found_saga = !is_window && started().is_ok_and(|names| !names.is_empty());
  if found_saga && let Err(problem) = enroll() {
    warn(problem);
  }
  for problem in WARNINGS.lock().map(|warnings| warnings.clone()).unwrap_or_default() {
    eprintln!("warning: {}", problem.replace('\n', " "));
  }
  exit(code);
}

fn run(words: Vec<&str>) -> Outcome {
  // `--saga <name>` always follows the command word, so it comes off before the rest is matched.
  let (chosen, words) = match words.as_slice() {
    [_, "--saga", name, ..] => (Some(name.to_string()), [&words[..1], &words[3..]].concat()),
    _ => (None, words),
  };
  let bare = chosen.is_none();
  // A check reads saga but never changes it, so its result stays the check's own.
  let is_write = !matches!(words.as_slice(), ["current"] | ["status", ..] | ["list"]);
  if is_write && std::env::var_os("SAGA_CHECK").is_some() {
    return Err(String::from(IN_CHECK));
  }
  // A press cut off midway finishes before any command reads the saga it acted on.
  if !matches!(words.as_slice(), ["decide", ..]) && std::env::var_os("SAGA_CHECK").is_none() {
    finish_decisions();
  }
  // A read runs the same upkeep as a write, so a cut-off drop finishes and every request is repaired before it shows.
  if !is_write && std::env::var_os("SAGA_CHECK").is_none() && Path::new(STATE_FOLDER).exists() {
    let _ = lock();
  }
  match words.as_slice() {
    ["start", "--force", saga] if bare => start(saga, true),
    ["start", saga] if bare => start(saga, false),
    ["decide", id, answer, "--key", key] if bare => decide(id, answer, key),
    ["current"] => current(chosen),
    ["advance"] => advance(chosen, None),
    ["advance", "--step", number] => advance(chosen, Some(number)),
    ["review"] => review(chosen, None),
    ["review", "--step", number] => review(chosen, Some(number)),
    ["unlock", id, "approve"] if bare => unlock(id, Answer::Approve),
    ["unlock", id, "reject", text] if bare => unlock(id, Answer::Reject(text.to_string())),
    ["unlock", id, "escalate", text] if bare => unlock(id, Answer::Escalate(text.to_string())),
    ["unlock", id, "send-back"] if bare => unlock(id, Answer::SendBack),
    ["status"] => status(chosen, false),
    ["status", "--marks"] => status(chosen, true),
    ["status", "--events-after", cursor] => events(chosen, cursor),
    ["status", "--inputs"] => inputs(chosen),
    ["list"] if bare => list(),
    ["wait"] if bare => wait(),
    ["park", "--reason", reason] => request_park(chosen, reason),
    ["restore", name] => request_restore(name, None),
    ["restore", "--run", run, name] => request_restore(name, Some(run)),
    ["drop", flags @ ..] => drop_flags(chosen, flags).map_or_else(|| Err(String::from(USAGE)), drop_saga),
    ["add", side, number, table] => add(chosen, side, number, table),
    ["move", number, side, target] => move_entry(chosen, number, side, target),
    ["label", number, text] => label(chosen, number, text),
    ["resolve", number] => resolve_finding(chosen, None, number),
    ["resolve", "--step", chapter, number] => resolve_finding(chosen, Some(chapter), number),
    ["decline", number, reason] => decline_finding(chosen, None, number, reason),
    ["decline", "--step", chapter, number, reason] => decline_finding(chosen, Some(chapter), number, reason),
    ["accept"] => accept(chosen),
    _ => Err(String::from(USAGE)),
  }
}

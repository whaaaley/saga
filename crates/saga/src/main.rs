use crate::commands::{accept, advance, auto_advance, current, decide, decline, init, issues, list, registry, resolve, shape, show, start, stats, status, update, verify, wait, window};
use crate::format::lint;
use crate::gates::outcome::Answer;
use crate::gates::{drop, keys, restore};
use crate::output::texts::IN_CHECK;
use crate::output::warn::WARNINGS;
use crate::output::{print, warn};
use crate::state::store;
use crate::state::types::STATE_FOLDER;
use crate::trust::stale::Failure;
use std::path::Path;
use std::process::exit;

// Every print goes through `output::print::write`, so a reader that closed its end drops the rest of the output
// rather than panicking the command partway through its work.
macro_rules! println {
  () => {
    $crate::output::print::write(format_args!("\n"))
  };
  ($($arg:tt)*) => {
    $crate::output::print::write(format_args!("{}\n", format_args!($($arg)*)))
  };
}

macro_rules! print {
  ($($arg:tt)*) => {
    $crate::output::print::write(format_args!($($arg)*))
  };
}

mod commands {
  pub(crate) mod accept;
  pub(crate) mod advance;
  pub(crate) mod auto_advance;
  pub(crate) mod current;
  pub(crate) mod decide;
  pub(crate) mod decline;
  pub(crate) mod init;
  pub(crate) mod issues;
  pub(crate) mod list;
  pub(crate) mod registry;
  pub(crate) mod resolve;
  pub(crate) mod shape;
  pub(crate) mod show;
  pub(crate) mod start;
  pub(crate) mod stats;
  pub(crate) mod status;
  pub(crate) mod update;
  pub(crate) mod verify;
  pub(crate) mod wait;
  pub(crate) mod window;
}
mod features;
mod format {
  pub(crate) mod include;
  pub(crate) mod lint;
  pub(crate) use saga_format::projects;
  pub(crate) mod saga;
  pub(crate) use saga_format::version;
}
mod trust {
  pub(crate) mod pin;
  pub(crate) mod request;
  pub(crate) mod sign;
  pub(crate) mod stale;
}
mod gates {
  pub(crate) mod build;
  pub(crate) mod check;
  pub(crate) mod drop;
  pub(crate) mod keys;
  pub(crate) mod outcome;
  pub(crate) mod placeholders;
  pub(crate) mod process;
  pub(crate) mod restore;
  pub(crate) mod review;
  pub(crate) mod router;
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
  pub(crate) mod agents;
  pub(crate) mod history;
  pub(crate) mod runners;
  pub(crate) mod store;
  pub(crate) mod types;
}

const USAGE: &str = "usage: saga init | lint <saga> | show [--marks | --inputs] <saga> | start [--force] <saga> | current [--saga <name>] | advance [--saga <name>] [--auto | --verbose] | unlock <id> approve | unlock <id> reject <findings> | unlock <id> escalate <reason> | decide <id> accept|reject|send-back --key <k> | status [--saga <name>] [--marks] | status --saga <name> --screens <n> | resolve [--saga <name>] <k> | decline [--saga <name>] <k> <reason> | list | stats --saga <name> [--run <id>] | drop [--saga <name>] [--chapter <n>] --reason <text> [--run <id>] [<name>] | restore [--run <id>] <name> | add [--saga <name>] (--before | --after) <n> '<table>' | move [--saga <name>] <n> (--before | --after) <m> | label [--saga <name>] <n> '<text>' | accept [--saga <name>] | wait [--session <id>] | update | verify-run | issues | window [<project>...]";

// Every command either finishes with an exit code, or fails with a message and exit 2.
type Outcome = anyhow::Result<i32>;

// A press's outcome, whose failure keeps whether the request it answered had moved on.
type Pressed = Result<i32, Failure>;

fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  let words: Vec<&str> = args.iter().map(|arg| arg.as_str()).collect();

  let is_window = matches!(words.as_slice(), ["window", ..]);
  // Lint promises to write nothing, so it leaves the registry as it found it.
  let is_lint = matches!(words.as_slice(), ["lint", ..] | ["show", ..]);
  // The window and hooks read list and status, so their refusals stay one line.
  let is_read = matches!(words.as_slice(), ["window", ..] | ["list", ..] | ["status", ..]);
  let outcome = match words.as_slice() {
    ["window", ..] => window::window(args[1..].to_vec()),
    // Copying the library needs no started saga, so it skips the layout check every other command runs first.
    ["init"] if std::env::var_os("SAGA_CHECK").is_some() => Err(anyhow::Error::msg(IN_CHECK)),
    ["init"] => init::init(),
    ["init", ..] => Err(anyhow::Error::msg(USAGE)),
    // Linting reads only the saga file, so it skips the layout check too.
    ["lint", saga] => lint::lint(saga),
    ["lint", ..] => Err(anyhow::Error::msg(USAGE)),
    // Showing reads only the saga file and writes nothing, as lint does.
    ["show", "--marks", saga] => show::marks(saga),
    ["show", "--inputs", saga] => show::inputs(saga),
    ["show", saga] if !saga.starts_with('-') => show::show(saga),
    ["show", ..] => Err(anyhow::Error::msg(USAGE)),
    _ => run(words),
  };

  let code = match outcome {
    Ok(code) => code,
    Err(error) => {
      eprintln!("saga: {:#}", error);
      if !is_read {
        for line in print::hint_lines("run saga status to see every started saga and its steps") {
          eprintln!("{}", line);
        }
      }
      2
    }
  };
  // Enrolling comes after the command's own output, so its one warning line never interrupts it.
  let found_saga = !is_window && !is_lint && store::started().is_ok_and(|names| !names.is_empty());
  if found_saga && let Err(problem) = registry::enroll() {
    warn::warn(format!("{:#}", problem));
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
    return Err(anyhow::Error::msg(IN_CHECK));
  }
  let deciding = matches!(words.as_slice(), ["decide", ..]);
  // A press cut off midway, or a drop that waited on a run, finishes before any command reads the saga it acted on.
  if !deciding && std::env::var_os("SAGA_CHECK").is_none() {
    decide::finish_decisions();
  }
  // A read runs the same upkeep as a write, so a cut-off drop finishes and every request is repaired before it shows.
  if !is_write && std::env::var_os("SAGA_CHECK").is_none() && Path::new(STATE_FOLDER).exists() {
    let _ = store::lock();
  }
  let outcome = route(&words, chosen, bare);
  // A drop pressed while this command's check or review ran waits for it, so the command carries it out once done.
  if !deciding && std::env::var_os("SAGA_CHECK").is_none() {
    decide::finish_decisions();
  }
  outcome
}

fn route(words: &[&str], chosen: Option<String>, bare: bool) -> Outcome {
  match words {
    ["start", "--force", saga] if bare => start::start(saga, true),
    ["start", saga] if bare => start::start(saga, false),
    ["decide", id, answer, "--key", key] if bare => decide::decide(id, answer, key),
    ["current"] => current::current(chosen),
    ["advance"] => advance::advance(chosen, false),
    ["advance", "--verbose"] => advance::advance(chosen, true),
    ["advance", "--auto"] => auto_advance::auto_advance(chosen),
    ["unlock", id, "approve"] if bare => keys::unlock(id, Answer::Approve),
    ["unlock", id, "reject", text] if bare => keys::unlock(id, Answer::Reject(text.to_string())),
    ["unlock", id, "escalate", text] if bare => keys::unlock(id, Answer::Escalate(text.to_string())),
    ["unlock", id, "send-back"] if bare => keys::unlock(id, Answer::SendBack),
    ["status"] => status::status(chosen, status::View::Steps),
    ["status", "--marks"] => status::status(chosen, status::View::Marks),
    ["status", "--tokens"] if !bare => status::status(chosen, status::View::Tokens),
    ["status", "--events-after", cursor] => status::events(chosen, cursor),
    ["status", "--inputs"] => status::inputs(chosen),
    ["status", "--features"] if bare => features::list(),
    ["status", "--auto-accept"] if bare => features::auto_accept(),
    ["status", "--agent-output"] => status::agent_output(chosen, None),
    ["status", "--agent-output", "--step", step] => status::agent_output(chosen, Some(step)),
    ["status", "--screens", step] => status::screens(chosen, step),
    ["stats"] => stats::stats(chosen, None),
    ["stats", "--run", run] => stats::stats(chosen, Some(run)),
    ["list"] if bare => list::list(),
    ["wait"] if bare => wait::wait(None),
    ["wait", "--session", session] if bare => wait::wait(Some(session)),
    ["update"] if bare => update::update(),
    ["verify-run"] if bare => verify::verify_run(),
    ["issues"] if bare => issues::issues(),
    ["restore", name] => restore::request_restore(name, None),
    ["restore", "--run", run, name] => restore::request_restore(name, Some(run)),
    ["drop", flags @ ..] => drop::drop_flags(chosen, flags).map_or_else(|| Err(anyhow::Error::msg(USAGE)), |flags| drop::drop_saga(flags).map_err(String::from).map_err(anyhow::Error::msg)),
    ["add", side, number, table] => shape::add(chosen, side, number, table),
    ["move", number, side, target] => shape::move_entry(chosen, number, side, target),
    ["label", number, text] => shape::label(chosen, number, text),
    ["resolve", number] => resolve::resolve_finding(chosen, number),
    ["decline", number, reason] => decline::decline_finding(chosen, number, reason),
    ["accept"] => accept::accept(chosen),
    _ => Err(anyhow::Error::msg(USAGE)),
  }
}

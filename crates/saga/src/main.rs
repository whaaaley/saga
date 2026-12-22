use crate::commands::{accept, current, decide, decline, go, init, issues, list, registry, resolve, start, status, window};
use crate::format::lint;
use crate::gates::outcome::Answer;
use crate::gates::{end, keys, restore};
use crate::output::texts::IN_CHECK;
use crate::output::warn::WARNINGS;
use crate::output::{print, warn};
use crate::progression::types::STATE_FOLDER;
use crate::requests::stale::Failure;
use crate::state::store;
use std::path::Path;
use std::process::exit;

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
  pub(crate) mod current;
  pub(crate) mod decide;
  pub(crate) mod decline;
  pub(crate) mod go;
  pub(crate) mod init;
  pub(crate) mod issues;
  pub(crate) mod list;
  pub(crate) mod registry;
  pub(crate) mod resolve;
  pub(crate) mod start;
  pub(crate) mod status;
  pub(crate) mod window;
}
mod config;
mod features;
mod format {
  pub(crate) mod ids;
  pub(crate) mod include;
  pub(crate) mod lint;
  pub(crate) use saga_format::projects;
  pub(crate) mod saga;
  pub(crate) use saga_format::version;
}
mod requests {
  pub(crate) mod pin;
  pub(crate) mod request;
  pub(crate) mod stale;
}
mod gates {
  pub(crate) mod attempt;
  pub(crate) mod build;
  pub(crate) mod check;
  pub(crate) mod drive;
  pub(crate) mod end;
  pub(crate) mod keys;
  pub(crate) mod outcome;
  pub(crate) mod placeholders;
  pub(crate) mod process;
  pub(crate) mod restore;
  pub(crate) mod review;
  pub(crate) mod router;
  pub(crate) mod spawn;
}
mod output {
  pub(crate) mod message;
  pub(crate) mod print;
  pub(crate) mod texts;
  pub(crate) mod warn;
}
#[cfg(test)]
mod machine_cases;
mod progression {
  mod editing;
  mod holding;
  pub(crate) mod machine;
  mod next;
  mod passing;
  mod progress;
  pub(crate) mod run;
  pub(crate) mod session;
  pub(crate) mod types;
}
mod state {
  pub(crate) mod agents;
  pub(crate) mod history;
  pub(crate) mod owners;
  pub(crate) mod runners;
  pub(crate) mod signed;
  pub(crate) mod store;
}

const USAGE: &str = "usage: saga --version | init | lint <saga> | start [--force] [--session <id>] <saga> | current [--saga <name>] | current --session <id> | go [--saga <name>] | go [--saga <name>] --session <id> | retry [--saga <name>] | unlock <id> approve | unlock <id> reject <findings> | unlock <id> escalate <reason> | decide <id> accept|reject|send-back | status [--saga <name>] [--marks] | status --saga <name> --screens <n> | status --preview [--marks | --inputs] <saga> | resolve [--saga <name>] <k> | decline [--saga <name>] <k> <reason> | list | end [--run <id>] --reason <text> <name> | restore [--run <id>] <name> | accept [--saga <name>] | issues | window [<project>...]";

type Outcome = anyhow::Result<i32>;

type Pressed = Result<i32, Failure>;

fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  let words: Vec<&str> = args.iter().map(|arg| arg.as_str()).collect();
  if matches!(words.as_slice(), ["--version"] | ["-v"]) {
    println!("saga {}", saga_format::version::build_version(option_env!("SAGA_VERSION")));
    return;
  }

  let is_window = matches!(words.as_slice(), ["window", ..]);
  let is_lint = matches!(words.as_slice(), ["lint", ..] | ["status", "--preview", ..]);
  let is_read = matches!(words.as_slice(), ["window", ..] | ["list", ..] | ["status", ..]);
  let outcome = match words.as_slice() {
    ["window", ..] => window::window(args[1..].to_vec()),
    ["review-timer", output, deadline, group, start] => gates::review::timer(output, deadline, group, start),
    ["init"] if std::env::var_os("SAGA_CHECK").is_some() => Err(anyhow::Error::msg(IN_CHECK)),
    ["init"] => init::init(),
    ["init", ..] => Err(anyhow::Error::msg(USAGE)),
    ["lint", saga] => lint::lint(saga),
    ["lint", ..] => Err(anyhow::Error::msg(USAGE)),
    ["status", "--preview", view @ ("--marks" | "--inputs"), saga] if !saga.starts_with('-') => status::preview(Some(view), saga),
    ["status", "--preview", saga] if !saga.starts_with('-') => status::preview(None, saga),
    ["status", "--preview", ..] => Err(anyhow::Error::msg(USAGE)),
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
  let (chosen, words) = match words.as_slice() {
    [_, "--saga", name, ..] => (Some(name.to_string()), [&words[..1], &words[3..]].concat()),
    _ => (None, words),
  };
  let bare = chosen.is_none();
  let is_write = !matches!(words.as_slice(), ["current"] | ["status", ..] | ["list"]);
  if is_write && std::env::var_os("SAGA_CHECK").is_some() {
    return Err(anyhow::Error::msg(IN_CHECK));
  }
  let deciding = matches!(words.as_slice(), ["decide", ..]);
  if !deciding && std::env::var_os("SAGA_CHECK").is_none() {
    decide::finish_decisions();
  }
  if !is_write && std::env::var_os("SAGA_CHECK").is_none() && Path::new(STATE_FOLDER).exists() {
    let _ = store::lock_reading();
  }
  let outcome = route(&words, chosen, bare);
  if !deciding && std::env::var_os("SAGA_CHECK").is_none() {
    decide::finish_decisions();
  }
  outcome
}

fn route(words: &[&str], chosen: Option<String>, bare: bool) -> Outcome {
  match words {
    ["start", "--force", saga] if bare => start::start(saga, true, None),
    ["start", saga] if bare => start::start(saga, false, None),
    ["start", "--force", "--session", session, saga] if bare => start::start(saga, true, Some(state::owners::checked(session)?)),
    ["start", "--session", session, saga] if bare => start::start(saga, false, Some(state::owners::checked(session)?)),
    ["current", "--session", session] if bare => current::current_for(state::owners::checked(session)?),
    ["decide", id, answer] if bare => decide::decide(id, answer),
    ["current"] => current::current(chosen),
    ["go"] => go::go(chosen),
    ["go", "--session", session] => match chosen {
      Some(name) => go::take(&name, state::owners::checked(session)?),
      None => go::go_session(session),
    },
    ["retry"] => go::retry(chosen),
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
    ["list"] if bare => list::list(),
    ["issues"] if bare => issues::issues(),
    ["restore", name] => restore::request_restore(name, None),
    ["restore", "--run", run, name] => restore::request_restore(name, Some(run)),
    ["end", flags @ ..] => end::end_flags(chosen, flags).map_or_else(|| Err(anyhow::Error::msg(USAGE)), |flags| end::end_saga(flags).map_err(String::from).map_err(anyhow::Error::msg)),
    ["resolve", number] => resolve::resolve_finding(chosen, number),
    ["decline", number, reason] => decline::decline_finding(chosen, number, reason),
    ["accept"] => accept::accept(chosen),
    _ => Err(anyhow::Error::msg(USAGE)),
  }
}

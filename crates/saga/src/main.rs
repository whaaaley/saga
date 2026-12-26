use crate::commands::{accept, costs, go, init, issues, registry, scores, start, status, stop, watch, window, worked};
use crate::format::lint;
use crate::gates::{end, restore};
use crate::output::texts::{IN_CHECK, REFUSED_HINT};
use crate::output::warn::WARNINGS;
use crate::output::{print, warn};
use crate::requests::question;
use crate::state::store;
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
  pub(crate) mod costs;
  pub(crate) mod edit;
  pub(crate) mod go;
  pub(crate) mod init;
  pub(crate) mod issues;
  pub(crate) mod registry;
  pub(crate) mod scores;
  pub(crate) mod start;
  pub(crate) mod status;
  pub(crate) mod stop;
  pub(crate) mod watch;
  pub(crate) mod window;
  pub(crate) mod worked;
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
  pub(crate) mod question;
  pub(crate) mod request;
}
mod gates {
  pub(crate) mod attempt;
  pub(crate) mod build;
  pub(crate) mod changes;
  pub(crate) mod check;
  pub(crate) mod drive;
  pub(crate) mod end;
  pub(crate) mod findings;
  pub(crate) mod keys;
  pub(crate) mod outcome;
  pub(crate) mod placeholders;
  pub(crate) mod restore;
  pub(crate) mod review;
  pub(crate) mod router;
}
#[cfg(test)]
mod machine_cases;
mod output {
  pub(crate) mod message;
  pub(crate) mod print;
  pub(crate) mod texts;
  pub(crate) mod warn;
}
mod progression {
  mod answers;
  mod editing;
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

const FORMS: [&str; 24] = [
  "--version",
  "init",
  "lint <saga>",
  "start [--force] [--session <id>] <saga>",
  "go [--saga <name>] [--session <id>]",
  "go --saga <name> --carry-on",
  "stop [--saga <name>] [--hold]",
  "resume [--saga <name>]",
  "accept [--id <id>]",
  "reject [--id <id>] <reason>",
  "status [--saga <name>] [--session <id>]",
  "status --list",
  "status --worked",
  "status [--saga <name>] --steps",
  "status [--saga <name>] --marks",
  "status --saga <name> --screens <n>",
  "status --saga <name> --tokens",
  "status [--saga <name>] --costs",
  "status --scores",
  "status --preview [--marks | --inputs] <saga>",
  "end [--run <id>] --reason <text> <name>",
  "restore [--run <id>] <name>",
  "issues",
  "window [<project>...]",
];

fn usage() -> String {
  format!("usage: saga {}", FORMS.join(" | "))
}

type Outcome = anyhow::Result<i32>;

fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  let words: Vec<&str> = args.iter().map(|arg| arg.as_str()).collect();
  if matches!(words.as_slice(), ["--version"] | ["-v"]) {
    println!("saga {}", saga_format::version::build_version(option_env!("SAGA_VERSION")));
    return;
  }

  if matches!(words.as_slice(), ["help"] | ["--help"] | [_, "--help"]) {
    println!("usage:\n  saga {}", FORMS.join("\n  saga "));
    return;
  }

  let is_window = matches!(words.as_slice(), ["window" | "watch", ..]);
  let is_lint = matches!(words.as_slice(), ["lint", ..] | ["status", "--preview", ..]);
  let is_read = is_window || (matches!(words.as_slice(), ["status", ..]) && words.iter().any(|word| word.starts_with("--") && !matches!(*word, "--saga" | "--session")));
  let outcome = match words.as_slice() {
    ["window", ..] => window::window(args[1..].to_vec()),
    ["watch", ..] => watch::watch(&args[1..]),
    ["review-timer", output, deadline, group, start] => gates::review::timer(output, deadline, group, start),
    ["init"] if std::env::var_os("SAGA_CHECK").is_some() => Err(anyhow::Error::msg(IN_CHECK)),
    ["init"] => init::init(),
    ["init", ..] => Err(anyhow::Error::msg(usage())),
    ["lint", saga] => lint::lint(saga),
    ["lint", ..] => Err(anyhow::Error::msg(usage())),
    ["status", "--preview", view @ ("--marks" | "--inputs"), saga] if !saga.starts_with('-') => status::preview(Some(view), saga),
    ["status", "--preview", saga] if !saga.starts_with('-') => status::preview(None, saga),
    ["status", "--preview", ..] => Err(anyhow::Error::msg(usage())),
    _ => run(words),
  };

  let code = match outcome {
    Ok(code) => code,
    Err(error) => {
      eprintln!("saga: {:#}", error);
      if !is_read {
        for line in print::hint_lines(REFUSED_HINT) {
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
  let takes_saga = matches!(words.as_slice(), ["status" | "go" | "stop" | "resume", ..]);
  let flag = words.iter().position(|word| *word == "--saga").filter(|at| takes_saga && at + 1 < words.len());
  let (chosen, words) = match flag {
    Some(at) => (Some(String::from(words[at + 1])), [&words[..at], &words[at + 2..]].concat()),
    None => (None, words),
  };
  let is_write = !matches!(words.as_slice(), ["status", ..]);
  if is_write && std::env::var_os("SAGA_CHECK").is_some() {
    return Err(anyhow::Error::msg(IN_CHECK));
  }
  let outcome = route(&words, chosen);
  if is_write {
    question::file_all_locked();
  }
  outcome
}

fn route(words: &[&str], chosen: Option<String>) -> Outcome {
  let bare = chosen.is_none();
  match words {
    ["start", "--force", saga] if bare => start::start(saga, true, None),
    ["start", saga] if bare => start::start(saga, false, None),
    ["start", "--force", "--session", session, saga] if bare => start::start(saga, true, Some(state::owners::checked(session)?)),
    ["start", "--session", session, saga] if bare => start::start(saga, false, Some(state::owners::checked(session)?)),
    ["go"] => go::go(chosen),
    ["go", "--carry-on"] => chosen.map_or_else(|| Err(anyhow::Error::msg(usage())), |name| go::carry_on(&name)),
    ["go", "--session", session] => match chosen {
      Some(name) => go::take(&name, state::owners::checked(session)?),
      None => go::go_session(state::owners::checked(session)?),
    },
    ["stop"] => stop::stop(chosen, false),
    ["stop", "--hold"] => stop::stop(chosen, true),
    ["resume"] => stop::resume(chosen),
    ["accept"] if bare => accept::accept(None),
    ["accept", "--id", id] if bare => accept::accept(Some(id)),
    ["reject"] if bare => accept::reject(None, ""),
    ["reject", "--id", id] if bare => accept::reject(Some(id), ""),
    ["reject", "--id", id, reason] if bare => accept::reject(Some(id), reason),
    ["reject", reason] if bare => accept::reject(None, reason),
    ["status"] => status::status(chosen, status::View::Blocks),
    ["status", "--session", session] if bare => status::session(state::owners::checked(session)?),
    ["status", "--list"] if bare => status::list(),
    ["status", "--worked"] if bare => worked::worked(),
    ["status", "--steps"] => status::status(chosen, status::View::Steps),
    ["status", "--marks"] => status::status(chosen, status::View::Marks),
    ["status", "--costs"] => chosen.map_or_else(costs::everything, |name| costs::saga(&name)),
    ["status", "--scores"] if bare => scores::scores(),
    ["status", "--tokens"] if !bare => status::status(chosen, status::View::Tokens),
    ["status", "--events-after", cursor] => status::events(chosen, cursor),
    ["status", "--inputs"] => status::inputs(chosen),
    ["status", "--features"] if bare => features::list(),
    ["status", "--agent-output"] => status::agent_output(chosen, None),
    ["status", "--agent-output", "--step", step] => status::agent_output(chosen, Some(step)),
    ["status", "--screens", step] => status::screens(chosen, step),
    ["issues"] if bare => issues::issues(),
    ["restore", name] if bare => restore::restore(name, None),
    ["restore", "--run", run, name] if bare => restore::restore(name, Some(run)),
    ["end", flags @ ..] => end::end_flags(chosen, flags).map_or_else(|| Err(anyhow::Error::msg(usage())), end::end_saga),
    _ => Err(anyhow::Error::msg(usage())),
  }
}

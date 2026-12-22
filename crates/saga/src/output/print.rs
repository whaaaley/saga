use crate::features;
use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::{outcome, router};
use crate::output::message::{self, Guide, HeldBlock, Message, StepBlock};
use crate::output::texts::HAND_OFF;
use crate::progression::machine;
use crate::progression::types::{Gate, Lifecycle, State};
use crate::state::store;
use std::fmt::Arguments;
use std::io;
use std::io::ErrorKind;

pub(crate) const HELD_NEXT: &str = "tell the user these steps wait on them, then stop";

pub(crate) const COMPLETE_HINT: &str = "the saga is complete; saga list shows every started saga and saga end --reason <text> <name> clears a finished one";

pub(crate) fn write(text: Arguments) {
  use std::io::Write;
  if let Err(error) = io::stdout().write_fmt(text)
    && error.kind() != ErrorKind::BrokenPipe
  {
    panic!("failed printing to stdout: {}", error);
  }
}

pub(crate) fn print_saga(saga: &Saga, state: &State, name: &str) -> anyhow::Result<()> {
  let message = match machine::lifecycle(state) {
    Lifecycle::InProgress => return print_chapter(saga, state, name),
    Lifecycle::Waiting => Message::Waiting {
      saga: saga.name.clone(),
      guide: waiting_guide(name)?,
    },
    Lifecycle::Held => Message::Held(held_block(saga, state, name)?),
    Lifecycle::Complete => Message::Complete { saga: None, guide: None },
  };
  message::print(&message);
  Ok(())
}

pub(crate) fn held_block(saga: &Saga, state: &State, name: &str) -> anyhow::Result<HeldBlock> {
  let held = machine::held_places(saga, state).into_iter().map(|(index, held)| (index + 1, saga.chapter[index].goal.clone(), held.reason.clone())).collect();
  let waits = machine::waiting(saga, state);
  let blocked = saga
    .entries
    .iter()
    .enumerate()
    .filter(|(place, entry)| machine::is_blocked(state, entry, &waits[*place]))
    .map(|(place, entry)| (entry.first + 1, saga.chapter[entry.first].goal.clone(), machine::needs_suffix(&waits[place])))
    .collect();
  Ok(HeldBlock {
    saga: saga.name.clone(),
    held,
    blocked,
    guide: held_guide(name)?,
  })
}

pub(crate) fn print_waiting_guide(name: &str) -> anyhow::Result<()> {
  message::print(&Message::Hint(waiting_guide(name)?));
  Ok(())
}

fn guide(hint: &str, next: Option<String>, name: &str) -> anyhow::Result<Guide> {
  let named = (store::started()?.len() > 1).then(|| String::from(name));
  Ok(Guide { hint: String::from(hint), next, named })
}

fn waiting_guide(name: &str) -> anyhow::Result<Guide> {
  guide(
    "the user begins it with the window's Begin, which holds the only key",
    Some(String::from("tell the user the saga waits for them to begin it, then stop")),
    name,
  )
}

fn held_guide(name: &str) -> anyhow::Result<Guide> {
  guide("held steps wait on the user's sign-off, given with the window's buttons, which hold the only key", Some(String::from(HELD_NEXT)), name)
}

pub(crate) fn refusal_guide() -> Guide {
  Guide {
    hint: String::from("run saga status to see every started saga and its steps"),
    next: None,
    named: None,
  }
}

pub(crate) fn complete_guide() -> Guide {
  Guide {
    hint: String::from(COMPLETE_HINT),
    next: None,
    named: None,
  }
}

pub(crate) fn print_after(saga: &Saga, state: &State, name: &str) -> anyhow::Result<()> {
  match machine::lifecycle(state) {
    Lifecycle::Waiting => print_waiting_guide(name),
    Lifecycle::InProgress => print_guide(saga, state, name),
    Lifecycle::Held => print_held_guide(name),
    Lifecycle::Complete => {
      message::print(&Message::Hint(complete_guide()));
      Ok(())
    }
  }
}

pub(crate) fn print_held_guide(name: &str) -> anyhow::Result<()> {
  message::print(&Message::Hint(held_guide(name)?));
  Ok(())
}

pub(crate) fn hint_lines(hint: &str) -> Vec<String> {
  message::render(&Message::Hint(Guide {
    hint: String::from(hint),
    next: None,
    named: None,
  }))
}

pub(crate) fn print_lines(lines: Vec<String>) {
  for line in lines {
    println!("{}", line);
  }
}

pub(crate) fn print_chapter(saga: &Saga, state: &State, name: &str) -> anyhow::Result<()> {
  let mut block = step_block(saga, state, name)?;
  block.guide = None;
  message::print(&Message::Step(block));
  print_guide(saga, state, name)
}

fn working<'a>(saga: &'a Saga, state: &State) -> &'a Chapter {
  let chapter = &saga.chapter[state.at(saga)];
  state.fixing().map_or(chapter, |index| &chapter.steps[index])
}

pub(crate) fn step_block(saga: &Saga, state: &State, name: &str) -> anyhow::Result<StepBlock> {
  let guide = step_guide(saga, state, name).ok();
  let chapter = &saga.chapter[state.at(saga)];
  let working = working(saga, state);
  let findings = state
    .findings()
    .iter()
    .enumerate()
    .map(|(index, finding)| {
      let label = match &finding.declined {
        Some(reason) => format!("declined: {}", reason),
        None if finding.resolved => String::from("resolved"),
        None => String::from("open"),
      };
      format!("{}. {} ({})", index + 1, finding.text, label)
    })
    .collect();
  Ok(StepBlock {
    saga: saga.name.clone(),
    step: state.at(saga) + 1,
    total: saga.chapter.len(),
    fix: state.fixing().map(|index| (index + 1, chapter.steps.len())),
    running: state.running().as_ref().filter(|attempt| attempt.gate != Gate::Retry).map(|attempt| String::from(outcome::gate_word(attempt.gate))),
    round: (state.rejected() > 0).then(|| state.rejected() + 1),
    goal: working.goal.clone(),
    check: describe_check(&working.check),
    findings,
    guide,
  })
}

pub(crate) fn print_guide(saga: &Saga, state: &State, name: &str) -> anyhow::Result<()> {
  message::print(&Message::Hint(step_guide(saga, state, name)?));
  Ok(())
}

pub(crate) fn step_guide(saga: &Saga, state: &State, name: &str) -> anyhow::Result<Guide> {
  let working = working(saga, state);
  let open = state.findings().iter().any(|finding| !finding.closed());
  let hint = match (&working.check, state.fixing(), open) {
    (Check::Verdict {}, None, true) => String::from("each finding is a subtask; fix it, then mark it with saga resolve <k>, and closing the last one starts the next review"),
    (Check::Verdict {}, _, _) if working.by_user => String::from("this step waits on the user's own sign-off, given with the window's buttons"),
    (Check::Verdict {}, _, _) => String::from(HAND_OFF),
    (Check::Command { .. } | Check::Exists { .. } | Check::Updated { .. } | Check::Sections { .. } | Check::Build { .. }, _, _) => {
      format!("saga runs this check itself when you stop, so the step passes only once its check holds: {}", describe_check(&working.check))
    }
  };
  features::enabled(features::BUILDER)?;
  let running = state.running().as_ref().map(|attempt| attempt.gate);
  let next = match (&working.check, running) {
    (Check::Build { .. }, Some(Gate::Build)) => String::from("wait for the builder, saga runs the check once it finishes"),
    (Check::Build { .. }, Some(Gate::Check)) => String::from("wait for the check, saga passes the step once it holds"),
    _ if state.failed().is_some() => working.texts.next.clone().unwrap_or_else(|| String::from("fix what failed, then run saga retry")),
    _ => next_action(working, open && state.fixing().is_none()),
  };
  guide(&hint, Some(next), name)
}

pub(crate) fn next_action(chapter: &Chapter, open: bool) -> String {
  let texts = &chapter.texts;
  let (written, built_in) = match (&chapter.check, open) {
    (Check::Verdict {}, true) => (&texts.next_dirty, "fix each open finding, then run saga resolve <k> for it"),
    (Check::Verdict {}, false) if chapter.by_user => (&texts.next, "show the user the work, then stop"),
    (Check::Verdict {}, false) => (&texts.next_review, "stop, and the run hands the work to your reviewer"),
    (Check::Command { .. } | Check::Exists { .. } | Check::Updated { .. } | Check::Sections { .. } | Check::Build { .. }, _) => (&texts.next, "work toward the goal, then stop"),
  };
  written.clone().unwrap_or_else(|| String::from(built_in))
}

pub(crate) fn shell_quoted(name: &str) -> String {
  let safe = name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-' || letter == '_' || letter == '.');
  if safe {
    return String::from(name);
  }
  format!("'{}'", name.replace('\'', "'\\''"))
}

pub(crate) fn describe_check(check: &Check) -> String {
  router::describe(check)
}

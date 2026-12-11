use crate::features;
use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::{outcome, router};
use crate::output::texts;
use crate::output::texts::{HAND_OFF, HELD_NEXT, SKILL_LINE};
use crate::progression::progress;
use crate::state::store;
use crate::state::types::{Gate, Lifecycle, State};
use std::fmt::Arguments;
use std::io;
use std::io::ErrorKind;

// Writes to standard output, dropping the text once the reader has closed its end, so the command still finishes
// its work and exits as it would; any other failure to write still panics as `print!` does.
pub(crate) fn write(text: Arguments) {
  use std::io::Write;
  if let Err(error) = io::stdout().write_fmt(text)
    && error.kind() != ErrorKind::BrokenPipe
  {
    panic!("failed printing to stdout: {}", error);
  }
}

// Prints a saga's active chapter, its held chapters once only they are left, or `complete`.
pub(crate) fn print_saga(saga: &Saga, state: &State, name: &str) -> anyhow::Result<()> {
  match progress::lifecycle(state) {
    Lifecycle::Waiting => {
      println!("{}: waits for the user to begin it", saga.name);
      print_waiting_guide(name)?;
    }
    Lifecycle::InProgress => {
      print_chapter(saga, state, name)?;
    }
    Lifecycle::Held => print_held(saga, state, name)?,
    Lifecycle::Complete => println!("complete"),
  }
  Ok(())
}

pub(crate) fn print_held(saga: &Saga, state: &State, name: &str) -> anyhow::Result<()> {
  println!("{}: held", saga.name);
  for (index, held) in progress::held_places(saga, state) {
    println!("held: {}. {} ({})", index + 1, saga.chapter[index].goal, held.reason);
  }
  let waits = progress::waiting(saga, state);
  for (place, entry) in saga.entries.iter().enumerate() {
    if progress::is_blocked(state, entry, &waits[place]) {
      println!("blocked: {}. {}{}", entry.first + 1, saga.chapter[entry.first].goal, progress::needs_suffix(&waits[place]));
    }
  }
  print_held_guide(name)
}

pub(crate) fn print_waiting_guide(name: &str) -> anyhow::Result<()> {
  print_named(hint_lines("the user begins it with the window's Begin, which holds the only key", &[]), name)?;
  println!("next: tell the user the saga waits for them to begin it, then stop");
  Ok(())
}

pub(crate) fn print_held_guide(name: &str) -> anyhow::Result<()> {
  let hint = "held steps wait on the user's sign-off, given with the window's buttons, which hold the only key";
  print_named(hint_lines(hint, &[]), name)?;
  println!("{}", HELD_NEXT);
  Ok(())
}

// The hint block for where a command leaves a saga.
pub(crate) fn print_after(saga: &Saga, state: &State, name: &str) -> anyhow::Result<()> {
  match progress::lifecycle(state) {
    Lifecycle::Waiting => print_waiting_guide(name),
    Lifecycle::InProgress => print_guide(saga, state, name),
    Lifecycle::Held => print_held_guide(name),
    Lifecycle::Complete => {
      print_lines(hint_lines("the saga is complete; saga list shows every started saga and saga drop <name> clears a finished one", &[]));
      Ok(())
    }
  }
}

// The blank line, hint, skill and don't lines that end an output, the next step left for the caller to print last.
pub(crate) fn hint_lines(hint: &str, donts: &[String]) -> Vec<String> {
  let mut lines = vec![String::new(), format!("hint: {}", hint), String::from(SKILL_LINE)];
  lines.extend(donts.iter().map(|dont| format!("don't: {}", dont)));
  lines
}

pub(crate) fn print_lines(lines: Vec<String>) {
  for line in lines {
    println!("{}", line);
  }
}

// Prints lines, naming the saga in every command they give when several sagas are started, so none refuses.
pub(crate) fn print_named(lines: Vec<String>, name: &str) -> anyhow::Result<()> {
  let named = store::started()?.len() > 1;
  for line in lines {
    println!("{}", if named { texts::with_saga(&line, name) } else { line });
  }
  Ok(())
}

pub(crate) fn print_chapter(saga: &Saga, state: &State, name: &str) -> anyhow::Result<()> {
  let chapter = &saga.chapter[state.at];
  let place = format!("{}: step {} of {}", saga.name, state.at + 1, saga.chapter.len());
  let working = match state.fixing {
    Some(index) => {
      println!("{}, fix {} of {}", place, index + 1, chapter.steps.len());
      &chapter.steps[index]
    }
    None => {
      println!("{}", place);
      chapter
    }
  };
  if let Some(attempt) = state.running.as_ref().filter(|attempt| attempt.gate != Gate::Retry) {
    println!("running: {}", outcome::gate_word(attempt.gate));
  }
  if state.rejected > 0 {
    println!("round: {}", state.rejected + 1);
  }
  println!("goal: {}", working.goal);
  println!("check: {}", describe_check(&working.check));
  for (index, finding) in state.findings.iter().enumerate() {
    let label = match &finding.declined {
      Some(reason) => format!("declined: {}", reason),
      None if finding.resolved => String::from("resolved"),
      None => String::from("open"),
    };
    println!("finding: {}. {} ({})", index + 1, finding.text, label);
  }
  print_guide(saga, state, name)
}

// The hint block and next line for the chapter or fix step a saga stands on.
pub(crate) fn print_guide(saga: &Saga, state: &State, name: &str) -> anyhow::Result<()> {
  let chapter = &saga.chapter[state.at];
  let working = match state.fixing {
    Some(index) => &chapter.steps[index],
    None => chapter,
  };
  let open = state.findings.iter().any(|finding| !finding.closed());
  let (hint, donts) = match (&working.check, state.fixing, open) {
    (Check::Verdict {}, None, true) => (
      String::from("each finding is a subtask; fix it, then mark it with saga resolve <k>, and once all are resolved run saga advance again"),
      vec![String::from("resolve a finding you have not fixed")],
    ),
    (Check::Verdict {}, _, _) if working.by_user => (String::from("this step waits on the user's own sign-off, given with the window's buttons"), Vec::new()),
    (Check::Verdict {}, _, _) => (String::from(HAND_OFF), Vec::new()),
    (Check::Command { .. } | Check::Exists { .. } | Check::Updated { .. } | Check::Sections { .. } | Check::Build { .. }, _, _) => (
      format!("saga advance runs this check itself, so the step passes only once its check holds: {}", describe_check(&working.check)),
      vec![String::from("edit the saga file or its check to make it pass")],
    ),
  };
  let several = progress::actives(state).len() > 1;
  // A builder step names what to do while its own attempt runs, since saga advance refuses until it decides.
  let running = state.running.as_ref().map(|attempt| attempt.gate);
  let next = match (&working.check, running) {
    (Check::Build { .. }, Some(Gate::Build)) => String::from("wait for the builder, saga runs the check once it finishes"),
    (Check::Build { .. }, Some(Gate::Check)) => String::from("wait for the check, saga passes the step once it holds"),
    _ => next_action(working, open && state.fixing.is_none(), features::enabled(features::BUILDER)?),
  };
  let mut lines = hint_lines(&hint, &donts);
  lines.push(format!("next: {}", next));
  if several {
    lines = lines.iter().map(|line| texts::with_chapter(line, state.at + 1)).collect();
  }
  print_named(lines, name)
}

// The chapter's own text for its state, or else saga's built-in one.
pub(crate) fn next_action(chapter: &Chapter, open: bool, building: bool) -> String {
  let texts = &chapter.texts;
  let (written, built_in) = match (&chapter.check, open) {
    (Check::Verdict {}, true) => (&texts.next_dirty, "fix each open finding, then run saga resolve <k> for it"),
    (Check::Verdict {}, false) if chapter.by_user => (
      &texts.next,
      "run saga advance now, which holds this step and puts Accept and Reject on its row in the window, then show the user the work and stop",
    ),
    (Check::Verdict {}, false) => (&texts.next_review, "run saga advance, which hands the work to your reviewer and waits for its unlock"),
    (Check::Build { .. }, _) if building => (&texts.next, "run saga advance, which hands this step to the builder and runs its check"),
    (Check::Command { .. } | Check::Exists { .. } | Check::Updated { .. } | Check::Sections { .. } | Check::Build { .. }, _) => (&texts.next, "work toward the goal, then run saga advance"),
  };
  written.clone().unwrap_or_else(|| String::from(built_in))
}

// A name as a shell reads it back: bare when it holds only safe letters, else single-quoted.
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

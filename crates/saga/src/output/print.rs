use crate::features;
use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::{outcome, router};
use crate::output::message::{self, Block, Guide, Message};
use crate::output::texts::{ASKED_HINT, COMPLETE_HINT};
use crate::progression::machine::{self, Decision, Stop};
use crate::progression::types::{Judged, Refused, Reply, State, Stopped};
use crate::requests::question::{self, Question};
use crate::state::store;
use std::fmt::Arguments;
use std::io;
use std::io::ErrorKind;

pub(crate) fn write(text: Arguments) {
  write_to(io::stdout(), "stdout", text);
}

pub(crate) fn write_wake(text: Arguments) {
  write_to(io::stderr(), "stderr", text);
}

fn write_to(mut stream: impl io::Write, name: &str, text: Arguments) {
  if let Err(error) = stream.write_fmt(text)
    && error.kind() != ErrorKind::BrokenPipe
  {
    panic!("failed printing to {}: {}", name, error);
  }
}

pub(crate) struct Shown<'a> {
  pub(crate) name: &'a str,
  pub(crate) saga: &'a Saga,
  pub(crate) state: &'a State,
}

pub(crate) struct Seen {
  pub(crate) decision: Decision,
  pub(crate) question: Option<Question>,
}

impl Shown<'_> {
  pub(crate) fn seen(&self) -> Seen {
    Seen {
      decision: question::decision(self.saga, self.state),
      question: question::of(self.name, self.saga, self.state),
    }
  }

  fn chapter(&self) -> Option<&Chapter> {
    self.state.active.as_ref().and_then(|_| self.saga.chapter.get(self.state.at(self.saga)))
  }

  fn working(&self) -> Option<&Chapter> {
    let chapter = self.chapter()?;
    self.state.fixing().map_or(Some(chapter), |index| chapter.steps.get(index))
  }

  pub(crate) fn place(&self) -> String {
    let total = self.saga.chapter.len();
    let step = self.state.active.as_ref().map_or(total, |_| self.state.at(self.saga) + 1);
    let fixes = self.chapter().map_or(0, |chapter| chapter.steps.len());
    let fix = self.state.fixing().map_or_else(String::new, |index| format!(", fix {} of {}", index + 1, fixes));
    let round = if self.state.rejected() > 0 { format!(", round {}", self.state.rejected() + 1) } else { String::new() };
    format!("step {} of {}{}{}", step, total, fix, round)
  }

  fn first(&self, decision: &Decision) -> String {
    let words = match decision {
      Decision::Stop(Stop::Complete) => String::from("complete"),
      Decision::Stop(Stop::Held) => format!("stopped by the user at {}", self.place()),
      Decision::Stop(Stop::Paused) => format!("paused at {}", self.place()),
      Decision::Stop(Stop::Asks) => format!("stopped at {}, for the user", self.place()),
      Decision::Stop(_) => format!("stopped at {}, for the agent", self.place()),
      Decision::Ready(_) | Decision::InFlight => format!("running {}", self.place()),
    };
    format!("{}: {}", self.saga.name, words)
  }

  fn asks_when(&self) -> bool {
    machine::pending(self.saga, self.state).is_some()
  }

  fn builds(&self) -> anyhow::Result<bool> {
    Ok(matches!(self.working().map(|working| &working.check), Some(Check::Build { .. })) && features::enabled(features::BUILDER)?)
  }

  pub(crate) fn stop_words(&self, seen: &Seen) -> anyhow::Result<Option<String>> {
    let Decision::Stop(stop) = &seen.decision else { return Ok(None) };
    Ok(match stop {
      Stop::Failed(why) => {
        let gate = match self.asks_when() {
          true => "when",
          false if self.builds()? => "build",
          false => "check",
        };
        Some(format!("{} failed: {}", gate, why.lines().next().unwrap_or_default()))
      }
      Stop::Unmet(problem) => Some(problem.clone()),
      Stop::Rejected { by_user: true } => Some(String::from("rejected by the user")),
      Stop::Rejected { by_user: false } => Some(String::from("review rejected")),
      Stop::Stuck(why) => Some(format!("stuck: {}", self.stuck(why))),
      Stop::Asks => seen.question.as_ref().map(|question| format!("sign-off: {}", question.title)),
      Stop::Held | Stop::Paused | Stop::Complete => None,
    })
  }

  fn stuck(&self, why: &str) -> String {
    match self.state.stopped() {
      Some(Stopped::Capped { .. }) => question::failed_times(self.state.failures(), why),
      _ => why.replace('\n', " "),
    }
  }

  pub(crate) fn refused(&self, seen: &Seen) -> Option<&Refused> {
    self.state.refused.as_ref().filter(|_| seen.decision == Decision::Stop(Stop::Rejected { by_user: true }))
  }

  fn hint(&self, decision: &Decision) -> String {
    let fixing = self.state.fixing().is_some();
    let gate = self.chapter().map(|chapter| (&chapter.check, chapter.by_user));
    String::from(match decision {
      Decision::InFlight => "saga wakes you only when it stops for you",
      Decision::Ready(_) => "saga go runs every gate it can until one does not pass",
      Decision::Stop(Stop::Complete) => COMPLETE_HINT,
      Decision::Stop(Stop::Held) => "only the user lets it go on, in the window; saga go starts nothing until then",
      Decision::Stop(Stop::Paused) => return format!("saga go --saga {} takes it up again where it stopped", shell_quoted(self.name)),
      Decision::Stop(Stop::Asks) => ASKED_HINT,
      Decision::Stop(Stop::Stuck(_)) => "going tries again, with the count of failures started over",
      Decision::Stop(Stop::Unmet(_)) => "saga checks the needs again when you go",
      Decision::Stop(Stop::Failed(_)) if self.asks_when() => "the step has not begun: saga asks its when again when you go",
      Decision::Stop(_) if fixing => "going runs this fix's check; the review runs again once every fix passes",
      Decision::Stop(stop) => match gate {
        Some((_, true)) if *stop != (Stop::Rejected { by_user: false }) => "going asks the user again",
        Some((Check::Verdict {}, _)) => "going closes these findings and starts the next review; write why into .saga/decisions.md for any you will not fix",
        _ => "saga runs this check again when you go",
      },
    })
  }

  fn next(&self, decision: &Decision) -> Option<String> {
    let built_in = match decision {
      Decision::InFlight => "stop",
      Decision::Ready(_) => "run saga go",
      Decision::Stop(Stop::Complete) => return None,
      Decision::Stop(Stop::Held) => "stop, and wait for the user",
      Decision::Stop(Stop::Paused) => "tell the user the saga is paused, then stop",
      Decision::Stop(Stop::Asks) => "show the user the work, then stop",
      Decision::Stop(Stop::Stuck(_)) => "tell the user why it is stuck, then stop; run saga go once you have their answer",
      Decision::Stop(Stop::Failed(_)) => return Some(self.written(false).filter(|_| !self.asks_when()).unwrap_or_else(|| String::from("fix what failed, then run saga go"))),
      Decision::Stop(Stop::Unmet(_)) => "fix what failed, then run saga go",
      Decision::Stop(Stop::Rejected { .. }) => return Some(self.written(true).unwrap_or_else(|| String::from("fix each finding, then run saga go"))),
    };
    Some(String::from(built_in))
  }

  fn written(&self, rejected: bool) -> Option<String> {
    let chapter = self.chapter()?;
    let own = self.working()?.texts.next.clone();
    let dirty = chapter.texts.next_dirty.clone();
    let reviews = matches!(chapter.check, Check::Verdict {}) && !chapter.by_user;
    match (reviews, self.state.fixing()) {
      (true, None) => dirty,
      (true, Some(_)) => own.or(dirty.filter(|_| rejected)),
      _ => own,
    }
  }

  pub(crate) fn block(&self, seen: &Seen) -> anyhow::Result<Block> {
    let running = self.state.running().as_ref().map(|attempt| {
      let after = match (self.state.held.is_some(), self.state.paused) {
        (true, _) => " (stops after it, by the user)",
        (false, true) => " (pauses after it)",
        (false, false) => "",
      };
      format!("{}{}", outcome::gate_word(attempt.gate), after)
    });
    let working = self.working();
    let findings = self.state.findings().iter().enumerate().filter(|(_, finding)| !finding.answered);
    let open = self.state.findings().iter().any(|finding| !finding.answered);
    let judged = self.state.active.as_ref().filter(|_| open).map(|active| &active.judged);
    let complete = seen.decision == Decision::Stop(Stop::Complete);
    let guide = (!complete).then(|| self.guide(&seen.decision)).transpose()?;
    Ok(Block {
      first: self.first(&seen.decision),
      running,
      stop: self.stop_words(seen)?,
      id: seen.question.as_ref().map(|question| question.id.clone()),
      detail: seen.question.iter().flat_map(|question| question.detail.lines()).map(String::from).collect(),
      meanwhile: self.meanwhile(),
      prompt: working.map(|chapter| chapter.prompt.clone()),
      check: working.map(|chapter| router::describe(&chapter.check, chapter.by_user)),
      findings: findings.map(|(index, finding)| (index + 1, finding.text.clone())).collect(),
      skipped: judged.and_then(Judged::counted),
      no_opinion: judged.and_then(|judged| judged.failed.clone()),
      guide,
      ..Block::default()
    })
  }

  fn meanwhile(&self) -> Option<String> {
    let aside = self.state.aside.as_ref()?;
    let step = machine::aside_step(self.saga, &aside.active);
    Some(match &aside.reply {
      Some(Reply::Accepted) => format!("step {} was accepted, taken up once this chapter ends", step),
      Some(Reply::Rejected { .. }) => format!("step {} was rejected, taken up once this chapter ends", step),
      None => {
        let question = question::aside(self.name, self.saga, self.state)?;
        format!("step {} waits for the user: {} ({})", step, question.title, question.id)
      }
    })
  }

  fn guide(&self, decision: &Decision) -> anyhow::Result<Guide> {
    let named = (store::started()?.len() > 1).then(|| String::from(self.name));
    Ok(Guide {
      hint: self.hint(decision),
      next: self.next(decision),
      named,
    })
  }

  pub(crate) fn left(&self, seen: &Seen, passes: Vec<String>) -> anyhow::Result<Block> {
    let output = match &seen.decision {
      Decision::Stop(Stop::Failed(why)) => why.lines().skip(1).map(String::from).collect(),
      _ => Vec::new(),
    };
    let block = self.block(seen)?;
    let guide = match block.guide {
      None if !passes.is_empty() => Some(self.guide(&seen.decision)?),
      guide => guide,
    };
    Ok(Block {
      passes,
      output,
      unlogged: self.asks_when(),
      guide,
      ..block
    })
  }
}

pub(crate) fn print_block(block: Block) {
  message::print(&Message::Block(Box::new(block)));
}

pub(crate) fn print_answered(name: &str, saga: &Saga, state: &State) -> anyhow::Result<()> {
  let shown = Shown { name, saga, state };
  let seen = shown.seen();
  let block = shown.block(&seen)?;
  let guide = Some(shown.guide(&seen.decision)?);
  print_block(Block { guide, ..block });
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

pub(crate) fn shell_quoted(name: &str) -> String {
  let safe = name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-' || letter == '_' || letter == '.');
  if safe {
    return String::from(name);
  }
  format!("'{}'", name.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  #[should_panic(expected = "failed printing to stderr: No space left on device")]
  fn a_wake_the_disk_has_no_room_for_is_never_lost_in_silence() {
    write_to(std::fs::OpenOptions::new().write(true).open("/dev/full").unwrap(), "stderr", format_args!("woken\n"));
  }
}

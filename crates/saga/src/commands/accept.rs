use crate::Outcome;
use crate::commands::{edit, start};
use crate::gates::{end, restore};
use crate::output::message::{self, Message, Said};
use crate::output::print;
use crate::progression::machine::{self, Event, Progression};
use crate::progression::types::Kind;
use crate::requests::question::{self, Question};
use crate::state::{history, signed, store};

const REASON_NEEDED: &str = "a reject needs its reason";

const REASON_BROKEN: &str = "a reject reason must be one line with no control characters";

fn asked(id: Option<&str>) -> anyhow::Result<Question> {
  let questions = question::waiting()?;
  if let Some(id) = id {
    let found = questions.into_iter().find(|question| question.id == id);
    return found.map_or_else(|| Err(anyhow::anyhow!("request {} is stale: the window shows the current one", id)), Ok);
  }
  match questions.as_slice() {
    [] => Err(anyhow::Error::msg("nothing waits for the user")),
    [only] => Ok(only.clone()),
    several => {
      let lines = several.iter().map(|question| format!("{} {}: {}: {}", question.id, question.name, question.kind.word(), question.title));
      let listed: Vec<String> = std::iter::once(String::from("several sagas wait for the user: name one with --id")).chain(lines).collect();
      Err(anyhow::Error::msg(listed.join("\n")))
    }
  }
}

pub(crate) fn accept(id: Option<&str>) -> Outcome {
  let guard = store::lock()?;
  let question = asked(id)?;
  let name = question.name.as_str();
  match question.kind {
    Kind::Begin => start::begin(name)?,
    Kind::SignOff | Kind::Escalated | Kind::Capped => answer(&question, Event::Accepted(question.kind))?,
    Kind::End => return end::accept(&question),
    Kind::Restore => return restore::accept(&question),
  }
  drop(guard);
  Ok(0)
}

fn answer(question: &Question, event: Event) -> anyhow::Result<()> {
  let name = question.name.as_str();
  edit::keep(name)?;
  let (saga, before) = store::load(name)?;
  let applied = Progression::new(&saga, before.clone()).apply(event)?;
  if let Some(index) = machine::passed_by(&saga, &before, &applied.state) {
    signed::keep(name, &saga, &applied.state, index);
  }
  history::record(&applied.events);
  store::write_state(name, &applied.state)?;
  if !applied.line.is_empty() {
    message::print(&Message::Line(applied.line));
  }
  print::print_answered(name, &saga, &applied.state)
}

pub(crate) fn reject(id: Option<&str>, reason: &str) -> Outcome {
  if reason.trim().is_empty() {
    return Err(anyhow::Error::msg(REASON_NEEDED));
  }
  if reason.chars().any(char::is_control) {
    return Err(anyhow::Error::msg(REASON_BROKEN));
  }
  let reason = reason.trim();
  let _lock = store::lock()?;
  let question = asked(id)?;
  let name = String::from(&question.name);
  let said = match question.kind {
    Kind::Restore => return restore::leave(&question),
    Kind::End => {
      end::forget(&name)?;
      message::print(&Message::Line(format!("kept {}", name)));
      if store::load(&name).is_err() {
        return Ok(0);
      }
      None
    }
    Kind::Begin => Some(Said::NotBegun(name)),
    Kind::SignOff | Kind::Escalated | Kind::Capped => None,
  };
  said.into_iter().for_each(|said| message::print(&Message::Said(said)));
  let event = Event::Rejected {
    kind: question.kind,
    about: question.about.clone(),
    reason: String::from(reason),
  };
  answer(&question, event)?;
  Ok(0)
}

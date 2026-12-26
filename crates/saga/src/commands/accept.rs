use crate::Outcome;
use crate::commands::edit;
use crate::output::message::{self, Message};
use crate::output::print;
use crate::progression::machine::{self, Event, Progression};
use crate::progression::types::Reply;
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
      let lines = several.iter().map(|question| format!("{} {}: {}", question.id, question.name, question.title));
      let listed: Vec<String> = std::iter::once(String::from("several sagas wait for the user: name one with --id")).chain(lines).collect();
      Err(anyhow::Error::msg(listed.join("\n")))
    }
  }
}

pub(crate) fn accept(id: Option<&str>) -> Outcome {
  let guard = store::lock()?;
  let question = asked(id)?;
  answer(&question, Reply::Accepted)?;
  drop(guard);
  Ok(0)
}

fn answer(question: &Question, reply: Reply) -> anyhow::Result<()> {
  let name = question.name.as_str();
  edit::keep(name)?;
  let (saga, before) = store::load(name)?;
  let applied = match question.aside {
    true => machine::replied(&saga, before.clone(), reply),
    false => Progression::new(&saga, before.clone()).apply(Event::from(reply))?,
  };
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
  let reply = Reply::Rejected {
    about: question.about.clone(),
    reason: String::from(reason),
  };
  answer(&question, reply)?;
  Ok(0)
}

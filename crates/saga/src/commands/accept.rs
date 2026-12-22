use crate::Outcome;
use crate::commands::start;
use crate::format::saga::Saga;
use crate::format::{ids, include};
use crate::gates::{end, outcome, restore};
use crate::output::message::{self, Message, Said};
use crate::output::print;
use crate::progression::machine::{self, Event, Progression};
use crate::progression::types::{Kind, State};
use crate::requests::pin;
use crate::requests::question::{self, Question};
use crate::state::{agents, history, signed, store};

const REASON_NEEDED: &str = "a reject needs its reason";

const REASON_BROKEN: &str = "a reject reason must be one line with no control characters";

struct Accepted {
  saga: Saga,
  state: State,
  written: Option<String>,
  removed: Vec<String>,
}

fn accepted(stored: State) -> anyhow::Result<Accepted> {
  let edited = include::read_saga(&stored.saga)?;
  if stored.shared.is_some() && ids::shared_text(&stored.saga)? != stored.shared {
    return Err(anyhow::anyhow!("{} is shared by every project: copy it into this project to edit it", stored.saga));
  }
  if let Some(refusal) = machine::disturbed(&edited, &stored).into_iter().next() {
    return Err(anyhow::Error::msg(refusal));
  }
  let removed = machine::removed(&edited, &stored);
  let written = ids::stamp(&stored.saga, &machine::known(&stored))?;
  let stamped = written.as_ref().map(|text| include::saga_from(&stored.saga, text)).transpose()?;
  let hash = pin::saga_hash(stamped.as_ref().unwrap_or(&edited));
  let kept = machine::accepted(&edited, stored, hash);
  machine::settle(&edited, kept.clone())?;
  let saga = stamped.unwrap_or(edited);
  let settled = machine::settle(&saga, kept)?;
  let state = machine::recorded(&saga, settled);
  Ok(Accepted { saga, state, written, removed })
}

fn asked(id: Option<&str>) -> anyhow::Result<Question> {
  let questions = question::waiting()?;
  if let Some(id) = id {
    let found = questions.into_iter().find(|question| question.id == id);
    return found.map_or_else(|| Err(gone(&format!("request {} is stale: the window shows the current one", id))), Ok);
  }
  match questions.as_slice() {
    [] => Err(gone("nothing waits for the user")),
    [only] => Ok(only.clone()),
    several => {
      let lines = several.iter().map(|question| format!("{} {}: {}: {}", question.id, question.name, question.kind.word(), question.title));
      let listed: Vec<String> = std::iter::once(String::from("several sagas wait for the user: name one with --id")).chain(lines).collect();
      Err(anyhow::Error::msg(listed.join("\n")))
    }
  }
}

fn gone(otherwise: &str) -> anyhow::Error {
  let behind = |name: &String| {
    let stored = store::read_state(name).ok()?;
    let saga = include::read_saga(&stored.saga).ok()?;
    pin::saga_changed(&saga, &stored).then(|| outcome::refuse_running(&stored).err())?
  };
  let running = store::started().unwrap_or_default().iter().find_map(behind);
  running.unwrap_or_else(|| anyhow::Error::msg(String::from(otherwise)))
}

pub(crate) fn accept(id: Option<&str>) -> Outcome {
  let guard = store::lock()?;
  let question = asked(id)?;
  let name = question.name.as_str();
  match question.kind {
    Kind::Begin => start::begin(name)?,
    Kind::SignOff | Kind::Escalated | Kind::Capped => answer(&question, Event::Accepted(question.kind))?,
    Kind::Edit => accept_edit(name)?,
    Kind::End => return end::accept(&question),
    Kind::Restore => return restore::accept(&question),
  }
  drop(guard);
  Ok(0)
}

fn answer(question: &Question, event: Event) -> anyhow::Result<()> {
  let name = question.name.as_str();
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

fn accept_edit(name: &str) -> anyhow::Result<()> {
  let Accepted { saga, state, written, removed } = accepted(store::read_state(name)?)?;
  let applied = Progression::new(&saga, state).apply(Event::Accepted(Kind::Edit))?;
  if let Some(text) = written {
    store::write_file(&applied.state.saga, &text)?;
  }
  history::record(&applied.events);
  store::write_state(name, &applied.state)?;
  agents::forget(name, &removed);
  message::print(&Message::Said(Said::AcceptedSaga));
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
    Kind::Edit => Some(Said::KeptRefusal),
    Kind::SignOff | Kind::Escalated | Kind::Capped => None,
  };
  said.into_iter().for_each(|said| message::print(&Message::Said(said)));
  let event = Event::Rejected {
    kind: question.kind,
    about: question.about.clone(),
    reason: String::from(reason),
  };
  refuse(&question, event)?;
  Ok(0)
}

fn refuse(question: &Question, event: Event) -> anyhow::Result<()> {
  if question.kind != Kind::Edit {
    return answer(question, event);
  }
  let name = question.name.as_str();
  let stored = store::read_state(name)?;
  let saga = include::read_saga(&stored.saga)?;
  let applied = Progression::new(&saga, stored).apply(event)?;
  store::write_state(name, &applied.state)?;
  let shown = machine::settle(&saga, applied.state)?;
  print::print_answered(name, &saga, &shown)
}

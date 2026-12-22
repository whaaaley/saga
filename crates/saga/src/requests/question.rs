use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::restore;
use crate::output::warn;
use crate::progression::machine::{self, Decision, Progression};
use crate::progression::types::{Kind, State, Stopped};
use crate::requests::ask::{self, Ask};
use crate::requests::pin;
use crate::requests::request::{self, RequestFile};
use crate::state::store;

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Question {
  pub(crate) id: String,
  pub(crate) name: String,
  pub(crate) kind: Kind,
  pub(crate) about: String,
  pub(crate) title: String,
  pub(crate) detail: Vec<String>,
  pub(crate) rejected: Option<String>,
  pub(crate) ask: Option<Ask>,
  filed: (String, String),
}

fn id_of(run: &str, kind: Kind, about: &str, answers: usize) -> String {
  let fields = [run, kind.word(), about, &answers.to_string()].map(String::from);
  pin::hash_fields(&fields).chars().take(16).collect()
}

pub(crate) fn decision(name: &str, saga: &Saga, state: &State) -> Decision {
  Progression::new(saga, state.clone()).decide(ask::ending(name, state).is_some())
}

pub(crate) fn failed_times(failures: usize, why: &str) -> String {
  let times = if failures == 1 { String::from("once") } else { format!("{} times", failures) };
  format!("failed {}: {}", times, why.lines().next().unwrap_or_default())
}

fn step_question(name: &str, saga: &Saga, state: &State) -> (String, String, (String, String)) {
  let index = state.at(saga);
  let goal = saga.chapter.get(index).map(|chapter| chapter.goal.clone()).unwrap_or_default();
  let title = match state.stopped() {
    Some(Stopped::Escalated { reason }) => reason.replace('\n', " "),
    Some(Stopped::Capped { why }) => failed_times(state.failures(), why),
    _ => goal.clone(),
  };
  let about = format!("{} {} {}", state.entry().unwrap_or_default(), state.inner().unwrap_or_default(), title);
  let detail = if title == goal { String::new() } else { title.clone() };
  (about, title, (format!("{}: step {}. {}", name, index + 1, goal), detail))
}

pub(crate) fn of(name: &str, saga: &Saga, state: &State) -> Option<Question> {
  let Decision::Stop(stop) = decision(name, saga, state) else { return None };
  let kind = stop.asks()?;
  let ask = ask::ending(name, state).filter(|_| kind == Kind::End);
  let mut detail = Vec::new();
  let (about, title, filed) = match kind {
    Kind::Begin => (pin::saga_hash(saga), saga.name.clone(), (format!("{}: begin", name), format!("begins {}", state.saga))),
    Kind::SignOff | Kind::Escalated | Kind::Capped => step_question(name, saga, state),
    Kind::Edit => {
      detail = machine::losses(saga, &store::read_state(name).unwrap_or_else(|_| state.clone()));
      let title = format!("{}: changed saga", name);
      (pin::saga_hash(saga), title.clone(), (title, detail.join("\n")))
    }
    Kind::End | Kind::Restore => ending(name, ask.as_ref()?),
  };
  let stands = |refused: &&crate::progression::types::Refused| refused.kind == kind && refused.about == about;
  let rejected = state.refused.as_ref().filter(stands).map(|refused| refused.reason.clone());
  Some(Question {
    id: id_of(&state.run.to_string(), kind, &about, state.answers),
    name: String::from(name),
    kind,
    about,
    title,
    detail,
    rejected,
    ask,
    filed,
  })
}

fn ending(name: &str, ask: &Ask) -> (String, String, (String, String)) {
  (format!("{} {}", ask.at, ask.about), ask.about.clone(), (format!("{}: end", name), ask.about.clone()))
}

fn asked(name: &str, kind: Kind, ask: Ask, (about, title, filed): (String, String, (String, String))) -> Question {
  Question {
    id: id_of(&ask.run, kind, &about, 0),
    name: String::from(name),
    kind,
    about,
    title,
    detail: Vec::new(),
    rejected: None,
    ask: Some(ask),
    filed,
  }
}

fn restoring(name: &str, ask: Ask) -> Question {
  let title = format!("restore {} run {}", name, ask.run);
  let filed = (title.clone(), String::from("bring back the kept run with its passed steps"));
  let about = format!("{} {} {}", ask.at, ask.about, ask.digest);
  asked(name, Kind::Restore, ask, (about, title, filed))
}

pub(crate) fn started(name: &str) -> anyhow::Result<Option<Question>> {
  let Ok(stored) = store::read_state(name) else {
    return Ok(ask::ending_broken(name).map(|ask| {
      let words = ending(name, &ask);
      asked(name, Kind::End, ask, words)
    }));
  };
  if let Some(ask) = ask::ending(name, &stored) {
    let words = ending(name, &ask);
    let id = id_of(&ask.run, Kind::End, &words.0, stored.answers);
    return Ok(Some(Question { id, ..asked(name, Kind::End, ask, words) }));
  }
  let saga = include::read_saga(&stored.saga)?;
  let state = machine::settle(&saga, stored.clone()).or_else(|broken| if pin::saga_changed(&saga, &stored) { Ok(stored) } else { Err(broken) })?;
  Ok(of(name, &saga, &state))
}

pub(crate) fn waiting() -> anyhow::Result<Vec<Question>> {
  let mut found: Vec<Question> = store::started()?.iter().filter_map(|name| started(name).ok().flatten()).collect();
  found.extend(ask::restoring().into_iter().filter(|(_, ask)| restore::stands(ask)).map(|(name, ask)| restoring(&name, ask)));
  Ok(found)
}

pub(crate) fn file_all_locked() {
  store::lock().into_iter().for_each(|_lock| file_all());
}

fn file_all() {
  let Ok(questions) = waiting() else { return };
  for id in request::filed().into_iter().filter(|id| !questions.iter().any(|question| &question.id == id)) {
    if let Err(problem) = request::remove(&id) {
      warn::warn(format!("{:#}", problem));
    }
  }
  for question in questions {
    let file = RequestFile::new(question.kind.word(), question.filed.0, question.filed.1);
    if let Err(problem) = request::file(&question.id, &file) {
      warn::warn(format!("{:#}", problem));
      return;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_id_changes_with_the_run_the_kind_what_is_asked_and_each_answer() {
    let ids = [
      id_of("7", Kind::SignOff, "a 0 Sign", 0),
      id_of("8", Kind::SignOff, "a 0 Sign", 0),
      id_of("7", Kind::Escalated, "a 0 Sign", 0),
      id_of("7", Kind::SignOff, "b 0 Sign", 0),
      id_of("7", Kind::SignOff, "a 0 Sign", 1),
    ];

    assert!(ids.iter().enumerate().all(|(index, id)| id.len() == 16 && !ids[..index].contains(id)), "{:?}", ids);
    assert_eq!(ids[0], id_of("7", Kind::SignOff, "a 0 Sign", 0));
  }

  #[test]
  fn a_capped_title_counts_its_failures_and_gives_the_last_ones_first_line() {
    assert_eq!(failed_times(1, "exit 1\nmore"), "failed once: exit 1");
    assert_eq!(failed_times(5, "exit 1"), "failed 5 times: exit 1");
  }
}

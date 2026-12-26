use crate::format::saga::Saga;
use crate::output::warn;
use crate::progression::machine::{self, Decision, Progression, Stop};
use crate::progression::types::State;
use crate::requests::pin;
use crate::requests::request::{self, RequestFile};
use crate::state::store;
use lib::counts::counted;

const SIGN_OFF: &str = "sign-off";

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Question {
  pub(crate) id: String,
  pub(crate) name: String,
  pub(crate) about: String,
  pub(crate) title: String,
  pub(crate) detail: String,
  pub(crate) aside: bool,
  filed: String,
}

fn id_of(run: &str, about: &str, answers: usize) -> String {
  let fields = [run, SIGN_OFF, about, &answers.to_string()].map(String::from);
  pin::hash_fields(&fields).chars().take(16).collect()
}

pub(crate) fn decision(saga: &Saga, state: &State) -> Decision {
  Progression::new(saga, state.clone()).decide()
}

pub(crate) fn failed_times(failures: usize, why: &str) -> String {
  let times = if failures == 1 {
    String::from("failed once")
  } else {
    format!("failed {}, the last", counted(failures, "time", "times"))
  };
  format!("{}: {}", times, why.lines().next().unwrap_or_default())
}

pub(crate) fn of(name: &str, saga: &Saga, state: &State) -> Option<Question> {
  if decision(saga, state) != Decision::Stop(Stop::Asks) {
    return None;
  }
  asked_at(name, saga, state, false)
}

/// The question the saga went on past, while the user has not answered it.
pub(crate) fn aside(name: &str, saga: &Saga, state: &State) -> Option<Question> {
  machine::left_waiting(saga, state).and_then(|standing| asked_at(name, saga, &standing, true))
}

fn asked_at(name: &str, saga: &Saga, state: &State, aside: bool) -> Option<Question> {
  let index = state.at(saga);
  let title = saga.chapter.get(index).map(|chapter| chapter.prompt.split_whitespace().collect::<Vec<&str>>().join(" ")).unwrap_or_default();
  let about = format!("{} {} {}", state.entry().unwrap_or_default(), state.inner().unwrap_or_default(), title);
  Some(Question {
    id: id_of(&state.run.to_string(), &about, state.answers),
    name: String::from(name),
    filed: format!("{}: step {}. {}", name, index + 1, title),
    about,
    title,
    aside,
    detail: state.left().map_or_else(String::new, |why| format!("left to the user: {}", why)),
  })
}

pub(crate) fn started(name: &str) -> anyhow::Result<Vec<Question>> {
  let (saga, state) = store::load(name)?;
  Ok(of(name, &saga, &state).into_iter().chain(aside(name, &saga, &state)).collect())
}

pub(crate) fn waiting() -> anyhow::Result<Vec<Question>> {
  Ok(store::started()?.iter().filter_map(|name| started(name).ok()).flatten().collect())
}

pub(crate) fn file_all_locked() {
  store::lock_to_read().into_iter().for_each(|_lock| file_all());
}

fn file_all() {
  let Ok(questions) = waiting() else { return };
  for id in request::filed().into_iter().filter(|id| !questions.iter().any(|question| &question.id == id)) {
    if let Err(problem) = request::remove(&id) {
      warn::warn(format!("{:#}", problem));
    }
  }
  for question in questions {
    let file = RequestFile::new(SIGN_OFF, question.filed, question.detail);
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
  fn an_id_changes_with_the_run_what_is_asked_and_each_answer() {
    let ids = [id_of("7", "a 0 Sign", 0), id_of("8", "a 0 Sign", 0), id_of("7", "b 0 Sign", 0), id_of("7", "a 0 Sign", 1)];

    assert!(ids.iter().enumerate().all(|(index, id)| id.len() == 16 && !ids[..index].contains(id)), "{:?}", ids);
    assert_eq!(ids[0], id_of("7", "a 0 Sign", 0));
  }

  #[test]
  fn a_capped_title_counts_its_failures_and_gives_the_last_ones_first_line() {
    assert_eq!(failed_times(1, "exit 1\nmore"), "failed once: exit 1");
    assert_eq!(failed_times(5, "exit 1"), "failed 5 times, the last: exit 1");
  }
}

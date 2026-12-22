use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::sign_off::{DialogTarget, SignOff};
use crate::socket::{self, AskedRequest, Filed};
use crate::tabs::{self, SagaTab, SagaTabs};

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) enum Asker {
  Run { tab: SagaTab, run: u64 },
  Tool { project: PathBuf, tool: String },
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Asked {
  pub(crate) asker: Asker,
  pub(crate) target: DialogTarget,
  pub(crate) id: String,
  pub(crate) rejected: bool,
}

impl Asked {
  fn request(&self) -> AskedRequest {
    match &self.asker {
      Asker::Run { tab, .. } => (tab.project.clone(), String::from("saga"), self.id.clone()),
      Asker::Tool { project, tool } => (project.clone(), tool.clone(), self.id.clone()),
    }
  }

  pub(crate) fn tab(&self) -> Option<&SagaTab> {
    match &self.asker {
      Asker::Run { tab, .. } => Some(tab),
      Asker::Tool { .. } => None,
    }
  }
}

#[derive(Debug, PartialEq, Default)]
pub(crate) struct Met(Option<HashSet<(Asker, String)>>);

impl Met {
  pub(crate) fn next(&mut self, now: &[Asked]) -> Option<Asked> {
    let Some(met) = &self.0 else {
      self.0 = Some(now.iter().map(|asked| (asked.asker.clone(), asked.id.clone())).collect());
      return None;
    };
    now.iter().filter(|asked| !asked.rejected).find(|asked| !met.contains(&(asked.asker.clone(), asked.id.clone()))).cloned()
  }

  pub(crate) fn add(&mut self, asker: Asker, id: &str) {
    if let Some(met) = &mut self.0 {
      met.insert((asker, String::from(id)));
    }
  }

  pub(crate) fn keep(&mut self, runs: &HashMap<SagaTab, u64>, known: &[SagaTab], open: impl Fn(&Path) -> bool) {
    if let Some(met) = &mut self.0 {
      met.retain(|(asker, _)| match asker {
        Asker::Run { tab, run } => known.contains(tab) && runs.get(tab) == Some(run),
        Asker::Tool { project, .. } => open(project),
      });
    }
  }
}

pub(crate) fn asked_by_run(tab: &SagaTab, run: u64, sign_off: &SignOff) -> Option<Asked> {
  let (id, _) = socket::pressed(&sign_off.accept)?;
  Some(Asked {
    asker: Asker::Run { tab: tab.clone(), run },
    target: DialogTarget::Saga,
    id: String::from(id),
    rejected: sign_off.rejected,
  })
}

pub(crate) fn asked_by_requests(others: &[(PathBuf, Vec<Filed>)], shown: &SagaTabs) -> Vec<Asked> {
  let strip = socket::asked_requests(others, &tabs::known(shown));
  let mut now = Vec::new();
  for (project, filed) in others {
    for request in filed.iter().filter(|filed| strip.contains(&(project.clone(), filed.tool.clone(), filed.id.clone()))) {
      now.push(Asked {
        asker: Asker::Tool {
          project: project.clone(),
          tool: request.tool.clone(),
        },
        target: DialogTarget::Request {
          project: project.clone(),
          tool: request.tool.clone(),
          id: request.id.clone(),
        },
        id: request.id.clone(),
        rejected: false,
      });
    }
  }
  now
}

pub(crate) fn left_to_the_user(asked: Vec<Asked>, pressing: &HashSet<AskedRequest>) -> Vec<Asked> {
  asked.into_iter().filter(|asked| !pressing.contains(&asked.request())).collect()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

  fn met(asked: &[Asked]) -> Met {
    let mut met = Met::default();
    met.next(asked);
    met
  }

  fn asked(saga: &str, id: &str) -> Asked {
    Asked {
      asker: run(saga, 1),
      target: DialogTarget::Saga,
      id: String::from(id),
      rejected: false,
    }
  }

  fn rejected(saga: &str, id: &str) -> Asked {
    Asked { rejected: true, ..asked(saga, id) }
  }

  fn run(saga: &str, run: u64) -> Asker {
    Asker::Run { tab: fixtures::tab("/p", saga), run }
  }

  fn filed(tool: &str, kind: &str, id: &str) -> Filed {
    Filed {
      id: String::from(id),
      tool: String::from(tool),
      kind: String::from(kind),
      title: String::from("same title"),
      detail: String::new(),
      saga: String::from("gone"),
    }
  }

  fn no_tabs() -> SagaTabs {
    SagaTabs {
      tabs: Vec::new(),
      closed: Vec::new(),
      shown: 0,
    }
  }

  fn open(met: &mut Met, now: &[Asked]) -> Option<String> {
    let opened = met.next(now)?;
    met.add(opened.asker, &opened.id);
    Some(opened.id)
  }

  #[test]
  fn a_question_waiting_at_the_first_read_opens_no_dialog() {
    let mut met = Met::default();

    let opened = [open(&mut met, &[asked("a", "1")]), open(&mut met, &[asked("a", "1")])];

    assert_eq!(opened, [None, None]);
  }

  #[test]
  fn a_press_before_the_first_read_settles_leaves_what_waits_then_without_a_dialog() {
    let mut met = Met::default();
    met.add(run("a", 1), "1");

    let opened = [open(&mut met, &[asked("b", "2")]), open(&mut met, &[asked("b", "2")])];

    assert_eq!(opened, [None, None]);
  }

  #[test]
  fn a_new_question_opens_its_dialog_once() {
    let mut met = met(&[]);

    let opened = [open(&mut met, &[asked("a", "1")]), open(&mut met, &[asked("a", "1")])];

    assert_eq!(opened, [Some(String::from("1")), None]);
  }

  #[test]
  fn a_question_whose_dialog_could_not_open_opens_on_a_later_read() {
    let mut met = met(&[]);

    let found = [met.next(&[asked("a", "1")]), met.next(&[asked("a", "1")])];

    assert_eq!(found, [Some(asked("a", "1")), Some(asked("a", "1"))]);
  }

  #[test]
  fn two_questions_arriving_together_open_one_after_the_other() {
    let mut met = met(&[]);
    let now = [asked("a", "1"), asked("b", "2")];

    let opened = [open(&mut met, &now), open(&mut met, &now), open(&mut met, &now)];

    assert_eq!(opened, [Some(String::from("1")), Some(String::from("2")), None]);
  }

  #[test]
  fn a_question_closed_with_esc_opens_no_dialog_once_the_edit_that_replaced_it_is_put_back() {
    let mut met = met(&[]);

    let opened = [open(&mut met, &[asked("a", "sign-off")]), open(&mut met, &[asked("a", "edit")]), open(&mut met, &[asked("a", "sign-off")])];

    assert_eq!(opened, [Some(String::from("sign-off")), Some(String::from("edit")), None]);
  }

  #[test]
  fn a_question_answered_on_its_row_opens_no_dialog_in_a_read_begun_before_the_press() {
    let mut met = met(&[]);
    met.add(run("a", 1), "1");

    assert_eq!(met.next(&[asked("a", "1")]), None);
  }

  #[test]
  fn a_question_the_user_rejected_opens_no_dialog_while_it_stands() {
    let mut met = met(&[]);

    assert_eq!(met.next(&[rejected("a", "2")]), None);
  }

  #[test]
  fn the_question_the_next_edit_asks_after_a_reject_opens_its_dialog() {
    let mut met = met(&[rejected("a", "2")]);

    assert_eq!(open(&mut met, &[asked("a", "3")]), Some(String::from("3")));
  }

  #[test]
  fn a_rejected_question_leaves_another_sagas_question_its_dialog() {
    let mut met = met(&[]);

    assert_eq!(open(&mut met, &[rejected("a", "2"), asked("b", "3")]), Some(String::from("3")));
  }

  #[test]
  fn a_failed_automatic_press_opens_one_dialog() {
    let mut met = met(&[]);
    let pressing = HashSet::from([asked("a", "1").request()]);
    let now = || vec![asked("a", "1")];

    let opened = [
      open(&mut met, &left_to_the_user(now(), &pressing)),
      open(&mut met, &left_to_the_user(now(), &HashSet::new())),
      open(&mut met, &left_to_the_user(now(), &HashSet::new())),
    ];

    assert_eq!(opened, [None, Some(String::from("1")), None]);
  }

  #[test]
  fn an_automatic_press_that_fails_after_the_first_read_still_opens_a_dialog() {
    let pressing = HashSet::from([asked("a", "1").request()]);
    let mut met = met(&left_to_the_user(vec![asked("a", "1")], &pressing));

    assert_eq!(open(&mut met, &left_to_the_user(vec![asked("a", "1")], &HashSet::new())), Some(String::from("1")));
  }

  #[test]
  fn ids_are_forgotten_once_their_run_or_project_leaves_the_window() {
    let tool = |project: &str| Asker::Tool {
      project: PathBuf::from(project),
      tool: String::from("other"),
    };
    let mut met = met(&[]);
    for asker in [run("a", 1), run("a", 2), run("gone", 1), tool("/p"), tool("/left")] {
      met.add(asker, "1");
    }
    let runs = HashMap::from([(fixtures::tab("/p", "a"), 2), (fixtures::tab("/p", "gone"), 1)]);

    met.keep(&runs, &[fixtures::tab("/p", "a")], |project| project == Path::new("/p"));

    let kept = HashSet::from([(run("a", 2), String::from("1")), (tool("/p"), String::from("1"))]);
    assert_eq!(met, Met(Some(kept)));
  }

  #[test]
  fn a_complete_saga_asks_nothing_so_opens_no_dialog() {
    let sign_off = SignOff {
      waiting: crate::sign_off::Waiting::Complete,
      accept: fixtures::args(&["end", "--reason", "complete", "--run", "7", "a"]),
      reject: None,
      rejected: false,
    };

    assert_eq!(asked_by_run(&fixtures::tab("/p", "a"), 7, &sign_off), None);
  }

  #[test]
  fn a_run_asks_by_its_questions_id_and_whether_the_user_rejected_it() {
    let sign_off = SignOff {
      rejected: true,
      ..fixtures::review_sign_off()
    };

    let expected = Asked { asker: run("a", 7), ..rejected("a", "91b7") };
    assert_eq!(asked_by_run(&fixtures::tab("/p", "a"), 7, &sign_off), Some(expected));
  }

  #[test]
  fn two_requests_of_one_tool_with_the_same_title_each_open_a_dialog() {
    let others = [(PathBuf::from("/p"), vec![filed("other", "changed", "r1"), filed("other", "changed", "r2")])];
    let mut met = met(&[]);
    let now = asked_by_requests(&others, &no_tabs());

    let opened = [open(&mut met, &now), open(&mut met, &now), open(&mut met, &now)];

    assert_eq!(opened, [Some(String::from("r1")), Some(String::from("r2")), None]);
  }

  #[test]
  fn a_restore_request_opens_the_dialog_of_its_strip_row() {
    let others = [(PathBuf::from("/p"), vec![filed("saga", "restore", "r1")])];

    let targets: Vec<DialogTarget> = asked_by_requests(&others, &no_tabs()).into_iter().map(|asked| asked.target).collect();

    let expected = DialogTarget::Request {
      project: PathBuf::from("/p"),
      tool: String::from("saga"),
      id: String::from("r1"),
    };
    assert_eq!(targets, [expected]);
  }

  #[test]
  fn an_end_request_opens_a_dialog_only_while_its_started_saga_has_no_tab() {
    let project = fixtures::socket_folder("closed-end");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/gone.toml"), "").unwrap();
    let others = [(project.clone(), vec![filed("saga", "end", "d1")])];
    let closed = SagaTabs {
      closed: vec![SagaTab {
        project: project.clone(),
        saga: String::from("gone"),
      }],
      ..no_tabs()
    };

    let asked = [asked_by_requests(&others, &closed).len(), asked_by_requests(&others, &no_tabs()).len()];
    let _ = std::fs::remove_dir_all(&project);

    assert_eq!(asked, [0, 1]);
  }

  #[test]
  fn a_sagas_own_question_opens_no_second_dialog_from_its_request_file() {
    let others = [(PathBuf::from("/p"), vec![filed("saga", "sign-off", "91b7"), filed("saga", "edit", "91b8")])];

    assert_eq!(asked_by_requests(&others, &no_tabs()), []);
  }
}

use crate::format::saga::Saga;
use crate::progression::progress;
use crate::progression::types::{Finding, Refused, State, Stopped};

fn answered(state: State) -> State {
  let mut state = State {
    answers: state.answers + 1,
    refused: None,
    ..state
  };
  for active in state.active.iter_mut().filter(|active| !matches!(active.stopped, Some(Stopped::Capped { .. }))) {
    active.failures = 0;
  }
  state
}

fn finding(reason: &str) -> Finding {
  Finding { text: String::from(reason), answered: false }
}

pub(crate) fn asking_again(saga: &Saga, state: State) -> State {
  let mut state = State { refused: None, ..state };
  for active in state.active.iter_mut() {
    active.stopped = progress::asks_sign_off(saga, &active.entry, active.inner).then_some(Stopped::SignOff);
    if active.fixing.is_none() {
      active.findings.iter_mut().for_each(|finding| finding.answered = true);
    }
  }
  state
}

pub(crate) fn uncapped(state: State) -> State {
  let mut state = answered(state);
  for active in state.active.iter_mut() {
    active.stopped = None;
    active.failures = 0;
  }
  state
}

pub(crate) fn accepted(state: State) -> State {
  answered(state)
}

pub(crate) fn rejected(saga: &Saga, state: State, about: &str, reason: &str) -> State {
  let mut state = new_round(progress::keep_findings(answered(state)), reason);
  state.refused = Some(Refused {
    about: String::from(about),
    reason: String::from(reason),
  });
  enter_fixes(saga, &mut state);
  state
}

fn new_round(state: State, reason: &str) -> State {
  let mut state = state;
  for active in state.active.iter_mut() {
    active.rejected += 1;
    active.findings = vec![finding(reason)];
    active.round_reviewers = vec![String::from("user")];
  }
  state
}

pub(crate) fn enter_fixes(saga: &Saga, state: &mut State) {
  let fixes: Vec<String> = saga.chapter[state.at(saga)].steps.iter().map(|fix| fix.goal.clone()).collect();
  for active in state.active.iter_mut() {
    active.failures = 0;
    active.stopped = Some(Stopped::Rejected { by_user: true });
    if active.fixing.is_none() && !fixes.is_empty() {
      progress::on_fix(saga, active, Some(0));
      active.fixes = fixes.clone();
    }
  }
}

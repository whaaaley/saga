use crate::format::saga::Saga;
use crate::progression::progress;
use crate::progression::types::{Finding, Refused, State, Stopped};

pub(crate) fn answered(mut state: State) -> State {
  state.answers += 1;
  state.refused = None;
  for active in state.active.iter_mut().filter(|active| !matches!(active.stopped, Some(Stopped::Capped { .. }))) {
    active.failures = 0;
  }
  state
}

pub(crate) fn asking_again(mut state: State) -> State {
  state.refused = None;
  for active in state.active.iter_mut() {
    active.stopped = None;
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

pub(crate) fn rejected(saga: &Saga, state: State, about: &str, reason: &str) -> State {
  let mut state = progress::keep_findings(answered(state));
  for active in state.active.iter_mut() {
    active.rejected += 1;
    active.findings = vec![Finding { text: String::from(reason), answered: false }];
    active.by_user = true;
    active.left = Some(String::new());
  }
  state.refused = Some(Refused {
    about: String::from(about),
    reason: String::from(reason),
  });
  enter_fixes(saga, &mut state);
  state
}

pub(crate) fn enter_fixes(saga: &Saga, state: &mut State) {
  let fixes: Vec<String> = saga.chapter[state.at(saga)].steps.iter().map(|fix| fix.title.clone()).collect();
  for active in state.active.iter_mut() {
    active.failures = 0;
    active.stopped = Some(Stopped::Rejected { by_user: true });
    if active.fixing.is_none() && !fixes.is_empty() {
      progress::on_fix(saga, active, Some(0));
      active.fixes = fixes.clone();
    }
  }
}

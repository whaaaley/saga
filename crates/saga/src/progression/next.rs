#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Mode {
  Manual,
  Auto,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Kind {
  File,
  Command,
  Build,
  Review,
  User,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Facts {
  pub(crate) waiting: bool,
  pub(crate) complete: bool,
  pub(crate) running: bool,
  pub(crate) open: usize,
  pub(crate) fixing: bool,
  pub(crate) config_changed: bool,
  pub(crate) pressing: bool,
  pub(crate) kind: Option<Kind>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Next {
  Waiting,
  Complete,
  Running,
  Open(usize),
  Review,
  ConfigChanged,
  Hold,
  Run,
  Quiet,
}

pub(crate) fn facts(saga: &crate::format::saga::Saga, state: &crate::progression::types::State) -> Facts {
  use crate::format::saga::Check;
  let chapter = &saga.chapter[state.at(saga)];
  let working = state.fixing().map_or(chapter, |index| &chapter.steps[index]);
  let kind = match &working.check {
    _ if state.entry().is_none() => None,
    _ if state.fixing().is_none() && chapter.by_user => Some(Kind::User),
    Check::Verdict {} => Some(Kind::Review),
    Check::Build { .. } => Some(Kind::Build),
    Check::Command { .. } => Some(Kind::Command),
    _ => Some(Kind::File),
  };
  Facts {
    waiting: state.waiting,
    complete: state.complete(),
    running: state.running().is_some(),
    open: state.findings().iter().filter(|finding| !finding.closed()).count(),
    fixing: state.fixing().is_some(),
    config_changed: crate::gates::review::refuse_changed_config(state).is_err(),
    pressing: false,
    kind,
  }
}

pub(crate) fn decide(facts: Facts, mode: Mode) -> Next {
  if mode == Mode::Auto {
    return auto(facts);
  }
  if facts.waiting {
    return Next::Waiting;
  }
  if facts.complete {
    return Next::Complete;
  }
  let Some(kind) = facts.kind else { return Next::Run };
  if facts.running {
    return Next::Running;
  }
  if !facts.fixing && facts.open > 0 {
    return Next::Open(facts.open);
  }
  if !facts.fixing && kind == Kind::Review {
    return Next::Review;
  }
  if facts.config_changed {
    return Next::ConfigChanged;
  }
  if !facts.fixing && kind == Kind::User {
    return Next::Hold;
  }
  Next::Run
}

fn auto(facts: Facts) -> Next {
  let idle = !facts.waiting && !facts.complete && !facts.running && !facts.fixing && facts.open == 0 && !facts.config_changed && !facts.pressing;
  match facts.kind {
    Some(Kind::Review) if idle => Next::Review,
    Some(Kind::Command | Kind::File) if idle => Next::Run,
    _ => Next::Quiet,
  }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Verdict {
  Approve,
  Reject,
  Escalate,
}

pub(crate) fn verdict_of(answer: crate::gates::outcome::Answer, review: bool) -> anyhow::Result<(Verdict, String)> {
  use crate::gates::outcome::Answer;
  match answer {
    Answer::Approve => Ok((Verdict::Approve, String::new())),
    Answer::Reject(text) => Ok((Verdict::Reject, text)),
    Answer::Escalate(reason) if review => Ok((Verdict::Escalate, reason)),
    Answer::Escalate(_) | Answer::SendBack if review => Err(anyhow::Error::msg("a review gate takes approve, reject or escalate")),
    Answer::Escalate(_) | Answer::SendBack => Err(anyhow::Error::msg("a check gate takes approve or reject")),
  }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Settled {
  NextFix(Option<usize>),
  Pass,
  Hold,
  Fail,
  EnterFixes,
}

pub(crate) fn settle(review: bool, verdict: Verdict, failures: usize, cap: usize, fixing: Option<usize>, fixes: usize) -> Settled {
  match (verdict, fixing) {
    (Verdict::Approve, Some(index)) if !review => Settled::NextFix(Some(index + 1).filter(|next| *next < fixes)),
    (Verdict::Approve, _) => Settled::Pass,
    (Verdict::Escalate, _) => Settled::Hold,
    (Verdict::Reject, _) if failures + 1 >= cap => Settled::Hold,
    (Verdict::Reject, _) if review && fixes > 0 => Settled::EnterFixes,
    (Verdict::Reject, _) => Settled::Fail,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_passing_check_passes_the_step_and_a_passing_fix_moves_to_the_next_fix_or_back_to_review() {
    assert_eq!(settle(false, Verdict::Approve, 0, 5, None, 0), Settled::Pass);
    assert_eq!(settle(false, Verdict::Approve, 0, 5, Some(0), 2), Settled::NextFix(Some(1)));
    assert_eq!(settle(false, Verdict::Approve, 0, 5, Some(1), 2), Settled::NextFix(None));
    assert_eq!(settle(true, Verdict::Approve, 3, 5, None, 2), Settled::Pass);
  }

  #[test]
  fn a_rejection_below_the_cap_fails_or_enters_the_review_fixes() {
    assert_eq!(settle(false, Verdict::Reject, 0, 5, None, 0), Settled::Fail);
    assert_eq!(settle(false, Verdict::Reject, 0, 5, Some(0), 2), Settled::Fail);
    assert_eq!(settle(true, Verdict::Reject, 0, 5, None, 2), Settled::EnterFixes);
    assert_eq!(settle(true, Verdict::Reject, 0, 5, None, 0), Settled::Fail);
  }

  #[test]
  fn a_rejection_reaching_the_cap_or_an_escalation_holds_the_step() {
    assert_eq!(settle(false, Verdict::Reject, 4, 5, None, 0), Settled::Hold);
    assert_eq!(settle(true, Verdict::Reject, 4, 5, None, 2), Settled::Hold);
    assert_eq!(settle(true, Verdict::Escalate, 0, 5, None, 2), Settled::Hold);
  }

  #[test]
  fn a_check_takes_approve_or_reject_and_a_review_also_escalate() {
    use crate::gates::outcome::Answer;
    assert_eq!(verdict_of(Answer::Reject(String::from("no")), false).unwrap(), (Verdict::Reject, String::from("no")));
    assert_eq!(verdict_of(Answer::Escalate(String::from("ask")), true).unwrap(), (Verdict::Escalate, String::from("ask")));
    assert_eq!(verdict_of(Answer::Escalate(String::from("ask")), false).unwrap_err().to_string(), "a check gate takes approve or reject");
    assert_eq!(verdict_of(Answer::SendBack, true).unwrap_err().to_string(), "a review gate takes approve, reject or escalate");
  }

  fn at(kind: Kind) -> Facts {
    Facts { kind: Some(kind), ..Facts::default() }
  }

  #[test]
  fn a_manual_advance_runs_a_command_file_or_build_step() {
    for kind in [Kind::Command, Kind::File, Kind::Build] {
      assert_eq!(decide(at(kind), Mode::Manual), Next::Run);
    }
  }

  #[test]
  fn a_manual_advance_reviews_a_review_step_and_holds_a_user_step() {
    assert_eq!(decide(at(Kind::Review), Mode::Manual), Next::Review);
    assert_eq!(decide(at(Kind::User), Mode::Manual), Next::Hold);
  }

  #[test]
  fn a_manual_advance_refuses_in_the_order_the_readme_states() {
    let all = Facts {
      waiting: true,
      complete: true,
      running: true,
      open: 2,
      config_changed: true,
      ..at(Kind::Command)
    };
    assert_eq!(decide(all, Mode::Manual), Next::Waiting);
    assert_eq!(decide(Facts { waiting: false, ..all }, Mode::Manual), Next::Complete);
    assert_eq!(decide(Facts { waiting: false, complete: false, ..all }, Mode::Manual), Next::Running);
    assert_eq!(
      decide(
        Facts {
          waiting: false,
          complete: false,
          running: false,
          ..all
        },
        Mode::Manual
      ),
      Next::Open(2)
    );
    assert_eq!(
      decide(
        Facts {
          waiting: false,
          complete: false,
          running: false,
          open: 0,
          ..all
        },
        Mode::Manual
      ),
      Next::ConfigChanged
    );
  }

  #[test]
  fn a_manual_review_starts_before_the_config_refusal_which_the_review_makes_itself() {
    assert_eq!(decide(Facts { config_changed: true, ..at(Kind::Review) }, Mode::Manual), Next::Review);
  }

  #[test]
  fn a_running_fix_runs_its_check_even_with_findings_open_and_on_a_review_step() {
    let fixing = Facts { fixing: true, open: 1, ..at(Kind::Review) };
    assert_eq!(decide(fixing, Mode::Manual), Next::Run);
    assert_eq!(decide(Facts { fixing: true, ..at(Kind::User) }, Mode::Manual), Next::Run);
  }

  #[test]
  fn an_auto_advance_runs_only_command_and_file_checks_and_starts_reviews() {
    assert_eq!(decide(at(Kind::Command), Mode::Auto), Next::Run);
    assert_eq!(decide(at(Kind::File), Mode::Auto), Next::Run);
    assert_eq!(decide(at(Kind::Review), Mode::Auto), Next::Review);
    assert_eq!(decide(at(Kind::Build), Mode::Auto), Next::Quiet);
    assert_eq!(decide(at(Kind::User), Mode::Auto), Next::Quiet);
  }

  #[test]
  fn an_auto_advance_stays_quiet_wherever_a_manual_one_would_refuse_or_wait() {
    for facts in [
      Facts { waiting: true, ..at(Kind::Command) },
      Facts { complete: true, ..at(Kind::Command) },
      Facts { running: true, ..at(Kind::Command) },
      Facts { open: 1, ..at(Kind::Review) },
      Facts { fixing: true, ..at(Kind::Command) },
      Facts { config_changed: true, ..at(Kind::Command) },
      Facts { pressing: true, ..at(Kind::Review) },
      Facts::default(),
    ] {
      assert_eq!(decide(facts, Mode::Auto), Next::Quiet, "{:?}", facts);
    }
  }
}

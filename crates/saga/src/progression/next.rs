#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Kind {
  File,
  Command,
  Build,
  Review,
  User,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct Facts {
  pub(crate) waiting: bool,
  pub(crate) complete: bool,
  pub(crate) held: Option<(String, usize)>,
  pub(crate) running: bool,
  pub(crate) open: usize,
  pub(crate) fixing: bool,
  pub(crate) failed: Option<String>,
  pub(crate) config_changed: Option<String>,
  pub(crate) kind: Option<Kind>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Ready {
  Check,
  Review,
  Hold,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Stop {
  Failed(String),
  Rejected,
  Escalated(String),
  Held,
  User,
  ConfigChanged(String),
  Waiting,
  Complete,
}

impl Stop {
  pub(crate) fn agent(&self) -> bool {
    matches!(self, Stop::Failed(_) | Stop::Rejected)
  }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Decision {
  Ready(Ready),
  InFlight,
  Stop(Stop),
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
  let held = crate::progression::progress::held_places(saga, state).into_iter().next().map(|(_, held)| (held.reason, held.failed));
  Facts {
    waiting: state.waiting,
    complete: state.complete(),
    held,
    running: state.running().is_some(),
    open: state.findings().iter().filter(|finding| !finding.closed()).count(),
    fixing: state.fixing().is_some(),
    failed: state.failed().cloned(),
    config_changed: crate::gates::review::refuse_changed_config(state).err().map(|problem| format!("{:#}", problem)),
    kind,
  }
}

pub(crate) fn decide(facts: Facts) -> Decision {
  if facts.waiting {
    return Decision::Stop(Stop::Waiting);
  }
  if facts.complete {
    return Decision::Stop(match facts.held {
      None => Stop::Complete,
      Some((reason, _)) if reason == "by user" => Stop::User,
      Some((_, failed)) if failed > 0 => Stop::Held,
      Some((reason, _)) => Stop::Escalated(reason),
    });
  }
  let Some(kind) = facts.kind else { return Decision::Ready(Ready::Check) };
  if facts.running {
    return Decision::InFlight;
  }
  if !facts.fixing && facts.open > 0 {
    return Decision::Stop(Stop::Rejected);
  }
  if !facts.fixing && kind == Kind::Review {
    return Decision::Ready(Ready::Review);
  }
  if let Some(why) = facts.config_changed {
    return Decision::Stop(Stop::ConfigChanged(why));
  }
  if !facts.fixing && kind == Kind::User {
    return Decision::Ready(Ready::Hold);
  }
  match facts.failed {
    Some(why) => Decision::Stop(Stop::Failed(why)),
    None => Decision::Ready(Ready::Check),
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
  fn a_command_file_or_build_step_is_ready_for_its_check() {
    for kind in [Kind::Command, Kind::File, Kind::Build] {
      assert_eq!(decide(at(kind)), Decision::Ready(Ready::Check));
    }
  }

  #[test]
  fn a_review_step_is_ready_for_review_and_a_user_step_for_its_hold() {
    assert_eq!(decide(at(Kind::Review)), Decision::Ready(Ready::Review));
    assert_eq!(decide(at(Kind::User)), Decision::Ready(Ready::Hold));
  }

  #[test]
  fn a_failed_check_stops_until_it_is_retried() {
    let failed = Facts {
      failed: Some(String::from("exit 1")),
      ..at(Kind::Command)
    };
    assert_eq!(decide(failed), Decision::Stop(Stop::Failed(String::from("exit 1"))));
  }

  #[test]
  fn each_stop_wins_in_the_order_the_readme_states() {
    let all = Facts {
      waiting: true,
      complete: true,
      running: true,
      open: 2,
      config_changed: Some(String::from("changed")),
      ..at(Kind::Command)
    };
    assert_eq!(decide(all.clone()), Decision::Stop(Stop::Waiting));
    assert_eq!(decide(Facts { waiting: false, ..all.clone() }), Decision::Stop(Stop::Complete));
    assert_eq!(
      decide(Facts {
        waiting: false,
        complete: false,
        ..all.clone()
      }),
      Decision::InFlight
    );
    assert_eq!(
      decide(Facts {
        waiting: false,
        complete: false,
        running: false,
        ..all.clone()
      }),
      Decision::Stop(Stop::Rejected)
    );
    let settled = Facts {
      waiting: false,
      complete: false,
      running: false,
      open: 0,
      ..all
    };
    assert_eq!(decide(settled), Decision::Stop(Stop::ConfigChanged(String::from("changed"))));
  }

  #[test]
  fn a_held_saga_stops_on_the_user_a_failure_hold_or_an_escalation() {
    let held = |reason: &str, failed: usize| {
      decide(Facts {
        complete: true,
        held: Some((String::from(reason), failed)),
        ..Facts::default()
      })
    };
    assert_eq!(held("by user", 0), Decision::Stop(Stop::User));
    assert_eq!(held("exit 1", 3), Decision::Stop(Stop::Held));
    assert_eq!(held("ask the user", 0), Decision::Stop(Stop::Escalated(String::from("ask the user"))));
  }

  #[test]
  fn a_review_starts_before_the_config_refusal_which_the_review_makes_itself() {
    assert_eq!(
      decide(Facts {
        config_changed: Some(String::new()),
        ..at(Kind::Review)
      }),
      Decision::Ready(Ready::Review)
    );
  }

  #[test]
  fn a_running_fix_runs_its_check_even_with_findings_open_and_on_a_review_step() {
    assert_eq!(decide(Facts { fixing: true, open: 1, ..at(Kind::Review) }), Decision::Ready(Ready::Check));
    assert_eq!(decide(Facts { fixing: true, ..at(Kind::User) }), Decision::Ready(Ready::Check));
  }

  #[test]
  fn only_failures_and_rejections_are_the_agents_to_answer() {
    assert!(Stop::Failed(String::new()).agent() && Stop::Rejected.agent());
    assert!(!Stop::User.agent() && !Stop::Complete.agent() && !Stop::Held.agent());
  }
}

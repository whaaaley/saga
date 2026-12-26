use crate::format::saga::{Check, Saga};
use crate::progression::progress;
use crate::progression::types::{State, Stopped};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Ready {
  When,
  Check,
  Review,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Stop {
  Failed(String),
  Unmet(String),
  Rejected { by_user: bool },
  Stuck(String),
  Asks,
  Held,
  Paused,
  Complete,
}

impl Stop {
  pub(crate) fn agent(&self) -> bool {
    matches!(self, Stop::Stuck(_) | Stop::Failed(_) | Stop::Unmet(_) | Stop::Rejected { .. })
  }

  pub(crate) fn asks(&self) -> bool {
    *self == Stop::Asks
  }

  /// Whether only the user can move the saga on, by an answer or by letting it go on.
  pub(crate) fn waits(&self) -> bool {
    matches!(self, Stop::Asks | Stop::Held)
  }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Decision {
  Ready(Ready),
  InFlight,
  Stop(Stop),
}

pub(crate) struct Facts<'a> {
  pub(crate) running: bool,
  pub(crate) held: bool,
  pub(crate) paused: bool,
  pub(crate) complete: bool,
  pub(crate) unmet: Option<String>,
  pub(crate) stopped: Option<&'a Stopped>,
  pub(crate) ready: Ready,
}

fn ready(saga: &Saga, state: &State) -> Ready {
  let reviews = state.fixing().is_none() && saga.chapter.get(state.at(saga)).is_some_and(|chapter| matches!(chapter.check, Check::Verdict {}));
  match progress::pending(saga, state) {
    Some(_) => Ready::When,
    None if reviews => Ready::Review,
    None => Ready::Check,
  }
}

pub(crate) fn facts<'a>(saga: &Saga, state: &'a State) -> Facts<'a> {
  let stopped = match state.stopped() {
    Some(Stopped::SignOff) if progress::stands_in(saga, state) => None,
    None if progress::asks_user(saga, state) => Some(&Stopped::SignOff),
    stopped => stopped,
  };
  Facts {
    running: state.running().is_some(),
    held: state.held.is_some(),
    paused: state.paused,
    complete: state.complete(),
    unmet: progress::unmet(saga, state),
    stopped,
    ready: ready(saga, state),
  }
}

pub(crate) fn decide(facts: Facts) -> Decision {
  if facts.running {
    return Decision::InFlight;
  }
  if facts.complete {
    return Decision::Stop(Stop::Complete);
  }
  if facts.held {
    return Decision::Stop(Stop::Held);
  }
  if facts.paused {
    return Decision::Stop(Stop::Paused);
  }
  if let Some(problem) = facts.unmet {
    return Decision::Stop(Stop::Unmet(problem));
  }
  match facts.stopped {
    Some(Stopped::Failed { why }) => Decision::Stop(Stop::Failed(why.clone())),
    Some(Stopped::Rejected { by_user }) => Decision::Stop(Stop::Rejected { by_user: *by_user }),
    Some(Stopped::SignOff) => Decision::Stop(Stop::Asks),
    Some(Stopped::Escalated { reason: why } | Stopped::Capped { why }) => Decision::Stop(Stop::Stuck(why.clone())),
    None => Decision::Ready(facts.ready),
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
    Answer::Escalate(_) | Answer::Nothing => Err(anyhow::Error::msg("a check gate takes approve or reject")),
  }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Settled {
  NextFix(Option<usize>),
  Pass,
  Escalate,
  Cap,
  Fail,
}

#[derive(Clone, Copy)]
pub(crate) struct Count {
  pub(crate) failures: usize,
  pub(crate) counted: bool,
  pub(crate) cap: usize,
}

impl Count {
  pub(crate) fn after(&self) -> usize {
    self.failures + usize::from(self.counted)
  }
}

pub(crate) fn settle(verdict: Verdict, count: Count, fixing: Option<usize>, fixes: usize) -> Settled {
  match (verdict, fixing) {
    (Verdict::Approve, Some(index)) => Settled::NextFix(Some(index + 1).filter(|next| *next < fixes)),
    (Verdict::Approve, None) => Settled::Pass,
    (Verdict::Escalate, _) => Settled::Escalate,
    (Verdict::Reject, _) if count.counted && count.after() >= count.cap => Settled::Cap,
    (Verdict::Reject, _) => Settled::Fail,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn count(failures: usize, counted: bool) -> Count {
    Count { failures, counted, cap: 5 }
  }

  #[test]
  fn a_passing_check_passes_the_step_and_a_passing_fix_moves_to_the_next_fix_or_back_to_review() {
    assert_eq!(settle(Verdict::Approve, count(0, true), None, 0), Settled::Pass);
    assert_eq!(settle(Verdict::Approve, count(0, true), Some(0), 2), Settled::NextFix(Some(1)));
    assert_eq!(settle(Verdict::Approve, count(0, true), Some(1), 2), Settled::NextFix(None));
    assert_eq!(settle(Verdict::Approve, count(3, true), None, 2), Settled::Pass);
  }

  #[test]
  fn a_rejection_reaches_the_cap_only_when_it_counts() {
    assert_eq!(settle(Verdict::Reject, count(3, true), None, 0), Settled::Fail);
    assert_eq!(settle(Verdict::Reject, count(4, true), None, 0), Settled::Cap);
    assert_eq!(settle(Verdict::Reject, count(4, false), None, 0), Settled::Fail);
    assert_eq!((count(4, false).after(), count(4, true).after()), (4, 5));
  }

  #[test]
  fn an_escalation_settles_as_one_whatever_the_count() {
    assert_eq!(settle(Verdict::Escalate, count(0, true), None, 2), Settled::Escalate);
  }

  #[test]
  fn a_check_takes_approve_or_reject_and_a_review_also_escalate() {
    use crate::gates::outcome::Answer;
    assert_eq!(verdict_of(Answer::Reject(String::from("no")), false).unwrap(), (Verdict::Reject, String::from("no")));
    assert_eq!(verdict_of(Answer::Escalate(String::from("ask")), true).unwrap(), (Verdict::Escalate, String::from("ask")));
    assert_eq!(verdict_of(Answer::Escalate(String::from("ask")), false).unwrap_err().to_string(), "a check gate takes approve or reject");
  }

  fn idle() -> Facts<'static> {
    Facts {
      running: false,
      held: false,
      paused: false,
      complete: false,
      unmet: None,
      stopped: None,
      ready: Ready::Check,
    }
  }

  #[test]
  fn an_idle_step_is_ready_for_its_own_gate() {
    assert_eq!(decide(idle()), Decision::Ready(Ready::Check));
    assert_eq!(decide(Facts { ready: Ready::Review, ..idle() }), Decision::Ready(Ready::Review));
  }

  #[test]
  fn each_stop_wins_in_the_order_the_readme_states() {
    let failed = Stopped::Failed { why: String::from("exit 1") };
    let all = |from: usize| Facts {
      running: from < 3,
      complete: from < 4,
      held: from < 5,
      paused: from < 6,
      unmet: (from < 7).then(|| String::from("entry b needs a")),
      stopped: Some(&failed),
      ready: Ready::Review,
    };

    assert_eq!(decide(all(2)), Decision::InFlight);
    assert_eq!(decide(all(3)), Decision::Stop(Stop::Complete));
    assert_eq!(decide(all(4)), Decision::Stop(Stop::Held));
    assert_eq!(decide(all(5)), Decision::Stop(Stop::Paused));
    assert_eq!(decide(all(6)), Decision::Stop(Stop::Unmet(String::from("entry b needs a"))));
    assert_eq!(decide(all(7)), Decision::Stop(Stop::Failed(String::from("exit 1"))));
  }

  #[test]
  fn each_step_stop_names_who_answers_it() {
    let why = String::from("why");
    let cases = [
      (Stopped::Failed { why: why.clone() }, Stop::Failed(why.clone()), (true, false)),
      (Stopped::Rejected { by_user: true }, Stop::Rejected { by_user: true }, (true, false)),
      (Stopped::SignOff, Stop::Asks, (false, true)),
      (Stopped::Escalated { reason: why.clone() }, Stop::Stuck(why.clone()), (true, false)),
      (Stopped::Capped { why: why.clone() }, Stop::Stuck(why), (true, false)),
    ];

    for (stopped, stop, answers) in cases {
      assert_eq!((stop.agent(), stop.asks()), answers);
      assert_eq!(decide(Facts { stopped: Some(&stopped), ..idle() }), Decision::Stop(stop));
    }
  }
}

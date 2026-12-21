use crate::progression::machine::Stop;
use saga_format::stream::Press;

#[derive(Default)]
pub(crate) struct Presses {
  kept: Option<Press>,
  acted: bool,
}

impl Presses {
  pub(crate) fn read_if(&mut self, press: Press, drives: impl Fn(&str) -> bool) {
    if press.saga().is_none_or(drives) {
      self.read(press);
    }
  }

  pub(crate) fn forget_unless(&mut self, drives: impl Fn(&str) -> bool) {
    if self.kept.as_ref().and_then(Press::saga).is_some_and(|saga| !drives(saga)) {
      self.kept = None;
      self.acted = false;
    }
  }

  pub(crate) fn read(&mut self, press: Press) {
    if press.acted() || !self.acted {
      self.acted |= press.acted();
      self.kept = Some(press);
    }
  }

  pub(crate) fn acted(&self) -> bool {
    self.acted
  }

  pub(crate) fn take(&mut self) -> Option<Press> {
    self.acted = false;
    self.kept.take()
  }
}

pub(crate) fn exits_at_first_look(first: bool, presses: &Presses, started: usize, elsewhere: bool, ran: &[(&[String], &Stop)]) -> bool {
  let complete = ran.len() == started && ran.iter().all(|(passes, stop)| passes.is_empty() && **stop == Stop::Complete);
  first && !presses.acted() && (started > 0 || elsewhere) && complete
}

pub(crate) fn woke(passes: &[String], stop: &Stop) -> bool {
  stop.agent() || (*stop == Stop::Complete && !passes.is_empty())
}

pub(crate) fn fingerprint<'a>(blocks: impl Iterator<Item = (&'a str, &'a str, &'a [String], &'a Stop)>) -> String {
  blocks.map(|(name, mark, passes, stop)| format!("{name}\n{mark}\n{passes:?}\n{stop:?}")).collect::<Vec<_>>().join("\n\n")
}

pub(crate) fn already_reported(acted: bool, last: Option<&str>, now: &str) -> bool {
  !acted && last == Some(now)
}

pub(crate) fn wakes(woke: bool, presses: &Presses) -> bool {
  woke || presses.acted()
}

#[derive(PartialEq, Debug)]
pub(crate) enum Form {
  Refused,
  Complete { named: bool },
  Saga,
  Stopped,
}

impl Form {
  pub(crate) fn of(passes: &[String], stop: &Stop) -> Form {
    match stop {
      Stop::ConfigChanged(_) => Form::Refused,
      Stop::Complete => Form::Complete { named: !passes.is_empty() },
      stop if stop.agent() => Form::Stopped,
      _ => Form::Saga,
    }
  }

  pub(crate) fn code(&self) -> i32 {
    match self {
      Form::Refused | Form::Stopped => 2,
      Form::Complete { .. } | Form::Saga => 0,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn press(outcome: &str, title: &str) -> Press {
    Press::new(1, ["saga", "q-1", "sign-off", title, "accept", outcome])
  }

  fn read(lines: &[(&str, &str)]) -> Presses {
    let mut presses = Presses::default();
    lines.iter().for_each(|(outcome, title)| presses.read(press(outcome, title)));
    presses
  }

  #[test]
  fn a_press_on_a_saga_the_driver_does_not_drive_is_read_past() {
    let mut presses = Presses::default();
    presses.read_if(press("acted", "plan: step 1. Sign it"), |saga| saga != "plan");
    assert!(!presses.acted());
    presses.read_if(press("acted", "mine: step 1. Sign it"), |saga| saga != "plan");
    assert!(presses.acted());
  }

  #[test]
  fn a_kept_press_on_a_saga_claimed_away_since_wakes_nothing() {
    let mut presses = Presses::default();
    presses.read_if(press("acted", "plan: step 1. Sign it"), |_| true);

    presses.forget_unless(|saga| saga != "plan");

    assert!(!presses.acted());
    assert!(presses.take().is_none());
  }

  #[test]
  fn a_press_naming_no_saga_is_read_by_every_driver() {
    let mut presses = Presses::default();
    presses.read_if(press("acted", "Sign it"), |_| false);
    assert!(presses.acted());
  }

  #[test]
  fn a_stop_already_reported_to_the_session_does_not_wake_it_again() {
    let stop = Stop::Complete;
    let now = fingerprint([("work", "1 4", &[][..], &stop)].into_iter());
    assert!(already_reported(false, Some(&now), &now));
    assert!(!already_reported(false, None, &now));
    assert!(!already_reported(false, Some("other"), &now));
    assert!(!already_reported(true, Some(&now), &now));
  }

  #[test]
  fn the_fingerprint_changes_with_each_event_the_saga_records() {
    let stop = Stop::Rejected;
    assert_ne!(fingerprint([("work", "1 4", &[][..], &stop)].into_iter()), fingerprint([("work", "1 6", &[][..], &stop)].into_iter()));
    assert_ne!(fingerprint([("work", "1 4", &[][..], &stop)].into_iter()), fingerprint([("work", "2 4", &[][..], &stop)].into_iter()));
  }

  #[test]
  fn the_fingerprint_changes_with_the_passes_or_the_saga() {
    let stop = Stop::Complete;
    let passes = vec!["passed step 1".to_string()];
    let bare = fingerprint([("work", "1 4", &[][..], &stop)].into_iter());
    assert_ne!(bare, fingerprint([("work", "1 4", passes.as_slice(), &stop)].into_iter()));
    assert_ne!(bare, fingerprint([("plan", "1 4", &[][..], &stop)].into_iter()));
  }

  #[test]
  fn the_last_acted_press_is_kept_over_a_later_stale_one() {
    let mut presses = read(&[("acted", "First"), ("acted", "Second"), ("stale", "Third")]);

    assert!(presses.acted());
    assert_eq!(presses.take().map(|press| press.title), Some(String::from("Second")));
  }

  #[test]
  fn without_an_acted_press_the_last_of_any_outcome_is_kept() {
    let mut presses = read(&[("stale", "First"), ("dismissed", "Second")]);

    assert!(!presses.acted());
    assert_eq!(presses.take().map(|press| press.title), Some(String::from("Second")));
  }

  #[test]
  fn taking_the_press_clears_it() {
    let mut presses = read(&[("acted", "First")]);
    presses.take();

    assert!(!presses.acted());
    assert!(presses.take().is_none());
  }

  const NONE: &[String] = &[];

  #[test]
  fn the_first_look_exits_when_every_saga_is_complete_and_no_press_acted() {
    assert!(exits_at_first_look(true, &read(&[("stale", "First")]), 2, false, &[(NONE, &Stop::Complete), (NONE, &Stop::Complete)]));
  }

  #[test]
  fn an_acted_press_outranks_the_first_look_exit() {
    assert!(!exits_at_first_look(true, &read(&[("acted", "First")]), 1, false, &[(NONE, &Stop::Complete)]));
  }

  #[test]
  fn the_first_look_stays_while_a_saga_is_not_complete_or_none_is_started() {
    let none = Presses::default();

    assert!(!exits_at_first_look(true, &none, 2, false, &[(NONE, &Stop::Complete), (NONE, &Stop::User)]));
    assert!(!exits_at_first_look(true, &none, 2, false, &[(NONE, &Stop::Complete)]));
    assert!(!exits_at_first_look(true, &none, 0, false, &[]));
    assert!(exits_at_first_look(true, &none, 0, true, &[]));
    assert!(!exits_at_first_look(false, &none, 1, false, &[(NONE, &Stop::Complete)]));
  }

  #[test]
  fn a_saga_completed_by_its_own_run_at_the_first_look_does_not_exit_it() {
    let passes = [String::from("passed step 1")];

    assert!(!exits_at_first_look(true, &Presses::default(), 1, false, &[(&passes, &Stop::Complete)]));
  }

  #[test]
  fn an_agent_stop_wakes_and_a_user_stop_does_not() {
    assert!(woke(&[], &Stop::Failed(String::from("exit 1"))));
    assert!(!woke(&[], &Stop::User));
  }

  #[test]
  fn completion_wakes_only_after_passes_of_its_own() {
    assert!(woke(&[String::from("passed step 1")], &Stop::Complete));
    assert!(!woke(&[], &Stop::Complete));
  }

  #[test]
  fn an_acted_press_alone_wakes_and_a_stale_one_does_not() {
    assert!(wakes(false, &read(&[("acted", "First")])));
    assert!(!wakes(false, &read(&[("stale", "First")])));
    assert!(wakes(true, &Presses::default()));
  }

  #[test]
  fn a_config_change_is_refused_with_exit_2() {
    let form = Form::of(&[], &Stop::ConfigChanged(String::from("changed")));

    assert_eq!((form.code(), form), (2, Form::Refused));
  }

  #[test]
  fn completion_is_named_only_after_passes_and_exits_0() {
    let passes = [String::from("passed step 1")];

    assert_eq!(Form::of(&passes, &Stop::Complete), Form::Complete { named: true });
    assert_eq!(Form::of(&[], &Stop::Complete), Form::Complete { named: false });
    assert_eq!(Form::Complete { named: true }.code(), 0);
  }

  #[test]
  fn an_agent_stop_prints_the_stop_message_with_exit_2() {
    assert_eq!(Form::of(&[], &Stop::Failed(String::from("exit 1"))), Form::Stopped);
    assert_eq!(Form::of(&[], &Stop::Rejected), Form::Stopped);
    assert_eq!(Form::Stopped.code(), 2);
  }

  #[test]
  fn a_user_stop_prints_the_saga_with_exit_0() {
    for stop in [Stop::Held, Stop::User, Stop::Escalated(String::from("why")), Stop::Waiting] {
      assert_eq!(Form::of(&[], &stop), Form::Saga);
    }
    assert_eq!(Form::Saga.code(), 0);
  }
}

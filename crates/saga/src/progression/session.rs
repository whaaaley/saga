use crate::progression::machine::Stop;
use saga_format::stream::Press;

#[derive(Default)]
pub(crate) struct Presses {
  kept: Option<Press>,
  acted: bool,
}

impl Presses {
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

pub(crate) fn exits_at_first_look(first: bool, presses: &Presses, complete: &[bool]) -> bool {
  first && !presses.acted() && !complete.is_empty() && complete.iter().all(|done| *done)
}

pub(crate) fn woke(passes: &[String], stop: &Stop) -> bool {
  stop.agent() || (*stop == Stop::Complete && !passes.is_empty())
}

pub(crate) fn wakes(woke: bool, presses: &Presses) -> bool {
  woke || presses.acted()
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

  #[test]
  fn the_first_look_exits_when_every_saga_is_complete_and_no_press_acted() {
    assert!(exits_at_first_look(true, &read(&[("stale", "First")]), &[true, true]));
  }

  #[test]
  fn an_acted_press_outranks_the_first_look_exit() {
    assert!(!exits_at_first_look(true, &read(&[("acted", "First")]), &[true]));
  }

  #[test]
  fn the_first_look_stays_while_a_saga_is_not_complete_or_none_is_started() {
    let none = Presses::default();

    assert!(!exits_at_first_look(true, &none, &[true, false]));
    assert!(!exits_at_first_look(true, &none, &[]));
    assert!(!exits_at_first_look(false, &none, &[true]));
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
}

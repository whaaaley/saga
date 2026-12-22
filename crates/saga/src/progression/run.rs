use crate::progression::next::{Decision, Ready, Stop};
use std::collections::VecDeque;

#[derive(Default, Debug, PartialEq)]
pub(crate) struct Acted {
  pub(crate) told: Vec<String>,
  pub(crate) passed: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Step {
  Told(String),
  Passed(String),
  Refused(Stop),
  Stopped(Stop),
}

pub(crate) trait Driver {
  fn decide(&mut self) -> anyhow::Result<Decision>;
  fn wait(&mut self);
  fn act(&mut self, ready: Ready) -> anyhow::Result<Acted>;
  fn answer(&mut self) -> anyhow::Result<Option<Acted>>;
  fn lift(&mut self) -> anyhow::Result<()>;
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Mode {
  Named,
  Alone,
  Driving,
}

pub(crate) struct Run<'a, D: Driver> {
  driver: &'a mut D,
  mode: Mode,
  first: bool,
  queued: VecDeque<Step>,
  done: bool,
}

impl<'a, D: Driver> Run<'a, D> {
  pub(crate) fn new(driver: &'a mut D, mode: Mode) -> Self {
    Run {
      driver,
      mode,
      first: true,
      queued: VecDeque::new(),
      done: false,
    }
  }

  fn queue(&mut self, acted: Acted) {
    self.queued.extend(acted.told.into_iter().map(Step::Told));
    self.queued.extend(acted.passed.into_iter().map(Step::Passed));
  }

  fn advance(&mut self) -> anyhow::Result<()> {
    let decision = self.driver.decide()?;
    let first = std::mem::replace(&mut self.first, false);
    match decision {
      Decision::Stop(stop @ Stop::Unmet(_)) => self.queued.push_back(Step::Stopped(stop)),
      Decision::Stop(stop) if first && stop.agent() && self.mode != Mode::Driving => {
        if let Some(acted) = self.driver.answer()? {
          self.queue(acted);
        }
      }
      Decision::Stop(Stop::Paused) if first && self.mode == Mode::Named => self.driver.lift()?,
      Decision::Stop(stop) if first && stop.asks().is_some() && self.mode == Mode::Named => self.queued.push_back(Step::Refused(stop)),
      Decision::Stop(stop) => self.queued.push_back(Step::Stopped(stop)),
      Decision::InFlight => self.driver.wait(),
      Decision::Ready(ready) => {
        let acted = self.driver.act(ready)?;
        self.queue(acted);
      }
    }
    Ok(())
  }
}

impl<D: Driver> Iterator for Run<'_, D> {
  type Item = anyhow::Result<Step>;

  fn next(&mut self) -> Option<Self::Item> {
    loop {
      if let Some(step) = self.queued.pop_front() {
        self.done |= matches!(step, Step::Stopped(_) | Step::Refused(_));
        return Some(Ok(step));
      }
      if self.done {
        return None;
      }
      if let Err(error) = self.advance() {
        self.done = true;
        return Some(Err(error));
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::progression::types::Kind;

  struct Scripted {
    decisions: VecDeque<Decision>,
    acts: Vec<String>,
  }

  impl Scripted {
    fn new(decisions: Vec<Decision>) -> Scripted {
      Scripted {
        decisions: decisions.into(),
        acts: Vec::new(),
      }
    }
  }

  impl Driver for Scripted {
    fn decide(&mut self) -> anyhow::Result<Decision> {
      self.decisions.pop_front().ok_or_else(|| anyhow::Error::msg("decided past the script"))
    }
    fn wait(&mut self) {
      self.acts.push(String::from("wait"));
    }
    fn act(&mut self, ready: Ready) -> anyhow::Result<Acted> {
      self.acts.push(format!("{:?}", ready));
      Ok(Acted {
        told: vec![format!("told {:?}", ready)],
        passed: vec![format!("passed {:?}", ready)],
      })
    }
    fn answer(&mut self) -> anyhow::Result<Option<Acted>> {
      self.acts.push(String::from("answer"));
      Ok(None)
    }
    fn lift(&mut self) -> anyhow::Result<()> {
      self.acts.push(String::from("lift"));
      Ok(())
    }
  }

  fn run(driver: &mut Scripted, mode: Mode) -> Vec<Step> {
    let steps = Run::new(driver, mode).collect::<anyhow::Result<Vec<_>>>().unwrap();
    steps.into_iter().filter(|step| matches!(step, Step::Stopped(_) | Step::Refused(_))).collect()
  }

  fn failed() -> Decision {
    Decision::Stop(Stop::Failed(String::from("exit 1")))
  }

  fn stopped() -> Vec<Step> {
    vec![Step::Stopped(Stop::Failed(String::from("exit 1")))]
  }

  #[test]
  fn a_run_goes_on_through_each_ready_gate_until_a_stop() {
    let asks = Stop::Asks(Kind::SignOff);
    let mut driver = Scripted::new(vec![Decision::Ready(Ready::Check), Decision::InFlight, Decision::Ready(Ready::Review), Decision::Stop(asks.clone())]);

    assert_eq!(run(&mut driver, Mode::Named), [Step::Stopped(asks)]);
    assert_eq!(driver.acts, ["Check", "wait", "Review"]);
  }

  #[test]
  fn a_run_the_agent_starts_answers_only_the_stop_it_finds() {
    for mode in [Mode::Named, Mode::Alone] {
      let mut driver = Scripted::new(vec![failed(), failed()]);

      assert_eq!(run(&mut driver, mode), stopped());
      assert_eq!(driver.acts, ["answer"]);
    }
  }

  #[test]
  fn a_need_that_has_not_passed_stops_every_run_and_is_never_answered() {
    let unmet = || Stop::Unmet(String::from("entry b needs a, which has not passed"));
    for mode in [Mode::Named, Mode::Alone, Mode::Driving] {
      let mut driver = Scripted::new(vec![Decision::Stop(unmet())]);

      assert_eq!(run(&mut driver, mode), [Step::Stopped(unmet())]);
      assert!(driver.acts.is_empty(), "{:?}", driver.acts);
    }
  }

  #[test]
  fn a_stop_that_comes_up_while_a_run_waits_is_shown_rather_than_answered() {
    let mut driver = Scripted::new(vec![Decision::InFlight, failed()]);

    assert_eq!(run(&mut driver, Mode::Named), stopped());
    assert_eq!(driver.acts, ["wait"]);
  }

  #[test]
  fn a_session_driver_answers_nothing_and_lifts_nothing() {
    for stop in [failed(), Decision::Stop(Stop::Paused)] {
      let mut driver = Scripted::new(vec![stop]);

      run(&mut driver, Mode::Driving);

      assert!(driver.acts.is_empty());
    }
  }

  #[test]
  fn only_a_named_run_lifts_a_pause_and_it_shows_the_stop_under_it() {
    let mut named = Scripted::new(vec![Decision::Stop(Stop::Paused), failed()]);
    let mut bare = Scripted::new(vec![Decision::Stop(Stop::Paused)]);

    assert_eq!(run(&mut named, Mode::Named), stopped());
    assert_eq!(named.acts, ["lift"]);
    assert_eq!(run(&mut bare, Mode::Alone), [Step::Stopped(Stop::Paused)]);
    assert!(bare.acts.is_empty());
  }

  #[test]
  fn only_a_named_run_is_refused_at_a_question_already_waiting() {
    let asks = || Decision::Stop(Stop::Asks(Kind::Begin));

    assert_eq!(run(&mut Scripted::new(vec![asks()]), Mode::Named), [Step::Refused(Stop::Asks(Kind::Begin))]);
    assert_eq!(run(&mut Scripted::new(vec![asks()]), Mode::Alone), [Step::Stopped(Stop::Asks(Kind::Begin))]);
  }

  #[test]
  fn each_pass_is_yielded_as_its_gate_acts_before_the_next_decision() {
    let mut driver = Scripted::new(vec![Decision::Ready(Ready::Check), Decision::Stop(Stop::Complete)]);
    let mut run = Run::new(&mut driver, Mode::Alone);

    assert_eq!(run.next().unwrap().unwrap(), Step::Told(String::from("told Check")));
    assert_eq!(run.next().unwrap().unwrap(), Step::Passed(String::from("passed Check")));
    assert_eq!(run.next().unwrap().unwrap(), Step::Stopped(Stop::Complete));
    assert!(run.next().is_none());
  }

  #[test]
  fn an_error_ends_the_iteration() {
    let mut driver = Scripted::new(vec![]);
    let mut run = Run::new(&mut driver, Mode::Alone);

    assert!(run.next().unwrap().is_err());
    assert!(run.next().is_none());
  }
}

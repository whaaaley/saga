use crate::progression::next::{Decision, Ready, Stop};
use std::collections::VecDeque;

pub(crate) fn nothing_to_retry(step: Option<usize>) -> String {
  format!("step {} has no failed check to retry", step.map_or(1, |step| step + 1))
}

#[derive(Default, Debug, PartialEq)]
pub(crate) struct Acted {
  pub(crate) told: Vec<String>,
  pub(crate) passed: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Step {
  Told(String),
  Passed(String),
  Stopped(Stop),
}

pub(crate) trait Driver {
  fn decide(&mut self) -> anyhow::Result<Decision>;
  fn wait(&mut self);
  fn act(&mut self, ready: Ready) -> anyhow::Result<Acted>;
  fn step(&self) -> Option<usize>;
}

pub(crate) struct Run<'a, D: Driver> {
  driver: &'a mut D,
  retrying: Option<usize>,
  queued: VecDeque<Step>,
  done: bool,
}

impl<'a, D: Driver> Run<'a, D> {
  pub(crate) fn new(driver: &'a mut D, retrying: Option<usize>) -> Self {
    Run {
      driver,
      retrying,
      queued: VecDeque::new(),
      done: false,
    }
  }

  fn acted(&mut self, ready: Ready) -> anyhow::Result<()> {
    let acted = self.driver.act(ready)?;
    self.queued.extend(acted.told.into_iter().map(Step::Told));
    self.queued.extend(acted.passed.into_iter().map(Step::Passed));
    Ok(())
  }

  fn advance(&mut self) -> anyhow::Result<()> {
    match self.driver.decide()? {
      Decision::Stop(Stop::Failed(_)) if self.retrying.is_some() && self.retrying == self.driver.step() => {
        self.retrying = None;
        self.acted(Ready::Check)
      }
      Decision::Stop(Stop::Waiting) => {
        self.queued.push_back(Step::Stopped(Stop::Waiting));
        Ok(())
      }
      _ if self.retrying.is_some() => Err(anyhow::Error::msg(nothing_to_retry(self.driver.step()))),
      Decision::Stop(stop) => {
        self.queued.push_back(Step::Stopped(stop));
        Ok(())
      }
      Decision::InFlight => {
        self.driver.wait();
        Ok(())
      }
      Decision::Ready(ready) => self.acted(ready),
    }
  }
}

impl<D: Driver> Iterator for Run<'_, D> {
  type Item = anyhow::Result<Step>;

  fn next(&mut self) -> Option<Self::Item> {
    loop {
      if let Some(step) = self.queued.pop_front() {
        self.done |= matches!(step, Step::Stopped(_));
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
  use std::collections::VecDeque;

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
    fn step(&self) -> Option<usize> {
      Some(1)
    }
  }

  fn run(driver: &mut Scripted, retrying: Option<usize>) -> anyhow::Result<(Vec<String>, Stop)> {
    let steps = Run::new(driver, retrying).collect::<anyhow::Result<Vec<_>>>()?;
    let passes = steps.iter().filter_map(|step| if let Step::Passed(pass) = step { Some(pass.clone()) } else { None }).collect();
    let stop = steps.into_iter().find_map(|step| if let Step::Stopped(stop) = step { Some(stop) } else { None });
    Ok((passes, stop.expect("a run ends on a stop")))
  }

  fn failed() -> Decision {
    Decision::Stop(Stop::Failed(String::from("exit 1")))
  }

  #[test]
  fn a_run_goes_on_through_each_ready_gate_until_a_stop() {
    let mut driver = Scripted::new(vec![
      Decision::Ready(Ready::Check),
      Decision::InFlight,
      Decision::Ready(Ready::Review),
      Decision::Ready(Ready::Hold),
      Decision::Stop(Stop::User),
    ]);

    let (passes, stop) = run(&mut driver, None).unwrap();

    assert_eq!(passes, ["passed Check", "passed Review", "passed Hold"]);
    assert_eq!(stop, Stop::User);
    assert_eq!(driver.acts, ["Check", "wait", "Review", "Hold"]);
  }

  #[test]
  fn a_failed_check_stops_a_run_without_running_it_again() {
    let mut driver = Scripted::new(vec![failed()]);

    let (passes, stop) = run(&mut driver, None).unwrap();

    assert!(passes.is_empty() && driver.acts.is_empty());
    assert_eq!(stop, Stop::Failed(String::from("exit 1")));
  }

  #[test]
  fn a_retry_reruns_the_failed_check_once() {
    let mut driver = Scripted::new(vec![failed(), failed()]);

    let (passes, stop) = run(&mut driver, Some(1)).unwrap();

    assert_eq!(passes, ["passed Check"]);
    assert_eq!(stop, Stop::Failed(String::from("exit 1")));
  }

  #[test]
  fn a_retry_whose_failure_was_answered_meanwhile_acts_on_nothing() {
    let mut driver = Scripted::new(vec![Decision::Ready(Ready::Review)]);

    assert_eq!(run(&mut driver, Some(1)).unwrap_err().to_string(), "step 2 has no failed check to retry");
    assert!(driver.acts.is_empty());
  }

  #[test]
  fn a_retry_of_a_step_no_longer_failing_acts_on_nothing() {
    let mut driver = Scripted::new(vec![failed()]);

    assert_eq!(run(&mut driver, Some(2)).unwrap_err().to_string(), "step 2 has no failed check to retry");
    assert!(driver.acts.is_empty());
  }

  #[test]
  fn a_driver_error_ends_the_run() {
    assert!(run(&mut Scripted::new(vec![]), None).is_err());
  }

  #[test]
  fn a_retry_of_a_saga_waiting_for_begin_stops_on_the_wait() {
    let mut driver = Scripted::new(vec![Decision::Stop(Stop::Waiting)]);

    assert_eq!(run(&mut driver, Some(1)).unwrap().1, Stop::Waiting);
  }

  #[test]
  fn each_pass_is_yielded_as_its_gate_acts_before_the_next_decision() {
    let mut driver = Scripted::new(vec![Decision::Ready(Ready::Check), Decision::Stop(Stop::User)]);
    let mut run = Run::new(&mut driver, None);

    assert_eq!(run.next().unwrap().unwrap(), Step::Told(String::from("told Check")));
    assert_eq!(run.next().unwrap().unwrap(), Step::Passed(String::from("passed Check")));
    assert_eq!(run.next().unwrap().unwrap(), Step::Stopped(Stop::User));
    assert!(run.next().is_none());
  }

  #[test]
  fn an_error_ends_the_iteration() {
    let mut driver = Scripted::new(vec![]);
    let mut run = Run::new(&mut driver, None);

    assert!(run.next().unwrap().is_err());
    assert!(run.next().is_none());
  }
}

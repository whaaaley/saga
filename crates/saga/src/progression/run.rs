use crate::progression::next::{Decision, Ready, Stop};

pub(crate) fn nothing_to_retry(step: Option<usize>) -> String {
  format!("step {} has no failed check to retry", step.map_or(1, |step| step + 1))
}

pub(crate) trait Driver {
  fn decide(&mut self) -> anyhow::Result<Decision>;
  fn wait(&mut self);
  fn act(&mut self, ready: Ready) -> anyhow::Result<Vec<String>>;
  fn step(&self) -> Option<usize>;
}

pub(crate) fn run(driver: &mut impl Driver, mut retrying: Option<usize>) -> anyhow::Result<(Vec<String>, Stop)> {
  let mut passes = Vec::new();
  loop {
    match driver.decide()? {
      Decision::Stop(Stop::Failed(_)) if retrying.is_some() && retrying == driver.step() => {
        retrying = None;
        passes.extend(driver.act(Ready::Check)?);
      }
      Decision::Stop(Stop::Waiting) => return Ok((passes, Stop::Waiting)),
      _ if retrying.is_some() => return Err(anyhow::Error::msg(nothing_to_retry(driver.step()))),
      Decision::Stop(stop) => return Ok((passes, stop)),
      Decision::InFlight => driver.wait(),
      Decision::Ready(ready) => passes.extend(driver.act(ready)?),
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
    fn act(&mut self, ready: Ready) -> anyhow::Result<Vec<String>> {
      self.acts.push(format!("{:?}", ready));
      Ok(vec![format!("passed {:?}", ready)])
    }
    fn step(&self) -> Option<usize> {
      Some(1)
    }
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
}

use crate::progression::next::Next;

#[derive(Debug, PartialEq)]
pub(crate) enum Stop {
  Failed(String),
  Rejected,
  Config(String),
  User,
  Complete,
}

impl Stop {
  pub(crate) fn agent(&self) -> bool {
    matches!(self, Stop::Failed(_) | Stop::Rejected)
  }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Decision {
  Stop(Stop),
  Config,
  InFlight,
  Review,
  Hold,
  Run(Option<String>),
}

pub(crate) fn decision(next: Next, complete: bool, failed: Option<String>) -> Decision {
  match next {
    Next::Complete if complete => Decision::Stop(Stop::Complete),
    Next::Waiting | Next::Complete => Decision::Stop(Stop::User),
    Next::Open(_) => Decision::Stop(Stop::Rejected),
    Next::ConfigChanged => Decision::Config,
    Next::Running => Decision::InFlight,
    Next::Review => Decision::Review,
    Next::Hold => Decision::Hold,
    Next::Run => Decision::Run(failed),
  }
}

pub(crate) trait Driver {
  fn decide(&mut self) -> anyhow::Result<Decision>;
  fn config(&mut self) -> String;
  fn wait(&mut self);
  fn review(&mut self) -> anyhow::Result<Vec<String>>;
  fn hold(&mut self) -> anyhow::Result<()>;
  fn check(&mut self) -> anyhow::Result<Vec<String>>;
}

pub(crate) fn run(driver: &mut impl Driver, mut retrying: bool) -> anyhow::Result<(Vec<String>, Stop)> {
  let mut passes = Vec::new();
  loop {
    match driver.decide()? {
      Decision::Stop(stop) => return Ok((passes, stop)),
      Decision::Config => return Ok((passes, Stop::Config(driver.config()))),
      Decision::InFlight => driver.wait(),
      Decision::Review => passes.extend(driver.review()?),
      Decision::Hold => driver.hold()?,
      Decision::Run(Some(why)) if !retrying => return Ok((passes, Stop::Failed(why))),
      Decision::Run(_) => {
        retrying = false;
        passes.extend(driver.check()?);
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
    acts: Vec<&'static str>,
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
    fn config(&mut self) -> String {
      self.acts.push("config");
      String::from("changed")
    }
    fn wait(&mut self) {
      self.acts.push("wait");
    }
    fn review(&mut self) -> anyhow::Result<Vec<String>> {
      self.acts.push("review");
      Ok(vec![String::from("reviewed")])
    }
    fn hold(&mut self) -> anyhow::Result<()> {
      self.acts.push("hold");
      Ok(())
    }
    fn check(&mut self) -> anyhow::Result<Vec<String>> {
      self.acts.push("check");
      Ok(vec![String::from("checked")])
    }
  }

  #[test]
  fn a_run_goes_on_through_each_gate_until_a_stop() {
    let mut driver = Scripted::new(vec![Decision::Run(None), Decision::InFlight, Decision::Review, Decision::Hold, Decision::Stop(Stop::User)]);

    let (passes, stop) = run(&mut driver, false).unwrap();

    assert_eq!(passes, ["checked", "reviewed"]);
    assert_eq!(stop, Stop::User);
    assert_eq!(driver.acts, ["check", "wait", "review", "hold"]);
  }

  #[test]
  fn a_failed_check_stops_a_run_without_running_it_again() {
    let mut driver = Scripted::new(vec![Decision::Run(Some(String::from("exit 1")))]);

    let (passes, stop) = run(&mut driver, false).unwrap();

    assert!(passes.is_empty());
    assert_eq!(stop, Stop::Failed(String::from("exit 1")));
    assert!(driver.acts.is_empty());
  }

  #[test]
  fn a_retry_reruns_the_failed_check_once() {
    let failed = || Decision::Run(Some(String::from("exit 1")));
    let mut driver = Scripted::new(vec![failed(), failed()]);

    let (passes, stop) = run(&mut driver, true).unwrap();

    assert_eq!(passes, ["checked"]);
    assert_eq!(stop, Stop::Failed(String::from("exit 1")));
  }

  #[test]
  fn a_config_change_stops_with_its_reason() {
    let mut driver = Scripted::new(vec![Decision::Config]);

    let (_, stop) = run(&mut driver, false).unwrap();

    assert_eq!(stop, Stop::Config(String::from("changed")));
  }

  #[test]
  fn each_next_maps_to_its_decision() {
    assert_eq!(decision(Next::Complete, true, None), Decision::Stop(Stop::Complete));
    assert_eq!(decision(Next::Complete, false, None), Decision::Stop(Stop::User));
    assert_eq!(decision(Next::Waiting, false, None), Decision::Stop(Stop::User));
    assert_eq!(decision(Next::Open(2), false, None), Decision::Stop(Stop::Rejected));
    assert_eq!(decision(Next::ConfigChanged, false, None), Decision::Config);
    assert_eq!(decision(Next::Running, false, None), Decision::InFlight);
    assert_eq!(decision(Next::Review, false, None), Decision::Review);
    assert_eq!(decision(Next::Hold, false, None), Decision::Hold);
    assert_eq!(decision(Next::Run, false, Some(String::from("x"))), Decision::Run(Some(String::from("x"))));
  }

  #[test]
  fn only_failures_and_rejections_are_the_agents_to_answer() {
    assert!(Stop::Failed(String::new()).agent() && Stop::Rejected.agent());
    assert!(!Stop::User.agent() && !Stop::Complete.agent() && !Stop::Config(String::new()).agent());
  }

  #[test]
  fn a_driver_error_ends_the_run() {
    let mut driver = Scripted::new(vec![]);

    assert!(run(&mut driver, false).is_err());
  }
}

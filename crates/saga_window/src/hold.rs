use crate::parse::{Run, View};
use crate::tabs::Lifecycle;

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Hold {
  Stop(Option<String>),
  Stopping(String),
  Resume,
}

pub(crate) fn offered(view: Option<&View>) -> Option<Hold> {
  let Some(View::Saga { current: Some(current), state, .. }) = view else { return None };
  match state {
    Lifecycle::Complete | Lifecycle::User => None,
    Lifecycle::Paused | Lifecycle::Held => Some(Hold::Resume),
    Lifecycle::Agent => Some(Hold::Stop(None)),
    Lifecycle::Running => {
      let running = current.running.as_deref().unwrap_or_default();
      let gate = ["check", "review", "build"].into_iter().find(|gate| running.split(' ').next() == Some(gate)).map(String::from);
      Some(match gate {
        Some(gate) if running.contains("(stops after it") => Hold::Stopping(gate),
        gate => Hold::Stop(gate),
      })
    }
  }
}

impl Hold {
  pub(crate) fn label(&self) -> String {
    match self {
      Hold::Stop(None) => String::from("Stop"),
      Hold::Stop(Some(gate)) => format!("Stop after this {}", gate),
      Hold::Stopping(gate) => format!("Stopping after this {}", gate),
      Hold::Resume => String::from("Resume"),
    }
  }

  pub(crate) fn command(&self, saga: &str) -> Vec<String> {
    let words: &[&str] = match self {
      Hold::Stop(_) => &["stop", "--hold", "--saga", saga],
      Hold::Stopping(_) | Hold::Resume => &["resume", "--saga", saga],
    };
    words.iter().copied().map(String::from).collect()
  }

  pub(crate) fn carries_on(&self) -> bool {
    *self == Hold::Resume
  }
}

pub(crate) const NOBODY_LISTENS: &str = "No agent is waiting to go on. Tell yours to run saga go.";

pub(crate) fn nobody_listens(result: &Run) -> bool {
  matches!(result, Run::Exited { code: 0, stdout, .. } if stdout.lines().any(|line| line.starts_with("no agent is waiting")))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

  fn shown(heading: &str) -> Option<Hold> {
    offered(Some(&fixtures::polled(fixtures::AT_2, &format!("Saga: {heading}\nprompt: Review it\ncheck: file a.txt\nnext: work\n"))))
  }

  fn says(heading: &str) -> Option<String> {
    shown(heading).map(|hold| hold.label())
  }

  #[test]
  fn a_going_saga_offers_a_stop_that_says_what_finishes_first() {
    let agent = "stopped at step 2 of 3, for the agent\nstop: check failed: exit status: 1, expected 0";
    assert_eq!(says(agent).as_deref(), Some("Stop"));
    assert_eq!(says("running step 2 of 3").as_deref(), Some("Stop"));
    for gate in ["check", "review", "build"] {
      assert_eq!(says(&format!("running step 2 of 3\nrunning: {gate}")), Some(format!("Stop after this {gate}")));
      assert_eq!(says(&format!("running step 2 of 3\nrunning: {gate} (stops after it, by the user)")), Some(format!("Stopping after this {gate}")));
    }
  }

  #[test]
  fn a_stopped_or_paused_saga_offers_resume_and_one_that_waits_for_the_user_nothing() {
    assert_eq!(shown("stopped by the user at step 2 of 3"), Some(Hold::Resume));
    assert_eq!(shown("paused at step 2 of 3"), Some(Hold::Resume));
    assert_eq!(shown("stopped at step 2 of 3, for the user\nstop: sign-off: look at it"), None);
    assert_eq!(offered(None), None);
  }

  #[test]
  fn each_press_runs_its_own_command_and_only_resume_carries_on() {
    let gate = || String::from("check");
    assert_eq!(Hold::Stop(Some(gate())).command("plan"), ["stop", "--hold", "--saga", "plan"]);
    assert_eq!(Hold::Stopping(gate()).command("plan"), ["resume", "--saga", "plan"]);
    assert_eq!(Hold::Resume.command("plan"), ["resume", "--saga", "plan"]);
    assert_eq!([Hold::Stop(None), Hold::Stopping(gate()), Hold::Resume].map(|hold| hold.carries_on()), [false, false, true]);
  }

  #[test]
  fn a_resume_nobody_waits_for_is_told_apart() {
    let ran = |code, stdout: &str| Run::Exited {
      code,
      stdout: String::from(stdout),
      stderr: String::new(),
    };
    assert!(nobody_listens(&ran(0, "Plan: goes on from step 2 of 3\nno agent is waiting to go on: tell yours to run saga go\n")));
    assert!(!nobody_listens(&ran(0, "Plan: goes on from step 2 of 3\n")));
    assert!(!nobody_listens(&Run::NotFound));
  }
}

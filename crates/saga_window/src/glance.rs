use crate::components::tabs::TabState;
use crate::parse::{self, View};
use crate::tabs::{Lifecycle, SagaTab};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) struct Worked {
  pub(crate) at: u64,
  pub(crate) until: u64,
}

pub(crate) type Workers = HashMap<SagaTab, Worked>;

pub(crate) const WORKED_STEP: std::time::Duration = std::time::Duration::from_secs(60);

pub(crate) const WORKED_COMMAND: [&str; 2] = ["status", "--worked"];

pub(crate) fn worked_lines(text: &str) -> Vec<(String, Worked)> {
  let line = |line: &str| {
    let (head, until) = line.rsplit_once(" until ")?;
    let (name, at) = head.rsplit_once(" worked ")?;
    Some((
      String::from(name),
      Worked {
        at: at.parse().ok()?,
        until: until.parse().ok()?,
      },
    ))
  };
  text.lines().filter_map(line).collect()
}

pub(crate) fn landed(workers: &mut Workers, project: &Path, text: &str) {
  workers.retain(|tab, _| tab.project != project);
  workers.extend(worked_lines(text).into_iter().map(|(saga, worked)| {
    let project = project.to_path_buf();
    (SagaTab { project, saga }, worked)
  }));
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Mood {
  Gate,
  Working,
  Quiet,
  Waits,
  Paused,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Glance {
  pub(crate) mood: Mood,
  pub(crate) text: String,
}

impl Glance {
  pub(crate) fn tab_state(&self) -> TabState {
    match self.mood {
      Mood::Gate => TabState::Running,
      Mood::Working => TabState::Working,
      Mood::Quiet => TabState::Quiet,
      Mood::Waits => TabState::Waits,
      Mood::Paused => TabState::Paused,
    }
  }
}

pub(crate) fn glance(view: Option<&View>, asked: bool, worked: Option<Worked>, now: u64) -> Option<Glance> {
  let Some(View::Saga { status, current, state }) = view else { return None };
  let step = parse::active_number(status, state.complete());
  let said = |mood, text| Some(Glance { mood, text });
  match state {
    Lifecycle::Complete => None,
    _ if asked => said(Mood::Waits, String::from("Waits for you")),
    Lifecycle::User => said(Mood::Waits, String::from("Waits for you")),
    Lifecycle::Paused => said(Mood::Paused, String::from("Paused")),
    Lifecycle::Held => match worked {
      Some(since) => said(Mood::Paused, format!("Stopped by you, {}", parse::ago(now.saturating_sub(since.at) / 1000))),
      None => said(Mood::Paused, String::from("Stopped by you")),
    },
    Lifecycle::Running => {
      let gate = current.as_ref().and_then(|current| current.running.as_deref()).unwrap_or_default();
      let doing = match gate.split(' ').next().unwrap_or_default() {
        "check" => "Checking",
        "review" => "Reviewing",
        "build" => "Building",
        _ => "On",
      };
      said(Mood::Gate, format!("{} step {}", doing, step))
    }
    Lifecycle::Agent => match worked {
      Some(worked) if now < worked.until => said(Mood::Working, format!("Working on step {}, {}", step, parse::ago(now.saturating_sub(worked.at) / 1000))),
      Some(worked) => said(Mood::Quiet, format!("Quiet for {}", parse::span(now.saturating_sub(worked.at) / 1000))),
      None => said(Mood::Quiet, format!("On step {}", step)),
    },
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

  const NOW: u64 = 1_766_500_000_000;
  const MINUTE: u64 = 60_000;

  fn shown(heading: &str) -> View {
    fixtures::polled(fixtures::AT_2, &format!("Saga: {heading}\nprompt: Review it\ncheck: file a.txt\nnext: work\n"))
  }

  fn text(heading: &str, worked: Option<Worked>) -> Option<(Mood, String)> {
    glance(Some(&shown(heading)), false, worked, NOW).map(|glance| (glance.mood, glance.text))
  }

  fn minutes(at: u64, until: u64) -> Option<Worked> {
    Some(Worked {
      at: NOW - at * MINUTE,
      until: NOW - at * MINUTE + until * MINUTE,
    })
  }

  const FOR_THE_AGENT: &str = "stopped at step 2 of 3, for the agent";

  #[test]
  fn an_agent_at_work_reads_as_working_on_its_step_with_the_time_of_its_last_sign() {
    assert_eq!(text(FOR_THE_AGENT, minutes(2, 15)), Some((Mood::Working, String::from("Working on step 2, 2m ago"))));
    assert_eq!(text(FOR_THE_AGENT, minutes(0, 15)), Some((Mood::Working, String::from("Working on step 2, just now"))));
  }

  #[test]
  fn a_step_nobody_works_on_reads_as_quiet_from_the_moment_saga_names() {
    assert_eq!(text(FOR_THE_AGENT, minutes(15, 15)), Some((Mood::Quiet, String::from("Quiet for 15m"))));
    assert_eq!(text(FOR_THE_AGENT, minutes(200, 15)), Some((Mood::Quiet, String::from("Quiet for 3h"))));
    assert_eq!(text(FOR_THE_AGENT, minutes(90, 120)), Some((Mood::Working, String::from("Working on step 2, 1h ago"))));
  }

  #[test]
  fn an_agent_s_step_saga_named_no_work_for_reads_as_its_step_alone() {
    assert_eq!(text(FOR_THE_AGENT, None), Some((Mood::Quiet, String::from("On step 2"))));
  }

  #[test]
  fn a_gate_saga_runs_names_what_it_does() {
    let running = |gate: &str| text(&format!("running step 2 of 3\nrunning: {gate}"), minutes(200, 15));

    assert_eq!(running("check"), Some((Mood::Gate, String::from("Checking step 2"))));
    assert_eq!(running("check (stops after it, by the user)"), Some((Mood::Gate, String::from("Checking step 2"))));
    assert_eq!(running("review"), Some((Mood::Gate, String::from("Reviewing step 2"))));
    assert_eq!(running("build"), Some((Mood::Gate, String::from("Building step 2"))));
    assert_eq!(running("when"), Some((Mood::Gate, String::from("On step 2"))));
  }

  #[test]
  fn a_saga_that_waits_for_the_user_or_was_paused_says_so_whoever_worked_last() {
    let worked = minutes(1, 15);

    assert_eq!(text("stopped at step 2 of 3, for the user", worked), Some((Mood::Waits, String::from("Waits for you"))));
    assert_eq!(text("paused at step 2 of 3", worked), Some((Mood::Paused, String::from("Paused"))));
    assert_eq!(text("stopped by the user at step 2 of 3", minutes(5, 0)), Some((Mood::Paused, String::from("Stopped by you, 5m ago"))));
    let asked = glance(Some(&shown(FOR_THE_AGENT)), true, worked, NOW);
    assert_eq!(asked.map(|glance| glance.mood), Some(Mood::Waits));
  }

  #[test]
  fn a_complete_or_unread_saga_has_nothing_to_say() {
    let complete = fixtures::polled("Saga\n  passed  1. Ship it\n", "Saga: complete\n");

    assert_eq!(glance(Some(&complete), false, minutes(1, 15), NOW), None);
    assert_eq!(glance(None, false, None, NOW), None);
  }

  #[test]
  fn a_project_s_new_times_replace_all_its_old_ones_and_no_other_project_s() {
    let mut workers = Workers::new();
    landed(&mut workers, Path::new("/a"), "plan worked 5 until 9\ngone worked 1 until 2\n");
    landed(&mut workers, Path::new("/b"), "plan worked 7 until 8\n");
    landed(&mut workers, Path::new("/a"), "plan worked 6 until 10\nplan worked soon until 3\n");

    let mut found: Vec<(String, u64)> = workers.iter().map(|(tab, worked)| (tab.project.display().to_string(), worked.at)).collect();
    found.sort();
    assert_eq!(found, [(String::from("/a"), 6), (String::from("/b"), 7)]);
  }
}

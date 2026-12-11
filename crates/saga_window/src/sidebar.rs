use std::collections::HashMap;

// The agent output sidebar's switch: whether a project turned it off, as its `--agent-output` read reports.
pub(crate) fn turned_off(printed: &str) -> bool {
  printed == "sidebar off\n"
}

// The `--agent-output` read of a saga: the run in progress, or the kept runs of the step the user selected.
pub(crate) fn agent_command(saga: &str, selected: Option<usize>) -> Vec<String> {
  let mut command = vec![String::from("status"), String::from("--saga"), String::from(saga), String::from("--agent-output")];
  if let Some(step) = selected {
    command.extend([String::from("--step"), step.to_string()]);
  }
  command
}

// The selection a click on step `clicked` leaves: an earlier step that ran an agent or check is selected, and the active
// step's row or the selected row clicked again clears the selection.
pub(crate) fn selection_after_click(selected: Option<usize>, clicked: usize, active: Option<usize>, ran: bool) -> Option<usize> {
  if active == Some(clicked) || selected == Some(clicked) {
    return None;
  }
  if ran { Some(clicked) } else { selected }
}

// The tabs whose selection turning raw mode on clears, every tab with one, so the run output raw mode shows, and the
// sidebar's, are each tab's live run, and each of them reads its live run again; turning it off clears none.
pub(crate) fn cleared_by_raw<T: Clone>(selected: &HashMap<T, usize>, raw: bool) -> Vec<T> {
  if raw { selected.keys().cloned().collect() } else { Vec::new() }
}

// Whether a read made for `read` still shows, the tab's selection now being `selected`.
pub(crate) fn read_applies(read: Option<usize>, selected: Option<usize>) -> bool {
  read == selected
}

// The selection a refreshed list keeps: the selected step while the list still holds it, none once it is gone.
pub(crate) fn kept_selection(selected: Option<usize>, steps: &[usize]) -> Option<usize> {
  selected.filter(|step| steps.contains(step))
}

// The muted line a selected step with no kept run shows.
pub(crate) fn no_kept_run(step: usize) -> String {
  format!("No run kept for step {}: it ran before saga kept each step's run.", step)
}

// The earlier steps of the chapter holding `active` whose runs the sidebar draws above the run in progress, oldest first.
pub(crate) fn past_steps(chapters: &[crate::parse::ChapterLine], active: usize) -> Vec<usize> {
  let mut found = Vec::new();
  for line in chapters {
    if line.group.is_some() {
      found.clear();
    }
    if line.number == active {
      return found;
    }
    if crate::components::chapter_row::ran(line) {
      found.push(line.number);
    }
  }
  Vec::new()
}

// Which of `past` the window has not read yet, since a passed step's runs never change.
pub(crate) fn unread(past: &[usize], kept: &std::collections::HashMap<usize, String>) -> Vec<usize> {
  past.iter().copied().filter(|step| !kept.contains_key(step)).collect()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

  #[test]
  fn a_project_with_the_sidebar_off_reads_as_turned_off() {
    assert!(turned_off("sidebar off\n"));
  }

  #[test]
  fn an_empty_agent_log_reads_as_on() {
    assert!(!turned_off(""));
  }

  #[test]
  fn turning_raw_mode_on_clears_every_tab_s_selected_step_so_each_shows_its_live_run() {
    let selected = HashMap::from([("a", 4), ("b", 7)]);

    let mut cleared = cleared_by_raw(&selected, true);
    cleared.sort();

    assert_eq!(cleared, vec!["a", "b"]);
  }

  #[test]
  fn turning_raw_mode_off_clears_no_selection() {
    assert_eq!(cleared_by_raw(&HashMap::from([("a", 4)]), false), Vec::<&str>::new());
  }

  #[test]
  fn with_no_step_selected_the_sidebar_reads_the_run_in_progress() {
    assert_eq!(agent_command("w", None), ["status", "--saga", "w", "--agent-output"]);
  }

  #[test]
  fn a_selected_step_is_read_with_its_number() {
    assert_eq!(agent_command("w", Some(5)), ["status", "--saga", "w", "--agent-output", "--step", "5"]);
  }

  #[test]
  fn a_click_on_an_earlier_step_that_ran_selects_it() {
    assert_eq!(selection_after_click(None, 5, Some(7), true), Some(5));
  }

  #[test]
  fn a_click_on_an_earlier_step_that_never_ran_keeps_the_selection() {
    assert_eq!(selection_after_click(Some(5), 4, Some(7), false), Some(5));
  }

  #[test]
  fn a_click_on_the_active_step_clears_the_selection() {
    assert_eq!(selection_after_click(Some(5), 7, Some(7), true), None);
  }

  #[test]
  fn a_second_click_on_the_selected_step_clears_the_selection() {
    assert_eq!(selection_after_click(Some(5), 5, Some(7), true), None);
  }

  #[test]
  fn a_poll_read_for_the_run_in_progress_is_left_unread_once_a_step_is_selected() {
    assert!(!read_applies(None, Some(5)));
  }

  #[test]
  fn a_read_for_the_selected_step_shows() {
    assert!(read_applies(Some(5), Some(5)));
  }

  #[test]
  fn a_selection_stays_while_its_step_is_listed() {
    assert_eq!(kept_selection(Some(5), &[4, 5, 6]), Some(5));
  }

  #[test]
  fn a_selection_clears_once_its_step_leaves_the_list() {
    assert_eq!(kept_selection(Some(5), &[4, 6]), None);
  }

  #[test]
  fn a_step_with_no_kept_run_says_why() {
    assert_eq!(no_kept_run(3), "No run kept for step 3: it ran before saga kept each step's run.");
  }

  fn chapters(status: &str, marks: &str) -> Vec<crate::parse::ChapterLine> {
    let shown = crate::parse::view(fixtures::exited(1, status), fixtures::exited(0, ""), fixtures::exited(1, marks));
    let crate::parse::View::Saga { status, .. } = shown else { panic!("{:?}", shown) };
    status.chapters
  }

  const TWO_CHAPTERS: &str = "Saga\nchapter 1: First\n  passed  1. Plan\n  passed  2. Build\nchapter 2: Second\n  passed  3. Write\n  passed  4. Build\n  passed  5. Review\n  passed  6. Sign\n  active  7. Commit\n";
  const MARKS: &str = "Saga 1 command_succeed\nSaga 2 agent_build\nSaga 3 command_succeed\nSaga 4 agent_build\nSaga 5 agent_review\nSaga 6 user_review\nSaga 7 command_succeed\n";

  #[test]
  fn the_past_runs_are_the_earlier_steps_of_the_active_chapter_that_ran_oldest_first() {
    assert_eq!(past_steps(&chapters(TWO_CHAPTERS, MARKS), 7), vec![3, 4, 5]);
  }

  #[test]
  fn the_first_step_of_a_chapter_has_no_past_runs() {
    assert_eq!(past_steps(&chapters(TWO_CHAPTERS, MARKS), 3), Vec::<usize>::new());
  }

  #[test]
  fn a_past_step_already_read_is_not_read_again() {
    let kept = std::collections::HashMap::from([(3, String::from("check step 3: Write\n"))]);

    assert_eq!(unread(&[3, 4], &kept), vec![4]);
  }
}

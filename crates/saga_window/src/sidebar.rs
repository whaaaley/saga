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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_project_with_the_sidebar_off_reads_as_turned_off() {
    assert!(turned_off("sidebar off\n"));
  }

  #[test]
  fn an_empty_agent_log_reads_as_on() {
    assert!(!turned_off(""));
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
}

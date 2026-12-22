use std::collections::HashMap;

pub(crate) fn turned_off(printed: &str) -> bool {
  printed == "sidebar off\n"
}

pub(crate) fn agent_command(saga: &str, selected: Option<usize>) -> Vec<String> {
  let mut command = vec![String::from("status"), String::from("--saga"), String::from(saga), String::from("--agent-output")];
  if let Some(step) = selected {
    command.extend([String::from("--step"), step.to_string()]);
  }
  command
}

pub(crate) fn selection_after_click(selected: Option<usize>, clicked: usize, active: Option<usize>, ran: bool) -> Option<usize> {
  if active == Some(clicked) || selected == Some(clicked) {
    return None;
  }
  if ran { Some(clicked) } else { selected }
}

pub(crate) fn cleared_by_raw<T: Clone>(selected: &HashMap<T, usize>, raw: bool) -> Vec<T> {
  if raw { selected.keys().cloned().collect() } else { Vec::new() }
}

pub(crate) fn read_applies(read: Option<usize>, selected: Option<usize>) -> bool {
  read == selected
}

pub(crate) fn kept_selection(selected: Option<usize>, steps: &[usize]) -> Option<usize> {
  selected.filter(|step| steps.contains(step))
}

pub(crate) fn no_kept_run(step: usize) -> String {
  format!("No run kept for step {}: it ran before saga kept each step's run.", step)
}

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

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum KeyRoute {
  Switcher,
  Step,
  Nothing,
}

pub(crate) struct Open {
  pub(crate) switcher: bool,
  pub(crate) dialog: bool,
  pub(crate) raw: bool,
}

pub(crate) fn key_route(open: Open, arrow: bool) -> KeyRoute {
  match (open.switcher, open.dialog || open.raw, arrow) {
    (true, _, true) => KeyRoute::Switcher,
    (false, false, _) => KeyRoute::Step,
    _ => KeyRoute::Nothing,
  }
}

pub(crate) fn walked_steps(chapters: &[crate::parse::ChapterLine], active: Option<usize>) -> Vec<usize> {
  chapters
    .iter()
    .filter(|line| active.is_none_or(|active| line.number < active) && crate::components::chapter_row::ran(line))
    .map(|line| line.number)
    .collect()
}

pub(crate) fn stepped(selected: Option<usize>, walk: &[usize], up: bool) -> Option<usize> {
  match (selected, up) {
    (None, true) => walk.last().copied(),
    (None, false) => None,
    (Some(step), true) => walk.iter().rev().find(|ran| **ran < step).copied().or(Some(step)),
    (Some(step), false) => walk.iter().find(|ran| **ran > step).copied(),
  }
}

pub(crate) fn unread<T>(past: &[usize], kept: &std::collections::HashMap<usize, T>) -> Vec<usize> {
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
    status.chapters.clone()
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

  const WAITING: &str = "Saga\nchapter 1: First\n  passed  1. Plan\n  passed  2. Build\n  passed  3. Sign\n  active  4. Review\n    stop     capped\n    asks     capped ab12\n  locked  5. Commit\n";
  const WAITING_MARKS: &str = "Saga 1 command_succeed\nSaga 2 agent_build\nSaga 3 user_review\nSaga 4 agent_review\nSaga 5 command_succeed\n";

  #[test]
  fn the_keys_walk_the_steps_above_the_active_one_that_ran() {
    assert_eq!(walked_steps(&chapters(TWO_CHAPTERS, MARKS), Some(7)), vec![1, 2, 3, 4, 5]);
  }

  #[test]
  fn with_no_active_step_the_keys_walk_every_step_that_ran_a_waiting_one_included() {
    assert_eq!(walked_steps(&chapters(WAITING, WAITING_MARKS), None), vec![1, 2, 4]);
  }

  #[test]
  fn up_with_no_selection_selects_the_nearest_step_that_ran() {
    assert_eq!(stepped(None, &[3, 4, 5], true), Some(5));
  }

  #[test]
  fn up_selects_the_step_above_and_stays_put_on_the_first() {
    assert_eq!(stepped(Some(4), &[3, 4, 5], true), Some(3));
    assert_eq!(stepped(Some(3), &[3, 4, 5], true), Some(3));
  }

  #[test]
  fn down_selects_the_step_below_and_clears_past_the_last() {
    assert_eq!(stepped(Some(4), &[3, 4, 5], false), Some(5));
    assert_eq!(stepped(Some(5), &[3, 4, 5], false), None);
  }

  #[test]
  fn down_with_no_selection_keeps_none() {
    assert_eq!(stepped(None, &[3, 4, 5], false), None);
  }

  #[test]
  fn up_with_no_step_that_ran_selects_nothing() {
    assert_eq!(stepped(None, &[], true), None);
  }

  fn open(switcher: bool, dialog: bool, raw: bool) -> Open {
    Open { switcher, dialog, raw }
  }

  #[test]
  fn with_nothing_open_the_arrows_and_k_and_j_move_the_step_selection() {
    assert_eq!(key_route(open(false, false, false), true), KeyRoute::Step);
    assert_eq!(key_route(open(false, false, false), false), KeyRoute::Step);
  }

  #[test]
  fn in_the_switcher_the_arrows_move_its_selection_and_k_and_j_do_nothing() {
    assert_eq!(key_route(open(true, false, false), true), KeyRoute::Switcher);
    assert_eq!(key_route(open(true, false, false), false), KeyRoute::Nothing);
  }

  #[test]
  fn a_shortcuts_or_sign_off_dialog_keeps_every_key_from_the_steps() {
    assert_eq!(key_route(open(false, true, false), true), KeyRoute::Nothing);
    assert_eq!(key_route(open(false, true, false), false), KeyRoute::Nothing);
  }

  #[test]
  fn raw_mode_keeps_every_key_from_the_steps() {
    assert_eq!(key_route(open(false, false, true), true), KeyRoute::Nothing);
    assert_eq!(key_route(open(false, false, true), false), KeyRoute::Nothing);
  }

  const FILES: &str = "Saga\nchapter 1: First\n  passed  1. Write it\n  passed  2. Touch it\n  passed  3. Update it\n  passed  4. Head it\n  active  5. Commit\n";
  const FILE_MARKS: &str = "Saga 1 command_succeed\nSaga 2 file_exists\nSaga 3 file_updated\nSaga 4 file_sections\nSaga 5 command_succeed\n";

  #[test]
  fn a_file_check_keeps_no_run_so_a_click_passes_it_by() {
    let lines = chapters(FILES, FILE_MARKS);

    let ran: Vec<usize> = lines.iter().filter(|line| crate::components::chapter_row::ran(line)).map(|line| line.number).collect();

    assert_eq!(ran, vec![1, 5]);
  }

  #[test]
  fn the_step_keys_walk_past_every_file_check() {
    assert_eq!(walked_steps(&chapters(FILES, FILE_MARKS), Some(5)), vec![1]);
  }

  #[test]
  fn a_click_on_a_file_check_keeps_the_selection() {
    let lines = chapters(FILES, FILE_MARKS);
    let touched = crate::components::chapter_row::ran(&lines[1]);

    assert_eq!(selection_after_click(Some(1), 2, Some(5), touched), Some(1));
  }
}

use crate::components::scroll_fade::fade_height;
use crate::tabs::{Listed, SagaTab};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

// The tab order and closed tabs the window keeps between runs, each closed tab with the run it closed.
#[derive(Debug, PartialEq, Default, Clone)]
pub(crate) struct Layout {
  pub(crate) order: Vec<SagaTab>,
  pub(crate) closed: Vec<(SagaTab, u64)>,
}

pub(crate) fn layout_path(config_home: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
  match config_home.filter(|folder| !folder.is_empty()) {
    Some(folder) => Some(Path::new(folder).join("saga/window.toml")),
    None => home.filter(|folder| !folder.is_empty()).map(|home| Path::new(home).join(".config/saga/window.toml")),
  }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedTab {
  pub(crate) project: PathBuf,
  pub(crate) saga: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedClosed {
  pub(crate) project: PathBuf,
  pub(crate) saga: String,
  pub(crate) run: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedLayout {
  #[serde(default)]
  pub(crate) order: Vec<SavedTab>,
  #[serde(default)]
  pub(crate) closed: Vec<SavedClosed>,
}

// An unreadable layout reads as the default, since a lost tab order costs nothing the window cannot rebuild.
pub(crate) fn parse_layout(text: &str) -> Option<Layout> {
  let saved = toml::from_str::<SavedLayout>(text).ok()?;
  Some(Layout {
    order: saved.order.into_iter().map(|tab| SagaTab { project: tab.project, saga: tab.saga }).collect(),
    closed: saved.closed.into_iter().map(|tab| (SagaTab { project: tab.project, saga: tab.saga }, tab.run)).collect(),
  })
}

// The layout a window starts from: none when the file holds one the window cannot read, so the window never saves over
// settings it did not load, and an empty one when there is no file yet.
pub(crate) fn loaded_layout(read: std::io::Result<String>) -> Option<Layout> {
  match read {
    Ok(text) => parse_layout(&text),
    Err(error) if error.kind() == ErrorKind::NotFound => Some(Layout::default()),
    Err(_) => None,
  }
}

pub(crate) fn saved_tab(tab: &SagaTab) -> SavedTab {
  let SagaTab { project, saga } = tab.clone();
  SavedTab { project, saga }
}

pub(crate) fn saved_closed(tab: &SagaTab, run: u64) -> SavedClosed {
  let SagaTab { project, saga } = tab.clone();
  SavedClosed { project, saga, run }
}

pub(crate) fn layout_text(layout: &Layout) -> String {
  let saved = SavedLayout {
    order: layout.order.iter().map(saved_tab).collect(),
    closed: layout.closed.iter().map(|(tab, run)| saved_closed(tab, *run)).collect(),
  };
  toml::to_string(&saved).unwrap_or_default()
}

// The tabs in their saved order, then each tab the save does not name in the order polled.
pub(crate) fn ordered(saved: &[SagaTab], tabs: Vec<SagaTab>) -> Vec<SagaTab> {
  let mut placed: Vec<SagaTab> = saved.iter().filter(|tab| tabs.contains(tab)).cloned().collect();
  for tab in tabs {
    if !placed.contains(&tab) {
      placed.push(tab);
    }
  }
  placed
}

// Where a page scroll lands: the part of the view below the top gradient further on, so the row that sat at the view's
// bottom stays in sight, held to the list's ends.
pub(crate) fn paged(scrolled: f32, height: f32, overflow: f32, direction: f32) -> f32 {
  (scrolled + direction * (height - fade_height(height))).clamp(0., overflow)
}

// The saved order after the shown tabs changed: each saved tab not shown keeps its place, as a registered project's while
// it is unwatched, the shown tabs fill the other places in their new order, and any shown tab the save lacks goes last.
pub(crate) fn merged_order(saved: &[SagaTab], shown: &[SagaTab]) -> Vec<SagaTab> {
  let mut placing = shown.iter().filter(|tab| saved.contains(tab));
  let mut order: Vec<SagaTab> = saved.iter().map(|tab| if shown.contains(tab) { placing.next().unwrap_or(tab).clone() } else { tab.clone() }).collect();
  for tab in shown {
    if !order.contains(tab) {
      order.push(tab.clone());
    }
  }
  order
}

// The event to show after reading a history: its last line, none once the history is gone, or the one shown before when
// the read failed otherwise, so a passing fault never blanks it.
pub(crate) fn next_event(before: Option<(u64, String)>, read: std::io::Result<String>) -> Option<(u64, String)> {
  match read {
    Ok(text) => last_event(&text),
    Err(error) if error.kind() == ErrorKind::NotFound => None,
    Err(_) => before,
  }
}

// The closed tabs still closed: each whose project was not polled, or whose saga is listed with the run it closed.
pub(crate) fn still_closed(closed: &[(SagaTab, u64)], found: &[(PathBuf, Vec<Listed>)]) -> Vec<(SagaTab, u64)> {
  let kept = |(tab, run): &&(SagaTab, u64)| match found.iter().find(|(project, _)| *project == tab.project) {
    None => true,
    Some((_, sagas)) => sagas.iter().any(|saga| saga.name == tab.saga && saga.run == *run),
  };
  closed.iter().filter(kept).cloned().collect()
}

// The last event a history holds, with its time in epoch milliseconds, from its `<run> <seq> <epoch ms> <event>` lines.
pub(crate) fn last_event(history: &str) -> Option<(u64, String)> {
  let line = history.lines().rev().find(|line| !line.is_empty())?;
  let mut fields = line.splitn(4, ' ');
  let time = fields.nth(2)?.parse().ok()?;
  Some((time, String::from(fields.next()?)))
}

// The current run's first event time and when each of its steps last passed, read once per history read.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct RunTimes {
  first: Option<u64>,
  passes: HashMap<usize, u64>,
}

pub(crate) fn run_times(history: &str) -> RunTimes {
  let mut times = RunTimes::default();
  let last = history.lines().rev().find(|line| !line.is_empty());
  let Some(run) = last.and_then(|line| line.split(' ').next()) else { return times };
  for line in history.lines() {
    let [found, _, time, event] = line.splitn(4, ' ').collect::<Vec<_>>()[..] else { continue };
    let Ok(time) = time.parse() else { continue };
    if found != run {
      continue;
    }
    times.first.get_or_insert(time);
    let Some(step) = event.strip_prefix("Step ").and_then(|rest| rest.split_once(" passed:")).and_then(|(step, _)| step.parse().ok()) else {
      continue;
    };
    times.passes.insert(step, time);
  }
  times
}

// When the chapter whose first step is `first` began: when the nearest earlier step not in `dropped` passed, or, with
// none before it, when the run's first event was recorded; none for a chapter not reached yet.
pub(crate) fn chapter_start(times: &RunTimes, first: usize, dropped: &HashSet<usize>) -> Option<u64> {
  match (1..first).rev().find(|step| !dropped.contains(step)) {
    Some(before) => times.passes.get(&before).copied(),
    None => times.first,
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;
  use crate::fixtures::LAYOUT_TOML;

  #[test]
  fn the_last_event_is_the_historys_last_line_with_its_time() {
    let history = "7 1 100 Chapter 1 passed: Write it\n7 2 200 Saga complete\n";

    assert_eq!(last_event(history), Some((200, String::from("Saga complete"))));
  }

  #[test]
  fn a_chapter_begins_when_the_step_before_its_first_passes() {
    let history = "7 1 100 Step 1 passed: One\n7 2 200 Step 2 passed: Two\n7 3 300 Chapter 1 passed: First\n";

    assert_eq!(chapter_start(&run_times(history), 3, &HashSet::new()), Some(200));
  }

  #[test]
  fn the_first_chapter_begins_with_the_run_s_first_event() {
    let history = "7 1 50 Saga restarted: one\n7 2 100 Step 1 passed: One\n";

    assert_eq!(chapter_start(&run_times(history), 1, &std::collections::HashSet::new()), Some(50));
  }

  #[test]
  fn a_chapter_after_dropped_steps_begins_when_the_last_step_before_them_passed() {
    let history = "7 1 50 Saga restarted: one\n7 2 100 Step 1 passed: One\n";
    let dropped = std::collections::HashSet::from([2, 3]);

    assert_eq!(chapter_start(&run_times(history), 4, &dropped), Some(100));
  }

  #[test]
  fn the_first_chapter_of_a_restarted_saga_begins_with_the_latest_run_s_first_event() {
    let history = "6 1 10 Saga restarted: one\n6 2 20 Step 1 passed: One\n7 1 50 Saga restarted: one\n";

    assert_eq!(chapter_start(&run_times(history), 1, &std::collections::HashSet::new()), Some(50));
  }

  #[test]
  fn a_chapter_reached_only_in_an_earlier_run_has_no_time() {
    let history = "6 1 10 Saga restarted: one\n6 2 20 Step 1 passed: One\n7 1 50 Saga restarted: one\n";

    assert_eq!(chapter_start(&run_times(history), 2, &std::collections::HashSet::new()), None);
  }

  #[test]
  fn a_chapter_not_reached_has_no_time() {
    let history = "7 1 50 Saga restarted: one\n7 2 100 Step 1 passed: One\n";

    assert_eq!(chapter_start(&run_times(history), 5, &std::collections::HashSet::new()), None);
  }

  #[test]
  fn a_step_passed_again_in_a_later_run_gives_the_later_time() {
    let history = "6 4 100 Step 2 passed: Two\n7 4 900 Step 2 passed: Two\n";

    assert_eq!(chapter_start(&run_times(history), 3, &HashSet::new()), Some(900));
  }

  #[test]
  fn a_pass_from_an_earlier_run_gives_no_time_in_the_run_after_it() {
    let history = "6 4 100 Step 2 passed: Two\n7 1 800 Saga restarted: gap\n7 2 900 Step 1 passed: One\n";

    assert_eq!(chapter_start(&run_times(history), 3, &HashSet::new()), None);
  }

  #[test]
  fn an_empty_history_has_no_event() {
    assert_eq!(last_event(""), None);
  }

  #[test]
  fn the_layout_lives_under_the_config_folder() {
    let config = std::ffi::OsString::from("/config");
    let home = std::ffi::OsString::from("/home/user");

    assert_eq!(layout_path(Some(&config), Some(&home)), Some(PathBuf::from("/config/saga/window.toml")));
    assert_eq!(layout_path(None, Some(&home)), Some(PathBuf::from("/home/user/.config/saga/window.toml")));
    assert_eq!(layout_path(None, None), None);
  }

  #[test]
  fn a_layout_reads_back_as_it_was_written() {
    let layout = super::Layout {
      order: vec![fixtures::tab("/a b", "plan"), fixtures::tab("/q\"uote", "build")],
      closed: vec![(fixtures::tab("/a b", "old"), 42)],
    };

    assert_eq!(parse_layout(&layout_text(&layout)), Some(layout));
  }

  #[test]
  fn a_written_layout_file_reads_as_its_tabs() {
    let expected = super::Layout {
      order: vec![fixtures::tab("/a b", "plan"), fixtures::tab("/q\"uote", "build")],
      closed: vec![(fixtures::tab("/a b", "old"), 42)],
    };

    assert_eq!(parse_layout(LAYOUT_TOML), Some(expected));
  }

  #[test]
  fn a_layout_is_written_as_the_toml_it_is_read_from() {
    let Some(layout) = parse_layout(LAYOUT_TOML) else { panic!("the layout does not parse") };

    let written: toml::Table = toml::from_str(&layout_text(&layout)).unwrap();

    assert_eq!(written, toml::from_str::<toml::Table>(LAYOUT_TOML).unwrap());
  }

  #[test]
  fn an_invalid_layout_is_refused_so_it_is_never_overwritten() {
    assert_eq!(loaded_layout(Ok(String::from("order = 5"))), None);
  }

  #[test]
  fn a_missing_layout_starts_empty() {
    assert_eq!(loaded_layout(Err(std::io::Error::from(ErrorKind::NotFound))), Some(super::Layout::default()));
  }

  #[test]
  fn an_unreadable_layout_is_refused_so_it_is_never_overwritten() {
    assert_eq!(loaded_layout(Err(std::io::Error::from(ErrorKind::PermissionDenied))), None);
  }

  #[test]
  fn a_valid_layout_loads_as_written() {
    assert_eq!(loaded_layout(Ok(String::from(LAYOUT_TOML))), parse_layout(LAYOUT_TOML));
  }

  #[test]
  fn saved_tabs_come_first_in_their_order_then_new_ones_as_polled() {
    let saved = vec![fixtures::tab("/b", "two"), fixtures::tab("/gone", "x"), fixtures::tab("/a", "one")];

    assert_eq!(
      ordered(&saved, vec![fixtures::tab("/a", "one"), fixtures::tab("/b", "two"), fixtures::tab("/c", "three")]),
      vec![fixtures::tab("/b", "two"), fixtures::tab("/a", "one"), fixtures::tab("/c", "three")]
    );
  }

  #[test]
  fn a_page_down_moves_the_view_less_its_top_gradient() {
    assert_eq!(paged(100., 400., 1000., 1.), 400.);
  }

  #[test]
  fn a_page_up_moves_back_the_same_distance() {
    assert_eq!(paged(400., 400., 1000., -1.), 100.);
  }

  #[test]
  fn a_page_stops_at_the_list_s_ends() {
    assert_eq!(paged(900., 400., 1000., 1.), 1000.);
    assert_eq!(paged(100., 400., 1000., -1.), 0.);
  }

  #[test]
  fn a_tab_unshown_while_others_move_keeps_its_saved_place() {
    let saved = vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b"), fixtures::tab("/c", "c")];

    let order = merged_order(&saved, &[fixtures::tab("/c", "c"), fixtures::tab("/a", "a")]);

    assert_eq!(order, vec![fixtures::tab("/c", "c"), fixtures::tab("/b", "b"), fixtures::tab("/a", "a")]);
    assert_eq!(ordered(&order, vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b"), fixtures::tab("/c", "c")]), order);
  }

  #[test]
  fn a_new_tab_moved_ahead_of_an_old_one_stays_there_through_a_poll_and_a_reload() {
    let saved = vec![fixtures::tab("/a", "a")];
    let polled = ordered(&saved, vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b")]);
    let known = merged_order(&saved, &polled);

    let saved = merged_order(&known, &[fixtures::tab("/b", "b"), fixtures::tab("/a", "a")]);
    let written = layout_text(&super::Layout { order: saved.clone(), closed: Vec::new() });
    let Some(reloaded) = parse_layout(&written) else { panic!("the layout does not parse") };

    assert_eq!(ordered(&saved, vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b")]), vec![fixtures::tab("/b", "b"), fixtures::tab("/a", "a")]);
    assert_eq!(ordered(&reloaded.order, vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b")]), vec![fixtures::tab("/b", "b"), fixtures::tab("/a", "a")]);
  }

  #[test]
  fn a_shown_tab_the_save_lacks_goes_last() {
    let saved = vec![fixtures::tab("/a", "a")];

    assert_eq!(merged_order(&saved, &[fixtures::tab("/n", "new"), fixtures::tab("/a", "a")]), vec![fixtures::tab("/a", "a"), fixtures::tab("/n", "new")]);
  }

  #[test]
  fn a_history_read_gives_its_last_event() {
    assert_eq!(next_event(None, Ok(String::from("7 1 5 Saga complete\n"))), Some((5, String::from("Saga complete"))));
  }

  #[test]
  fn a_history_gone_shows_no_event() {
    let gone = std::io::Error::from(ErrorKind::NotFound);

    assert_eq!(next_event(Some((5, String::from("old"))), Err(gone)), None);
  }

  #[test]
  fn a_failed_history_read_keeps_the_last_event() {
    let failed = std::io::Error::from(ErrorKind::PermissionDenied);

    assert_eq!(next_event(Some((5, String::from("old"))), Err(failed)), Some((5, String::from("old"))));
  }
}

use crate::log_window::{click, drawn, draws, now, opened, running, settle};
use crate::notices::{RunKey, events_read};
use crate::sign_off::SignOffs;
use crate::tabs::{FirstRead, Lifecycle, Listed, SagaTab};
use crate::{SagaWindow, fixtures};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px};
use lib::local_time::Moment;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;

struct Drawn<'a> {
  root: PathBuf,
  window: Entity<SagaWindow>,
  cx: &'a mut VisualTestContext,
}

impl Drop for Drawn<'_> {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.root);
  }
}

/// A window whose saga command prints what `did` wrote for the project it runs in.
fn window<'a>(name: &str, width: f32, cx: &'a mut TestAppContext) -> Drawn<'a> {
  let root = fixtures::socket_folder(name);
  let saga = fixtures::program(&root, "#!/bin/sh\n[ \"$*\" = 'status --days' ] && cat days\n");
  let (window, cx) = opened(width, FirstRead { read: 1, total: 1, settled: true }, cx);
  window.update(cx, |window, _| window.sagas = vec![saga]);
  Drawn { root, window, cx }
}

impl Drawn<'_> {
  fn did(&self, project: &str, lines: &[(u64, &str)]) {
    let folder = self.root.join(project);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("days"), lines.iter().map(|(at, what)| format!("{at} {what}\n")).collect::<String>()).unwrap();
  }

  fn poll(&mut self, projects: &[&str], events: &[u64]) {
    let lines: String = events.iter().enumerate().map(|(index, at)| format!("{} {} Step {} passed: Write it\n", index + 1, at, index + 1)).collect();
    let (mut results, mut heard, mut open) = (Vec::new(), Vec::new(), Vec::new());
    for project in projects.iter().map(|project| self.root.join(project)) {
      let tab = SagaTab {
        project: project.clone(),
        saga: String::from("plan"),
      };
      let listed = Listed {
        name: String::from("plan"),
        lifecycle: Lifecycle::Running,
        run: 1,
      };
      results.push((project.clone(), Ok(vec![(listed, running("Plan"), SignOffs::default())])));
      heard.push((project.clone(), Some(vec![(RunKey { tab, run: 1 }, events_read(fixtures::exited(0, &lines)))])));
      open.push(project);
    }
    self.window.update(self.cx, |window, cx| window.polled((results, heard), open, 0, cx));
    settle(self.cx);
  }

  fn point_at(&mut self, selector: &str) {
    let at = drawn(self.cx, selector).center();
    self.cx.simulate_mouse_move(at, None, Modifiers::none());
    self.cx.executor().advance_clock(Duration::from_secs(1));
    self.cx.run_until_parked();
  }
}

fn day(at: u64) -> String {
  Moment::at(at).day.short()
}

/// The day or the hour as a square names it, before its shade.
fn named(at: u64, hour: bool) -> String {
  let seconds = Duration::from_millis(at).as_secs().to_string();
  let format = if hour { "+%a, %B %-d, %H:00" } else { "+%a, %B %-d" };
  let printed = std::process::Command::new("date").env("LC_ALL", "C").args(["-d", &format!("@{seconds}"), format]).output().unwrap();
  String::from(String::from_utf8(printed.stdout).unwrap().trim_end())
}

fn square(at: u64, hour: bool, shade: usize) -> String {
  format!("square {}: {}", named(at, hour), shade)
}

#[gpui::test]
fn the_year_stands_over_the_log_with_a_square_for_each_day_until_today(cx: &mut TestAppContext) {
  let mut shown = window("grid-year", 1200., cx);
  let today = now();
  let mut lines = vec![(today, "step"); 8];
  lines.extend([(today - 9 * DAY, "step"); 2]);
  lines.extend([(today - 8 * DAY, "step"); 3]);
  shown.did("a", &lines);
  shown.poll(&["a"], &[today]);

  for square in [square(today, false, 4), square(today - 9 * DAY, false, 1), square(today - 8 * DAY, false, 2), square(today - 7 * DAY, false, 0)] {
    assert!(draws(shown.cx, &square), "{square}");
  }
  assert!(!draws(shown.cx, &square(today + DAY, false, 0)));
  assert!(draws(shown.cx, &square(today - 364 * DAY, false, 0)));
  let (grid, hour) = (drawn(shown.cx, "day-grid"), drawn(shown.cx, "hour 0: 0 chapters, 1 step"));
  assert!(grid.bottom() <= hour.top(), "{grid:?} {hour:?}");
}

#[gpui::test]
fn a_button_picks_what_the_grid_counts(cx: &mut TestAppContext) {
  let mut shown = window("grid-buttons", 1200., cx);
  let today = now();
  let mut lines = vec![(today, "step"); 1_383];
  lines.extend([(today - 8 * DAY, "commit a@example.com fix: it"), (today, "chapter"), (today, "saga"), (today - 8 * DAY, "saga")]);
  shown.did("a", &lines);
  shown.poll(&["a"], &[today]);
  assert!(draws(shown.cx, "measure Steps passed 1,383, chosen") && draws(shown.cx, "measure Chapters passed 1") && draws(shown.cx, "measure Sagas completed 2"));
  assert!(draws(shown.cx, &square(today - 8 * DAY, false, 0)));

  click(shown.cx, "measure Commits 1");

  assert!(draws(shown.cx, "measure Commits 1, chosen") && draws(shown.cx, "measure Steps passed 1,383"));
  assert!(draws(shown.cx, &square(today - 8 * DAY, false, 4)) && draws(shown.cx, &square(today, false, 0)));
}

#[gpui::test]
fn pointing_at_a_day_names_it_with_its_count_and_the_projects_that_did_the_most(cx: &mut TestAppContext) {
  let mut shown = window("grid-popup", 1200., cx);
  let at = now() - 8 * DAY;
  let projects = [("a", 3), ("b", 9), ("c", 1), ("d", 5), ("e", 2), ("f", 4)];
  for (project, steps) in projects {
    shown.did(project, &vec![(at, "step"); steps]);
  }
  shown.poll(&projects.map(|(project, _)| project), &[now()]);

  shown.point_at(&square(at, false, 4));

  let popup = format!("day-popup {} | 24 steps | {:?}", named(at, false), [("b", 9), ("d", 5), ("f", 4), ("a", 3), ("2 more", 3)]);
  assert!(draws(shown.cx, &popup), "{popup}");

  shown.point_at(&square(at, false, 4));
  assert!(draws(shown.cx, &popup), "{popup}");

  shown.point_at("hour 0: 0 chapters, 6 steps");
  assert!(!draws(shown.cx, &popup));
}

#[gpui::test]
fn pointing_at_an_hour_names_its_day_and_hour_with_what_was_done_in_it_alone(cx: &mut TestAppContext) {
  let mut shown = window("grid-hour-popup", 1200., cx);
  let at = wednesday(now());
  shown.did("a", &[(at, "commit a@example.com fix: a"), (at + HOUR, "commit a@example.com fix: b")]);
  shown.did("b", &[(at, "commit a@example.com fix: c"), (at, "commit a@example.com fix: d")]);
  shown.poll(&["a", "b"], &[now()]);
  click(shown.cx, "measure Commits 4");
  click(shown.cx, &square(at, false, 4));

  shown.point_at(&square(at, true, 4));

  let popup = format!("day-popup {} | 3 commits | {:?}", named(at, true), [("b", 2), ("a", 1)]);
  assert!(draws(shown.cx, &popup), "{popup}");
}

#[gpui::test]
fn pressing_a_day_opens_its_week_and_the_switch_goes_back_with_the_log_in_its_place(cx: &mut TestAppContext) {
  let mut shown = window("grid-week", 1200., cx);
  let (today, then) = (now(), wednesday(now()));
  shown.did("a", &[(then, "step"), (then, "step")]);
  shown.poll(&["a"], &[today]);
  let hour = "hour 0: 0 chapters, 1 step";
  let top = drawn(shown.cx, hour).top();
  assert!(draws(shown.cx, "view Year, chosen"));

  click(shown.cx, &square(then, false, 4));
  assert!(draws(shown.cx, "view Week, chosen") && draws(shown.cx, &square(then, true, 4)));
  assert!(draws(shown.cx, "grid-label 21:00") && !draws(shown.cx, &square(today, true, 0)));
  assert_eq!(drawn(shown.cx, hour).top(), top);

  click(shown.cx, "view Year");
  assert!(draws(shown.cx, &square(then, false, 4)) && draws(shown.cx, "view Year, chosen"));

  click(shown.cx, "view Week");
  assert!(draws(shown.cx, &square(today, true, 0)) && !draws(shown.cx, &square(today + HOUR, true, 0)));
}

#[gpui::test]
fn pressing_an_hour_moves_the_log_to_its_newest_line(cx: &mut TestAppContext) {
  let mut shown = window("grid-hour", 1200., cx);
  let today = now();
  let then = wednesday(today);
  shown.did("a", &[(then, "step")]);
  let mut events = vec![then - HOUR; 60];
  events.extend([then; 3]);
  events.extend([today; 60]);
  shown.poll(&["a"], &events);
  click(shown.cx, &square(then, false, 4));
  let label = format!("hour-label-61 {}, {}", day(then), named(then, true).rsplit(", ").next().unwrap_or_default());
  assert!(!draws(shown.cx, &label), "{label}");

  click(shown.cx, &square(then - 2 * HOUR, true, 0));
  assert!(!draws(shown.cx, &label), "{label}");

  click(shown.cx, &square(then, true, 4));
  assert!(draws(shown.cx, &label), "{label}");
  assert!(!draws(shown.cx, "day-grid"));
}

#[gpui::test]
fn nothing_of_the_grid_is_cut_off_at_any_width(cx: &mut TestAppContext) {
  let today = now();
  for (width, weeks) in [(360., 28), (420., 28), (720., 41), (1200., 53)] {
    let mut shown = window(&format!("grid-width-{width}"), width, cx);
    shown.did("a", &vec![(today, "step"); 1_383]);
    shown.poll(&["a"], &[today]);
    let oldest = square(today - (weeks - 1) * 7 * DAY, false, 0);
    let inside = |shown: &mut Drawn, part: &str| {
      let part = drawn(shown.cx, part);
      assert!(part.left() >= px(12.) && part.right() <= px(width - 12.), "{width}: {part:?}");
    };
    for part in [&oldest, &square(today, false, 4), "measure Steps passed 1,383, chosen", "measure Sagas completed 0", "view Week"] {
      inside(&mut shown, part);
    }

    let side = drawn(shown.cx, &oldest).size;
    click(shown.cx, &square(today - 7 * DAY, false, 0));
    let (week, last) = (last_week(today), "grid-label 21:00");
    for part in ["view Week, chosen", last, &square(week, true, 0)] {
      inside(&mut shown, part);
    }
    assert_eq!(drawn(shown.cx, &square(week, true, 0)).size, side);
  }
}

/// Noon on the Wednesday of an earlier week, so the hours and days around it are in that week too.
fn wednesday(today: u64) -> u64 {
  let then = (4..=10).map(|days| today - days * DAY).find(|at| named(*at, false).starts_with("Wed")).unwrap();
  then + 12 * HOUR - Moment::at(then).hour as u64 * HOUR
}

/// Eleven at night, a week ago.
fn last_week(today: u64) -> u64 {
  let then = today - 7 * DAY;
  then + (23 - Moment::at(then).hour as u64) * HOUR
}

#[gpui::test]
fn a_project_is_read_again_once_it_did_something_and_leaves_the_grid_with_its_folder(cx: &mut TestAppContext) {
  let mut shown = window("grid-again", 1200., cx);
  let today = now();
  shown.did("a", &[(today, "step")]);
  shown.did("b", &[(today, "step")]);
  shown.poll(&["a", "b"], &[today]);
  assert!(draws(shown.cx, "measure Steps passed 2, chosen"));

  shown.did("a", &[(today, "step"), (today, "step")]);
  shown.poll(&["a", "b"], &[today]);
  assert!(draws(shown.cx, "measure Steps passed 2, chosen"));

  shown.poll(&["a", "b"], &[today, today]);
  assert!(draws(shown.cx, "measure Steps passed 3, chosen"));

  shown.poll(&["b"], &[today, today]);
  assert!(draws(shown.cx, "measure Steps passed 1, chosen"));
}

#[gpui::test]
fn a_project_whose_saga_cannot_count_its_days_leaves_the_grid_empty(cx: &mut TestAppContext) {
  let mut shown = window("grid-refused", 1200., cx);
  fs::create_dir_all(shown.root.join("a")).unwrap();
  shown.poll(&["a"], &[now()]);

  assert!(draws(shown.cx, "measure Steps passed 0, chosen") && draws(shown.cx, &square(now(), false, 0)));
}

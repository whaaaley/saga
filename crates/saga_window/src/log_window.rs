use crate::notices::events_read;
use crate::parse::{Run, View};
use crate::sign_off::{Pressing, SignOffs};
use crate::tabs::{FirstRead, Lifecycle, Listed, SagaTab};
use crate::{SagaWindow, fixtures, parse, tabs};
use gpui::{Bounds, Entity, Modifiers, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MORNING: u64 = 1_766_500_000_000;
const HOUR: u64 = 3_600_000;

struct Read {
  saga: &'static str,
  run: u64,
  view: View,
  sign_offs: SignOffs,
  events: Vec<(u64, String)>,
}

fn exited(printed: &str) -> Run {
  fixtures::exited(1, printed)
}

pub(crate) fn running(name: &str) -> View {
  let steps: String = (4..=80).map(|step| format!("  locked  {step}. Step {step} of it\n")).collect();
  let printed = format!("{name}\nmilestone 1: First release\nchapter 1: Export\n  passed  1. Write it\n  passed  2. Review it\nchapter 2: Import\n  active  3. Read it back\n{steps}");
  parse::view(exited(&printed), fixtures::exited(0, fixtures::ON_3), fixtures::unmarked())
}

fn read(saga: &'static str, events: &[(u64, &str)]) -> Read {
  Read {
    saga,
    run: 1,
    view: running("CSV export: values that hold a comma"),
    sign_offs: SignOffs::default(),
    events: events.iter().map(|(at, event)| (*at, String::from(*event))).collect(),
  }
}

fn asking(saga: &'static str, events: &[(u64, &str)]) -> Read {
  Read {
    view: fixtures::asking("sign-off: look at it"),
    sign_offs: SignOffs {
      sign_off: Some(fixtures::review_sign_off()),
      ..SignOffs::default()
    },
    ..read(saga, events)
  }
}

fn project() -> PathBuf {
  PathBuf::from("/p")
}

fn poll(window: &Entity<SagaWindow>, reads: Vec<Read>, cx: &mut VisualTestContext) {
  let mut heard = Vec::new();
  let mut sagas = Vec::new();
  for read in reads {
    let lines: String = read.events.iter().enumerate().map(|(index, (at, event))| format!("{} {} {}\n", index + 1, at, event)).collect();
    let tab = fixtures::tab("/p", read.saga);
    heard.push((crate::notices::RunKey { tab, run: read.run }, events_read(fixtures::exited(0, &lines))));
    let listed = Listed {
      name: String::from(read.saga),
      lifecycle: Lifecycle::Running,
      run: read.run,
    };
    sagas.push((listed, read.view, read.sign_offs));
  }
  window.update(cx, |window, cx| window.polled((vec![(project(), Ok(sagas))], vec![(project(), Some(heard))]), vec![project()], 0, cx));
  cx.run_until_parked();
}

pub(crate) fn opened(width: f32, first_read: FirstRead, cx: &mut TestAppContext) -> (Entity<SagaWindow>, &mut VisualTestContext) {
  cx.update(|cx| cx.bind_keys(crate::keybindings::bindings()));
  let (window, cx) = cx.add_window_view(|_, cx| SagaWindow {
    first_read,
    player: fixtures::args(&["true"]),
    ..SagaWindow::blank(cx.focus_handle())
  });
  cx.simulate_resize(size(px(width), px(1000.)));
  window.update_in(cx, |shown, window, cx| shown.focus.focus(window, cx));
  cx.run_until_parked();
  (window, cx)
}

const SETTLED: FirstRead = FirstRead { read: 1, total: 1, settled: true };

fn window_of(reads: Vec<Read>, cx: &mut TestAppContext) -> (Entity<SagaWindow>, &mut VisualTestContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  poll(&window, reads, cx);
  (window, cx)
}

pub(crate) fn find(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
  cx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

pub(crate) fn drawn(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
  find(cx, String::from(selector)).unwrap_or_else(|| panic!("{selector} is not drawn"))
}

pub(crate) fn draws(cx: &mut VisualTestContext, selector: &str) -> bool {
  find(cx, String::from(selector)).is_some()
}

pub(crate) fn settle(cx: &mut VisualTestContext) {
  for _ in 0..6 {
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
  }
  cx.run_until_parked();
}

pub(crate) fn click(cx: &mut VisualTestContext, selector: &str) {
  let at = drawn(cx, selector).center();
  cx.simulate_click(at, Modifiers::none());
  settle(cx);
}

fn shown_saga(window: &Entity<SagaWindow>, cx: &mut VisualTestContext) -> String {
  window.read_with(cx, |window, _| window.tabs.tabs[window.tabs.shown].saga.clone())
}

pub(crate) fn now() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
}

const PASSED: &str = "Step 1 passed: Write it";

#[gpui::test]
fn the_window_opens_on_the_log_with_nothing_of_a_tab_beside_it(cx: &mut TestAppContext) {
  let (_, cx) = window_of(vec![read("csv", &[(MORNING, PASSED)])], cx);

  assert!(draws(cx, "log 1: Step CSV export | Write it"));
  let of_a_tab = ["title", "step-text-3", "band-step", "issues-toggle", "sidebar-toggle"].map(|part| draws(cx, part));
  assert_eq!(of_a_tab, [false; 5]);

  click(cx, "tab-0");
  let of_a_tab = ["title", "step-text-3", "band-step", "issues-toggle", "sidebar-toggle"].map(|part| draws(cx, part));
  assert_eq!(of_a_tab, [true; 5]);
  assert!(!draws(cx, "log 1: Step CSV export | Write it"));
}

#[gpui::test]
fn the_log_says_what_happened_newest_first(cx: &mut TestAppContext) {
  let events = [
    "Step 1 passed: Write it. Then format it, and stop.",
    "Run ended on step 2: check check passed 51416 3319 0 0 0 0 203180 2050781",
    "Review rejected on step 2: 1. src/export.rs:12: The comma is lost. So is the quote. 2. src/export.rs:40: Two names.",
    "Findings answered on step 2",
    "Step 2 passed: Review it",
    "Chapter 1 passed: Export",
    "Milestone 1 passed: First release",
    "Step 3 waits for the user: sign-off: Read it back. Does it match?",
    "Step 3 is stuck: the check failed 7 times",
    "Saga complete",
  ];
  let (_, cx) = window_of(vec![read("csv", &events.map(|event| (MORNING, event)))], cx);

  let lines = [
    "log 1: Complete CSV export | Saga complete",
    "log 2: Stuck CSV export | Stuck: the check failed 7 times",
    "log 3: Waiting CSV export | Waits for you: Read it back",
    "log 4: Chapter CSV export | First release",
    "log 5: Chapter CSV export | Export",
    "log 6: Step CSV export | Review it",
    "log 7: Answered CSV export | Fixed what the review found",
    "log 8: Rejected CSV export | Review found something: src/export.rs:12: The comma is lost",
    "log 9: Step CSV export | Write it",
  ];
  let tops = lines.map(|line| drawn(cx, line).top());
  assert!(tops.is_sorted(), "{tops:?}");
  assert!(!draws(cx, "log-text-10"));
}

#[gpui::test]
fn lines_of_several_sagas_stand_by_time_under_their_hours(cx: &mut TestAppContext) {
  let csv = read("csv", &[(MORNING, PASSED), (MORNING, "Chapter 1 passed: Export"), (MORNING + HOUR, "Step 2 passed: Review it")]);
  let pdf = Read {
    view: running("PDF"),
    ..read("pdf", &[(MORNING + 1000, "Step 1 passed: Draw it"), (MORNING + 1000, "Milestone 1 passed: First release")])
  };
  let (_, cx) = window_of(vec![csv, pdf], cx);

  let rows = [
    "hour 0: 0 chapters, 1 step",
    "log 1: Step CSV export | Review it",
    "hour 2: 1 chapter, 2 steps",
    "log 3: Chapter PDF | First release",
    "log 4: Step PDF | Draw it",
    "log 5: Chapter CSV export | Export",
    "log 6: Step CSV export | Write it",
  ];
  let tops = rows.map(|row| drawn(cx, row).top());
  assert!(tops.is_sorted(), "{tops:?}");
  assert!(draws(cx, "today: 0 chapters, 0 steps done"));
}

#[gpui::test]
fn the_top_counts_what_passed_today(cx: &mut TestAppContext) {
  let at = now();
  let events = [
    (MORNING, PASSED),
    (at, "Step 2 passed: Review it"),
    (at, "Step 3 passed: Read it back"),
    (at, "Chapter 2 passed: Import"),
    (at, "Milestone 1 passed: First release"),
  ];
  let (_, cx) = window_of(vec![read("csv", &events)], cx);

  assert!(draws(cx, "today: 1 chapter, 2 steps done"));
}

#[gpui::test]
fn a_closed_tab_and_a_muted_project_are_in_the_log(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  window.update(cx, |window, _| {
    window.muted.insert(project());
    window.layout.closed.push((fixtures::tab("/p", "csv"), 1));
  });
  poll(&window, vec![read("csv", &[(MORNING, PASSED)])], cx);

  assert!(!draws(cx, "tab-0"));
  click(cx, "log 1: Step CSV export | Write it");
  assert!(draws(cx, "tab-0") && draws(cx, "title"));
  assert_eq!(window.read_with(cx, |window, _| window.layout.closed.len()), 0);
}

#[gpui::test]
fn an_ended_saga_keeps_its_lines_which_take_no_click(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("csv", &[(MORNING, PASSED)]), read("pdf", &[])], cx);
  poll(&window, vec![read("pdf", &[])], cx);

  click(cx, "log 1: Step CSV export | Write it");
  assert!(draws(cx, "log 1: Step CSV export | Write it"));
}

#[gpui::test]
fn the_dialog_of_a_step_left_to_the_user_says_why_under_its_title(cx: &mut TestAppContext) {
  let current = fixtures::exited(3, &fixtures::asks("sign-off: Show it", &["left to the user: a matter of taste"]));
  let steps = "Saga\n  passed  1. Write it\n  active  2. Show it\n    stop     sign-off: Show it\n    asks     sign-off 91b7\n  locked  3. Ship it\n";
  let left = Read {
    view: parse::view(fixtures::exited(3, steps), current, fixtures::unmarked()),
    ..asking("csv", &[(MORNING, PASSED)])
  };
  let (window, cx) = window_of(vec![left], cx);
  click(cx, "tab-0");

  let lines = window.read_with(cx, |window, _| window.dialog_view(&crate::sign_off::DialogTarget::Saga).map(|(_, lines, _)| lines));

  assert_eq!(lines, Some(vec![String::from("Show it"), String::from("left to the user: a matter of taste")]));
}

#[gpui::test]
fn a_repeated_read_adds_no_line_twice_and_a_new_event_comes_in_on_top(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("csv", &[(MORNING, PASSED)])], cx);

  poll(&window, vec![read("csv", &[(MORNING, PASSED), (MORNING, "Step 2 passed: Review it")])], cx);

  assert!(draws(cx, "log 1: Step CSV export | Review it") && draws(cx, "log 2: Step CSV export | Write it"));
  assert!(!draws(cx, "log-text-3"));
}

fn in_view(step: usize, cx: &mut VisualTestContext) -> bool {
  find(cx, format!("step-text-{step}")).is_some_and(|text| text.top() > px(100.) && text.bottom() < px(900.))
}

#[gpui::test]
fn a_click_on_a_line_shows_its_step_on_its_tab(cx: &mut TestAppContext) {
  let events = [
    (MORNING, "Step 60 passed: Step 60 of it"),
    (MORNING, "Chapter 1 passed: Export"),
    (MORNING, "Milestone 1 passed: First release"),
    (MORNING, "Chapter 2 passed: Import"),
    (MORNING, "Saga complete"),
  ];
  let (window, cx) = window_of(vec![read("pdf", &[]), read("csv", &events)], cx);

  for (line, step, away) in [
    ("log 5: Step CSV export | Step 60 of it", 60, 3),
    ("log 4: Chapter CSV export | Export", 2, 60),
    ("log 3: Chapter CSV export | First release", 80, 3),
    ("log 2: Chapter CSV export | Import", 80, 3),
    ("log 1: Complete CSV export | Saga complete", 80, 3),
  ] {
    click(cx, line);
    assert_eq!(shown_saga(&window, cx), "csv");
    assert!(in_view(step, cx), "step {step} of {line}");
    assert!(!in_view(away, cx), "step {away} of {line}");
    click(cx, "log-button");
  }
}

#[gpui::test]
fn the_log_button_goes_to_the_log_and_back_to_the_tab_shown_last(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("csv", &[(MORNING, PASSED)]), read("pdf", &[])], cx);

  click(cx, "tab-1");
  click(cx, "log-button");
  assert!(draws(cx, "log 1: Step CSV export | Write it") && !draws(cx, "title"));

  click(cx, "log-button");
  assert!(draws(cx, "title"));
  assert_eq!(shown_saga(&window, cx), "pdf");
}

#[gpui::test]
fn the_log_button_stays_on_the_log_with_no_tab(cx: &mut TestAppContext) {
  let (_, cx) = window_of(Vec::new(), cx);

  click(cx, "log-button");

  assert!(draws(cx, "nothing has happened yet"));
}

#[gpui::test]
fn the_window_goes_to_the_log_when_its_last_saga_ends(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("csv", &[(MORNING, PASSED)])], cx);
  click(cx, "tab-0");

  poll(&window, Vec::new(), cx);

  assert!(draws(cx, "log 1: Step CSV export | Write it"));
}

#[gpui::test]
fn on_the_log_the_keys_of_the_shown_tab_do_nothing_and_ctrl_l_goes_right_of_it(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("csv", &[(MORNING, PASSED)]), read("pdf", &[])], cx);
  let kept = |window: &Entity<SagaWindow>, cx: &mut VisualTestContext| window.read_with(cx, |window, _| (window.tabs.clone(), window.sidebar_open, window.issues_open));
  let before = kept(&window, cx);

  cx.simulate_keystrokes("ctrl-w ctrl-shift-l ctrl-r ctrl-b");
  cx.run_until_parked();
  assert_eq!(kept(&window, cx), before);
  assert!(draws(cx, "log 1: Step CSV export | Write it"));

  cx.simulate_keystrokes("ctrl-l");
  cx.run_until_parked();
  assert!(draws(cx, "title"));
  assert_eq!(shown_saga(&window, cx), "pdf");
}

#[gpui::test]
fn ctrl_enter_on_the_log_shows_the_waiting_saga_and_its_dialog(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("pdf", &[]), asking("csv", &[])], cx);

  cx.simulate_keystrokes("ctrl-enter");
  settle(cx);

  assert_eq!(shown_saga(&window, cx), "csv");
  assert!(!window.read_with(cx, |window, _| window.on_log));
  assert!(draws(cx, "dialog-close"));
}

#[gpui::test]
fn ctrl_enter_leaves_a_shown_saga_that_asks_nothing_for_one_that_does(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("pdf", &[]), asking("csv", &[])], cx);
  click(cx, "tab-0");

  cx.simulate_keystrokes("ctrl-enter");
  settle(cx);

  assert_eq!(shown_saga(&window, cx), "csv");
  assert!(draws(cx, "dialog-close"));
}

#[gpui::test]
fn ctrl_enter_keeps_the_shown_saga_when_it_asks_something(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![asking("pdf", &[]), asking("csv", &[])], cx);
  click(cx, "tab-1");
  click(cx, "dialog-close");

  cx.simulate_keystrokes("ctrl-enter");
  settle(cx);

  assert_eq!(shown_saga(&window, cx), "csv");
  assert!(draws(cx, "dialog-close"));
}

#[gpui::test]
fn ctrl_enter_stays_on_the_log_while_nothing_waits_or_the_answer_is_on_its_way(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![asking("csv", &[]), read("pdf", &[])], cx);
  window.update(cx, |window, _| window.busy.insert(fixtures::tab("/p", "csv"), Pressing { run: 1, exited_at: None }));

  cx.simulate_keystrokes("ctrl-enter");
  settle(cx);

  assert!(window.read_with(cx, |window, _| window.on_log));
}

#[gpui::test]
fn ctrl_enter_passes_over_a_saga_whose_answer_is_on_its_way_for_the_next_that_waits(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![asking("csv", &[]), asking("pdf", &[])], cx);
  window.update(cx, |window, _| window.busy.insert(fixtures::tab("/p", "csv"), Pressing { run: 1, exited_at: None }));

  cx.simulate_keystrokes("ctrl-enter");
  settle(cx);

  assert!(!window.read_with(cx, |window, _| window.on_log));
  assert_eq!(shown_saga(&window, cx), "pdf");
  assert!(draws(cx, "dialog-close"));
}

#[gpui::test]
fn ctrl_enter_leaves_a_shown_saga_whose_answer_is_on_its_way_for_the_next_that_waits(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![asking("csv", &[]), asking("pdf", &[])], cx);
  click(cx, "tab-0");
  click(cx, "dialog-close");
  window.update(cx, |window, _| window.busy.insert(fixtures::tab("/p", "csv"), Pressing { run: 1, exited_at: None }));

  cx.simulate_keystrokes("ctrl-enter");
  settle(cx);

  assert_eq!(shown_saga(&window, cx), "pdf");
  assert!(draws(cx, "dialog-close"));
}

#[gpui::test]
fn a_question_opens_no_dialog_on_the_log_and_one_dialog_on_its_tab(cx: &mut TestAppContext) {
  let waits = [(MORNING, "Step 2 waits for the user: sign-off: Show it")];
  let (window, cx) = window_of(vec![asking("csv", &waits), read("pdf", &[])], cx);
  assert!(draws(cx, "log 1: Waiting Saga | Waits for you: Show it"));
  assert!(!draws(cx, "dialog-close"));

  click(cx, "log 1: Waiting Saga | Waits for you: Show it");
  assert_eq!(shown_saga(&window, cx), "csv");
  click(cx, "dialog-close");
  assert!(!draws(cx, "dialog-close"));

  click(cx, "log-button");
  click(cx, "tab-0");
  assert!(draws(cx, "title") && !draws(cx, "dialog-close"));
}

#[gpui::test]
fn a_question_that_came_up_on_the_log_opens_its_dialog_on_its_own_tab_and_no_other(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![asking("csv", &[]), read("pdf", &[])], cx);

  click(cx, "tab-1");
  poll(&window, vec![asking("csv", &[]), read("pdf", &[])], cx);
  assert!(!draws(cx, "dialog-close"));

  click(cx, "tab-0");
  assert!(draws(cx, "title"));
  click(cx, "dialog-close");

  poll(&window, vec![asking("csv", &[]), read("pdf", &[])], cx);
  click(cx, "tab-1");
  click(cx, "tab-0");
  assert!(draws(cx, "title") && !draws(cx, "dialog-close"));
}

#[gpui::test]
fn a_chapter_that_passes_raises_a_toast_on_another_tab_and_none_on_the_log(cx: &mut TestAppContext) {
  let passes = |passed: usize| {
    let mark = |step: usize| if step <= passed { "passed" } else { "active" };
    let printed = format!("CSV\nchapter 1: Export\n  {}  1. Write it\nchapter 2: Import\n  {}  2. Read it\n", mark(1), if passed == 0 { "locked" } else { "active" });
    Read {
      view: parse::view(exited(&printed), fixtures::exited(0, fixtures::ON_2), fixtures::unmarked()),
      ..read("csv", &[])
    }
  };
  for (tab, toasts) in [(None, 0), (Some("tab-0"), 1)] {
    let (window, cx) = window_of(vec![read("pdf", &[]), passes(0)], cx);
    if let Some(tab) = tab {
      click(cx, tab);
    }

    poll(&window, vec![read("pdf", &[]), passes(1)], cx);

    assert_eq!(window.read_with(cx, |window, _| window.toasts.showing.len()), toasts, "{tab:?}");
  }
}

#[gpui::test]
fn an_empty_log_says_what_is_missing(cx: &mut TestAppContext) {
  let (window, cx) = window_of(Vec::new(), cx);
  assert!(draws(cx, "nothing has happened yet"));

  let mut refuse = |view: View| {
    window.update(cx, |window, cx| window.polled((vec![(project(), Err(view))], Vec::new()), vec![project()], 0, cx));
    cx.run_until_parked();
    ["Saga not found", "refusal-card", "nothing has happened yet"].map(|part| draws(cx, part))
  };
  assert_eq!(refuse(View::NotFound), [true, false, false]);
  assert_eq!(refuse(View::Refused(String::from("saga: cannot read config.toml"))), [false, true, false]);
}

#[gpui::test]
fn the_first_read_shows_its_progress_until_the_first_line(cx: &mut TestAppContext) {
  let first_read = FirstRead { read: 1, total: 3, settled: false };
  let (window, cx) = opened(1000., first_read, cx);
  assert!(draws(cx, "log-button") && draws(cx, "loading-track") && draws(cx, "reading 1 of 3"));

  poll(&window, vec![read("csv", &[(MORNING, PASSED)])], cx);

  assert!(draws(cx, "log 1: Step CSV export | Write it") && !draws(cx, "loading-track"));
}

#[gpui::test]
fn what_keeps_saga_from_running_shows_in_place_of_the_log(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("csv", &[(MORNING, PASSED)])], cx);

  window.update(cx, |window, cx| {
    window.trouble = Some(String::from("WSL is not installed"));
    window.show_shortcuts(false, cx);
  });
  cx.run_until_parked();

  assert!(draws(cx, "refusal-card") && !draws(cx, "log-text-1"));
}

#[gpui::test]
fn a_line_in_a_small_window_puts_its_text_at_full_width_under_its_name(cx: &mut TestAppContext) {
  for (width, stacked) in [(420., true), (719., true), (720., false)] {
    let (window, cx) = opened(width, SETTLED, cx);
    poll(&window, vec![read("csv", &[(MORNING, PASSED)])], cx);

    let (line, text) = (drawn(cx, "log 1: Step CSV export | Write it"), drawn(cx, "log-text-1"));
    assert_eq!(text.top() > line.top() + px(20.), stacked, "{width}");
    assert_eq!(text.size.width > px(width * 0.9), stacked, "{width}: {text:?}");
  }
}

#[gpui::test]
fn a_line_lights_and_takes_clicks_from_edge_to_edge_with_its_text_inside_the_margins(cx: &mut TestAppContext) {
  let time = format!("log-time-1 {}", lib::local_time::Moment::at(MORNING).to_second());
  for (width, margin) in [(420., 12.), (719., 12.), (720., 48.), (1600., 48.)] {
    let (window, cx) = opened(width, SETTLED, cx);
    for edge in [1., width - 1.] {
      poll(&window, vec![read("csv", &[(MORNING, PASSED)])], cx);
      let line = drawn(cx, "log 1: Step CSV export | Write it");
      assert_eq!((line.left(), line.right()), (px(0.), px(width)), "{width}");
      assert_eq!(drawn(cx, &time).left(), px(margin), "{width}");
      let last = if width < 720. { "log-text-1" } else { "log-glance-1 On step 3" };
      assert_eq!(drawn(cx, last).right(), px(width - margin), "{width}");

      cx.simulate_click(point(px(edge), line.center().y), Modifiers::none());
      settle(cx);
      assert!(draws(cx, "title"), "{width}: {edge}");
      click(cx, "log-button");
    }
  }
}

#[gpui::test]
fn a_log_scrolled_down_keeps_its_place_when_a_line_comes_in(cx: &mut TestAppContext) {
  let mut events: Vec<(u64, &str)> = vec![(MORNING, PASSED); 80];
  let (window, cx) = window_of(vec![read("csv", &events)], cx);
  assert!(draws(cx, "log-text-2") && !draws(cx, "log-text-80"));
  let over = point(px(500.), px(500.));
  cx.simulate_event(ScrollEvent {
    position: over,
    delta: ScrollDelta::Pixels(point(px(0.), px(-900.))),
    ..ScrollEvent::default()
  });
  cx.run_until_parked();
  let before = drawn(cx, "log-text-30").top();

  events.push((MORNING, "Step 2 passed: Review it"));
  poll(&window, vec![read("csv", &events)], cx);

  assert_eq!(drawn(cx, "log-text-31").top(), before);

  let around = read("pdf", &[(MORNING - 1, "Step 1 passed: Draw it"), (MORNING + 1, "Step 2 passed: Print it")]);
  poll(&window, vec![read("csv", &events), around], cx);

  assert_eq!(drawn(cx, "log-text-32").top(), before);
}

#[gpui::test]
fn a_window_asked_for_a_tab_opens_on_it(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  let wanted: SagaTab = fixtures::tab("/p", "pdf");
  window.update(cx, |window, _| window.opening = Some(wanted));

  poll(&window, vec![read("csv", &[(MORNING, PASSED)]), read("pdf", &[])], cx);

  assert!(draws(cx, "title"));
  assert_eq!(shown_saga(&window, cx), "pdf");
  assert_eq!(tabs::stepped(&window.read_with(cx, |window, _| window.tabs.clone()), 1).shown, 0);
}

#[gpui::test]
fn a_window_a_project_is_added_to_shows_its_tab_once_it_is_read(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  let add = |projects: &[&str]| saga_format::launch::asked(&saga_format::launch::add_bytes(&projects.iter().map(PathBuf::from).collect::<Vec<_>>()));
  let listed = |project: &str, names: &[&'static str]| {
    let view = |name: &&str| {
      (
        Listed {
          name: String::from(*name),
          lifecycle: Lifecycle::Running,
          run: 1,
        },
        running("CSV export: values that hold a comma"),
        SignOffs::default(),
      )
    };
    (PathBuf::from(project), Ok(names.iter().map(view).collect()))
  };
  let land = |cx: &mut VisualTestContext, results: Vec<crate::notices::Polled>| {
    let open = vec![project(), PathBuf::from("/q"), PathBuf::from("/none")];
    window.update(cx, |window, cx| window.polled((results, Vec::new()), open, 0, cx));
    settle(cx);
  };
  window.update(cx, |window, _| window.projects = vec![project()]);
  land(cx, vec![listed("/p", &["csv"])]);

  window.update(cx, |window, _| window.take_asked(vec![add(&["/none", "/q"])]));
  land(cx, vec![listed("/p", &["csv"]), listed("/none", &[])]);
  assert!(window.read_with(cx, |window, _| window.on_log));
  land(cx, vec![listed("/p", &["csv"]), listed("/none", &[]), listed("/q", &["pdf"])]);
  assert!(draws(cx, "title"));
  assert_eq!(shown_saga(&window, cx), "pdf");

  window.update(cx, |window, _| window.take_asked(vec![add(&["/p"])]));
  land(cx, vec![listed("/p", &["csv"]), listed("/none", &[]), listed("/q", &["pdf"])]);
  assert_eq!(shown_saga(&window, cx), "csv");
  assert_eq!(window.read_with(cx, |window, _| window.projects.clone()), [project(), PathBuf::from("/none"), PathBuf::from("/q")]);

  let shown = window.read_with(cx, |window, _| window.tabs.shown);
  window.update(cx, |window, cx| window.close_tab(shown, cx));
  land(cx, vec![listed("/p", &["csv"]), listed("/none", &[]), listed("/q", &["pdf"])]);
  assert_eq!(shown_saga(&window, cx), "pdf");
  window.update(cx, |window, _| window.take_asked(vec![add(&["/p"])]));
  land(cx, vec![listed("/p", &["csv"]), listed("/none", &[]), listed("/q", &["pdf"])]);
  assert_eq!(shown_saga(&window, cx), "csv");
}

#[gpui::test]
fn a_project_added_to_the_window_that_has_it_is_read_again(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  window.update(cx, |window, _| window.projects = vec![project()]);
  let asked = saga_format::launch::asked(&saga_format::launch::add_bytes(&[project()]));

  let reread = window.update(cx, |window, _| window.take_asked(vec![asked]));

  assert_eq!(reread, [project()]);
}

#[gpui::test]
fn a_window_that_gets_the_focus_is_the_one_used_last(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  let socket = std::env::temp_dir().join(format!("saga-focus-{}.sock", std::process::id()));
  let lock = std::fs::File::create(socket.with_extension("lock")).unwrap();
  let used = || lock.metadata().unwrap().modified().unwrap();
  window.update(cx, |window, _| window.socket = Some(socket.clone()));
  window.update_in(cx, |shown, window, cx| shown.follow_focus(window, cx));
  cx.deactivate_window();
  lock.set_modified(UNIX_EPOCH).unwrap();
  cx.run_until_parked();
  assert_eq!(used(), UNIX_EPOCH);

  cx.update(|window, _| window.activate_window());
  cx.run_until_parked();

  assert!(used() > UNIX_EPOCH);
  std::fs::remove_file(socket.with_extension("lock")).unwrap();
}

#[gpui::test]
fn the_keys_that_scroll_the_list_scroll_the_log(cx: &mut TestAppContext) {
  let events: Vec<(u64, &str)> = vec![(MORNING, PASSED); 80];
  let (_, cx) = window_of(vec![read("csv", &events)], cx);

  for (down, up) in [("space", "shift-space"), ("pagedown", "pageup")] {
    for (key, top_drawn) in [(down, false), (up, true)] {
      cx.simulate_keystrokes(key);
      let mut frames = 0;
      while draws(cx, "log-text-1") != top_drawn && frames < 400 {
        cx.executor().advance_clock(Duration::from_millis(5));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        frames += 1;
      }
      assert_eq!(draws(cx, "log-text-1"), top_drawn, "{key}");
    }
  }
}

#[gpui::test]
fn the_log_button_goes_to_the_first_tab_when_none_was_shown(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("csv", &[(MORNING, PASSED)]), read("pdf", &[])], cx);

  click(cx, "log-button");

  assert!(draws(cx, "title"));
  assert_eq!(shown_saga(&window, cx), "csv");
}

#[gpui::test]
fn a_saga_started_again_keeps_the_lines_of_its_last_run(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![read("csv", &[(MORNING, PASSED), (MORNING, "Step 2 passed: Review it")])], cx);

  let again = Read {
    run: 2,
    ..read("csv", &[(MORNING + 1000, "Step 1 passed: Write it again")])
  };
  poll(&window, vec![again], cx);

  let lines = ["log 1: Step CSV export | Write it again", "log 2: Step CSV export | Review it", "log 3: Step CSV export | Write it"];
  assert_eq!(lines.map(|line| draws(cx, line)), [true; 3]);
  click(cx, lines[2]);
  assert!(draws(cx, lines[2]) && !draws(cx, "title"));
}

#[gpui::test]
fn a_log_with_no_line_shows_the_reads_until_the_last_one_ends(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., FirstRead { read: 2, total: 3, settled: false }, cx);
  poll(&window, vec![read("csv", &[])], cx);
  assert!(draws(cx, "tab-0") && draws(cx, "log-button"));
  assert_eq!(["loading-track", "nothing has happened yet"].map(|part| draws(cx, part)), [true, false]);

  window.update(cx, |window, _| window.first_read = SETTLED);
  poll(&window, vec![read("csv", &[])], cx);
  assert_eq!(["loading-track", "nothing has happened yet"].map(|part| draws(cx, part)), [false, true]);
}

#[cfg(unix)]
fn local(at: u64) -> libc::tm {
  let seconds = (at / 1000) as libc::time_t;
  let mut found: libc::tm = unsafe { std::mem::zeroed() };
  unsafe { libc::localtime_r(&seconds, &mut found) };
  found
}

#[cfg(unix)]
#[gpui::test]
fn a_line_shows_its_local_time_and_an_earlier_day_s_heading_its_day(cx: &mut TestAppContext) {
  let today = now();
  let (_, cx) = window_of(vec![read("csv", &[(MORNING, PASSED), (today, "Step 2 passed: Review it")])], cx);

  let (new, old) = (local(today), local(MORNING));
  let clock = |at: libc::tm| format!("{:02}:{:02}:{:02}", at.tm_hour, at.tm_min, at.tm_sec);
  for shown in [
    format!("hour-label-0 {:02}:00", new.tm_hour),
    format!("log-time-1 {}", clock(new)),
    format!("hour-label-2 Dec {}, {:02}:00", old.tm_mday, old.tm_hour),
    format!("log-time-3 {}", clock(old)),
  ] {
    assert!(draws(cx, &shown), "{shown}");
  }
}

const FOR_THE_AGENT: &str = "Saga: stopped at step 3 of 3, for the agent\nprompt: Ship it\ncheck: file a.txt\nnext: work\n";

fn stopped(saga: &'static str, events: &[(u64, &str)]) -> Read {
  Read {
    view: fixtures::polled(fixtures::AT_3, FOR_THE_AGENT),
    ..read(saga, events)
  }
}

fn work(window: &Entity<SagaWindow>, saga: &str, (at, until): (u64, u64), cx: &mut VisualTestContext) {
  let worked = crate::glance::Worked {
    at: now() - at * 60_000,
    until: now() + until * 60_000,
  };
  window.update(cx, |window, cx| {
    window.workers.insert(fixtures::tab("/p", saga), worked);
    window.tick_tabs(cx);
  });
  cx.run_until_parked();
}

#[gpui::test]
fn a_tab_says_who_works_on_its_saga_and_says_it_anew_once_that_changes(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![stopped("export", &[(MORNING, "Step 2 passed: Review it")])], cx);
  drawn(cx, "tab-glance-0 On step 3");

  work(&window, "export", (2, 13), cx);
  drawn(cx, "tab-glance-0 Working on step 3, 2m ago");

  work(&window, "export", (190, 0), cx);
  drawn(cx, "tab-glance-0 Quiet for 3h");
}

#[gpui::test]
fn only_a_saga_s_newest_line_in_the_log_says_who_works_on_it(cx: &mut TestAppContext) {
  let events = [(MORNING, "Step 1 passed: Write it"), (MORNING + 1000, "Step 2 passed: Review it")];
  let (window, cx) = window_of(vec![stopped("export", &events)], cx);
  work(&window, "export", (2, 13), cx);
  window.update(cx, |_, cx| cx.notify());
  cx.run_until_parked();

  drawn(cx, "log-glance-1 Working on step 3, 2m ago");
  assert_eq!(find(cx, String::from("log-glance-2 Working on step 3, 2m ago")), None);
}

#[gpui::test]
fn a_second_that_changes_no_tab_s_words_draws_no_tab_again(cx: &mut TestAppContext) {
  let (window, cx) = window_of(vec![stopped("export", &[(MORNING, "Step 2 passed: Review it")])], cx);
  work(&window, "export", (2, 13), cx);
  let told = std::rc::Rc::new(std::cell::Cell::new(0));
  let counted = told.clone();
  let part = window.read_with(cx, |window, _| window.parts.as_ref().map(|parts| parts.tabs.clone())).expect("the parts are drawn");
  let _watch = cx.update(|_, cx| cx.observe(&part, move |_, _| counted.set(counted.get() + 1)));

  window.update(cx, |window, cx| window.tick_tabs(cx));
  cx.run_until_parked();
  assert_eq!(told.get(), 0);

  work(&window, "export", (5, 10), cx);
  assert_eq!(told.get(), 1);
}

#[gpui::test]
fn a_line_that_says_its_saga_waits_does_not_say_it_twice(cx: &mut TestAppContext) {
  let (_, cx) = window_of(vec![asking("export", &[(MORNING, "Step 2 waits for the user: sign-off: Show it")])], cx);

  assert!(draws(cx, "log 1: Waiting Saga | Waits for you: Show it"));
  assert!(!draws(cx, "log-glance-1 Waits for you"));
  assert!(draws(cx, "tab-glance-0 Waits for you"));
}

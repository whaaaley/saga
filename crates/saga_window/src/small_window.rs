use crate::components::tabs::TabState;
use crate::go_to::placement;
use crate::list_rows::ListRow;
use crate::parse::{Run, View};
use crate::tabs::{FirstRead, Launching, Lifecycle, Row};
use crate::{Project, SagaWindow, fixtures, parse, sign_off};
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualContext, VisualTestContext, px, size};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const LONG: &str = "Publish only what the reviewer approved in the last step, tell the session of each saga it names, and move each adopted or declined proposal to its folder. If it refuses because the reviewer did not answer, run the review again, read what it says in full, and write down in one line what changed since the round before, so the next reader finds the reason beside the work and not in a chat that nobody opens a second time.";

fn exited(printed: String) -> Run {
  fixtures::exited(3, &printed)
}

fn waiting() -> View {
  let steps = format!("Process: reviews shared rules and checks every project\nchapter 1: Publish\n  passed  1. Write it\n  active  2. {LONG}\n    stop     sign-off: look at it\n    asks     sign-off 91b7\n  locked  3. Ship it\n");
  let current =
    format!("Process: stopped at step 2 of 3, for the user\nstop: sign-off: look at it\nid: 91b7\nprompt: {LONG}\ncheck: the user signs off\n\nhint: the user answers this in the window\nnext: show the user the work, then stop\n");
  parse::view(exited(steps), exited(current), exited(String::from("Process 1 command_succeed\nProcess 2 user_review\nProcess 3 command_succeed\n")))
}

fn went_on(label: &str, said: &str) -> View {
  let steps = format!("Process\n  passed  1. Write it\n  {label:<7} 2. Show it\n  active  3. Write the docs\n");
  let current = format!("Process: stopped at step 3 of 3, for the agent\nstop: check failed: exit status: 1, expected 0\nmeanwhile: {said}\nprompt: Write the docs\ncheck: file a.txt\nnext: fix it\n");
  parse::view(exited(steps), exited(current), exited(String::from("Process 1 command_succeed\nProcess 2 user_review\nProcess 3 file_exists\n")))
}

fn rejected() -> View {
  let steps = format!("Process\nchapter 1: Publish\n  passed  1. Write it\n  active  2. {LONG} (round 2)\n  locked  3. Ship it\n");
  let finding = "finding: 1. src/export.rs:12: the second export overwrites the first one when both end within the same second, so one of them is lost";
  let current = format!("Process: stopped at step 2 of 3, for the agent, round 2\nstop: review rejected\nprompt: {LONG}\ncheck: an approving unlock from its opener\n{finding}\nnext: fix it\n");
  parse::view(exited(steps), exited(current), exited(String::from("Process 1 command_succeed\nProcess 2 agent_review\nProcess 3 command_succeed\n")))
}

fn shown(view: View, width: f32, cx: &mut TestAppContext) -> &mut VisualTestContext {
  opened(view, width, cx).1
}

fn opened(view: View, width: f32, cx: &mut TestAppContext) -> (Entity<SagaWindow>, &mut VisualTestContext) {
  let asks = matches!(&view, View::Saga { state: Lifecycle::User, .. }).then(fixtures::review_sign_off);
  let sign_off = asks.or_else(|| sign_off::sign_off("plan", &view, &[]));
  let (opened, cx) = cx.add_window_view(|_, cx| {
    let tab = fixtures::tab("/p", "plan");
    let mut window = SagaWindow {
      sidebar_open: false,
      issues_open: false,
      ..SagaWindow::blank(cx.focus_handle())
    };
    window.runs.insert(tab.clone(), 7);
    window.tabs.tabs.push(tab.clone());
    let project = Project {
      view: Some(view),
      event: None,
      sign_off,
      failure: None,
      agent: None,
      agent_failure: None,
      sidebar_off: false,
      screens: Vec::new(),
    };
    window.states.insert(tab, project);
    window.show_tabs(window.tabs.clone(), cx);
    window.first_read = FirstRead { read: 1, total: 1, settled: true };
    window
  });
  cx.simulate_resize(size(px(width), px(1000.)));
  cx.run_until_parked();
  (opened, cx)
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
  cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
  let at = drawn(cx, selector).center();
  cx.simulate_click(at, Modifiers::none());
  cx.run_until_parked();
}

const LINE: f32 = crate::style::ICON_SIZE;

#[gpui::test]
fn a_step_in_a_small_window_takes_most_of_its_width(cx: &mut TestAppContext) {
  for width in [420., 640.] {
    let cx = shown(waiting(), width, cx);

    let text = drawn(cx, "step-text-2").size.width;
    assert!(text >= px(width * 0.7), "{text:?} of {width}");
  }
}

#[gpui::test]
fn the_active_step_in_a_small_window_takes_its_full_width_under_its_caption(cx: &mut TestAppContext) {
  for width in [420., 640.] {
    let cx = shown(waiting(), width, cx);

    let (text, gate) = (drawn(cx, "band-step"), drawn(cx, "band-stop"));
    assert_eq!((text.size.width, gate.size.width), (px(width - 24.), px(width - 24.)));
  }
}

#[gpui::test]
fn a_finding_in_a_small_window_takes_its_full_width(cx: &mut TestAppContext) {
  for width in [420., 640.] {
    let cx = shown(rejected(), width, cx);

    assert_eq!(drawn(cx, "band-finding").size.width, px(width - 24.));
  }
}

#[gpui::test]
fn a_long_step_in_a_small_window_shows_its_first_lines_until_it_is_clicked(cx: &mut TestAppContext) {
  let cx = shown(waiting(), 420., cx);
  let heights = |cx: &mut VisualTestContext| (drawn(cx, "step-text-2").size.height, drawn(cx, "band-step").size.height);
  let (list, band) = heights(cx);
  assert!(list <= px(LINE * 4.) && band <= px(LINE * 4.), "{list:?} and {band:?}");

  click(cx, "step-text-2");
  let (opened, still) = heights(cx);
  assert!(opened > px(LINE * 6.), "{opened:?}");
  assert_eq!(still, band);

  click(cx, "step-text-2");
  click(cx, "band-step");
  let (closed, opened) = heights(cx);
  assert_eq!(closed, list);
  assert!(opened > px(LINE * 6.), "{opened:?}");
}

#[gpui::test]
fn a_long_step_leaves_the_run_log_to_the_output_until_it_is_clicked(cx: &mut TestAppContext) {
  let (opened, cx) = opened(rejected(), 900., cx);
  let printed = format!("reviewer step 2: {LONG}\nrunning 1000\nBash scripts/check test\n");
  opened.update(cx, |opened, cx| {
    let read = crate::tabs::agent_read(fixtures::exited(0, &printed), false, std::path::Path::new("/p")).unwrap();
    opened.states.values_mut().for_each(|state| state.agent = read.prepared.clone());
    opened.sidebar_open = true;
    cx.notify();
  });
  cx.run_until_parked();
  let heights = |cx: &mut VisualTestContext| (drawn(cx, "run-step").size.height, drawn(cx, "band-step").size.height);
  let (folded, band) = heights(cx);
  assert!(folded <= px(LINE * 4.), "{folded:?}");

  click(cx, "run-step");
  let (whole, still) = heights(cx);
  assert!(whole > px(LINE * 6.), "{whole:?}");
  assert_eq!(still, band);

  click(cx, "run-step");
  assert_eq!(heights(cx).0, folded);
}

#[gpui::test]
fn a_run_log_that_closes_takes_its_moving_marks_with_it(cx: &mut TestAppContext) {
  let (opened, cx) = opened(rejected(), 900., cx);
  let toggled = |open: bool, cx: &mut VisualTestContext| {
    opened.update(cx, |opened, cx| {
      let read = crate::tabs::agent_read(fixtures::exited(0, "reviewer step 2: Review it\nrunning 1000\nReading it\n"), false, std::path::Path::new("/p")).unwrap();
      opened.states.values_mut().for_each(|state| state.agent = read.prepared.clone());
      opened.sidebar_open = open;
      cx.notify();
    });
    cx.run_until_parked();
    opened.read_with(cx, |opened, cx| crate::components::moving::kept(&opened.parts.as_ref().unwrap().log.read(cx).marks))
  };
  assert!(toggled(true, cx) > 0);

  assert_eq!(toggled(false, cx), 0);
  assert!(toggled(true, cx) > 0, "the marks move again once the run log is back");
}

fn fixing(heading: &str) -> View {
  let steps = "Process\nchapter 1: Publish\n  passed  1. Write it\n  active  2. Review it (round 2)\n    active   Fix it\n  locked  3. Ship it\n";
  let current = format!("Process: {heading}\nprompt: Fix it\ncheck: command scripts/check test\nnext: fix it\n");
  parse::view(
    exited(String::from(steps)),
    exited(current),
    exited(String::from("Process 1 command_succeed\nProcess 2 agent_review\nProcess 3 command_succeed\n")),
  )
}

#[gpui::test]
fn nothing_in_a_saga_s_body_moves_but_while_saga_runs_its_gate(cx: &mut TestAppContext) {
  let moving = |heading: &str, width: f32, cx: &mut TestAppContext| {
    let (opened, cx) = opened(fixing(heading), width, cx);
    let count = |cx: &mut VisualTestContext| opened.read_with(cx, |opened, cx| crate::components::moving::kept(&opened.parts.as_ref().unwrap().body.read(cx).marks));
    let quiet = count(cx);
    let at = crate::epoch_millis();
    opened.update(cx, |opened, cx| {
      opened.workers.insert(fixtures::tab("/p", "plan"), crate::glance::Worked { at, until: at + 900_000 });
      cx.notify();
    });
    cx.run_until_parked();
    (quiet, count(cx))
  };

  let bar_row_fix_and_band = 4;
  let shining_gate_names_beside_the_row_and_band = 2;
  for (width, turning) in [(500., bar_row_fix_and_band), (900., bar_row_fix_and_band + shining_gate_names_beside_the_row_and_band)] {
    assert_eq!(moving("running step 2 of 3\nrunning: check", width, cx), (turning, turning), "at {width}");
    for still in [
      "stopped at step 2 of 3, for the agent\nstop: check failed: exit status: 1, expected 0",
      "stopped at step 2 of 3, for the user\nstop: sign-off: look at it",
    ] {
      assert_eq!(moving(still, width, cx), (0, 0), "{still} at {width}");
    }
  }
}

#[gpui::test]
fn a_saga_whose_file_can_t_be_read_has_a_button_that_closes_its_tab(cx: &mut TestAppContext) {
  let (window, cx) = opened(View::Refused(String::from("sagas/plan.toml: unknown field `goal`")), 900., cx);
  drawn(cx, "unreadable");
  assert!(cx.debug_bounds("close-pill").is_none(), "the only tab never closes");

  window.update(cx, |window, cx| {
    window.tabs.tabs.push(fixtures::tab("/q", "other"));
    cx.notify();
  });
  cx.run_until_parked();
  click(cx, "close-pill");
  assert_eq!(window.read_with(cx, |window, _| window.tabs.tabs.clone()), [fixtures::tab("/q", "other")]);
}

#[gpui::test]
fn a_tab_says_where_its_saga_stands(cx: &mut TestAppContext) {
  let shown = [
    ("running step 2 of 3\nrunning: check", "tab-glance-0 Checking step 2"),
    ("running step 2 of 3\nrunning: review", "tab-glance-0 Reviewing step 2"),
    ("running step 2 of 3\nrunning: build", "tab-glance-0 Building step 2"),
    ("stopped at step 2 of 3, for the agent\nstop: check failed: exit status: 1, expected 0", "tab-glance-0 On step 2"),
    ("stopped at step 2 of 3, for the user\nstop: sign-off: look at it", "tab-glance-0 Waits for you"),
    ("paused at step 2 of 3", "tab-glance-0 Paused"),
    ("stopped by the user at step 2 of 3", "tab-glance-0 Stopped by you"),
  ];
  for (heading, said) in shown {
    let cx = opened(fixing(heading), 900., cx).1;
    drawn(cx, said);
  }
}

#[gpui::test]
fn each_tab_shows_its_x_unhovered_but_the_only_one(cx: &mut TestAppContext) {
  let (window, cx) = opened(rejected(), 900., cx);
  assert_eq!(cx.debug_bounds("close-0"), None);

  window.update(cx, |window, cx| {
    window.tabs.tabs.push(fixtures::tab("/q", "other"));
    cx.notify();
  });
  cx.run_until_parked();

  let (tab, close) = (drawn(cx, "tab-1"), drawn(cx, "close-1"));
  assert!(close.left() >= tab.left() && close.right() <= tab.right(), "{tab:?} {close:?}");
  click(cx, "close-0");
  assert_eq!(window.read_with(cx, |window, _| window.tabs.tabs.clone()), [fixtures::tab("/q", "other")]);
}

#[gpui::test]
fn a_saga_s_page_holds_one_button_that_stops_it_or_lets_it_go_on(cx: &mut TestAppContext) {
  let shown = [
    ("running step 2 of 3\nrunning: check", "hold Stop after this check"),
    ("running step 2 of 3\nrunning: check (stops after it, by the user)", "hold Stopping after this check"),
    ("stopped at step 2 of 3, for the agent\nstop: check failed: exit status: 1, expected 0", "hold Stop"),
    ("stopped by the user at step 2 of 3", "hold Resume"),
  ];
  for (heading, said) in shown {
    for width in [420., 900.] {
      let cx = opened(fixing(heading), width, cx).1;
      let (button, title) = (drawn(cx, said), drawn(cx, "title"));
      assert!(button.right() <= px(width) && title.right() <= button.left(), "{said} at {width}: {button:?} {title:?}");
    }
  }
}

#[gpui::test]
fn a_page_with_nothing_to_stop_holds_no_such_button(cx: &mut TestAppContext) {
  let View::Saga { status, .. } = fixing("running step 2 of 3") else { panic!("no saga") };
  let preview = View::Saga {
    status,
    current: None,
    state: Lifecycle::Running,
  };
  let views = [fixing("stopped at step 2 of 3, for the user\nstop: sign-off: look at it"), fixing("complete"), preview];
  for view in views {
    let cx = opened(view, 900., cx).1;
    let held = ["hold Stop", "hold Stop after this check", "hold Resume"].map(|button| cx.debug_bounds(button).is_some());
    assert_eq!((drawn(cx, "title").size.width > px(0.), held), (true, [false; 3]));
  }
}

#[gpui::test]
fn a_pressed_button_takes_no_second_press_until_saga_answers(cx: &mut TestAppContext) {
  let (opened, cx) = opened(fixing("stopped by the user at step 2 of 3"), 900., cx);
  let pressing = crate::sign_off::Pressing { run: 7, exited_at: None };
  opened.update(cx, |opened, cx| {
    opened.busy.insert(fixtures::tab("/p", "plan"), pressing.clone());
    cx.notify();
  });
  cx.run_until_parked();

  click(cx, "hold Resume");

  opened.read_with(cx, |opened, _| assert_eq!(opened.busy.values().collect::<Vec<_>>(), [&pressing]));
}

#[gpui::test]
fn a_saga_s_icon_turns_only_while_saga_runs_its_gate(cx: &mut TestAppContext) {
  let going = |heading: &str, cx: &mut TestAppContext| {
    opened(fixing(heading), 900., cx)
      .0
      .read_with(cx, |window, _| [window.going(&fixtures::tab("/p", "plan")), window.going(&fixtures::tab("/p", "unread"))])
  };

  assert_eq!(going("running step 2 of 3\nrunning: check", cx), [TabState::Running, TabState::Quiet]);
  assert_eq!(going("stopped at step 2 of 3, for the agent\nstop: check failed: exit status: 1, expected 0", cx), [TabState::Quiet, TabState::Quiet]);
}

#[gpui::test]
fn a_long_step_in_a_wider_window_leaves_the_check_and_the_next_action_in_view(cx: &mut TestAppContext) {
  let cx = shown(rejected(), 900., cx);
  cx.simulate_resize(size(px(900.), px(600.)));
  cx.run_until_parked();

  let next = drawn(cx, "band-next");
  assert!(next.bottom() <= px(600. - crate::style::FOOT_HEIGHT), "{next:?}");
}

#[gpui::test]
fn a_long_step_in_a_wider_window_opens_in_the_list_and_the_band_apart(cx: &mut TestAppContext) {
  let cx = shown(rejected(), 900., cx);
  let heights = |cx: &mut VisualTestContext| ["step-text-2", "band-step"].map(|text| drawn(cx, text).size.height);
  let [list, band] = heights(cx);
  assert!(list <= px(LINE * 4.) && band <= px(LINE * 4.), "{list:?} and {band:?}");

  click(cx, "step-text-2");
  let [opened, still] = heights(cx);
  assert!(opened > px(LINE * 5.) && still == band, "{opened:?} and {still:?}");

  click(cx, "band-step");
  let [_, opened] = heights(cx);
  assert!(opened > px(LINE * 5.), "{opened:?}");
}

#[gpui::test]
fn a_click_on_a_short_step_leaves_the_long_one_closed(cx: &mut TestAppContext) {
  let cx = shown(waiting(), 420., cx);
  let heights = |cx: &mut VisualTestContext| ["step-text-1", "step-text-2"].map(|step| drawn(cx, step).size.height);
  let before = heights(cx);

  click(cx, "step-text-1");
  assert_eq!(heights(cx), before);
}

#[gpui::test]
fn a_waiting_step_in_a_small_window_shows_accept_and_reject(cx: &mut TestAppContext) {
  for width in [420., 640.] {
    let cx = shown(waiting(), width, cx);

    let band = drawn(cx, "band-step").top();
    for button in ["accept", "reject"] {
      let button = drawn(cx, button);
      assert!(button.right() <= px(width) && button.bottom() <= band, "{button:?} over {band:?}");
    }
  }
}

#[gpui::test]
fn a_long_saga_name_in_a_small_window_leaves_its_state_whole(cx: &mut TestAppContext) {
  for width in [420., 640.] {
    let cx = shown(waiting(), width, cx);

    let (title, state) = (drawn(cx, "title"), drawn(cx, "state"));
    assert!(title.right() <= state.left(), "{title:?} runs into {state:?}");
    assert!(state.right() <= px(width - 12.), "{state:?} leaves the window");
  }
}

#[gpui::test]
fn a_list_beside_the_issues_takes_most_of_the_width_left(cx: &mut TestAppContext) {
  let cx = shown(waiting(), 840., cx);
  let window = cx.window_handle().downcast::<SagaWindow>().unwrap();
  window.update(cx, |opened, window, cx| opened.toggle_issues(window, cx)).unwrap();
  cx.run_until_parked();

  let text = drawn(cx, "step-text-2").size.width;
  assert!(text >= px((840. - 380.) * 0.7), "{text:?}");
}

#[gpui::test]
fn a_wide_window_keeps_its_columns(cx: &mut TestAppContext) {
  let cx = shown(waiting(), 1280., cx);

  let bounds = ["step-text-2", "band-step", "band-stop"].map(|selector| drawn(cx, selector));
  let columns = bounds.map(|bounds| (f32::from(bounds.left()), f32::from(bounds.size.width), f32::from(bounds.size.height)));
  assert_eq!(columns, [(93., 1048., 96.), (174., 967., 96.), (174., 1094., 24.)]);
}

fn asks_for_a_frame(cx: &mut VisualTestContext) -> bool {
  let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
  cx.run_until_parked();
  asked > 0
}

#[gpui::test]
fn a_named_row_is_found_while_the_list_rests_at_its_end(cx: &mut TestAppContext) {
  let (opened, cx) = opened(rejected(), 1280., cx);
  let _ = [(); 4].map(|()| asks_for_a_frame(cx));
  opened.update(cx, |opened, cx| {
    opened.launching = Some(Launching::new(String::from("plan"), Some(Row::Step(3))));
    opened.place = Some(false);
    cx.notify();
  });
  cx.run_until_parked();

  let _ = [(); 6].map(|()| asks_for_a_frame(cx));

  assert!(opened.read_with(cx, |opened, _| opened.launching.as_ref().is_some_and(|launching| launching.placed)));
}

fn reviewed(findings: usize) -> View {
  let lines: String = (1..=findings).map(|number| format!("      open     {number}. finding {number}\n")).collect();
  let later: String = (3..=40).map(|number| format!("  locked  {number}. Later\n")).collect();
  let steps = format!("Process\n  passed  1. Write it\n  active  2. Review it\n    round 1\n{lines}{later}");
  let current = "Process: running step 2 of 40\nprompt: Review it\ncheck: the reviewer approves\nnext: stop\n";
  parse::view(exited(steps), exited(String::from(current)), exited(String::from("Process 2 agent_review\n")))
}

fn read_again(opened: &Entity<SagaWindow>, view: View, cx: &mut VisualTestContext) {
  opened.update(cx, |opened, cx| {
    let state = opened.states.get_mut(&fixtures::tab("/p", "plan")).expect("the saga");
    let moved = placement(state.view.as_ref(), &view);
    state.view = Some(view);
    opened.go_along(moved);
    cx.notify();
  });
  frames(cx);
}

fn frames(cx: &mut VisualTestContext) {
  for _ in 0..200 {
    cx.executor().advance_clock(Duration::from_millis(16));
    asks_for_a_frame(cx);
  }
}

fn row_top(opened: &Entity<SagaWindow>, title: &str, cx: &mut VisualTestContext) -> Option<f32> {
  top_of(opened, |row| matches!(row, ListRow::Detail(step) if step.title.contains(title)), cx)
}

fn top_of(opened: &Entity<SagaWindow>, wanted: impl Fn(&ListRow) -> bool, cx: &mut VisualTestContext) -> Option<f32> {
  opened.read_with(cx, |opened, _| {
    let rows = opened.lazy.borrow().rows.clone();
    let item = rows.iter().position(wanted)?;
    let list = opened.list();
    list.item(item).map(|row| f32::from(row.top() - list.view().top()))
  })
}

fn three_steps(findings: usize) -> View {
  let lines: String = (1..=findings).map(|number| format!("      open     {number}. finding {number}\n")).collect();
  let steps = format!("Saga\n  passed  1. Write it\n  active  2. Review it\n    round 1\n{lines}  locked  3. Ship it\n");
  fixtures::polled(&steps, fixtures::ON_2)
}

#[gpui::test]
fn a_saga_shorter_than_the_window_stays_at_the_top_as_steps_pass_and_lines_come_in(cx: &mut TestAppContext) {
  let first = |row: &ListRow| matches!(row, ListRow::Step(step) if step.number == 1);
  let (opened, cx) = opened(fixtures::polled(fixtures::AT_2, fixtures::ON_2), 1280., cx);
  frames(cx);

  let mut tops = vec![top_of(&opened, first, cx)];
  for view in [three_steps(3), three_steps(6), fixtures::polled(fixtures::AT_3, fixtures::ON_3)] {
    read_again(&opened, view, cx);
    tops.push(top_of(&opened, first, cx));
  }

  assert_eq!(tops, [Some(0.); 4]);
}

#[gpui::test]
fn a_long_active_step_opens_at_its_newest_line_and_follows_the_next_one(cx: &mut TestAppContext) {
  let (opened, cx) = opened(reviewed(60), 1280., cx);
  frames(cx);
  let height = opened.read_with(cx, |opened, _| f32::from(opened.list().view().size.height));

  let opened_at = row_top(&opened, "finding 60", cx).expect("the newest line is drawn");
  read_again(&opened, reviewed(75), cx);
  let followed_to = row_top(&opened, "finding 75", cx).expect("the line that came in is drawn");

  assert!((opened_at - height / 2.).abs() < 40., "{opened_at} of {height}");
  assert!((followed_to - height / 2.).abs() < 40., "{followed_to} of {height}");
}

fn scroll_by(opened: &Entity<SagaWindow>, distance: f32, cx: &mut VisualTestContext) {
  opened.update(cx, |opened, cx| {
    let list = opened.list();
    list.jump(list.scrolled() + distance);
    cx.notify();
  });
  frames(cx);
}

/// The first finding in view and how far down the list it is.
fn read_now(opened: &Entity<SagaWindow>, cx: &mut VisualTestContext) -> (String, f32) {
  let mut titles = (1..=60).map(|number| format!("{number}. finding {number}"));
  let shown = titles.find_map(|title| Some((title.clone(), row_top(opened, &title, cx).filter(|top| *top >= 0.)?)));
  shown.expect("a finding is in view")
}

#[gpui::test]
fn someone_reading_up_in_a_long_active_step_stays_there_as_lines_come_in(cx: &mut TestAppContext) {
  let (opened, cx) = opened(reviewed(60), 1280., cx);
  frames(cx);
  scroll_by(&opened, -1_000., cx);
  let before = read_now(&opened, cx);

  read_again(&opened, reviewed(75), cx);

  assert_eq!(read_now(&opened, cx), before);
}

#[gpui::test]
fn someone_reading_up_stays_there_when_a_taller_list_shows_the_newest_line_by_itself(cx: &mut TestAppContext) {
  let (opened, cx) = opened(reviewed(60), 1280., cx);
  cx.simulate_resize(size(px(1280.), px(500.)));
  frames(cx);
  scroll_by(&opened, -300., cx);
  let before = read_now(&opened, cx);

  cx.simulate_resize(size(px(1280.), px(1200.)));
  frames(cx);
  assert!(row_top(&opened, "60. finding 60", cx).is_some(), "the taller list shows the newest line");
  read_again(&opened, reviewed(75), cx);

  assert_eq!(read_now(&opened, cx), before);
}

#[gpui::test]
fn the_buttons_that_come_in_near_the_title_of_a_long_step_are_brought_into_view(cx: &mut TestAppContext) {
  let (opened, cx) = opened(reviewed(60), 1280., cx);
  frames(cx);
  let buttons = |row: &ListRow| *row == ListRow::Buttons(2);

  opened.update(cx, |opened, cx| {
    let state = opened.states.get_mut(&fixtures::tab("/p", "plan")).expect("the saga");
    state.sign_off = Some(fixtures::review_sign_off());
    cx.notify();
  });
  frames(cx);

  let height = opened.read_with(cx, |opened, _| f32::from(opened.list().view().size.height));
  assert!(top_of(&opened, buttons, cx).is_some_and(|top| top > 0. && top < height));
}

#[gpui::test]
fn a_step_added_to_a_complete_saga_is_gone_to_though_someone_scrolled_away(cx: &mut TestAppContext) {
  let passed: String = (1..=80).map(|number| format!("  passed  {number}. Step {number}\n")).collect();
  let done = parse::view(exited(format!("Process\n{passed}complete\n")), exited(String::from("Process: complete\n")), exited(String::new()));
  let current = "Process: running step 81 of 81\nprompt: Tell them\ncheck: file a.txt\nnext: stop\n";
  let added = parse::view(exited(format!("Process\n{passed}  active  81. Tell them\n")), exited(String::from(current)), exited(String::new()));
  let (opened, cx) = opened(done, 1280., cx);
  frames(cx);
  scroll_by(&opened, -1_000., cx);

  read_again(&opened, added, cx);

  let last = |row: &ListRow| matches!(row, ListRow::Step(line) if line.number == 81);
  assert!(top_of(&opened, last, cx).is_some());
}

#[gpui::test]
fn someone_who_scrolls_back_to_the_newest_line_follows_it_again(cx: &mut TestAppContext) {
  let (opened, cx) = opened(reviewed(60), 1280., cx);
  frames(cx);
  scroll_by(&opened, -1_000., cx);
  scroll_by(&opened, 1_000., cx);

  read_again(&opened, reviewed(75), cx);

  assert!(row_top(&opened, "finding 75", cx).is_some());
}

#[gpui::test]
fn a_waiting_tab_pulses_on_every_frame_with_or_without_the_focus(cx: &mut TestAppContext) {
  let cx = shown(waiting(), 640., cx);
  cx.update(|window, _| window.activate_window());
  cx.run_until_parked();
  assert_eq!([(); 6].map(|()| asks_for_a_frame(cx)), [true; 6]);

  cx.deactivate_window();

  assert_eq!([(); 6].map(|()| asks_for_a_frame(cx)), [true; 6]);
}

#[gpui::test]
fn a_question_the_saga_went_on_past_keeps_its_tab_waiting_until_it_is_answered(cx: &mut TestAppContext) {
  let asks = shown(went_on("waiting", "step 2 waits for the user: Show it (91b7)"), 640., cx);
  drawn(asks, "tab-glance-0 Waits for you");
  drawn(asks, "band-meanwhile");
  assert_eq!([(); 6].map(|()| asks_for_a_frame(asks)), [true; 6]);

  let answered = shown(went_on("locked", "step 2 was accepted, taken up once this chapter ends"), 640., cx);
  drawn(answered, "tab-glance-0 On step 3");
  drawn(answered, "band-meanwhile");
  assert!([(); 6].map(|()| asks_for_a_frame(answered)).contains(&false));
}

#[gpui::test]
fn a_poll_that_finds_nothing_new_draws_only_the_times_once_a_second(cx: &mut TestAppContext) {
  let cx = shown(waiting(), 640., cx);
  let window = cx.window_handle().downcast::<SagaWindow>().unwrap();
  let drawn = Rc::new(RefCell::new(Vec::new()));
  window
    .update(cx, |window, _, cx| {
      let parts = window.parts.clone().unwrap();
      for (name, part) in [("tabs", parts.tabs), ("body", parts.body), ("log", parts.log), ("foot", parts.foot)] {
        let drawn = drawn.clone();
        cx.observe(&part, move |_, _, _| drawn.borrow_mut().push(name)).detach();
      }
    })
    .unwrap();
  let polled = |ago: Duration, trouble: Option<&str>, cx: &mut VisualTestContext| {
    drawn.borrow_mut().clear();
    let begun = window.update(cx, |window, _, cx| {
      window.clock = Instant::now() - ago;
      window.begin_poll(Vec::new(), trouble.map(String::from), cx)
    });
    begun.unwrap();
    cx.run_until_parked();
    drawn.borrow().clone()
  };

  assert_eq!(polled(Duration::ZERO, None, cx), Vec::<&str>::new());
  assert_eq!(polled(Duration::from_secs(1), None, cx), ["body", "log", "foot"]);
  assert_eq!(polled(Duration::ZERO, Some("WSL is not installed"), cx), ["tabs", "body", "log", "foot"]);
  assert_eq!(polled(Duration::ZERO, Some("WSL is not installed"), cx), Vec::<&str>::new());
}

fn twelve_tabs(width: f32, cx: &mut TestAppContext) -> &mut VisualTestContext {
  let cx = shown(waiting(), width, cx);
  show(cx, |window| {
    window.tabs.tabs = (0..12).map(|index| fixtures::tab("/p", &format!("review-{index}"))).collect();
    window.tabs.shown = 0;
  });
  cx
}

fn show(cx: &mut VisualTestContext, change: impl FnOnce(&mut SagaWindow)) {
  let window = cx.window_handle().downcast::<SagaWindow>().unwrap();
  window
    .update(cx, |window, _, cx| {
      change(window);
      cx.notify();
    })
    .unwrap();
  settle(cx);
}

fn settle(cx: &mut VisualTestContext) {
  cx.run_until_parked();
  let _ = [(); 3].map(|()| asks_for_a_frame(cx));
}

const TABS: [&str; 12] = ["tab-0", "tab-1", "tab-2", "tab-3", "tab-4", "tab-5", "tab-6", "tab-7", "tab-8", "tab-9", "tab-10", "tab-11"];

fn in_view(cx: &mut VisualTestContext, tab: usize) -> bool {
  let (bar, tab) = (drawn(cx, "tab-bar"), drawn(cx, TABS[tab]));
  tab.left() >= bar.left() && tab.right() <= bar.right()
}

#[gpui::test]
fn the_shown_tab_of_twelve_is_whole_in_view_and_every_name_can_be_read(cx: &mut TestAppContext) {
  for width in [1280., 420.] {
    let cx = twelve_tabs(width, cx);
    let widths = TABS.map(|tab| drawn(cx, tab).size.width);
    assert!(widths.iter().all(|tab| *tab >= px(130.)), "{widths:?} at {width}");
    for shown in [0, 11, 5, 0, 7] {
      show(cx, |window| window.tabs.shown = shown);

      assert!(in_view(cx, shown), "tab {shown} at {width}");
    }
  }
}

#[gpui::test]
fn the_shown_tab_stays_in_view_when_the_window_narrows_or_tabs_come_before_it(cx: &mut TestAppContext) {
  let cx = twelve_tabs(1280., cx);
  show(cx, |window| window.tabs.shown = 6);

  cx.simulate_resize(size(px(420.), px(1000.)));
  settle(cx);
  assert!(in_view(cx, 6), "after the window narrows");

  show(cx, |window| {
    window.tabs.tabs.rotate_right(5);
    window.tabs.shown = 11;
  });
  assert!(in_view(cx, 11), "after five tabs come before it");
}

#[gpui::test]
fn a_tab_bar_scrolled_by_hand_stays_there_until_another_tab_is_shown(cx: &mut TestAppContext) {
  let cx = twelve_tabs(420., cx);
  let over = drawn(cx, "tab-bar").center();
  cx.simulate_event(gpui::ScrollEvent {
    position: over,
    delta: gpui::ScrollDelta::Pixels(gpui::point(px(-900.), px(0.))),
    ..gpui::ScrollEvent::default()
  });
  let window = cx.window_handle().downcast::<SagaWindow>().unwrap();
  window.update(cx, |_, _, cx| cx.notify()).unwrap();
  settle(cx);
  assert!(!in_view(cx, 0), "a redraw leaves the bar where it was scrolled");

  show(cx, |window| window.tabs.shown = 1);
  assert!(in_view(cx, 1));
}

fn with_both_sidebars<'a>(width: f32, event: &str, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
  let cx = shown(rejected(), width, cx);
  show(cx, |window| {
    window.sidebar_open = true;
    window.issues_open = true;
    window.states.values_mut().for_each(|state| state.event = Some((0, String::from(event))));
  });
  cx
}

#[gpui::test]
fn the_two_bars_cross_the_window_with_the_sidebars_between_them(cx: &mut TestAppContext) {
  let cx = with_both_sidebars(1600., "Step 1 passed: Write it", cx);

  let foot = drawn(cx, "status-bar");
  assert_eq!((foot.left(), foot.right(), foot.bottom()), (px(0.), px(1600.), px(1000.)));
  for sidebar in ["issues-sidebar", "run-log"] {
    let sidebar = drawn(cx, sidebar);
    assert_eq!((sidebar.top(), sidebar.bottom()), (px(crate::style::TOP_BAR_HEIGHT), foot.top()));
  }
}

#[gpui::test]
fn a_sidebar_s_button_opens_and_closes_it_and_moves_nothing_in_the_bars(cx: &mut TestAppContext) {
  let cx = with_both_sidebars(1600., "Step 1 passed: Write it", cx);
  let places = |cx: &mut VisualTestContext| ["log-button", "tab-0", "issues-toggle", "raw-toggle", "sidebar-toggle"].map(|part| drawn(cx, part));
  let open = places(cx);
  assert!(open[2].left() == px(6.) && open[4].right() == px(1594.), "{open:?}");

  for (button, sidebar) in [("issues-toggle", "issues-sidebar"), ("sidebar-toggle", "run-log")] {
    click(cx, button);
    assert!(cx.debug_bounds(sidebar).is_none(), "{sidebar} is still open");
    assert_eq!(places(cx), open);
  }
  click(cx, "issues-toggle");
  assert!(cx.debug_bounds("issues-sidebar").is_some());
}

#[gpui::test]
fn a_press_on_a_sidebar_too_wide_for_the_window_opens_it_once_it_fits(cx: &mut TestAppContext) {
  let cx = with_both_sidebars(420., "Step 1 passed: Write it", cx);
  assert!(cx.debug_bounds("issues-sidebar").is_none() && cx.debug_bounds("run-log").is_none());

  click(cx, "issues-toggle");
  click(cx, "sidebar-toggle");
  cx.simulate_resize(size(px(1600.), px(1000.)));
  settle(cx);

  assert!(cx.debug_bounds("issues-sidebar").is_some() && cx.debug_bounds("run-log").is_some());
}

#[gpui::test]
fn a_long_event_in_a_small_window_leaves_its_time_and_the_buttons_whole(cx: &mut TestAppContext) {
  let cx = with_both_sidebars(420., LONG, cx);

  let mut edge = px(0.);
  for part in ["issues-toggle", "status-ago", "raw-toggle", "sidebar-toggle"].map(|part| drawn(cx, part)) {
    assert!(part.left() >= edge && part.size.width > px(20.), "{part:?} after {edge:?}");
    edge = part.right();
  }
  assert!(edge <= px(420.), "{edge:?}");
}

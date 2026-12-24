use crate::parse::{Run, View};
use crate::tabs::{FirstRead, Lifecycle};
use crate::{Project, SagaWindow, fixtures, parse};
use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualContext, VisualTestContext, px, size};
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

fn rejected() -> View {
  let steps = format!("Process\nchapter 1: Publish\n  passed  1. Write it\n  active  2. {LONG} (round 2)\n  locked  3. Ship it\n");
  let finding = "finding: 1. src/export.rs:12: the second export overwrites the first one when both end within the same second, so one of them is lost";
  let current = format!("Process: stopped at step 2 of 3, for the agent, round 2\nstop: review rejected\nprompt: {LONG}\ncheck: an approving unlock from its opener\n{finding}\nnext: fix it\n");
  parse::view(exited(steps), exited(current), exited(String::from("Process 1 command_succeed\nProcess 2 agent_review\nProcess 3 command_succeed\n")))
}

fn shown(view: View, width: f32, cx: &mut TestAppContext) -> &mut VisualTestContext {
  let sign_off = matches!(&view, View::Saga { state: Lifecycle::User, .. }).then(fixtures::review_sign_off);
  let (_, cx) = cx.add_window_view(|_, cx| {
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
  cx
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
  window.update(cx, |window, _, cx| window.toggle_issues(cx)).unwrap();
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
fn a_waiting_tab_pulses_four_times_a_second_without_the_focus(cx: &mut TestAppContext) {
  let cx = shown(waiting(), 640., cx);
  cx.update(|window, _| window.activate_window());
  cx.run_until_parked();
  assert_eq!([(); 6].map(|()| asks_for_a_frame(cx)), [true; 6]);

  cx.deactivate_window();
  let _ = [(); 4].map(|()| asks_for_a_frame(cx));

  assert_eq!([(); 4].map(|()| asks_for_a_frame(cx)), [false; 4]);

  for _ in 0..2 {
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    assert_eq!([(); 3].map(|()| asks_for_a_frame(cx)), [true, false, false], "the tab pulses again after a quarter of a second");
  }
}

#[gpui::test]
fn a_poll_that_finds_nothing_new_draws_only_the_times_once_a_second(cx: &mut TestAppContext) {
  let cx = shown(waiting(), 640., cx);
  let window = cx.window_handle().downcast::<SagaWindow>().unwrap();
  let drawn = Rc::new(RefCell::new(Vec::new()));
  window
    .update(cx, |window, _, cx| {
      let parts = window.parts.clone().unwrap();
      for (name, part) in [("tabs", parts.tabs), ("body", parts.body), ("log", parts.log)] {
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
  assert_eq!(polled(Duration::from_secs(1), None, cx), ["body", "log"]);
  assert_eq!(polled(Duration::ZERO, Some("WSL is not installed"), cx), ["tabs", "body", "log"]);
  assert_eq!(polled(Duration::ZERO, Some("WSL is not installed"), cx), Vec::<&str>::new());
}

use crate::issues::{Issue, IssueStatus};
use crate::style::{EDGE, LINE, MONO_FAMILY, MUTED, SURFACE, TEXT};
use gpui::{AnyElement, App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, canvas, div, px, rgb};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub(super) const STEPS: usize = 2_000;
const STEPS_A_CHAPTER: usize = 10;
pub(super) const ROUNDS: usize = if cfg!(test) { 3 } else { 60 };
const CHECK_LINES: usize = if cfg!(test) { 120 } else { 1_500 };
const COMMANDS_A_ROUND: usize = 10;
const PAST_RUNS: usize = 4;
pub(super) const ISSUES: usize = 2_000;
const ISSUES_A_CHAIN: usize = 10;
const PAST_ROUNDS: usize = if cfg!(test) { 1 } else { 3 };
pub(super) const ARRIVING_LINES: usize = 40;

const SHOWN_TIME: Duration = Duration::from_secs(2);
const WARM_UP: Duration = Duration::from_secs(1);
const SWEEP_SPEED: f32 = 4_000.;
const LONGEST_STEP: Duration = Duration::from_millis(100);
const LINES_EVERY: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Meter {
  began: Option<Instant>,
  frames: VecDeque<(Instant, Duration)>,
}

thread_local! {
  static METER: RefCell<Meter> = RefCell::default();
  static DRIVEN: Cell<bool> = const { Cell::new(false) };
}

impl Meter {
  fn end(&mut self, now: Instant, kept: Option<Duration>) {
    let Some(began) = self.began.take() else { return };
    self.frames.push_back((now, now.duration_since(began)));
    while let Some(kept) = kept
      && self.frames.front().is_some_and(|(ended, _)| now.duration_since(*ended) > kept)
    {
      self.frames.pop_front();
    }
  }

  fn report(&self) -> String {
    let (Some((first, _)), Some((last, _))) = (self.frames.front(), self.frames.back()) else {
      return String::from("no frame yet");
    };
    let mut spent: Vec<f64> = self.frames.iter().map(|(_, spent)| spent.as_secs_f64() * 1000.).collect();
    spent.sort_by(f64::total_cmp);
    let (middle, slow, worst) = (spent[spent.len() / 2], spent[spent.len() * 95 / 100], spent[spent.len() - 1]);
    let seconds = last.duration_since(*first).as_secs_f64();
    let rate = if seconds > 0. { (self.frames.len() - 1) as f64 / seconds } else { 0. };
    format!("{:.1} ms a frame, 95th {:.1} ms, worst {:.1} ms, {:.0} frames a second", middle, slow, worst, rate)
  }
}

pub(crate) fn begin_frame() {
  METER.with_borrow_mut(|meter| meter.began = Some(Instant::now()));
}

fn forget_frames() {
  METER.with_borrow_mut(|meter| *meter = Meter::default());
}

fn report() -> String {
  METER.with_borrow(Meter::report)
}

pub(crate) fn measure(time: Duration, cx: &mut App, done: impl FnOnce(String, &mut App) + 'static) {
  DRIVEN.set(true);
  cx.spawn(async move |cx| {
    cx.background_executor().timer(WARM_UP).await;
    forget_frames();
    cx.background_executor().timer(time).await;
    cx.update(|cx| done(report(), cx));
  })
  .detach();
}

pub(super) fn end_of_frame() -> AnyElement {
  canvas(|_, _, _| (), |_, _, _, _| METER.with_borrow_mut(|meter| meter.end(Instant::now(), (!DRIVEN.get()).then_some(SHOWN_TIME))))
    .absolute()
    .size(px(1.))
    .into_any_element()
}

pub(super) struct Sweep {
  pub(super) on: Rc<Cell<bool>>,
  down: Cell<bool>,
  moved: Cell<Option<Instant>>,
}

fn swept(scrolled: f32, overflow: f32, down: bool, moved: f32) -> (f32, bool) {
  let to = if down { scrolled + moved } else { scrolled - moved };
  match to {
    to if to >= overflow => (overflow, false),
    to if to <= 0. => (0., true),
    to => (to, down),
  }
}

impl Sweep {
  pub(super) fn new() -> Sweep {
    Sweep {
      on: Rc::new(Cell::new(DRIVEN.get())),
      down: Cell::new(true),
      moved: Cell::new(None),
    }
  }

  pub(super) fn beside(&self) -> Sweep {
    Sweep { on: self.on.clone(), ..Sweep::new() }
  }

  pub(super) fn step(&self, scrolled: f32, overflow: f32, now: Instant) -> Option<f32> {
    if !self.on.get() {
      self.moved.set(None);
      return None;
    }
    if overflow <= 0. {
      return None;
    }
    let since = self.moved.replace(Some(now)).map_or(Duration::ZERO, |moved| now.duration_since(moved).min(LONGEST_STEP));
    let (to, down) = swept(scrolled, overflow, self.down.get(), since.as_secs_f32() * SWEEP_SPEED);
    self.down.set(down);
    Some(to)
  }
}

pub(super) struct Arriving {
  on: Cell<bool>,
  began: Instant,
}

impl Arriving {
  pub(super) fn new() -> Arriving {
    Arriving {
      on: Cell::new(DRIVEN.get()),
      began: Instant::now(),
    }
  }

  pub(super) fn more(&self, now: Instant) -> bool {
    self.on.get() && (now.duration_since(self.began).as_millis() / LINES_EVERY.as_millis()) % 2 == 1
  }
}

fn toggle(name: &'static str, on: &Cell<bool>, flip: impl Fn() + 'static) -> AnyElement {
  let button = div()
    .id(name)
    .debug_selector(move || format!("stress-{}", name))
    .flex_none()
    .px_3()
    .py_1()
    .rounded_full()
    .border_1()
    .border_color(rgb(LINE))
    .cursor_pointer();
  let button = if on.get() { button.bg(rgb(LINE)).text_color(rgb(TEXT)) } else { button.bg(rgb(SURFACE)).text_color(rgb(MUTED)) };
  button.on_click(move |_, _, _| flip()).child(name).into_any_element()
}

pub(super) fn controls(sweep: &Sweep, arriving: Option<&Rc<Arriving>>) -> AnyElement {
  let flipped = sweep.on.clone();
  let sweep = toggle("Sweep", &sweep.on, move || flipped.set(!flipped.get()));
  let arriving = arriving.cloned().map(|arriving| {
    let flipped = arriving.clone();
    toggle("New lines", &arriving.on, move || flipped.on.set(!flipped.on.get()))
  });
  let said = div().flex_1().min_w(px(0.)).font_family(MONO_FAMILY).text_size(px(12.)).child(report());
  div()
    .flex_none()
    .flex()
    .items_center()
    .gap_2()
    .p(px(EDGE))
    .border_b_1()
    .border_color(rgb(LINE))
    .child(said)
    .child(sweep)
    .children(arriving)
    .into_any_element()
}

pub(super) fn long_saga(steps: usize) -> (String, String, String) {
  let (mut status, mut marks) = (String::from("Long saga\n"), String::new());
  let active = steps / 2;
  for step in 1..=steps {
    let chapter = step.div_ceil(STEPS_A_CHAPTER);
    if step % STEPS_A_CHAPTER == 1 {
      if chapter % 10 == 1 {
        let _ = writeln!(status, "milestone {}: Milestone {}", chapter / 10 + 1, chapter / 10 + 1);
      }
      let _ = writeln!(status, "chapter {} / feature green: Add part {} of the export, from its contract to its commit", chapter, chapter);
      if chapter > 1 {
        let _ = writeln!(status, "    needs {}", chapter - 1);
      }
      if step <= active {
        let _ = writeln!(status, "    began {}", 1_797_738_023_289 + step * 1_000);
      }
    }
    let review = step % 3 == 0;
    let label = if step < active {
      "passed"
    } else if step == active {
      "active"
    } else {
      "locked"
    };
    let rounds = if review && step < active { " (2 rounds)" } else { "" };
    let _ = writeln!(
      status,
      "  {}  {}. Write step {} of the export in crates/export/src/writer.rs as README.md's Export section states it, so a value holding a comma, a quote or a newline comes back whole, and cover each line it adds with a test{}",
      label, step, step, rounds
    );
    if review && step < active {
      let _ = writeln!(
        status,
        "    round 1\n      answered 1. medium harm, certain: crates/export/src/writer.rs:{}: A value holding a comma and a quote ends its field early, since the quote is written before it is doubled, so a reader takes the rest of the row as a column of its own. Double each quote before the field is wrapped, as RFC 4180 section 2.7 states, and cover it with a test. (rule: every value reads back)\n      answered 2. medium harm, certain: crates/export/tests/writer.rs:{}: The test reads only the first row back, so a broken second row passes unseen. (rule: every row is written)\n    round 2",
        step, step
      );
    }
    let _ = writeln!(marks, "{} {}", step, if review { "agent_review" } else { "command_succeed" });
  }
  let current = format!(
    "Long saga: running step {} of {}\nprompt: Write step {} of the export\ncheck: command scripts/check test\nnext: run saga go\n",
    active, steps, active
  );
  (status, current, marks)
}

fn check_round(log: &mut String, round: usize, lines: usize) {
  let _ = writeln!(log, "run: started {} check round {}\ntool: scripts/check cov", 1_797_741_740_736_usize + round * 60_000, round);
  for line in 0..lines {
    let _ = match line % 100 {
      99 => writeln!(log, "tool+ {}", "error[E0308]: mismatched types, expected `&str`, found `String` in crates/export/src/writer.rs ".repeat(6)),
      _ => writeln!(log, "tool+ test components::export::tests::a_value_holding_case_{}_{}_comes_back_whole ... ok", round, line),
    };
  }
}

fn review_round(log: &mut String, round: usize) {
  let _ = writeln!(log, "run: started {} reviewer round {}", 1_797_741_740_736_usize + round * 60_000 + 30_000, round);
  for command in 1..=COMMANDS_A_ROUND {
    let _ = writeln!(log, "tool: cargo test --test export case_{}_{} -- --nocapture", round, command);
    let _ = writeln!(log, "The writer quotes nothing yet, so a comma splits its value in two, and every later column of that row moves one place to the right.");
    let _ = writeln!(
      log,
      "Read src/export.rs\n--- a/src/export.rs\n+++ b/src/export.rs\n@@ -{},3 +{},4 @@ fn write_value(out: &mut String, value: &str) {{",
      command, command
    );
    let _ = writeln!(
      log,
      " fn write_value(out: &mut String, value: &str) {{\n-  out.push_str(value);\n+  let quoted = value.contains(',');\n+  out.push_str(&value.replace('\"', \"'\"));\n }}"
    );
  }
  let _ = writeln!(log, "run: ended {} rejected", 1_797_741_740_736_usize + round * 60_000 + 50_000);
}

pub(super) fn long_log(rounds: usize, arrived: usize) -> String {
  let mut log = String::from("check step 9: Cover each line the export adds\nrunning 1797741740736\n");
  for round in 1..=rounds {
    check_round(&mut log, round, CHECK_LINES);
    let _ = writeln!(log, "run: ended {} check failed", 1_797_741_740_736_usize + round * 60_000 + 20_000);
    review_round(&mut log, round);
  }
  check_round(&mut log, rounds + 1, CHECK_LINES + arrived);
  log
}

pub(super) fn long_backlog(count: usize) -> Vec<Issue> {
  let issue = |number: usize| Issue {
    id: format!("sg-{:04}", number),
    title: format!("Quote a value holding a comma, case {}, so a spreadsheet reads it back as one column", number),
    status: match number {
      number if number * 5 <= count * 2 => IssueStatus::Closed,
      number if number % 100 == 0 => IssueStatus::InProgress,
      _ => IssueStatus::Open,
    },
    priority: Some((number % 5) as u8),
    labels: vec![String::from("export")],
    deps: (number % ISSUES_A_CHAIN != 1).then(|| format!("sg-{:04}", number - 1)).into_iter().chain([String::from("sg-0001")]).collect(),
    link: None,
  };
  (1..=count).map(issue).collect()
}

pub(super) fn past_logs() -> Vec<String> {
  let past = |step: usize| {
    let mut log = format!("check step {}: Write the export\nended 1797741740736 1797741940736 check passed\n", step);
    for round in 1..=PAST_ROUNDS {
      check_round(&mut log, round, CHECK_LINES);
      let _ = writeln!(log, "run: ended {} check passed", 1_797_741_740_736_usize + round * 60_000 + 20_000);
    }
    log
  };
  (5..5 + PAST_RUNS).map(past).collect()
}

pub(crate) fn measured(args: &[String]) -> Option<Result<(String, f32), String>> {
  let (first, rest) = args.split_first()?;
  if first != "--measure" {
    return None;
  }
  let usage = || String::from("usage: saga-window-preview --measure <component> <seconds>");
  let [name, seconds] = rest else { return Some(Err(usage())) };
  Some(seconds.parse().ok().filter(|seconds: &f32| seconds.is_finite() && *seconds > 0.).map(|seconds| (name.clone(), seconds)).ok_or_else(usage))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_meter_reports_its_middle_slow_and_worst_frames_and_its_rate() {
    let start = Instant::now();
    let mut meter = Meter::default();
    assert_eq!(meter.report(), "no frame yet");
    for (frame, spent) in [4_u64, 6, 5, 20, 4].into_iter().enumerate() {
      let end = start + Duration::from_millis(100 * (frame as u64 + 1));
      meter.began = Some(end - Duration::from_millis(spent));
      meter.end(end, None);
      meter.end(end, None);
    }

    assert_eq!(meter.report(), "5.0 ms a frame, 95th 20.0 ms, worst 20.0 ms, 10 frames a second");
  }

  #[test]
  fn a_meter_shows_the_rate_of_its_last_two_seconds_and_a_measure_keeps_every_frame() {
    let start = Instant::now();
    let (mut shown, mut whole) = (Meter::default(), Meter::default());
    for at in (0..4).map(|second| second * 1_000).chain((4_100..=6_000).step_by(100)) {
      let end = start + Duration::from_millis(at);
      (shown.began, whole.began) = (Some(end), Some(end));
      shown.end(end, Some(SHOWN_TIME));
      whole.end(end, None);
    }

    assert_eq!((shown.frames.len(), whole.frames.len()), (20, 24));
    assert!(shown.report().ends_with(" 10 frames a second"), "{}", shown.report());
  }

  #[test]
  fn a_measure_names_a_component_and_its_seconds() {
    let read = |args: &[&str]| measured(&args.iter().map(|arg| String::from(*arg)).collect::<Vec<_>>());

    assert_eq!((read(&[]), read(&["long-saga"])), (None, None));
    assert_eq!(read(&["--measure", "long-saga", "5"]), Some(Ok((String::from("long-saga"), 5.))));
    assert!(
      [&["--measure"][..], &["--measure", "long-saga", "soon"], &["--measure", "long-saga", "0"]]
        .iter()
        .all(|args| matches!(read(args), Some(Err(_))))
    );
  }

  #[gpui::test]
  fn a_measured_page_sweeps_and_reports_only_the_frames_after_its_warm_up(cx: &mut gpui::TestAppContext) {
    let said = Rc::new(RefCell::new(None));
    let heard = said.clone();
    begin_frame();
    METER.with_borrow_mut(|meter| meter.end(Instant::now(), None));
    cx.update(|cx| measure(Duration::from_secs(2), cx, move |report, _| *heard.borrow_mut() = Some(report)));
    cx.run_until_parked();
    cx.executor().advance_clock(WARM_UP);
    cx.run_until_parked();
    let early = said.borrow().clone();
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    let sweeps = Sweep::new().on.get();
    DRIVEN.set(false);

    assert_eq!((early, said.borrow().clone(), sweeps), (None, Some(String::from("no frame yet")), true));
  }

  #[test]
  fn a_sweep_turns_at_either_end() {
    assert_eq!(
      [swept(90., 100., true, 20.), swept(100., 100., false, 20.), swept(10., 100., false, 20.), swept(0., 100., true, 20.)],
      [(100., false), (80., false), (0., true), (20., true)]
    );
  }

  #[test]
  fn a_sweep_moves_only_while_it_is_on_and_by_the_time_passed() {
    let sweep = Sweep::new();
    let start = Instant::now();
    assert_eq!(sweep.step(0., 9_000., start), None);
    sweep.on.set(true);

    assert_eq!((sweep.step(0., 9_000., start), sweep.step(0., 9_000., start + Duration::from_millis(50))), (Some(0.), Some(SWEEP_SPEED / 20.)));
  }

  #[test]
  fn a_sweep_waits_for_its_pane_s_layout_before_it_turns() {
    let sweep = Sweep::new();
    sweep.on.set(true);
    let start = Instant::now();
    assert_eq!(sweep.step(0., 0., start), None);

    assert_eq!(
      (sweep.step(9_000., 9_000., start + Duration::from_millis(50)), sweep.step(9_000., 9_000., start + Duration::from_millis(100))),
      (Some(9_000.), Some(9_000. - SWEEP_SPEED / 20.))
    );
  }

  #[test]
  fn a_frame_drawn_late_moves_the_sweep_no_further_than_a_tenth_of_a_second() {
    let sweep = Sweep::new();
    sweep.on.set(true);
    let start = Instant::now();
    sweep.step(0., 90_000., start);

    assert_eq!(sweep.step(0., 90_000., start + Duration::from_secs(10)), Some(SWEEP_SPEED / 10.));
  }

  #[test]
  fn lines_arrive_only_while_they_are_on_and_every_other_beat() {
    let arriving = Arriving::new();
    let beat = |count: u32| arriving.began + LINES_EVERY * count;
    assert!(!arriving.more(beat(1)));
    arriving.on.set(true);

    assert_eq!([0, 1, 2, 3].map(|count| arriving.more(beat(count))), [false, true, false, true]);
  }
}

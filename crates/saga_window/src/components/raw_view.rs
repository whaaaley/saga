use crate::components::agent_output::AgentRun;
use crate::components::agent_sidebar::MONO_SIZE;
use crate::components::log_pane::LogPane;
use crate::components::raw_text::{self, RawLine};
use crate::list_rows::changed_range;
use crate::style::{EDGE, LINE_RATIO, MONO_FAMILY, MUTED, SANS_FAMILY, TEXT};
use gpui::{AnyElement, IntoElement, ListOffset, ParentElement, Styled, div, list, px, rgb};
use std::rc::Rc;
use std::sync::Arc;

pub(crate) struct RawPane {
  pub(crate) log: LogPane,
  said: String,
  past: Vec<Arc<AgentRun>>,
  past_text: Vec<String>,
  run: Option<Arc<AgentRun>>,
  lines: Rc<Vec<RawLine>>,
}

fn printed(run: Option<&Arc<AgentRun>>) -> &str {
  run.map_or("", |run| run.printed.as_str())
}

struct Layout<'a> {
  label: usize,
  runs: Vec<(Option<&'a str>, usize)>,
}

fn layout<'a>(said: &str, past: &'a [String], live: &str) -> Layout<'a> {
  let label = said.lines().count() + 1;
  let mut start = label + 1;
  let mut runs = Vec::new();
  for (text, printed) in past.iter().map(|text| (Some(text.as_str()), text.as_str())).chain([(None, live)]) {
    runs.push((text, start));
    start += printed.lines().count();
  }
  Layout { label, runs }
}

fn placed(at: usize, was: &Layout, is: &Layout) -> usize {
  if at < was.label {
    return at.min(is.label - 1);
  }
  let Some(&(text, start)) = was.runs.iter().rev().find(|(_, start)| at >= *start) else { return is.label };
  let found = is.runs.iter().find(|(now, _)| *now == text);
  found.map_or(is.label + 1, |(_, now)| now + (at - start))
}

impl RawPane {
  pub(crate) fn new() -> RawPane {
    RawPane {
      log: LogPane::new(MONO_SIZE * LINE_RATIO),
      said: String::new(),
      past: Vec::new(),
      past_text: Vec::new(),
      run: None,
      lines: Rc::default(),
    }
  }

  fn sync(&mut self, said: &str, past: &[Arc<AgentRun>], run: Option<&Arc<AgentRun>>) {
    let past: Vec<Arc<AgentRun>> = past.iter().filter(|kept| !run.is_some_and(|run| run.same(kept))).cloned().collect();
    let shared = match (&self.run, run) {
      (Some(was), Some(now)) => Arc::ptr_eq(was, now),
      (was, now) => was.is_none() && now.is_none(),
    };
    let past_same = past.len() == self.past.len() && past.iter().zip(&self.past).all(|(now, was)| Arc::ptr_eq(now, was));
    let same = !self.lines.is_empty() && self.said == said && past_same && (shared || printed(self.run.as_ref()) == printed(run));
    let run_was = std::mem::replace(&mut self.run, run.cloned());
    if same {
      return self.log.unchanged();
    }
    let texts: Vec<String> = if past_same { self.past_text.clone() } else { past.iter().map(|kept| kept.printed.clone()).collect() };
    let lines = raw_text::raw_lines(said, &texts, printed(run));
    let (range, count) = changed_range(&self.lines, &lines);
    let at_foot = self.log.at_foot_now();
    let was = layout(&self.said, &self.past_text, printed(run_was.as_ref()));
    let is = layout(said, &texts, printed(run));
    self.log.splice(range, count, |at| placed(at, &was, &is));
    if at_foot {
      self.log.state.scroll_to_end();
    }
    self.said = String::from(said);
    self.past = past;
    self.past_text = texts;
    self.lines = Rc::new(lines);
  }
}

fn raw_row(line: &RawLine) -> AnyElement {
  let row = div().px(px(EDGE)).line_height(px(MONO_SIZE * LINE_RATIO));
  match line {
    RawLine::Label(label) => row.pt(px(12.)).font_family(SANS_FAMILY).text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(rgb(MUTED)).child(*label),
    RawLine::Printed(printed) => {
      let row = row.font_family(MONO_FAMILY).text_size(px(MONO_SIZE)).text_color(rgb(TEXT));
      row.min_h(px(MONO_SIZE * LINE_RATIO)).whitespace_normal().child(printed.clone())
    }
  }
  .into_any_element()
}

pub(crate) fn raw_view(said: &str, past: &[Arc<AgentRun>], run: Option<&Arc<AgentRun>>, pane: &mut RawPane) -> AnyElement {
  pane.sync(said, past, run);
  let lines = pane.lines.clone();
  let shown = list(pane.log.state.clone(), move |at, _, _| raw_row(&lines[at])).pb(px(EDGE));
  pane.log.scroll.list_area(shown).flex_1().min_h(px(0.)).into_any_element()
}

pub(crate) struct ShownPane {
  pub(crate) log: LogPane,
  show: Option<String>,
  lines: Rc<Vec<RawLine>>,
}

impl ShownPane {
  pub(crate) fn new() -> ShownPane {
    ShownPane {
      log: LogPane::new(MONO_SIZE * LINE_RATIO),
      show: None,
      lines: Rc::default(),
    }
  }

  fn sync(&mut self, show: &str) {
    if self.show.as_deref() == Some(show) {
      return self.log.unchanged();
    }
    let lines = raw_text::shown_lines(show);
    let (range, count) = changed_range(&self.lines, &lines);
    let top = self.show.is_none().then_some(ListOffset { item_ix: 0, offset_in_item: px(0.) });
    let last = lines.len().saturating_sub(1);
    match top {
      Some(top) => self.log.splice_keeping(range, count, Some(top)),
      None => self.log.splice(range, count, |at| at.min(last)),
    }
    self.show = Some(String::from(show));
    self.lines = Rc::new(lines);
  }
}

pub(crate) fn raw_shown(show: &str, pane: &mut ShownPane) -> AnyElement {
  pane.sync(show);
  let lines = pane.lines.clone();
  let shown = list(pane.log.state.clone(), move |at, _, _| raw_row(&lines[at])).pb(px(EDGE));
  pane.log.scroll.list_area(shown).flex_1().min_h(px(0.)).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{Context, InteractiveElement, Render, TestAppContext, VisualTestContext, Window, size};
  use std::cell::RefCell;

  fn run(lines: usize) -> Arc<AgentRun> {
    let mut printed = String::from("check step 9: Cover it\nrunning 1797741740736\nrun: started 1797741740736 check round 1\ntool: scripts/check cov\n");
    for line in 0..lines {
      printed.push_str(&format!("tool+ test case_{} ... ok\n", line));
    }
    Arc::new(crate::components::agent_output::parse(&printed).expect("a run"))
  }

  struct Previewed(String, Rc<RefCell<ShownPane>>);

  impl Render for Previewed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      div().size_full().flex().flex_col().debug_selector(|| String::from("shown")).child(raw_shown(&self.0, &mut self.1.borrow_mut()))
    }
  }

  #[gpui::test]
  fn a_preview_s_raw_text_draws_a_row_per_printed_line_under_its_label(cx: &mut TestAppContext) {
    let show = String::from("CSV export\n  locked  1. Write it\nwarning: step 1: weak\n");
    let pane = Rc::new(RefCell::new(ShownPane::new()));
    let held = pane.clone();
    let (_, cx) = cx.add_window_view(|_, _| Previewed(show, held));
    cx.simulate_resize(size(px(600.), px(400.)));
    cx.run_until_parked();

    assert!(cx.debug_bounds("shown").is_some_and(|shown| shown.size.height > px(0.)));
    assert_eq!(pane.borrow().lines.len(), 4);
  }

  #[gpui::test]
  fn a_long_preview_s_raw_text_lays_out_only_the_rows_in_view_from_its_top(cx: &mut TestAppContext) {
    let show: String = (0..10_000).map(|step| format!("  locked  {}. Write it\n", step + 1)).collect();
    let pane = Rc::new(RefCell::new(ShownPane::new()));
    let held = pane.clone();
    let (_, cx) = cx.add_window_view(|_, _| Previewed(show, held));
    cx.simulate_resize(size(px(600.), px(400.)));
    cx.run_until_parked();

    let state = pane.borrow().log.state.clone();
    assert_eq!((state.bounds_for_item(0).is_some(), state.bounds_for_item(9_000).is_some()), (true, false));
  }

  type Held = Rc<RefCell<(Arc<AgentRun>, RawPane, &'static str, Vec<Arc<AgentRun>>)>>;

  struct Shown(Held);

  impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let (run, pane, said, past) = &mut *self.0.borrow_mut();
      div().size_full().flex().flex_col().child(raw_view(said, past, Some(run), pane))
    }
  }

  fn opened(lines: usize, cx: &mut TestAppContext) -> (Held, &mut VisualTestContext) {
    let held: Held = Rc::new(RefCell::new((run(lines), RawPane::new(), "complete", Vec::new())));
    let drawn = held.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Shown(drawn));
    cx.simulate_resize(size(px(600.), px(400.)));
    redraw(cx);
    (held, cx)
  }

  fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
  }

  fn left_below(held: &Held) -> f32 {
    let scroll = &held.borrow().1.log.scroll;
    scroll.overflow() - scroll.scrolled()
  }

  #[test]
  fn raw_mode_prints_a_run_once_that_is_both_an_earlier_step_s_and_the_last_one() {
    let printed = |past: &[Arc<AgentRun>]| {
      let mut pane = RawPane::new();
      pane.sync("complete", past, Some(&run(5)));
      pane.lines.clone()
    };

    assert_eq!(printed(&[earlier(7, 5), run(5)]), printed(&[earlier(7, 5)]));
  }

  #[gpui::test]
  fn a_raw_view_at_its_foot_follows_the_lines_a_run_adds(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    let before = held.borrow().1.log.scroll.overflow();

    held.borrow_mut().0 = run(260);
    redraw(cx);
    redraw(cx);

    assert!(held.borrow().1.log.scroll.overflow() > before);
    assert!(left_below(&held) < 1., "{} left below", left_below(&held));
  }

  #[gpui::test]
  fn a_raw_view_up_to_a_pixel_above_its_foot_still_follows_the_lines_a_run_adds(cx: &mut TestAppContext) {
    for above in [0.5, 1.] {
      let (held, cx) = opened(200, cx);
      let scroll = held.borrow().1.log.scroll.clone();
      scroll.hold(scroll.overflow() - above);
      redraw(cx);
      let (before, stood) = (scroll.overflow(), left_below(&held));

      for lines in [260, 320] {
        held.borrow_mut().0 = run(lines);
        redraw(cx);
        redraw(cx);
        assert!(left_below(&held) < 1., "from {} above, {} lines: {} left below", above, lines, left_below(&held));
      }
      cx.simulate_resize(size(px(300.), px(250.)));
      redraw(cx);
      redraw(cx);

      assert!((stood - above).abs() < 0.01, "stood {} above, not {}", stood, above);
      assert!(scroll.overflow() > before);
      assert!(left_below(&held) < 1., "from {} above, resized: {} left below", above, left_below(&held));
    }
  }

  #[gpui::test]
  fn a_raw_view_just_over_a_pixel_above_its_foot_stays_where_it_is_as_a_run_adds_lines(cx: &mut TestAppContext) {
    for above in [1.01, 1.25] {
      let (held, cx) = opened(200, cx);
      let scroll = held.borrow().1.log.scroll.clone();
      scroll.hold(scroll.overflow() - above);
      redraw(cx);
      let before = top_line(&held);

      held.borrow_mut().0 = run(260);
      redraw(cx);
      redraw(cx);

      assert_eq!(top_line(&held), before, "from {} above", above);
      assert!(left_below(&held) > 100., "from {} above: {} left below", above, left_below(&held));
    }
  }

  #[gpui::test]
  fn a_raw_view_two_million_pixels_long_follows_from_a_pixel_above_its_foot_and_no_further(cx: &mut TestAppContext) {
    for (above, follows) in [(0.5, true), (1., true), (1.05, false), (1.25, false)] {
      let (held, cx) = opened(107_000, cx);
      let state = held.borrow().1.log.state.clone();
      held.borrow().1.log.scroll.hold(held.borrow().1.log.scroll.overflow() - 10.);
      redraw(cx);
      let mut top = state.logical_scroll_top();
      top.offset_in_item += px(crate::components::log_pane::below_view(&state).expect("a foot in reach") - above);
      state.scroll_to(top);
      redraw(cx);
      let (stood, before) = (crate::components::log_pane::below_view(&state).expect("a foot in reach"), top_line(&held));

      held.borrow_mut().0 = run(107_060);
      redraw(cx);
      redraw(cx);

      assert!(held.borrow().1.log.scroll.overflow() > 2_000_000.);
      assert!((stood - above).abs() < 0.01, "stood {} above, not {}", stood, above);
      assert_eq!(crate::components::log_pane::below_view(&state).is_some_and(|below| below < 1.), follows, "from {} above", above);
      if !follows {
        assert_eq!(top_line(&held), before, "from {} above", above);
      }
    }
  }

  #[gpui::test]
  fn a_raw_view_scrolled_up_stays_where_it_is_as_a_run_adds_lines(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    held.borrow().1.log.scroll.jump(300.);
    redraw(cx);
    redraw(cx);
    let (before, below) = (held.borrow().1.log.scroll.scrolled(), left_below(&held));

    held.borrow_mut().0 = run(260);
    redraw(cx);

    assert!(before > 100. && below > 100., "{} above, {} below", before, below);
    assert!((held.borrow().1.log.scroll.scrolled() - before).abs() < 1.);
  }

  fn top_line(held: &Held) -> (RawLine, gpui::Pixels) {
    let pane = &held.borrow().1;
    let top = pane.log.state.logical_scroll_top();
    (pane.lines[top.item_ix].clone(), top.offset_in_item)
  }

  #[gpui::test]
  fn a_raw_view_scrolled_up_keeps_its_line_as_the_step_above_and_the_log_below_both_change(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    held.borrow().1.log.scroll.jump(1_500.);
    redraw(cx);
    redraw(cx);
    let before = top_line(&held);

    held.borrow_mut().0 = run(260);
    held.borrow_mut().2 = "step 2\nround: 2\nfinding: 1. Cover it";
    redraw(cx);

    assert!(matches!(&before.0, RawLine::Printed(line) if line.contains("case_")), "{:?}", before);
    assert_eq!(top_line(&held), before);
  }

  #[gpui::test]
  fn a_raw_view_scrolled_to_the_step_stays_on_it_as_the_step_shortens(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    held.borrow_mut().2 = "step 2\nround: 2\nfinding: 1. Cover it\nfinding: 2. Name it";
    redraw(cx);
    held.borrow().1.log.state.scroll_to(gpui::ListOffset { item_ix: 4, offset_in_item: px(0.) });
    redraw(cx);

    held.borrow_mut().0 = run(260);
    held.borrow_mut().2 = "complete";
    redraw(cx);

    assert_eq!(top_line(&held).0, RawLine::Printed(String::from("complete")));
  }

  fn earlier(step: usize, lines: usize) -> Arc<AgentRun> {
    let mut printed = format!("reviewer step {}: Review it\nended 1797741740000 1797741741000 approved\nrun: started 1797741740000 reviewer round 1\n", step);
    for line in 0..lines {
      printed.push_str(&format!("earlier_{}_{}\n", step, line));
    }
    printed.push_str("run: ended 1797741741000 approved\n");
    Arc::new(crate::components::agent_output::parse(&printed).expect("a run"))
  }

  #[gpui::test]
  fn a_raw_view_at_its_foot_stays_there_as_an_earlier_step_s_runs_arrive_above(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);

    held.borrow_mut().3 = vec![earlier(7, 120)];
    redraw(cx);
    redraw(cx);

    assert!(held.borrow().1.lines.iter().any(|line| matches!(line, RawLine::Printed(printed) if printed == "earlier_7_0")));
    assert!(left_below(&held) < 1., "{} left below", left_below(&held));
  }

  #[gpui::test]
  fn a_raw_view_scrolled_up_keeps_its_line_as_an_earlier_step_s_runs_arrive_above(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    held.borrow().1.log.scroll.jump(1_500.);
    redraw(cx);
    redraw(cx);
    let before = top_line(&held);

    held.borrow_mut().3 = vec![earlier(7, 120)];
    redraw(cx);

    assert!(held.borrow().1.lines.iter().any(|line| matches!(line, RawLine::Printed(printed) if printed == "earlier_7_0")));
    assert!(matches!(&before.0, RawLine::Printed(line) if line.contains("case_")), "{:?}", before);
    assert_eq!(top_line(&held), before);
  }

  #[gpui::test]
  fn a_raw_view_scrolled_into_an_earlier_step_keeps_its_line_as_the_live_run_grows(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    held.borrow_mut().3 = vec![earlier(6, 150), earlier(7, 150)];
    redraw(cx);
    let at = held.borrow().1.lines.iter().position(|line| matches!(line, RawLine::Printed(printed) if printed == "earlier_7_40")).expect("step 7's run");
    held.borrow().1.log.state.scroll_to(gpui::ListOffset { item_ix: at, offset_in_item: px(0.) });
    redraw(cx);
    let before = top_line(&held);

    held.borrow_mut().0 = run(260);
    redraw(cx);

    assert_eq!(top_line(&held), before);
  }

  #[gpui::test]
  fn a_raw_view_shows_earlier_history_replaced_by_runs_of_the_same_length(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    held.borrow_mut().3 = vec![earlier(7, 50)];
    redraw(cx);

    held.borrow_mut().3 = vec![earlier(8, 50)];
    redraw(cx);

    let lines = held.borrow().1.lines.clone();
    assert!(lines.iter().any(|line| matches!(line, RawLine::Printed(printed) if printed == "earlier_8_0")));
    assert!(!lines.iter().any(|line| matches!(line, RawLine::Printed(printed) if printed == "earlier_7_0")));
  }
}

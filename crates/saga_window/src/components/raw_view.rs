use crate::components::agent_output::AgentRun;
use crate::components::agent_sidebar::MONO_SIZE;
use crate::components::raw_text::{self, RawLine};
use crate::components::scroll::Scroll;
use crate::list_rows::{Estimate, OVERDRAW, changed_range, splice_in_place};
use crate::style::{EDGE, LINE, LINE_RATIO, MONO_FAMILY, MUTED, SANS_FAMILY, TEXT};
use gpui::{AnyElement, IntoElement, ListAlignment, ListState, ParentElement, Styled, div, list, px, rgb};
use std::rc::Rc;
use std::sync::Arc;

const AT_FOOT: f32 = 1.;
const ROUNDING: f32 = 0.002;

pub(crate) struct RawPane {
  state: ListState,
  pub(crate) scroll: Scroll,
  estimate: Estimate,
  said: String,
  run: Option<Arc<AgentRun>>,
  lines: Rc<Vec<RawLine>>,
}

fn printed(run: Option<&Arc<AgentRun>>) -> &str {
  run.map_or("", |run| run.printed.as_str())
}

fn log_start(lines: &[RawLine]) -> usize {
  lines.iter().rposition(|line| matches!(line, RawLine::Label(_))).unwrap_or(0)
}

fn below_view(state: &ListState) -> Option<f32> {
  let (top, view) = (state.logical_scroll_top(), state.viewport_bounds().size.height);
  if top.item_ix >= state.item_count() {
    return Some(0.);
  }
  let mut below = -view - top.offset_in_item;
  for at in top.item_ix..state.item_count() {
    below += state.bounds_for_item(at)?.size.height;
    if below > view {
      return None;
    }
  }
  Some(f32::from(below))
}

impl RawPane {
  pub(crate) fn new() -> RawPane {
    let state = ListState::new(0, ListAlignment::Bottom, px(OVERDRAW));
    RawPane {
      scroll: Scroll::over_list(state.clone(), rgb(LINE)),
      state,
      estimate: Estimate::new(MONO_SIZE * LINE_RATIO),
      said: String::new(),
      run: None,
      lines: Rc::default(),
    }
  }

  fn sync(&mut self, said: &str, run: Option<&Arc<AgentRun>>) {
    let shared = match (&self.run, run) {
      (Some(was), Some(now)) => Arc::ptr_eq(was, now),
      (was, now) => was.is_none() && now.is_none(),
    };
    let same = !self.lines.is_empty() && self.said == said && (shared || printed(self.run.as_ref()) == printed(run));
    self.run = run.cloned();
    if same {
      return self.estimate.keep(&self.state, false);
    }
    let lines = raw_text::raw_lines(said, printed(run));
    let (range, count) = changed_range(&self.lines, &lines);
    let stays = self.scroll.overflow() - self.scroll.landing() < AT_FOOT + 1.;
    let at_foot = stays && below_view(&self.state).is_some_and(|below| below <= AT_FOOT + ROUNDING);
    let (log_was, log_is) = (log_start(&self.lines), log_start(&lines));
    splice_in_place(&self.state, range, count, |at| if at < log_was { at.min(log_is - 1) } else { at - log_was + log_is });
    if at_foot {
      self.state.scroll_to_end();
    }
    self.estimate.keep(&self.state, true);
    self.said = String::from(said);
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

pub(crate) fn raw_view(said: &str, run: Option<&Arc<AgentRun>>, pane: &mut RawPane) -> AnyElement {
  pane.sync(said, run);
  let lines = pane.lines.clone();
  let shown = list(pane.state.clone(), move |at, _, _| raw_row(&lines[at])).pb(px(EDGE));
  pane.scroll.list_area(shown).flex_1().min_h(px(0.)).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{Context, Render, TestAppContext, VisualTestContext, Window, size};
  use std::cell::RefCell;

  fn run(lines: usize) -> Arc<AgentRun> {
    let mut printed = String::from("check step 9: Cover it\nrunning 1797741740736\nrun: started 1797741740736 check round 1\ntool: scripts/check cov\n");
    for line in 0..lines {
      printed.push_str(&format!("tool+ test case_{} ... ok\n", line));
    }
    Arc::new(crate::components::agent_output::parse(&printed).expect("a run"))
  }

  type Held = Rc<RefCell<(Arc<AgentRun>, RawPane, &'static str)>>;

  struct Shown(Held);

  impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let (run, pane, said) = &mut *self.0.borrow_mut();
      div().size_full().flex().flex_col().child(raw_view(said, Some(run), pane))
    }
  }

  fn opened(lines: usize, cx: &mut TestAppContext) -> (Held, &mut VisualTestContext) {
    let held: Held = Rc::new(RefCell::new((run(lines), RawPane::new(), "complete")));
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
    let scroll = &held.borrow().1.scroll;
    scroll.overflow() - scroll.scrolled()
  }

  #[gpui::test]
  fn a_raw_view_at_its_foot_follows_the_lines_a_run_adds(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    let before = held.borrow().1.scroll.overflow();

    held.borrow_mut().0 = run(260);
    redraw(cx);
    redraw(cx);

    assert!(held.borrow().1.scroll.overflow() > before);
    assert!(left_below(&held) < 1., "{} left below", left_below(&held));
  }

  #[gpui::test]
  fn a_raw_view_up_to_a_pixel_above_its_foot_still_follows_the_lines_a_run_adds(cx: &mut TestAppContext) {
    for above in [0.5, 1.] {
      let (held, cx) = opened(200, cx);
      let scroll = held.borrow().1.scroll.clone();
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
      let scroll = held.borrow().1.scroll.clone();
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
      let state = held.borrow().1.state.clone();
      held.borrow().1.scroll.hold(held.borrow().1.scroll.overflow() - 10.);
      redraw(cx);
      let mut top = state.logical_scroll_top();
      top.offset_in_item += px(below_view(&state).expect("a foot in reach") - above);
      state.scroll_to(top);
      redraw(cx);
      let (stood, before) = (below_view(&state).expect("a foot in reach"), top_line(&held));

      held.borrow_mut().0 = run(107_060);
      redraw(cx);
      redraw(cx);

      assert!(held.borrow().1.scroll.overflow() > 2_000_000.);
      assert!((stood - above).abs() < 0.01, "stood {} above, not {}", stood, above);
      assert_eq!(below_view(&state).is_some_and(|below| below < 1.), follows, "from {} above", above);
      if !follows {
        assert_eq!(top_line(&held), before, "from {} above", above);
      }
    }
  }

  #[gpui::test]
  fn a_raw_view_scrolled_up_stays_where_it_is_as_a_run_adds_lines(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    held.borrow().1.scroll.jump(300.);
    redraw(cx);
    redraw(cx);
    let (before, below) = (held.borrow().1.scroll.scrolled(), left_below(&held));

    held.borrow_mut().0 = run(260);
    redraw(cx);

    assert!(before > 100. && below > 100., "{} above, {} below", before, below);
    assert!((held.borrow().1.scroll.scrolled() - before).abs() < 1.);
  }

  fn top_line(held: &Held) -> (RawLine, gpui::Pixels) {
    let pane = &held.borrow().1;
    let top = pane.state.logical_scroll_top();
    (pane.lines[top.item_ix].clone(), top.offset_in_item)
  }

  #[gpui::test]
  fn a_raw_view_scrolled_up_keeps_its_line_as_the_step_above_and_the_log_below_both_change(cx: &mut TestAppContext) {
    let (held, cx) = opened(200, cx);
    held.borrow().1.scroll.jump(1_500.);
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
    held.borrow().1.state.scroll_to(gpui::ListOffset { item_ix: 4, offset_in_item: px(0.) });
    redraw(cx);

    held.borrow_mut().0 = run(260);
    held.borrow_mut().2 = "complete";
    redraw(cx);

    assert_eq!(top_line(&held).0, RawLine::Printed(String::from("complete")));
  }
}

use crate::components::diff;
use crate::components::diff::{Kind, Row};
use crate::style::{LINE, MUTED};
use gpui::{AnyElement, App, FontFeatures, InteractiveElement, IntoElement, ParentElement, ScrollEvent, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, point, px, rgb, rgba};

const BACKGROUND: u32 = 0x101315;
const HUNK: u32 = 0x2aa4e0;
const THUMB_INSET: f32 = 4.;
const THUMB_HEIGHT: f32 = 4.;

fn code(text: String, spans: Option<&[crate::components::highlight::Span]>) -> AnyElement {
  match spans {
    Some(spans) => crate::components::highlight::styled(text, spans).into_any_element(),
    None => text.into_any_element(),
  }
}

pub fn diff_thumb(view: f32, content: f32, scrolled: f32) -> Option<(f32, f32)> {
  if content - view < 0.5 {
    return None;
  }
  let track = view - THUMB_INSET * 2.;
  Some((THUMB_INSET + scrolled / content * track, track * view / content))
}

fn shifted(scroll: &ScrollHandle, event: &ScrollEvent, window: &mut Window, cx: &mut App) {
  let delta = event.delta.pixel_delta(window.line_height());
  if !event.modifiers.shift || delta.x != px(0.) {
    return;
  }
  let offset = scroll.offset();
  let far = -scroll.max_offset().x;
  scroll.set_offset(point((offset.x + delta.y).clamp(far, px(0.)), offset.y));
  window.refresh();
  cx.stop_propagation();
}

pub fn diff_block(rows: &[Row], inset: f32, sign_width: f32, name: &str, scroll: &ScrollHandle) -> AnyElement {
  let rows = rows.iter().enumerate().map(|(k, row)| {
    let selector = format!("{name}-row-{k}");
    let line = div().debug_selector(move || selector).flex().flex_none().px(px(inset)).whitespace_nowrap();
    match row {
      Row::Hunk(text) => line.text_color(rgb(HUNK)).child(text.clone()),
      Row::NoNewline(text) => line.text_color(rgb(MUTED)).child(div().w(px(sign_width)).flex_none()).child(text.clone()),
      Row::Line(kind, text, spans) => {
        let (sign, color) = match kind {
          Kind::Added => ("+", diff::color(*kind)),
          Kind::Removed => ("-", diff::color(*kind)),
          Kind::Context => (" ", MUTED),
        };
        let line = match diff::tint(*kind) {
          Some(tint) => line.bg(rgba(tint)),
          None => line,
        };
        let text = if text.is_empty() { String::from(" ") } else { text.clone() };
        line.text_color(rgb(color)).child(div().w(px(sign_width)).flex_none().child(sign)).child(div().flex_none().child(code(text, spans.as_deref())))
      }
    }
  });
  let column = div().flex_none().min_w_full().flex().flex_col().children(rows);
  let wheel = scroll.clone();
  let scrolled = div()
    .id(gpui::SharedString::from(format!("{name}-scroll")))
    .w_full()
    .flex()
    .overflow_x_scroll()
    .restrict_scroll_to_axis()
    .track_scroll(scroll)
    .on_scroll(move |event, window, cx| shifted(&wheel, event, window, cx))
    .child(column);
  let view = f32::from(scroll.bounds().size.width);
  let reach = f32::from(scroll.max_offset().x);
  let thumb = diff_thumb(view, view + reach, -f32::from(scroll.offset().x)).map(|(left, length)| {
    let selector = format!("{name}-thumb");
    div().debug_selector(move || selector).absolute().bottom(px(0.)).left(px(left)).w(px(length)).h(px(THUMB_HEIGHT)).rounded_full().bg(rgb(LINE))
  });
  let laid = scroll.clone();
  let relaid = move |_: Vec<gpui::Bounds<gpui::Pixels>>, window: &mut Window, cx: &mut App| {
    let now = (f32::from(laid.bounds().size.width), f32::from(laid.max_offset().x));
    if (now.0 - view).abs() > 0.5 || (now.1 - reach).abs() > 0.5 {
      let shown = window.current_view();
      cx.defer(move |cx| cx.notify(shown));
    }
  };
  div()
    .relative()
    .on_children_prepainted(relaid)
    .py_1()
    .flex()
    .flex_col()
    .bg(rgb(BACKGROUND))
    .border_t_1()
    .border_b_1()
    .border_color(rgb(LINE))
    .font_features(FontFeatures::disable_ligatures())
    .child(scrolled)
    .children(thumb)
    .into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::components::diff::Kind;
  use gpui::{Context, Render, Window};

  #[test]
  fn a_block_whose_rows_fit_draws_no_thumb() {
    assert_eq!(diff_thumb(200., 200., 0.), None);
  }

  #[test]
  fn the_thumb_starts_at_its_inset_with_the_share_of_the_block_in_view() {
    assert_eq!(diff_thumb(200., 400., 0.), Some((4., 96.)));
  }

  #[test]
  fn the_thumb_moves_by_the_share_scrolled() {
    assert_eq!(diff_thumb(200., 400., 200.), Some((100., 96.)));
  }

  struct Block(Vec<Row>, ScrollHandle, f32);

  impl Render for Block {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      div().w(px(self.2)).child(diff_block(&self.0, 12., 7., "diff", &self.1))
    }
  }

  fn line(text: &str) -> Row {
    Row::Line(Kind::Added, String::from(text), None)
  }

  #[gpui::test]
  fn a_long_diff_line_keeps_one_row_and_draws_a_thumb(cx: &mut gpui::TestAppContext) {
    let long = "let label = format!(\"round {} of {}\", count + 1, total.max(count + 1).min(cap));";
    let (_, cx) = cx.add_window_view(|_, _| Block(vec![line("let cap = 5;"), line(long)], ScrollHandle::new(), 240.));
    cx.run_until_parked();

    let short = cx.debug_bounds("diff-row-0").map(|bounds| f32::from(bounds.size.height));
    let long = cx.debug_bounds("diff-row-1").map(|bounds| f32::from(bounds.size.height));
    assert_eq!((long, cx.debug_bounds("diff-thumb").is_some()), (short, true));
  }

  #[gpui::test]
  fn a_sideways_wheel_moves_every_row_together_to_the_far_end_and_moves_the_thumb(cx: &mut gpui::TestAppContext) {
    let long = "let label = format!(\"round {} of {}\", count + 1, total.max(count + 1).min(cap));";
    let (_, cx) = cx.add_window_view(|_, _| Block(vec![line("let cap = 5;"), line(long)], ScrollHandle::new(), 240.));
    cx.run_until_parked();
    let left = |cx: &mut gpui::VisualTestContext, selector: &'static str| cx.debug_bounds(selector).map(|bounds| f32::from(bounds.left()));
    let before = (left(cx, "diff-row-0"), left(cx, "diff-row-1"), left(cx, "diff-thumb"));

    cx.simulate_event(gpui::ScrollEvent {
      position: gpui::point(px(100.), px(10.)),
      delta: gpui::ScrollDelta::Pixels(gpui::point(px(-2_000.), px(0.))),
      ..Default::default()
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let after = (left(cx, "diff-row-0"), left(cx, "diff-row-1"), left(cx, "diff-thumb"));
    let far_end = cx.debug_bounds("diff-row-1").map(|bounds| f32::from(bounds.right()).round());

    let moved = |was: Option<f32>, now: Option<f32>| was.zip(now).map(|(was, now)| was - now);
    let rows = (moved(before.0, after.0), moved(before.1, after.1));
    let thumb_moved = before.2.zip(after.2).is_some_and(|(was, now)| now > was);
    assert_eq!((rows.0.is_some_and(|shift| shift > 0.), rows.0 == rows.1, far_end, thumb_moved), (true, true, Some(240.), true));
  }

  #[gpui::test]
  fn shift_with_the_wheel_scrolls_the_block_sideways(cx: &mut gpui::TestAppContext) {
    let long = "let label = format!(\"round {} of {}\", count + 1, total.max(count + 1).min(cap));";
    let (_, cx) = cx.add_window_view(|_, _| Block(vec![line(long)], ScrollHandle::new(), 240.));
    cx.run_until_parked();
    let before = cx.debug_bounds("diff-row-0").map(|bounds| f32::from(bounds.left()));

    cx.simulate_event(gpui::ScrollEvent {
      position: gpui::point(px(100.), px(10.)),
      delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-60.))),
      modifiers: gpui::Modifiers::shift(),
      ..Default::default()
    });
    cx.run_until_parked();
    let after = cx.debug_bounds("diff-row-0").map(|bounds| f32::from(bounds.left()));

    assert_eq!(before.zip(after).map(|(was, now)| was - now), Some(60.));
  }

  #[gpui::test]
  fn narrowing_a_block_past_its_widest_row_draws_the_thumb(cx: &mut gpui::TestAppContext) {
    let (block, cx) = cx.add_window_view(|_, _| Block(vec![line("let label = format!(\"round {}\", count);")], ScrollHandle::new(), 600.));
    cx.run_until_parked();
    let wide = cx.debug_bounds("diff-thumb").is_some();

    block.update(cx, |block, cx| {
      block.2 = 120.;
      cx.notify();
    });
    cx.run_until_parked();

    assert_eq!((wide, cx.debug_bounds("diff-thumb").is_some()), (false, true));
  }

  #[gpui::test]
  fn a_short_diff_draws_no_thumb(cx: &mut gpui::TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Block(vec![line("let cap = 5;")], ScrollHandle::new(), 240.));
    cx.run_until_parked();

    assert!(cx.debug_bounds("diff-row-0").is_some() && cx.debug_bounds("diff-thumb").is_none());
  }
}

use crate::components::fade;
use crate::components::fade::Fill;
use crate::parse;
use crate::style::{BLUE, EDGE, FOOT_HEIGHT, LINE, LINE_RATIO, MUTED, SURFACE, TEXT, band_shade};
use gpui::{AnyElement, App, ClickEvent, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn status_bar(event: Option<&(u64, String)>, note: Option<&str>, raw: bool, toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
  let mut bar = div()
    .flex()
    .flex_none()
    .items_center()
    .gap_2()
    .h(px(FOOT_HEIGHT))
    .pl(px(EDGE))
    .pr(px(4.))
    .text_size(px(11.))
    .line_height(px(11. * LINE_RATIO))
    .bg(band_shade())
    .border_t_1()
    .border_color(rgb(LINE));
  if let Some(note) = note {
    let shown = fade::trailing(String::from(note), Fill { background: band_shade(), hovered: None }).flex_1().text_color(rgb(MUTED));
    bar = bar.child(shown.debug_selector(|| String::from("status-note")));
  } else if let Some((at, event)) = event {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default();
    bar = bar
      .child(div().flex_none().size(px(8.)).rounded_full().bg(rgb(BLUE)))
      .child(fade::trailing(event.clone(), Fill { background: band_shade(), hovered: None }).flex_1())
      .child(div().flex_none().text_color(rgb(MUTED)).child(parse::ago(now.saturating_sub(*at) / 1000)));
  } else {
    bar = bar.child(div().flex_1().text_color(rgb(MUTED)).child("No events yet"));
  }
  let button = div().id("raw-toggle").flex_none().flex().items_center().h(px(24.)).px_2().rounded(px(6.)).font_weight(FontWeight::SEMIBOLD).cursor_pointer();
  let lit = |button: gpui::Stateful<gpui::Div>| button.bg(rgb(SURFACE)).text_color(rgb(TEXT));
  let button = if raw { lit(button) } else { button.text_color(rgb(MUTED)).hover(|hovered| hovered.bg(rgb(SURFACE))) };
  bar.child(button.child("RAW").on_click(toggle)).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;

  struct Bar(Option<&'static str>);

  impl gpui::Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      let event = (0, String::from("Step 3 passed"));
      div().w(px(720.)).child(status_bar(Some(&event), self.0, false, |_, _, _| {}))
    }
  }

  fn drawn(note: Option<&'static str>, cx: &mut gpui::TestAppContext) -> Option<gpui::Bounds<gpui::Pixels>> {
    let (_, cx) = cx.add_window_view(move |_, _| Bar(note));
    cx.run_until_parked();
    cx.debug_bounds("status-note")
  }

  #[gpui::test]
  fn a_preview_s_note_takes_the_place_of_the_last_event(cx: &mut gpui::TestAppContext) {
    let note = drawn(Some("preview: nothing is started; edit sagas/export.toml and this tab rereads"), cx).expect("the note");

    assert!(note.size.width > px(0.), "{:?}", note);
  }

  #[gpui::test]
  fn a_started_saga_s_bar_has_no_note(cx: &mut gpui::TestAppContext) {
    assert_eq!(drawn(None, cx), None);
  }
}

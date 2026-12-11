// The bar along the window's foot: the shown saga's last event and how long ago it happened.

use crate::components::fade;
use crate::components::fade::Fill;
use crate::parse;
use crate::style::{BLUE, EDGE, FOOT_HEIGHT, LINE, LINE_RATIO, MUTED, SURFACE, TEXT, band_shade};
use gpui::{AnyElement, App, ClickEvent, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb};
use std::time::{SystemTime, UNIX_EPOCH};

// The text sits 1px low in the box, since centering counts the descenders and the eye centers the capitals.
pub fn status_bar(event: Option<&(u64, String)>, raw: bool, toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
  let mut bar = div()
    .flex()
    .flex_none()
    .items_center()
    .gap_2()
    .h(px(FOOT_HEIGHT))
    .pl(px(EDGE))
    .pr(px(4.))
    .pt(px(1.))
    .text_size(px(11.))
    .line_height(px(11. * LINE_RATIO))
    .bg(band_shade())
    .border_t_1()
    .border_color(rgb(LINE));
  if let Some((at, event)) = event {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default();
    bar = bar
      .child(div().flex_none().size(px(8.)).rounded_full().bg(rgb(BLUE)))
      .child(fade::trailing(event.clone(), Fill { background: band_shade(), hovered: None }).flex_1())
      .child(div().flex_none().text_color(rgb(MUTED)).child(parse::ago(now.saturating_sub(*at) / 1000)));
  } else {
    bar = bar.child(div().flex_1().text_color(rgb(MUTED)).child("No events yet"));
  }
  // RAW is a rounded rectangle like a tab, lit while raw mode is on, set inside the bar so the bar keeps its height.
  let button = div().id("raw-toggle").flex_none().flex().items_center().h(px(24.)).px_2().rounded(px(6.)).font_weight(FontWeight::SEMIBOLD).cursor_pointer();
  let lit = |button: gpui::Stateful<gpui::Div>| button.bg(rgb(SURFACE)).text_color(rgb(TEXT));
  let button = if raw { lit(button) } else { button.text_color(rgb(MUTED)).hover(|hovered| hovered.bg(rgb(SURFACE))) };
  bar.child(button.child("RAW").on_click(toggle)).into_any_element()
}

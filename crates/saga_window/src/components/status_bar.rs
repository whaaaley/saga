// The bar along the window's foot: the shown saga's last event and how long ago it happened.

use crate::components::fade;
use crate::components::fade::Fill;
use crate::parse;
use crate::style::{BLUE, EDGE, FOOT_HEIGHT, LINE, LINE_RATIO, MUTED, band_shade};
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px, rgb};
use std::time::{SystemTime, UNIX_EPOCH};

// The text sits 1px low in the box, since centering counts the descenders and the eye centers the capitals.
pub fn status_bar(event: Option<&(u64, String)>) -> AnyElement {
  let mut bar = div()
    .flex()
    .flex_none()
    .items_center()
    .gap_2()
    .h(px(FOOT_HEIGHT))
    .px(px(EDGE))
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
    bar = bar.child(div().text_color(rgb(MUTED)).child("No events yet"));
  }
  bar.into_any_element()
}

// The strip under the tabs listing other tools' requests for the shown project, each with its own Reject and Accept.

use crate::components::sign_off::{SignOffButtons, band_buttons};
use crate::{LINE, MUTED, RED};
use gpui::{AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb};

// The tallest a request's detail grows before it scrolls, so a detail listing hundreds of files never pushes the
// buttons out of the window.
const DETAIL_HEIGHT: f32 = 120.;

pub struct RequestRow {
  pub tool: String,
  pub title: String,
  pub detail: String,
  pub buttons: SignOffButtons,
}

pub fn requests_strip(rows: Vec<RequestRow>, warnings: Vec<String>, failure: Option<String>) -> AnyElement {
  let mut strip = div().flex().flex_col().flex_none().gap_2().px_3().py_2().border_b_1().border_color(rgb(LINE));
  for (index, row) in rows.into_iter().enumerate() {
    let named = div().flex().flex_col().flex_1().min_w_0().child(format!("{}: {}", row.tool, row.title));
    let named = if row.detail.is_empty() {
      named
    } else {
      let detail = div().id(("request-detail", index)).max_h(px(DETAIL_HEIGHT)).overflow_y_scroll();
      named.child(detail.text_size(px(12.)).text_color(rgb(MUTED)).child(row.detail))
    };
    strip = strip.child(div().flex().items_start().gap_3().child(named).child(band_buttons(&row.buttons)));
  }
  for warning in warnings {
    strip = strip.child(div().text_color(rgb(RED)).child(warning));
  }
  if let Some(failure) = failure {
    strip = strip.child(div().text_color(rgb(RED)).child(failure));
  }
  strip.into_any_element()
}

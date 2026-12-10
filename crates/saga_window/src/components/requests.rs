// The strip under the saga header listing other tools' requests for the shown project, each with its own Accept and Reject.

use crate::components::sign_off;
use crate::components::sign_off::SignOffButtons;
use crate::style::{EDGE, LINE, RED};
use gpui::{AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb};

// The tallest the strip grows before it scrolls, a few rows, so dozens of requests never push the saga out of view.
const STRIP_HEIGHT: f32 = 132.;

pub struct RequestRow {
  pub tool: String,
  pub title: String,
  pub buttons: SignOffButtons,
}

pub fn requests_strip(rows: Vec<RequestRow>, warnings: Vec<String>, failure: Option<String>) -> AnyElement {
  // Each request is one line, its detail shown only in its dialog.
  let mut strip = div().id("requests-strip").flex().flex_col().flex_none().gap_2().px(px(EDGE)).py_2().max_h(px(STRIP_HEIGHT)).overflow_y_scroll();
  for row in rows {
    let named = div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(format!("{}: {}", row.tool, row.title));
    strip = strip.child(div().flex().items_center().gap_3().child(named).child(sign_off::band_buttons(&row.buttons)));
  }
  let strip = strip.children(warnings.into_iter().chain(failure).map(|line| div().text_color(rgb(RED)).child(line)));
  div().flex_none().border_b_1().border_color(rgb(LINE)).child(strip).into_any_element()
}

use crate::components::fade::Fill;
use crate::components::sign_off::SignOffButtons;
use crate::components::{fade, sign_off};
use crate::style::{BACKGROUND, EDGE, LINE, RED};
use gpui::{AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb};

const STRIP_HEIGHT: f32 = 132.;

pub struct RequestRow {
  pub tool: String,
  pub title: String,
  pub buttons: SignOffButtons,
}

pub fn requests_strip(rows: Vec<RequestRow>, failure: Option<String>) -> AnyElement {
  let mut strip = div().id("requests-strip").flex().flex_col().flex_none().gap_2().px(px(EDGE)).py_2().max_h(px(STRIP_HEIGHT)).overflow_y_scroll();
  for row in rows {
    let behind = Fill { background: rgb(BACKGROUND), hovered: None };
    let named = fade::trailing(format!("{}: {}", row.tool, row.title), behind).flex_1();
    strip = strip.child(div().flex().items_center().gap_3().child(named).child(sign_off::band_buttons(&row.buttons)));
  }
}

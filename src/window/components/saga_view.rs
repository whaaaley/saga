// A started saga's view: its header, the scrolling list of steps, and the band under it.

use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};

pub fn saga_view(header: impl IntoElement, list: impl IntoElement, band: impl IntoElement) -> AnyElement {
  div().flex_1().min_h(px(0.)).flex().flex_col().child(header).child(list).child(band).into_any_element()
}

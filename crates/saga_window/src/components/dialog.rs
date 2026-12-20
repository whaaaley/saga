use crate::style;
use crate::style::{BACKGROUND, LINE};
use gpui::{AnyElement, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, div, px, rgb};

pub const DIALOG_WIDTH: f32 = 420.;
pub const SIGN_OFF_WIDTH: f32 = 560.;

pub fn dialog(id: impl Into<ElementId>, width: f32, opacity: f32, content: Vec<AnyElement>) -> AnyElement {
  let card = div().flex().flex_col().gap_4().w(px(width)).max_w_full().p_6().rounded(px(8.)).bg(rgb(BACKGROUND)).border_1().border_color(rgb(LINE));
  let backdrop = div().id(id).occlude().absolute().top_0().left_0().size_full().p_4().flex().items_center().justify_center();
  backdrop.bg(style::scrim(style::SCRIM_ALPHA)).opacity(opacity).child(card.children(content)).into_any_element()
}

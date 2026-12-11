// The card every dialog draws over the dimmed window, its content stacked inside.

use crate::style::{BACKGROUND, LINE};
use gpui::{AnyElement, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, black, div, px, rgb};

pub const DIALOG_WIDTH: f32 = 420.;
// A sign-off's chapter label and facts run long, so its dialog is wider than the switcher's.
pub const SIGN_OFF_WIDTH: f32 = 560.;

// `width` lets a dialog of two columns, such as the shortcuts list, take the room its descriptions need, never past the window.
// `opacity` fades the card and its overlay in together as the dialog opens.
pub fn dialog(id: impl Into<ElementId>, width: f32, opacity: f32, content: Vec<AnyElement>) -> AnyElement {
  let card = div().flex().flex_col().gap_4().w(px(width)).max_w_full().p_6().rounded(px(8.)).bg(rgb(BACKGROUND)).border_1().border_color(rgb(LINE));
  // Occluding stops clicks and scrolls over the dimmed window reaching the controls under it.
  let backdrop = div().id(id).occlude().absolute().top_0().left_0().size_full().p_4().flex().items_center().justify_center();
  backdrop.bg(black().opacity(0.5)).opacity(opacity).child(card.children(content)).into_any_element()
}

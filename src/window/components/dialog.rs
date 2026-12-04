// The card every dialog draws over the dimmed window, its content stacked inside.

use crate::{BACKGROUND, LINE};
use gpui::{AnyElement, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, black, div, px, rgb};

pub fn dialog(id: impl Into<ElementId>, content: Vec<AnyElement>) -> AnyElement {
  let card = div().flex().flex_col().gap_4().w(px(420.)).p_6().rounded(px(8.)).bg(rgb(BACKGROUND)).border_1().border_color(rgb(LINE));
  // Occluding stops clicks and scrolls over the dimmed window reaching the controls under it.
  let backdrop = div().id(id).occlude().absolute().top_0().left_0().size_full().flex().items_center().justify_center();
  backdrop.bg(black().opacity(0.5)).child(card.children(content)).into_any_element()
}

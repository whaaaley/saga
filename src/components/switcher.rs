// A dialog over a dimmed window listing the in-progress sagas, each its state icon, its name and its project's folder,
// with the selected row lit.

use crate::components::tabs::{TabState, state_icon};
use crate::{LINE, MUTED, SURFACE, TEXT};
use gpui::{AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, black, div, px, rgb};

pub struct SwitcherRow {
  pub name: String,
  pub folder: String,
}

pub fn switcher_dialog(rows: Vec<SwitcherRow>, selected: usize) -> AnyElement {
  let mut list = div().flex().flex_col().gap_1();
  if rows.is_empty() {
    list = list.child(div().px_2().text_color(rgb(MUTED)).child("no saga in progress"));
  }
  for (index, row) in rows.into_iter().enumerate() {
    let mut line = div().flex().items_center().gap_2().h(px(32.)).px_2().rounded(px(6.));
    if index == selected {
      line = line.bg(rgb(LINE));
    }
    let name = div().text_color(rgb(if index == selected { TEXT } else { MUTED })).child(row.name);
    list = list.child(line.child(state_icon(&TabState::Running, index)).child(name).child(div().text_color(rgb(MUTED)).child(row.folder)));
  }
  let title = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child("Sagas in progress");
  let hint = div().text_size(px(12.)).text_color(rgb(MUTED)).child("Up and Down choose, Enter shows, Esc closes");
  let card = div().flex().flex_col().gap_4().w(px(420.)).p_6().rounded(px(8.)).bg(rgb(SURFACE)).border_1().border_color(rgb(LINE));
  // Occluding stops clicks and scrolls over the dimmed window reaching the controls under it.
  let backdrop = div().id("switcher").occlude().absolute().top_0().left_0().size_full().flex().items_center().justify_center();
  backdrop.bg(black().opacity(0.5)).child(card.child(title).child(list).child(hint)).into_any_element()
}

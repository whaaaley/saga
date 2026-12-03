// A dialog listing the window's keyboard shortcuts over a dimmed window, each a key and what it does.

use crate::{LINE, MUTED, SURFACE, TEXT};
use gpui::{AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, black, div, px, rgb};

pub struct Shortcut {
  pub keys: String,
  pub action: String,
}

// `legend` closes the dialog with each mark the window draws beside what it means.
pub fn shortcuts_dialog(shortcuts: Vec<Shortcut>, legend: Vec<(AnyElement, String)>) -> AnyElement {
  let mut rows = div().flex().flex_col().gap_2();
  for shortcut in shortcuts {
    let keys = div().flex_none().w(px(140.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child(shortcut.keys);
    rows = rows.child(div().flex().gap_4().child(keys).child(div().text_color(rgb(MUTED)).child(shortcut.action)));
  }
  let mut marks = div().flex().flex_col().gap_2();
  for (glyph, meaning) in legend {
    let shown = div().flex_none().w(px(140.)).flex().items_center().child(glyph);
    marks = marks.child(div().flex().gap_4().items_center().child(shown).child(div().text_color(rgb(MUTED)).child(meaning)));
  }
  let title = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child("Keyboard shortcuts");
  let hint = div().text_size(px(12.)).text_color(rgb(MUTED)).child("Esc closes this");
  let card = div().flex().flex_col().gap_4().w(px(420.)).p_6().rounded(px(8.)).bg(rgb(SURFACE)).border_1().border_color(rgb(LINE));
  let legend_title = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child("Marks");
  let panel = card.child(title).child(rows).child(legend_title).child(marks).child(hint);
  // Occluding stops clicks and scrolls over the dimmed window reaching the controls under it.
  let backdrop = div().id("shortcuts").occlude().absolute().top_0().left_0().size_full().flex().items_center().justify_center();
  backdrop.bg(black().opacity(0.5)).child(panel).into_any_element()
}

// A dialog listing the window's keyboard shortcuts over a dimmed window, each a key and what it does.

use crate::components::dialog::dialog;
use crate::{MUTED, TEXT};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Styled, div, px, rgb};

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
    // The meaning shrinks below its text width so a long one wraps inside the card rather than running past it.
    let meaning = div().flex_1().min_w(px(0.)).text_color(rgb(MUTED)).child(meaning);
    marks = marks.child(div().flex().gap_4().items_start().child(shown).child(meaning));
  }
  let title = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child("Keyboard shortcuts");
  let hint = div().text_size(px(12.)).text_color(rgb(MUTED)).child("Esc closes this");
  let legend_title = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child("Marks");
  let content = vec![title.into_any_element(), rows.into_any_element(), legend_title.into_any_element(), marks.into_any_element(), hint.into_any_element()];
  dialog("shortcuts", content)
}

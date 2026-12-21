use crate::components::dialog::Close;
use crate::components::{chapter_row, dialog};
use crate::parse::Mark;
use crate::style::{MARK_SIZE, MUTED, TEXT};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Styled, div, px, rgb};

const SHORTCUTS_WIDTH: f32 = 840.;
const KEYS_WIDTH: f32 = 108.;

pub struct Shortcut {
  pub keys: String,
  pub action: String,
}

pub fn legend() -> Vec<(AnyElement, String)> {
  vec![
    (chapter_row::mark_glyph(Some(Mark::Check), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::Check))),
    (chapter_row::mark_glyph(Some(Mark::Review), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::Review))),
    (chapter_row::mark_glyph(Some(Mark::Build), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::Build))),
    (chapter_row::mark_glyph(Some(Mark::User), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::User))),
  ]
}

fn halves<T>(mut listed: Vec<T>) -> (Vec<T>, Vec<T>) {
  let rest = listed.split_off(listed.len().div_ceil(2));
  (listed, rest)
}

pub fn shortcuts_dialog(shortcuts: Vec<Shortcut>, legend: Vec<(AnyElement, String)>, setting: &str, opacity: f32, on_close: Close) -> AnyElement {
  let row = |shortcut: Shortcut| {
    let keys = div().flex_none().w(px(KEYS_WIDTH)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child(shortcut.keys);
    div().flex().gap_4().child(keys).child(div().flex_1().min_w(px(0.)).text_color(rgb(MUTED)).child(shortcut.action))
  };
  let (left, right) = halves(shortcuts);
  let column = |shortcuts: Vec<Shortcut>| div().flex_1().min_w(px(0.)).flex().flex_col().gap_2().children(shortcuts.into_iter().map(row));
  let rows = div().flex().gap_4().child(column(left)).child(column(right));
  let marks = div().flex().flex_col().gap_2().children(legend.into_iter().map(|(glyph, meaning)| {
    let shown = div().flex_none().w(px(KEYS_WIDTH)).flex().items_center().child(glyph);
    let meaning = div().flex_1().min_w(px(0.)).text_color(rgb(MUTED)).child(meaning);
    div().flex().gap_4().items_start().child(shown).child(meaning)
  }));
  let title = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child("Keyboard shortcuts");
  let hint = div().text_size(px(12.)).text_color(rgb(MUTED)).child("Esc closes this");
  let legend_title = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child("Marks");
  let setting = (!setting.is_empty()).then(|| div().text_size(px(12.)).text_color(rgb(MUTED)).child(String::from(setting)).into_any_element());
  let hints = div().flex().flex_col().gap_1().child(hint).children(setting);
  let content = vec![title.into_any_element(), rows.into_any_element(), legend_title.into_any_element(), marks.into_any_element(), hints.into_any_element()];
  dialog::dialog("shortcuts", SHORTCUTS_WIDTH, opacity, on_close, content)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_shortcuts_split_in_order_into_two_columns_the_left_taking_the_odd_one() {
    assert_eq!(halves(vec![1, 2, 3, 4, 5]), (vec![1, 2, 3], vec![4, 5]));
  }
}

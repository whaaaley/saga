use crate::components::dialog::Close;
use crate::components::dialog::DIALOG_WIDTH;
use crate::components::tabs::TabState;
use crate::components::{dialog, tabs};
use crate::icons::BIG_ICON;
use crate::style::{LINE, LINE_RATIO, MUTED, TEXT};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Styled, div, px, rgb};

pub struct SwitcherRow {
  pub name: String,
  pub folder: String,
  pub going: TabState,
}

pub fn switcher_dialog(rows: Vec<SwitcherRow>, selected: usize, opacity: f32, on_close: Close) -> AnyElement {
  let mut list = div().flex().flex_col().gap_1();
  if rows.is_empty() {
    list = list.child(div().px_2().text_color(rgb(MUTED)).child("no saga in progress"));
  }
  for (index, row) in rows.into_iter().enumerate() {
    let mut line = div().flex().items_center().gap_2().h(px(32.)).line_height(px(14. * LINE_RATIO)).px_2().rounded(px(6.));
    if index == selected {
      line = line.bg(rgb(LINE));
    }
    let name = div().text_color(rgb(if index == selected { TEXT } else { MUTED })).child(row.name);
    list = list.child(line.child(tabs::state_icon(&row.going, BIG_ICON)).child(name).child(div().text_color(rgb(MUTED)).child(row.folder)));
  }
  let title = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child("Sagas in progress");
  let hint = div().text_size(px(12.)).text_color(rgb(MUTED)).child("Up and Down choose, Enter shows, Esc closes");
  dialog::dialog("switcher", DIALOG_WIDTH, opacity, on_close, vec![title.into_any_element(), list.into_any_element(), hint.into_any_element()])
}

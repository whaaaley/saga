use crate::style::{BLUE, LINE, MUTED, PANEL, TEXT};
use gpui::{AnyElement, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Styled, StyledText, div, px, rgb};

pub(crate) struct TextField {
  pub(crate) before: &'static str,
  pub(crate) after: &'static str,
  pub(crate) focused: bool,
}

const PLACEHOLDER: &str = "Tell the agent what to change";

fn caret(before: &str, after: &str) -> (String, std::ops::Range<usize>) {
  let under = after.chars().next().map_or(1, char::len_utf8);
  let text = if after.is_empty() { format!("{} ", before) } else { format!("{}{}", before, after) };
  (text, before.len()..before.len() + under)
}

pub(crate) fn text_field(field: TextField) -> AnyElement {
  let (text, at) = caret(field.before, field.after);
  let block = HighlightStyle {
    color: Some(rgb(PANEL).into()),
    background_color: Some(rgb(TEXT).into()),
    ..HighlightStyle::default()
  };
  let written = match (field.focused, field.before.is_empty() && field.after.is_empty()) {
    (false, true) => div().text_color(rgb(MUTED)).child(PLACEHOLDER),
    (true, true) => div().flex().child(StyledText::new(text).with_highlights([(at, block)])).child(div().text_color(rgb(MUTED)).child(PLACEHOLDER)),
    (true, false) => div().child(StyledText::new(text).with_highlights([(at, block)])),
    (false, false) => div().child(text),
  };
  let shown = div().id("text-field").px_3().py_2().rounded(px(8.)).bg(rgb(PANEL));
  let shown = shown.border_1().border_color(rgb(if field.focused { BLUE } else { LINE })).cursor_text().child(written);
  shown.into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_caret_covers_the_letter_after_it_or_a_space_past_the_end() {
    assert_eq!(caret("too ", "é b"), (String::from("too é b"), 4..6));
    assert_eq!(caret("too", ""), (String::from("too "), 3..4));
  }
}

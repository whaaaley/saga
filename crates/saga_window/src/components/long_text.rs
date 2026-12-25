use crate::style::{ICON_SIZE, MUTED};
use gpui::{Div, FontWeight, ParentElement, Styled, div, px, rgb};
use std::rc::Rc;

pub type Open = Rc<dyn Fn(TextAt, &mut gpui::Window, &mut gpui::App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextAt {
  List(usize),
  Band(usize),
  Run(usize),
}

const SHOWN_LINES: usize = 3;

const CHARACTER: f32 = 7.3;

pub(crate) fn is_long(text: &str, width: f32) -> bool {
  text.chars().count() as f32 * CHARACTER > (SHOWN_LINES + 1) as f32 * width
}

pub(crate) fn long_text(text: String, width: f32, opened: bool) -> Div {
  let long = is_long(&text, width);
  let body = div().line_height(px(ICON_SIZE)).child(text);
  if !long {
    return body;
  }
  let (body, word) = if opened {
    (body, "Show less")
  } else {
    (body.max_h(px(SHOWN_LINES as f32 * ICON_SIZE)).overflow_hidden(), "Show all")
  };
  let toggle = div().text_size(px(12.)).font_weight(FontWeight::NORMAL).text_color(rgb(MUTED)).child(word);
  div().flex().flex_col().cursor_pointer().child(body).child(toggle)
}

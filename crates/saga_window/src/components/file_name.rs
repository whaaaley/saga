use gpui::{Div, ParentElement, SharedString, Styled, div};

pub fn cut(name: impl Into<SharedString>) -> Div {
  div().w_full().overflow_hidden().whitespace_nowrap().text_ellipsis_middle().child(name.into())
}

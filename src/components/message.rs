// A centered icon and message in place of the list, for a saga that is missing, not started or refused.

use crate::components::sign_off::{SignOffButtons, band_buttons};
use crate::{INSET, MUTED, RED, WARNING_PATH};
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px, rgb, svg};

// A refusal's first line is its message, and any lines after it are command output, such as a parse error's pointer,
// which only reads right left-aligned as printed.
pub fn headline(reason: &str) -> (String, Option<String>) {
  match reason.split_once('\n') {
    Some((first, rest)) => (first.to_string(), Some(rest.to_string())),
    None => (reason.to_string(), None),
  }
}

pub fn refused(reason: &str) -> AnyElement {
  let (message, detail) = headline(reason);
  let Some(detail) = detail else { return centered(WARNING_PATH, RED, message) };
  div()
    .flex_1()
    .flex()
    .flex_col()
    .items_center()
    .justify_center()
    .gap_4()
    .px(px(INSET))
    .child(svg().path(String::from(WARNING_PATH)).size(px(32.)).text_color(rgb(RED)))
    .child(div().max_w(px(560.)).text_center().text_color(rgb(MUTED)).child(message))
    // A proportional face shifts a parse error's pointer off the column it marks, so the detail keeps a monospace one.
    .child(div().max_w(px(560.)).font_family("monospace").text_color(rgb(MUTED)).child(detail))
    .into_any_element()
}

pub fn centered(path: &str, color: u32, message: String) -> AnyElement {
  div()
    .flex_1()
    .flex()
    .flex_col()
    .items_center()
    .justify_center()
    .gap_4()
    .px(px(INSET))
    .child(svg().path(String::from(path)).size(px(32.)).text_color(rgb(color)))
    .child(div().max_w(px(420.)).text_center().text_color(rgb(MUTED)).child(message))
    .into_any_element()
}

// A refusal the user can accept, such as changed work, with its Accept under the message rather than in a band.
pub fn refused_with_buttons(reason: &str, buttons: &SignOffButtons, failure: Option<String>) -> AnyElement {
  let mut below = div().flex().flex_col().flex_none().items_center().gap_2().pb(px(24.)).child(band_buttons(buttons));
  if let Some(failure) = failure {
    below = below.child(div().text_color(rgb(RED)).child(failure));
  }
  div().flex_1().flex().flex_col().child(refused(reason)).child(below).into_any_element()
}

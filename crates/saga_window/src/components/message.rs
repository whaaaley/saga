// A centered icon and message in place of the list, for a saga that is missing, not started or refused.

use crate::animation;
use crate::components::sign_off;
use crate::components::sign_off::SignOffButtons;
use crate::icons::{SPINNER_PATH, WARNING_PATH};
use crate::style::{EDGE, LINE_RATIO, MONO_FAMILY, MUTED, RED, SURFACE};
use gpui::{AnyElement, FontFeatures, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Transformation, div, percentage, px, rgb, svg};

// A refusal's lines as saga printed them, each kept whole with its leading spaces, so a parse error's pointer stays
// under the column it marks.
pub fn printed_lines(reason: &str) -> Vec<String> {
  reason.trim_end_matches('\n').lines().map(String::from).collect()
}

pub fn refused(reason: &str) -> AnyElement {
  let lines = printed_lines(reason).into_iter().map(|line| div().whitespace_nowrap().child(line));
  let printed = div()
    .id("refusal")
    .max_w_full()
    .overflow_x_scroll()
    .p_4()
    .rounded_md()
    .bg(rgb(SURFACE))
    .font_family(MONO_FAMILY)
    .font_features(FontFeatures::disable_ligatures())
    .text_size(px(13.))
    .line_height(px(13. * LINE_RATIO))
    .text_color(rgb(MUTED))
    .children(lines);
  div()
    .flex_1()
    .flex()
    .flex_col()
    .items_center()
    .justify_center()
    .gap_4()
    .px(px(EDGE))
    .child(svg().path(String::from(WARNING_PATH)).size(px(32.)).text_color(rgb(RED)))
    .child(printed)
    .into_any_element()
}

pub fn centered(path: &str, color: u32, message: String) -> AnyElement {
  icon_over(svg().path(String::from(path)).size(px(32.)).text_color(rgb(color)).into_any_element(), message)
}

// An icon above muted text, both centered in the space left.
fn icon_over(icon: AnyElement, message: String) -> AnyElement {
  div()
    .flex_1()
    .flex()
    .flex_col()
    .items_center()
    .justify_center()
    .gap_4()
    .px(px(EDGE))
    .child(icon)
    .child(div().max_w(px(420.)).text_center().text_color(rgb(MUTED)).child(message))
    .into_any_element()
}

// A refusal the user can accept, such as changed work, with its Accept under the message rather than in a band.
pub fn refused_with_buttons(reason: &str, buttons: &SignOffButtons, failure: Option<String>) -> AnyElement {
  let mut below = div().flex().flex_col().flex_none().items_center().gap_2().pb(px(24.)).child(sign_off::band_buttons(buttons));
  if let Some(failure) = failure {
    below = below.child(div().text_color(rgb(RED)).child(failure));
  }
  div().flex_1().flex().flex_col().child(refused(reason)).child(below).into_any_element()
}

// The centered text with a turning spinner above it, while the window's first read has projects left.
pub fn loading(message: String) -> AnyElement {
  let turn = Transformation::rotate(percentage(animation::spinner_turn(animation::animation_step())));
  let icon = svg().path(SPINNER_PATH).size(px(32.)).text_color(rgb(MUTED)).with_transformation(turn);
  let spinner = div().debug_selector(|| String::from("loading-spinner")).child(icon);
  icon_over(spinner.into_any_element(), message)
}

#[cfg(test)]
mod tests {
  use super::*;

  // A view drawing the loading message again each frame.
  struct Loading;

  impl gpui::Render for Loading {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      loading(String::from("reading projects, 1 of 3 read"))
    }
  }

  #[gpui::test]
  fn the_loading_message_draws_a_spinner(cx: &mut gpui::TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Loading);
    cx.run_until_parked();

    assert!(cx.debug_bounds("loading-spinner").is_some());
  }
}

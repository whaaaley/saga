use crate::components::pill;
use crate::components::pill::Clicked;
use crate::components::sign_off;
use crate::components::sign_off::SignOffButtons;
use crate::icons::WARNING_PATH;
use crate::style::{BLUE, EDGE, LINE, LINE_RATIO, MONO_FAMILY, MUTED, RED, SURFACE};
use gpui::{AnyElement, FontFeatures, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb, svg};

pub fn printed_lines(reason: &str) -> Vec<String> {
  reason.trim_end_matches('\n').lines().map(String::from).collect()
}

pub fn refused(reason: &str) -> AnyElement {
  refused_under(WARNING_PATH, reason, false)
}

pub fn refused_under(icon: &'static str, reason: &str, wrapped: bool) -> AnyElement {
  let line = |line: String| if wrapped { div().whitespace_normal().child(line) } else { div().whitespace_nowrap().child(line) };
  let lines = printed_lines(reason).into_iter().map(line);
  let printed = div()
    .id("refusal")
    .debug_selector(|| String::from("refusal-card"))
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
    .min_w(px(0.))
    .flex()
    .flex_col()
    .items_center()
    .justify_center()
    .gap_4()
    .px(px(EDGE))
    .child(svg().path(String::from(icon)).size(px(32.)).text_color(rgb(RED)))
    .child(printed)
    .into_any_element()
}

pub fn centered(path: &str, color: u32, message: String) -> AnyElement {
  icon_over(svg().path(String::from(path)).size(px(32.)).text_color(rgb(color)).into_any_element(), message)
}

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
    .child(div().debug_selector(|| message.clone()).max_w(px(420.)).text_center().text_color(rgb(MUTED)).child(message))
    .into_any_element()
}

pub fn unreadable(reason: &str, close: Option<Clicked>) -> AnyElement {
  let said = div()
    .debug_selector(|| String::from("unreadable"))
    .flex_none()
    .pb(px(72.))
    .text_center()
    .text_color(rgb(MUTED))
    .child("Saga can't read this file. Once it is right, the tab shows the saga by itself.");
  div().relative().flex_1().flex().flex_col().child(refused(reason)).child(said).children(close.map(pill::close_pill)).into_any_element()
}

pub fn refused_with_buttons(reason: &str, buttons: &SignOffButtons, failure: Option<String>) -> AnyElement {
  let mut below = div().flex().flex_col().flex_none().items_center().gap_2().pb(px(24.)).child(sign_off::band_buttons(buttons));
  if let Some(failure) = failure {
    below = below.child(div().text_color(rgb(RED)).child(failure));
  }
  div().flex_1().flex().flex_col().child(refused(reason)).child(below).into_any_element()
}

pub const LOADING_WIDTH: f32 = 240.;

pub fn loading(message: String, share: f32) -> AnyElement {
  let fill = div().debug_selector(|| String::from("loading-fill")).h_full().w(px(LOADING_WIDTH * share.clamp(0., 1.))).rounded_full().bg(rgb(BLUE));
  let track = div().debug_selector(|| String::from("loading-track")).w(px(LOADING_WIDTH)).h(px(4.)).rounded_full().bg(rgb(LINE)).child(fill);
  icon_over(track.into_any_element(), message)
}

#[cfg(test)]
mod tests {
  use super::*;

  struct Loading;

  impl gpui::Render for Loading {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      loading(String::from("reading 1 of 3"), 0.33)
    }
  }

  struct Refused(bool);

  impl gpui::Render for Refused {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      let reason = "saga: no chapter or saga probe: looked in chapters, .saga/chapters, /home/u/.config/saga/chapters, each holding no probe.toml at all\n";
      div().w(px(400.)).h(px(600.)).flex().child(refused_under(WARNING_PATH, reason, self.0))
    }
  }

  fn card(wrapped: bool, cx: &mut gpui::TestAppContext) -> (f32, f32) {
    let (_, cx) = cx.add_window_view(|_, _| Refused(wrapped));
    cx.run_until_parked();
    cx.debug_bounds("refusal-card").map(|bounds| (f32::from(bounds.size.width), f32::from(bounds.size.height))).expect("a card")
  }

  #[gpui::test]
  fn a_wrapped_refusal_shows_its_whole_line_within_the_pane_while_the_shared_card_keeps_it_on_one(cx: &mut gpui::TestAppContext) {
    let (wrapped, kept) = (card(true, cx), card(false, cx));

    assert!(wrapped.0 <= 400. && wrapped.1 > kept.1 * 1.5, "{:?} {:?}", wrapped, kept);
  }

  #[gpui::test]
  fn the_loading_message_draws_a_bar_filled_to_its_share_and_no_spinner(cx: &mut gpui::TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Loading);
    cx.run_until_parked();

    let track = cx.debug_bounds("loading-track").map(|bounds| (f32::from(bounds.size.width), f32::from(bounds.size.height)));
    let fill = cx.debug_bounds("loading-fill").map(|bounds| f32::from(bounds.size.width).round());
    assert_eq!((track, fill, cx.debug_bounds("loading-spinner").is_some()), (Some((240., 4.)), Some(79.), false));
  }
}

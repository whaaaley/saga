use crate::components::fade;
use crate::components::fade::Fill;
use crate::components::tabs::SidebarToggle;
use crate::icons::{ISSUES_OPEN_PATH, ISSUES_PATH, SIDEBAR_OPEN_PATH, SIDEBAR_PATH};
use crate::parse;
use crate::style::{FOOT_HEIGHT, HOVERED, LINE, LINE_RATIO, MUTED, SURFACE, TEXT, band_shade};
use gpui::{AnyElement, App, ClickEvent, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb, svg};
use std::time::{SystemTime, UNIX_EPOCH};

const BUTTON_WIDTH: f32 = 28.;
const BUTTON_HEIGHT: f32 = 24.;
const SIDE: f32 = 6.;

pub struct StatusBarInput<'a> {
  pub event: Option<&'a (u64, String)>,
  pub note: Option<&'a str>,
  pub raw: bool,
  pub issues: Option<SidebarToggle>,
  pub run_log: Option<SidebarToggle>,
}

fn sidebar_button(id: &'static str, paths: (&'static str, &'static str), toggle: SidebarToggle) -> AnyElement {
  let (path, color) = if toggle.open { (paths.0, TEXT) } else { (paths.1, MUTED) };
  let on_toggle = toggle.on_toggle;
  let icon = svg().path(path).size(px(16.)).text_color(rgb(color));
  let button = div()
    .id(id)
    .debug_selector(|| String::from(id))
    .flex_none()
    .w(px(BUTTON_WIDTH))
    .h(px(BUTTON_HEIGHT))
    .flex()
    .items_center()
    .justify_center()
    .rounded(px(6.))
    .cursor_pointer();
  let button = if toggle.open { button.bg(rgb(SURFACE)) } else { button.hover(|style| style.bg(rgb(HOVERED))) };
  button.child(icon).on_click(move |_, window, cx| on_toggle(window, cx)).into_any_element()
}

pub fn status_bar(input: StatusBarInput, on_raw: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
  let StatusBarInput { event, note, raw, issues, run_log } = input;
  let issues = issues.map(|toggle| sidebar_button("issues-toggle", (ISSUES_OPEN_PATH, ISSUES_PATH), toggle));
  let run_log = run_log.map(|toggle| sidebar_button("sidebar-toggle", (SIDEBAR_OPEN_PATH, SIDEBAR_PATH), toggle));
  let bar = div()
    .debug_selector(|| String::from("status-bar"))
    .flex()
    .flex_none()
    .items_center()
    .gap_2()
    .h(px(FOOT_HEIGHT))
    .px(px(SIDE))
    .text_size(px(11.))
    .line_height(px(11. * LINE_RATIO))
    .bg(band_shade())
    .border_t_1()
    .border_color(rgb(LINE))
    .children(issues);
  let said = div().flex_1().min_w_0().flex().items_center().gap_2();
  let said = if let Some(note) = note {
    let shown = fade::trailing(String::from(note), Fill { background: band_shade(), hovered: None }).text_color(rgb(MUTED));
    said.child(shown.debug_selector(|| String::from("status-note")))
  } else if let Some((at, event)) = event {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default();
    let event = fade::trailing(event.clone(), Fill { background: band_shade(), hovered: None });
    let ago = div().flex_none().text_color(rgb(MUTED)).child(parse::ago(now.saturating_sub(*at) / 1000));
    said.child(event).child(ago.debug_selector(|| String::from("status-ago")))
  } else {
    said.child(div().text_color(rgb(MUTED)).child("No events yet"))
  };
  let button = div()
    .id("raw-toggle")
    .flex_none()
    .flex()
    .items_center()
    .h(px(BUTTON_HEIGHT))
    .px_2()
    .rounded(px(6.))
    .font_weight(FontWeight::SEMIBOLD)
    .cursor_pointer();
  let lit = |button: gpui::Stateful<gpui::Div>| button.bg(rgb(SURFACE)).text_color(rgb(TEXT));
  let button = if raw { lit(button) } else { button.text_color(rgb(MUTED)).hover(|hovered| hovered.bg(rgb(SURFACE))) };
  let raw = button.debug_selector(|| String::from("raw-toggle")).child("RAW").on_click(on_raw);
  bar.child(said).child(raw).children(run_log).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;

  struct Bar(Option<&'static str>);

  impl gpui::Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      let event = (0, String::from("Step 3 passed"));
      let input = StatusBarInput {
        event: Some(&event),
        note: self.0,
        raw: false,
        issues: None,
        run_log: None,
      };
      div().w(px(720.)).child(status_bar(input, |_, _, _| {}))
    }
  }

  fn drawn(note: Option<&'static str>, cx: &mut gpui::TestAppContext) -> Option<gpui::Bounds<gpui::Pixels>> {
    let (_, cx) = cx.add_window_view(move |_, _| Bar(note));
    cx.run_until_parked();
    cx.debug_bounds("status-note")
  }

  #[gpui::test]
  fn a_preview_s_note_takes_the_place_of_the_last_event(cx: &mut gpui::TestAppContext) {
    let note = drawn(Some("preview: nothing is started; edit sagas/export.toml and this tab rereads"), cx).expect("the note");

    assert!(note.size.width > px(0.), "{:?}", note);
  }

  #[gpui::test]
  fn a_started_saga_s_bar_has_no_note(cx: &mut gpui::TestAppContext) {
    assert_eq!(drawn(None, cx), None);
  }
}

// A bar of rounded tabs under a 1px border, each a state icon, a name and a muted detail: the shown
// tab filled with its name white, the others' names muted, a hovered tab lit with an X that closes it.

use crate::{BELL_PATH, BLUE, CHECKED_PATH, HOVERED, LINE, MUTED, RED, SPINNER_PATH, SURFACE, TEXT, WARNING_PATH};
use gpui::{
  Animation, AnimationExt, AnyElement, App, HighlightStyle, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, StyledText, Transformation, Window, div, percentage, px, rgb, svg, transparent_black,
};
use std::rc::Rc;
use std::time::Duration;

pub enum TabState {
  Running,
  Complete,
  // Complete and not yet seen.
  Bell,
  Problem,
}

pub struct Tab {
  pub name: String,
  pub detail: String,
  pub state: TabState,
}

const TAB_ICON: f32 = 16.;
const CLOSE_SIZE: f32 = 20.;
// Gaps of 8px between the icon, text and X, and 8px and 4px of side padding.
const TAB_GAPS: f32 = 8. * 2. + 8. + 4.;
// A tab shrinks no narrower than its icon, X, gaps and padding, so its controls never overlap the next tab.
const TAB_MIN: f32 = TAB_ICON + CLOSE_SIZE + TAB_GAPS;

pub fn state_icon(state: &TabState, index: usize) -> AnyElement {
  let turning = Animation::new(Duration::from_secs(1)).repeat();
  match state {
    TabState::Running => svg()
      .path(SPINNER_PATH)
      .size(px(TAB_ICON))
      .text_color(rgb(BLUE))
      .with_animation(("tab-spinner", index), turning, |svg, turn| svg.with_transformation(Transformation::rotate(percentage(turn))))
      .into_any_element(),
    TabState::Complete => svg().path(CHECKED_PATH).size(px(TAB_ICON)).text_color(rgb(BLUE)).into_any_element(),
    TabState::Bell => svg().path(BELL_PATH).size(px(TAB_ICON)).text_color(rgb(BLUE)).into_any_element(),
    TabState::Problem => svg().path(WARNING_PATH).size(px(TAB_ICON)).text_color(rgb(RED)).into_any_element(),
  }
}

// Called with the index of the tab clicked; the bar calls each from any number of click listeners.
pub type Picked = Rc<dyn Fn(usize, &mut Window, &mut App)>;

pub struct TabBarInput {
  pub tabs: Vec<Tab>,
  pub shown: usize,
  pub on_show: Picked,
  pub on_close: Picked,
}

pub fn tab_bar(input: TabBarInput) -> AnyElement {
  let TabBarInput { tabs, shown, on_show, on_close } = input;
  // Tabs share the window's width, each cutting its text with an ellipsis, and once each is down to its controls the bar scrolls sideways.
  let mut bar = div()
    .id("tab-bar")
    .flex()
    .flex_none()
    .w_full()
    .min_w(px(0.))
    .overflow_x_scroll()
    .items_center()
    .gap_2()
    .px_3()
    .py_2()
    .border_b_1()
    .border_color(rgb(LINE));
  for (index, tab) in tabs.into_iter().enumerate() {
    // The name and detail are one line of text, so a narrow tab cuts them with a single ellipsis at the end rather than one each.
    // Only the shown tab's name is white, so it stands out without a heavier weight changing its width.
    let label = format!("{}  {}", tab.name, tab.detail);
    let detail = HighlightStyle {
      color: Some(rgb(MUTED).into()),
      ..HighlightStyle::default()
    };
    let text = StyledText::new(label.clone()).with_highlights([(tab.name.len()..label.len(), detail)]);
    let name = div().min_w(px(0.)).truncate().text_color(rgb(if index == shown { TEXT } else { MUTED })).child(text);
    let close_picked = on_close.clone();
    let close = div()
      .id(("close", index))
      .flex_none()
      .flex()
      .items_center()
      .justify_center()
      .size(px(CLOSE_SIZE))
      .rounded(px(4.))
      .text_color(transparent_black())
      .group_hover("tab", |style| style.text_color(rgb(MUTED)).bg(rgb(LINE)))
      .child("×")
      .on_click(move |_, window, cx| {
        cx.stop_propagation();
        close_picked(index, window, cx);
      });
    let show_picked = on_show.clone();
    let mut button = div()
      .id(("tab", index))
      .group("tab")
      .flex_initial()
      .min_w(px(TAB_MIN))
      .flex()
      .items_center()
      .gap_2()
      .pl_2()
      .pr_1()
      .h(px(32.))
      .rounded(px(6.))
      .child(div().flex_none().child(state_icon(&tab.state, index)))
      .child(name)
      .child(close)
      .on_click(move |_, window, cx| show_picked(index, window, cx));
    if index == shown {
      button = button.bg(rgb(SURFACE));
    } else {
      button = button.hover(|style| style.bg(rgb(HOVERED)));
    }
    bar = bar.child(button);
  }
  bar.into_any_element()
}

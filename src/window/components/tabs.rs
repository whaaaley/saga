// A bar of rounded tabs under a 1px border, each a state icon, a name and a muted detail: the shown
// tab filled with its name white, the others' names muted, a hovered tab lit with an X that closes it.

use crate::animation;
use crate::icons::{BELL_PATH, CHECKED_PATH, SPINNER_PATH, WARNING_PATH};
use crate::style::{BLUE, HOVERED, LINE, MUTED, RED, SURFACE, TEXT};
use gpui::{
  AnyElement, App, Div, ElementId, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Stateful, StatefulInteractiveElement, Styled, StyledText, Transformation, Window, div, percentage, px, rgb, svg, transparent_black,
};
use std::rc::Rc;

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

pub fn state_icon(state: &TabState) -> AnyElement {
  let glyph = |path: &'static str, color: u32| svg().path(path).size(px(TAB_ICON)).text_color(rgb(color));
  match state {
    TabState::Running => glyph(SPINNER_PATH, BLUE)
      .with_transformation(Transformation::rotate(percentage(animation::spinner_turn(animation::animation_step()))))
      .into_any_element(),
    TabState::Complete => glyph(CHECKED_PATH, BLUE).into_any_element(),
    TabState::Bell => glyph(BELL_PATH, BLUE).into_any_element(),
    TabState::Problem => glyph(WARNING_PATH, RED).into_any_element(),
  }
}

// A tab's shell, which the tab bar and the pill leading back to the active step both draw: a 32px row with 6px
// corners holding an icon, text and any controls 8px apart.
pub fn tab_frame(id: impl Into<ElementId>) -> Stateful<Div> {
  div().id(id).flex().items_center().gap_2().h(px(32.)).rounded(px(6.))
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
    let mut button = tab_frame(("tab", index))
      .group("tab")
      .flex_initial()
      .min_w(px(TAB_MIN))
      .pl_2()
      .pr_1()
      .child(div().flex_none().child(state_icon(&tab.state)))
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

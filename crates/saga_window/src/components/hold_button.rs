use crate::style::{LINE, LINE_RATIO, MUTED, TEXT};
use gpui::{AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb};

pub fn hold_button(label: String, busy: bool, on_press: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
  let selector = format!("hold {label}");
  let button = div()
    .id("hold")
    .debug_selector(|| selector)
    .flex()
    .items_center()
    .h(px(28.))
    .px_3()
    .rounded(px(6.))
    .bg(rgb(LINE))
    .text_color(rgb(if busy { MUTED } else { TEXT }))
    .text_size(px(13.))
    .line_height(px(13. * LINE_RATIO))
    .font_weight(FontWeight::SEMIBOLD)
    .child(label);
  if busy {
    return button.into_any_element();
  }
  button.cursor_pointer().on_click(move |_, window, cx| on_press(window, cx)).into_any_element()
}

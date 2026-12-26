use crate::icons;
use crate::icons::{CLOSE_PATH, SMALL_ICON};
use crate::style::{LINE, MUTED};
use gpui::{App, ClickEvent, Div, ElementId, InteractiveElement, ParentElement, Stateful, StatefulInteractiveElement, Styled, Window, div, px, rgb};

pub const CLOSE_SIZE: f32 = 20.;

pub fn lit<E: Styled>(button: E) -> E {
  button.bg(rgb(LINE))
}

pub fn close_button(id: impl Into<ElementId>, closed: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
  div()
    .id(id)
    .flex_none()
    .flex()
    .items_center()
    .justify_center()
    .size(px(CLOSE_SIZE))
    .rounded(px(4.))
    .cursor_pointer()
    .hover(lit)
    .on_click(move |_: &ClickEvent, window, cx| {
      cx.stop_propagation();
      closed(window, cx);
    })
    .child(icons::icon(CLOSE_PATH, SMALL_ICON).text_color(rgb(MUTED)))
}

#[cfg(test)]
mod tests {
  #[test]
  fn the_tab_bar_and_the_toasts_draw_their_x_through_the_close_button() {
    for (name, source) in [("tabs.rs", include_str!("tabs.rs")), ("toasts.rs", include_str!("toasts.rs"))] {
      assert!(source.contains("close_button::close_button("), "{} draws its own X", name);
    }
  }
}

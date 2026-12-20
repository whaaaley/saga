use crate::components::close_button;
use crate::components::close_button::CLOSE_SIZE;
use crate::style;
use crate::style::{BACKGROUND, LINE};
use gpui::{AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px, rgb};
use std::rc::Rc;

pub const DIALOG_WIDTH: f32 = 420.;
pub const SIGN_OFF_WIDTH: f32 = 560.;

pub type Close = Rc<dyn Fn(&mut Window, &mut App)>;

pub const CLOSE_ROOM: f32 = CLOSE_SIZE + 8.;
const CLOSE_TOP: f32 = 26.;
const CLOSE_RIGHT: f32 = 22.;

pub fn dialog(id: impl Into<ElementId>, width: f32, opacity: f32, on_close: Close, content: Vec<AnyElement>) -> AnyElement {
  let closing = close_button::close_button("dialog-close", move |window, cx| on_close(window, cx)).debug_selector(|| String::from("dialog-close"));
  let closing = closing.absolute().top(px(CLOSE_TOP)).right(px(CLOSE_RIGHT));
  let card = div()
    .relative()
    .flex()
    .flex_col()
    .gap_4()
    .w(px(width))
    .max_w_full()
    .p_6()
    .rounded(px(8.))
    .bg(rgb(BACKGROUND))
    .border_1()
    .border_color(rgb(LINE));
  let backdrop = div().id(id).occlude().absolute().top_0().left_0().size_full().p_4().flex().items_center().justify_center();
  backdrop.bg(style::scrim(style::SCRIM_ALPHA)).opacity(opacity).child(card.children(content).child(closing)).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{Context, Modifiers, Render};
  use std::cell::Cell;

  struct Shown(Rc<Cell<usize>>);

  impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let closed = self.0.clone();
      let content = vec![div().child("A dialog").into_any_element()];
      div().size_full().child(dialog("shown", DIALOG_WIDTH, 1., Rc::new(move |_, _| closed.set(closed.get() + 1)), content))
    }
  }

  #[gpui::test]
  fn a_click_on_a_dialog_s_x_closes_it_once(cx: &mut gpui::TestAppContext) {
    let closed = Rc::new(Cell::new(0));
    let counted = closed.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Shown(counted));
    cx.run_until_parked();

    let button = cx.debug_bounds("dialog-close").unwrap();
    cx.simulate_click(button.center(), Modifiers::none());

    assert_eq!(closed.get(), 1);
  }
}

// The toasts stacked at the window's top right, under the saga's header, newest first, each with its close button.

use crate::icons::CLOSE_PATH;
use crate::style::{GLYPH_SIZE, LINE_RATIO, MARK_SIZE, MUTED, SURFACE, TEXT};
use gpui::{AnyElement, App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb, svg};
use std::rc::Rc;

pub struct ToastCard {
  pub id: u64,
  pub icon: &'static str,
  pub color: u32,
  pub title: String,
  pub body: String,
}

pub type Dismissed = Rc<dyn Fn(u64, &mut Window, &mut App)>;

pub fn toast_stack(cards: Vec<ToastCard>, top: f32, on_dismiss: Dismissed) -> AnyElement {
  let mut stack = div().absolute().top(px(top)).right(px(16.)).w(px(328.)).flex().flex_col().gap_2();
  for card in cards {
    let dismiss = on_dismiss.clone();
    let id = card.id;
    let close = div()
      .id(("toast-close", id as usize))
      .cursor_pointer()
      .on_click(move |_, window, cx| dismiss(id, window, cx))
      .child(svg().path(CLOSE_PATH).size(px(MARK_SIZE)).text_color(rgb(MUTED)));
    let title = div().flex_1().min_w_0().font_weight(gpui::FontWeight::SEMIBOLD).text_size(px(14.)).line_height(px(14. * LINE_RATIO));
    let title = title.text_color(rgb(TEXT)).child(card.title);
    let icon = svg().path(card.icon).size(px(GLYPH_SIZE)).flex_none().text_color(rgb(card.color));
    let head = div().flex().items_center().gap_2().child(icon).child(title).child(close);
    let body = div().text_size(px(13.)).line_height(px(13. * LINE_RATIO)).text_color(rgb(MUTED)).child(card.body);
    let toast = div().id(("toast", id as usize)).occlude().flex().flex_col().py_3().px(px(14.)).rounded(px(6.)).bg(rgb(SURFACE));
    stack = stack.child(toast.child(head).child(body));
  }
  stack.into_any_element()
}

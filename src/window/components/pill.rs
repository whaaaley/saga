use crate::go_to::Toward;
use crate::icons::{ARROW_DOWN_PATH, ARROW_UP_PATH};
use crate::style::{BLUE, LINE, MUTED, PILL, TEXT};
use gpui::{AnyElement, App, ClickEvent, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb, svg};
use std::rc::Rc;

pub type Clicked = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

// The pill over the list's foot that leads back to the row the list centers, `toward` it.
pub fn go_to_pill(label: String, toward: Toward, clicked: Clicked) -> AnyElement {
  let arrow = match toward {
    Toward::Up => ARROW_UP_PATH,
    Toward::Down => ARROW_DOWN_PATH,
  };
  let pill = div()
    .id("go-to-pill")
    .flex()
    .items_center()
    .gap(px(7.))
    .h(px(32.))
    .px(px(12.))
    .rounded_full()
    .bg(rgb(PILL))
    .border_1()
    .border_color(rgb(LINE))
    .cursor_pointer()
    .on_click(move |event, window, cx| clicked(event, window, cx))
    .child(svg().path(arrow).size(px(14.)).text_color(rgb(BLUE)))
    .child(div().text_size(px(13.)).text_color(rgb(TEXT)).child(label))
    .child(div().text_size(px(12.)).text_color(rgb(MUTED)).child("Ctrl+G"));
  div().absolute().left_0().right_0().bottom(px(20.)).flex().justify_center().child(pill).into_any_element()
}

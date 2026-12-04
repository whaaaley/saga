// The Reject and Accept buttons a saga waiting on the user shows, small at the band's right and large in the sign-off
// dialog, where a ring marks the button Enter runs.

use crate::components::dialog::dialog;
use crate::{AMBER, BACKGROUND, BLUE, LINE, MUTED, RED, TEXT};
use gpui::{AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb, transparent_black};
use std::rc::Rc;

// Called with true for Accept and false for Reject.
pub type Pressed = Rc<dyn Fn(bool, &mut Window, &mut App)>;

pub struct SignOffButtons {
  pub rejectable: bool,
  // While a button's command runs, both show dimmed and take no clicks.
  pub busy: bool,
  pub on_press: Pressed,
  // The band row naming what Accept and Reject act on, when that is not the active step.
  pub names: Option<(String, String, String)>,
  // The line naming what the buttons decide, shown above them on a row, as a drop request's saga and reason.
  pub title: Option<String>,
  // The Reject and Accept buttons' words.
  pub labels: (&'static str, &'static str),
  // The held step whose own row carries these buttons, whose Accept takes the waiting color, or none for the band.
  pub row: Option<usize>,
}

fn button(accept: bool, large: bool, buttons: &SignOffButtons) -> AnyElement {
  let label = if accept { buttons.labels.1 } else { buttons.labels.0 };
  let id = match (large, buttons.row) {
    (true, _) => ("dialog-button", usize::from(accept)),
    (false, Some(number)) => ("row-button", number * 2 + usize::from(accept)),
    (false, None) => ("band-button", usize::from(accept)),
  };
  let accent = if buttons.row.is_some() { AMBER } else { BLUE };
  let mut shown = div().id(id).flex().items_center().justify_center().rounded(px(if large { 8. } else { 6. })).child(label);
  shown = match (accept, large) {
    (true, _) => shown.bg(rgb(accent)).text_color(rgb(BACKGROUND)).font_weight(FontWeight::SEMIBOLD),
    (false, true) => shown.bg(rgb(LINE)).text_color(rgb(TEXT)).font_weight(FontWeight::SEMIBOLD),
    (false, false) if buttons.title.is_some() => shown.bg(rgb(LINE)).text_color(rgb(TEXT)).font_weight(FontWeight::SEMIBOLD),
    (false, false) => shown.border_1().border_color(rgb(LINE)).text_color(rgb(MUTED)),
  };
  shown = if large { shown.w_full().h(px(44.)).text_size(px(15.)) } else { shown.h(px(28.)).px_3().text_size(px(13.)) };
  if buttons.busy {
    return shown.opacity(0.5).into_any_element();
  }
  let pressed = buttons.on_press.clone();
  shown.cursor_pointer().on_click(move |_, window, cx| pressed(accept, window, cx)).into_any_element()
}

pub fn band_buttons(buttons: &SignOffButtons) -> AnyElement {
  let mut row = div().flex_none().flex().items_start().gap_2();
  if buttons.rejectable {
    row = row.child(button(false, false, buttons));
  }
  row.child(button(true, false, buttons)).into_any_element()
}

pub struct SignOffDialog {
  pub title: String,
  pub lines: Vec<String>,
  // Whether Enter runs Accept rather than Reject.
  pub accept_focused: bool,
  pub buttons: SignOffButtons,
}

// The focused button sits in a ring a few pixels out, and the other in a clear one, so moving focus shifts nothing.
fn ringed(focused: bool, shown: AnyElement) -> AnyElement {
  let ring = if focused { rgb(BLUE).into() } else { transparent_black() };
  div().flex_1().p(px(3.)).rounded(px(11.)).border_2().border_color(ring).child(shown).into_any_element()
}

pub fn sign_off_dialog(shown: SignOffDialog) -> AnyElement {
  let title = div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(RED)).child(shown.title);
  let mut waiting = div().flex().flex_col().gap(px(6.)).child(title);
  for line in shown.lines {
    waiting = waiting.child(div().text_color(rgb(TEXT)).child(line));
  }
  let mut row = div().flex().gap_2();
  if shown.buttons.rejectable {
    row = row.child(ringed(!shown.accept_focused, button(false, true, &shown.buttons)));
  }
  row = row.child(ringed(shown.accept_focused, button(true, true, &shown.buttons)));
  let hint = div().flex().justify_center().text_size(px(12.)).text_color(rgb(MUTED)).child("Tab and Shift+Tab choose, Enter signs off, Esc closes");
  dialog("sign-off", vec![waiting.into_any_element(), row.into_any_element(), hint.into_any_element()])
}

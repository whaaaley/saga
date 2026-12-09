// The Accept and Reject buttons a saga waiting on the user shows, small at the band's right and large in the sign-off
// dialog, where a ring marks the button Enter runs.

use crate::components::dialog;
use crate::components::dialog::DIALOG_WIDTH;
use crate::components::fade;
use crate::components::fade::Fill;
use crate::style::{BACKGROUND, LINE, MUTED, PANEL, RED, TEXT};
use gpui::{AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb, transparent_black};
use std::rc::Rc;

// Called with true for Accept and false for Reject.
pub type Pressed = Rc<dyn Fn(bool, &mut Window, &mut App)>;

pub struct SignOffButtons {
  pub rejectable: bool,
  // While a button's command runs, both show dimmed and take no clicks.
  pub busy: bool,
  pub on_press: Pressed,
  // The line naming what the buttons decide, shown above them on a row, as a drop request's saga and reason.
  pub title: Option<String>,
  // The Reject and Accept buttons' words.
  pub labels: (&'static str, &'static str),
  // The held step whose own row carries these buttons, or none for the band.
  pub row: Option<usize>,
  // Accept's fill, which the Tab ring around either button takes too.
  pub accent: u32,
  // Which of the pair Tab ringed, its accept or its reject, none while neither is.
  pub ringed: Option<bool>,
}

fn button(accept: bool, large: bool, buttons: &SignOffButtons) -> AnyElement {
  let label = if accept { buttons.labels.1 } else { buttons.labels.0 };
  let id = match (large, buttons.row) {
    (true, _) => ("dialog-button", usize::from(accept)),
    (false, Some(number)) => ("row-button", number * 2 + usize::from(accept)),
    (false, None) => ("band-button", usize::from(accept)),
  };
  let mut shown = div().id(id).flex().items_center().justify_center().rounded(px(if large { DIALOG_RADIUS } else { 6. })).child(label);
  shown = if accept {
    shown.bg(rgb(buttons.accent)).text_color(rgb(BACKGROUND))
  } else {
    shown.bg(rgb(LINE)).text_color(rgb(TEXT))
  };
  shown = shown.font_weight(FontWeight::SEMIBOLD);
  shown = if large { shown.w_full().h(px(44.)).text_size(px(15.)) } else { shown.h(px(28.)).px_3().text_size(px(13.)) };
  if buttons.busy {
    return shown.opacity(0.5).into_any_element();
  }
  let pressed = buttons.on_press.clone();
  let shown = shown.cursor_pointer().on_click(move |_, window, cx| pressed(accept, window, cx));
  if large || buttons.ringed != Some(accept) {
    return shown.into_any_element();
  }
  // The ring sits outside the button's box, so ringing a button moves nothing beside it.
  let out = -(RING_GAP + RING_WIDTH);
  let ring = div()
    .absolute()
    .top(px(out))
    .bottom(px(out))
    .left(px(out))
    .right(px(out))
    .rounded(px(6. + RING_GAP + RING_WIDTH))
    .border(px(RING_WIDTH))
    .border_color(rgb(buttons.accent));
  div().relative().child(shown).child(ring).into_any_element()
}

pub fn band_buttons(buttons: &SignOffButtons) -> AnyElement {
  let row = div().flex_none().flex().items_start().gap_2().child(button(true, false, buttons));
  row.children(buttons.rejectable.then(|| button(false, false, buttons))).into_any_element()
}

// Opens what a fact row names, as its screenshot or design.
pub type Open = Rc<dyn Fn(&mut Window, &mut App)>;

// One row of a chapter sign-off's facts, its value in `color` and opened on a click when `open` is set.
pub struct Fact {
  pub key: &'static str,
  pub value: String,
  pub color: u32,
  pub open: Option<Open>,
}

pub struct SignOffDialog {
  pub title: String,
  pub lines: Vec<String>,
  // The held step under a chapter's label, muted.
  pub note: Option<String>,
  pub facts: Vec<Fact>,
  // Whether Enter runs Accept rather than Reject.
  pub accept_focused: bool,
  pub buttons: SignOffButtons,
  pub hint: String,
}

// The dialog button's corner, which the ring around it rounds out from.
const DIALOG_RADIUS: f32 = 8.;
const RING_GAP: f32 = 3.;
const RING_WIDTH: f32 = 2.;

// The focused button sits in a ring a few pixels out, and the other in a clear one, so moving focus shifts nothing; the
// ring's corner is the button's plus the gap and border, so both curves stay concentric.
fn ringed(focused: bool, accent: u32, shown: AnyElement) -> AnyElement {
  let ring = if focused { rgb(accent).into() } else { transparent_black() };
  let radius = DIALOG_RADIUS + RING_GAP + RING_WIDTH;
  div().flex_1().p(px(RING_GAP)).rounded(px(radius)).border(px(RING_WIDTH)).border_color(ring).child(shown).into_any_element()
}

pub fn sign_off_dialog(shown: SignOffDialog) -> AnyElement {
  let title = div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(RED)).child(shown.title);
  let lines = shown.lines.into_iter().map(|line| div().text_color(rgb(TEXT)).child(line));
  let note = shown.note.map(|note| div().text_color(rgb(MUTED)).child(note));
  let waiting = div().flex().flex_col().gap(px(6.)).child(title).children(lines).children(note);
  let facts = (!shown.facts.is_empty()).then(|| facts_table(shown.facts));
  let mut row = div().flex().gap_2().child(ringed(shown.accept_focused, shown.buttons.accent, button(true, true, &shown.buttons)));
  if shown.buttons.rejectable {
    row = row.child(ringed(!shown.accept_focused, shown.buttons.accent, button(false, true, &shown.buttons)));
  }
  let hint = div().flex().justify_center().text_size(px(12.)).text_color(rgb(MUTED)).child(shown.hint);
  let mut content = vec![waiting.into_any_element()];
  content.extend(facts);
  content.extend([row.into_any_element(), hint.into_any_element()]);
  dialog::dialog("sign-off", DIALOG_WIDTH, content)
}

// The card's inset, which the facts table reaches past so it runs edge to edge.
const CARD_INSET: f32 = 24.;
const FACT_KEY_WIDTH: f32 = 108.;

fn facts_table(facts: Vec<Fact>) -> AnyElement {
  let rows = facts.into_iter().enumerate().map(|(index, fact)| {
    let key = div().flex_none().w(px(FACT_KEY_WIDTH)).text_color(rgb(MUTED)).child(fact.key);
    let text = fade::trailing(fact.value, Fill { background: rgb(PANEL), hovered: None });
    let value = div().id(("fact", index)).flex_1().min_w_0().overflow_hidden().text_color(rgb(fact.color)).child(text);
    let value = match fact.open {
      Some(open) => value.cursor_pointer().on_click(move |_, window, cx| open(window, cx)),
      None => value,
    };
    div().flex().child(key).child(value)
  });
  let table = div().mx(px(-CARD_INSET)).px(px(CARD_INSET)).py_3().flex().flex_col().gap(px(4.)).bg(rgb(PANEL));
  table.children(rows).into_any_element()
}

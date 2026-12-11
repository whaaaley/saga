// The Accept and Reject buttons a saga waiting on the user shows, small at the band's right and large in the sign-off
// dialog, where a ring marks the button Enter runs.

use crate::components::dialog;
use crate::components::dialog::SIGN_OFF_WIDTH;
use crate::components::fade;
use crate::components::fade::Fill;
use crate::style::{BACKGROUND, LINE, LINE_RATIO, MUTED, PANEL, RED, TEXT};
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
  shown = if large {
    shown.w_full().h(px(44.)).text_size(px(15.)).line_height(px(15. * LINE_RATIO))
  } else {
    shown.h(px(28.)).px_3().text_size(px(13.)).line_height(px(13. * LINE_RATIO))
  };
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
  // The requests a folded line answers together, muted and scrolling under its summary.
  pub listed: Vec<String>,
  // The held step under a chapter's label, muted.
  pub note: Option<String>,
  pub facts: Vec<Fact>,
  // A held step's screenshots, drawn under its lines and scrolling past the lines' height.
  pub screens: Option<AnyElement>,
  // Which button Enter runs, Accept or Reject, or none before one is chosen.
  pub focus: Option<bool>,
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

pub fn sign_off_dialog(shown: SignOffDialog, opacity: f32) -> AnyElement {
  let title = div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(RED)).child(shown.title);
  let note = shown.note.map(|note| div().text_color(rgb(MUTED)).child(note));
  let listed = (!shown.listed.is_empty()).then(|| listed_lines(shown.listed));
  let screens = shown.screens.map(|screens| div().id("dialog-screens").max_h(px(LINES_HEIGHT)).overflow_y_scroll().child(screens));
  let waiting = div().flex().flex_col().gap_2().child(title).child(dialog_lines(shown.lines)).children(listed).children(note).children(screens);
  let facts = (!shown.facts.is_empty()).then(|| facts_table(shown.facts));
  let mut row = div().flex().gap_2().child(ringed(shown.focus == Some(true), shown.buttons.accent, button(true, true, &shown.buttons)));
  if shown.buttons.rejectable {
    row = row.child(ringed(shown.focus == Some(false), shown.buttons.accent, button(false, true, &shown.buttons)));
  }
  let hint = div().flex().justify_center().text_size(px(12.)).text_color(rgb(MUTED)).child(shown.hint);
  let mut content = vec![waiting.into_any_element()];
  content.extend(facts);
  content.extend([row.into_any_element(), hint.into_any_element()]);
  dialog::dialog("sign-off", SIGN_OFF_WIDTH, opacity, content)
}

// The tallest the dialog's lines grow before they scroll, so a request with hundreds of detail lines keeps the buttons
// in the window.
const LINES_HEIGHT: f32 = 320.;

fn listed_lines(lines: Vec<String>) -> AnyElement {
  let shown = lines.into_iter().map(|line| div().text_color(rgb(MUTED)).child(line));
  div().id("dialog-listed").flex().flex_col().gap(px(4.)).max_h(px(LINES_HEIGHT)).overflow_y_scroll().children(shown).into_any_element()
}

fn dialog_lines(lines: Vec<String>) -> AnyElement {
  let shown = lines.into_iter().map(|line| div().text_color(rgb(TEXT)).child(line));
  div().id("dialog-lines").flex().flex_col().gap_2().max_h(px(LINES_HEIGHT)).overflow_y_scroll().children(shown).into_any_element()
}

// The card's inset, which the facts table reaches past so it runs edge to edge.
const CARD_INSET: f32 = 24.;
const FACT_KEY_WIDTH: f32 = 108.;

fn facts_table(facts: Vec<Fact>) -> AnyElement {
  let rows = facts.into_iter().enumerate().map(|(index, fact)| {
    let key = div().flex_none().w(px(FACT_KEY_WIDTH)).text_color(rgb(MUTED)).child(fact.key);
    let value = div().id(("fact", index)).flex_1().min_w_0().overflow_hidden().text_color(rgb(fact.color));
    // A file's path stays one line and fades at the edge, since a click opens the whole file, while any other fact, as
    // the step On accept runs, wraps whole so the user reads all of it before pressing.
    let value = match fact.open {
      Some(open) => {
        let path = fade::trailing(fact.value, Fill { background: rgb(PANEL), hovered: None });
        value.child(path).cursor_pointer().on_click(move |_, window, cx| open(window, cx))
      }
      None => value.whitespace_normal().child(fact.value),
    };
    div().flex().child(key).child(value)
  });
  let table = div().mx(px(-CARD_INSET)).px(px(CARD_INSET)).py_3().flex().flex_col().gap(px(4.)).bg(rgb(PANEL));
  table.children(rows).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Bounds, Context, Pixels, Render, canvas, point, size};
  use std::cell::RefCell;

  // How tall the facts table draws one fact holding `value` at a narrow width, by where a marker after it lands.
  fn fact_height(cx: &mut gpui::TestAppContext, value: &str, opens: bool) -> Option<f32> {
    let cx = cx.add_empty_window();
    let after: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    struct Shown(Rc<RefCell<Option<Bounds<Pixels>>>>, String, bool);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let after = self.0.clone();
        let open: Option<Open> = if self.2 { Some(Rc::new(|_: &mut Window, _: &mut gpui::App| {})) } else { None };
        let fact = Fact {
          key: "On accept",
          value: self.1.clone(),
          color: TEXT,
          open,
        };
        let marker = div().h(px(10.)).child(canvas(move |bounds, _, _| *after.borrow_mut() = Some(bounds), |_, _, _, _| {}).size_full());
        div().w(px(320.)).flex().flex_col().child(facts_table(vec![fact])).child(marker)
      }
    }
    let view = after.clone();
    let value = String::from(value);
    cx.draw(point(px(0.), px(0.)), size(px(320.), px(2_000.)), move |_, cx| cx.new(|_| Shown(view, value, opens)).into_any_element());
    after.borrow().map(|bounds| f32::from(bounds.top()))
  }

  const LONG: &str = "Review the implementation with the reviewer agent against the project's style guide too, fixing each finding";

  #[gpui::test]
  fn a_fact_that_opens_nothing_wraps_its_whole_text(cx: &mut gpui::TestAppContext) {
    let short = fact_height(cx, "Commit", false);
    let long = fact_height(cx, LONG, false);

    assert!(long > short, "{:?} {:?}", long, short);
  }

  #[gpui::test]
  fn a_fact_that_opens_a_file_stays_on_one_line(cx: &mut gpui::TestAppContext) {
    let short = fact_height(cx, "a.png", true);
    let long = fact_height(cx, LONG, true);

    assert_eq!(long, short);
  }

  #[gpui::test]
  fn hundreds_of_dialog_lines_scroll_so_what_follows_them_stays_in_view(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let after: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    struct Shown(Rc<RefCell<Option<Bounds<Pixels>>>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let lines = (1..=300).map(|line| format!("detail line {}", line)).collect();
        let after = self.0.clone();
        let marker = div().h(px(10.)).child(canvas(move |bounds, _, _| *after.borrow_mut() = Some(bounds), |_, _, _, _| {}).size_full());
        div().flex().flex_col().child(dialog_lines(lines)).child(marker)
      }
    }
    let view = after.clone();
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(10_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let top = after.borrow().map(|bounds| f32::from(bounds.top()));

    assert_eq!(top, Some(LINES_HEIGHT));
  }
}

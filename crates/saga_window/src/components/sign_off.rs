use crate::components::dialog;
use crate::components::dialog::SIGN_OFF_WIDTH;
use crate::components::dialog::{CLOSE_ROOM, Close};
use crate::components::file_name;
use crate::style::{BACKGROUND, LINE, LINE_RATIO, MUTED, PANEL, RED, TEXT};
use gpui::{AnyElement, App, FontWeight, HighlightStyle, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, StyledText, Window, div, px, rgb, transparent_black};
use std::rc::Rc;

pub type Pressed = Rc<dyn Fn(bool, &mut Window, &mut App)>;

pub struct SignOffButtons {
  pub rejectable: bool,
  pub busy: bool,
  pub on_press: Pressed,
  pub title: Option<String>,
  pub labels: (&'static str, &'static str),
  pub row: Option<usize>,
  pub accent: u32,
  pub ringed: Option<bool>,
}

pub(crate) fn button_colors(accept: bool, busy: bool, accent: u32) -> (u32, u32) {
  match (busy, accept) {
    (true, _) => (LINE, MUTED),
    (false, true) => (accent, BACKGROUND),
    (false, false) => (LINE, TEXT),
  }
}

fn button(accept: bool, large: bool, dimmed: bool, buttons: &SignOffButtons) -> AnyElement {
  let label = if accept { buttons.labels.1 } else { buttons.labels.0 };
  let id = match (large, buttons.row) {
    (true, _) => ("dialog-button", usize::from(accept)),
    (false, Some(number)) => ("row-button", number * 2 + usize::from(accept)),
    (false, None) => ("band-button", usize::from(accept)),
  };
  let mut shown = div().id(id).flex().items_center().justify_center().rounded(px(if large { DIALOG_RADIUS } else { 6. })).child(label);
  let (fill, ink) = button_colors(accept, buttons.busy || dimmed, buttons.accent);
  shown = shown.bg(rgb(fill)).text_color(rgb(ink));
  shown = shown.font_weight(FontWeight::SEMIBOLD);
  shown = if large {
    shown.w_full().h(px(44.)).text_size(px(15.)).line_height(px(15. * LINE_RATIO))
  } else {
    shown.h(px(28.)).px_3().text_size(px(13.)).line_height(px(13. * LINE_RATIO))
  };
  if buttons.busy {
    return shown.into_any_element();
  }
  let pressed = buttons.on_press.clone();
  let shown = shown.cursor_pointer().on_click(move |_, window, cx| pressed(accept, window, cx));
  if large || buttons.ringed != Some(accept) {
    return shown.into_any_element();
  }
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
  let row = div().flex_none().flex().items_start().gap_2().child(button(true, false, false, buttons));
  row.children(buttons.rejectable.then(|| button(false, false, false, buttons))).into_any_element()
}

pub type Open = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct Fact {
  pub key: &'static str,
  pub value: String,
  pub color: u32,
  pub open: Option<Open>,
}

pub struct ReasonField {
  pub before: String,
  pub after: String,
  pub focused: bool,
  pub blank: bool,
  pub on_focus: Open,
}

pub struct SignOffDialog {
  pub title: String,
  pub source: Option<String>,
  pub lines: Vec<String>,
  pub listed: Vec<String>,
  pub note: Option<String>,
  pub facts: Vec<Fact>,
  pub screens: Option<AnyElement>,
  pub focus: Option<bool>,
  pub reason: Option<ReasonField>,
  pub buttons: SignOffButtons,
  pub hint: String,
}

const DIALOG_RADIUS: f32 = 8.;
const RING_GAP: f32 = 3.;
const RING_WIDTH: f32 = 2.;

fn ringed(focused: bool, accent: u32, shown: AnyElement) -> AnyElement {
  let ring = if focused { rgb(accent).into() } else { transparent_black() };
  let radius = DIALOG_RADIUS + RING_GAP + RING_WIDTH;
  div().flex_1().p(px(RING_GAP)).rounded(px(radius)).border(px(RING_WIDTH)).border_color(ring).child(shown).into_any_element()
}

pub fn sign_off_dialog(shown: SignOffDialog, opacity: f32, on_close: Close) -> AnyElement {
  let title = div().pr(px(CLOSE_ROOM)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(RED)).child(shown.title);
  let source = shown.source.map(|source| div().id("dialog-source").pr(px(CLOSE_ROOM)).text_size(px(12.)).text_color(rgb(MUTED)).child(source));
  let title = div().flex().flex_col().gap(px(2.)).child(title).children(source);
  let note = shown.note.map(|note| div().text_color(rgb(MUTED)).child(note));
  let listed = (!shown.listed.is_empty()).then(|| listed_lines(shown.listed));
  let screens = shown.screens.map(|screens| div().id("dialog-screens").max_h(px(LINES_HEIGHT)).overflow_y_scroll().child(screens));
  let waiting = div().flex().flex_col().gap_2().child(title).child(dialog_lines(shown.lines)).children(listed).children(note).children(screens);
  let facts = (!shown.facts.is_empty()).then(|| facts_table(shown.facts));
  let blank = shown.reason.as_ref().is_some_and(|reason| reason.blank);
  let field = shown.reason.map(|reason| reason_field(reason, shown.buttons.accent));
  let mut row = div().flex().gap_2().child(ringed(shown.focus == Some(true), shown.buttons.accent, button(true, true, false, &shown.buttons)));
  if shown.buttons.rejectable {
    row = row.child(ringed(shown.focus == Some(false), shown.buttons.accent, button(false, true, blank, &shown.buttons)));
  }
  let hint = div().flex().justify_center().text_size(px(12.)).text_color(rgb(MUTED)).child(shown.hint);
  let mut content = vec![waiting.into_any_element()];
  content.extend(facts);
  content.extend(field);
  content.extend([row.into_any_element(), hint.into_any_element()]);
  dialog::dialog("sign-off", SIGN_OFF_WIDTH, opacity, on_close, content)
}

const PLACEHOLDER: &str = "Tell the agent what to change";

fn caret(before: &str, after: &str) -> (String, std::ops::Range<usize>) {
  let under = after.chars().next().map_or(1, char::len_utf8);
  let text = if after.is_empty() { format!("{} ", before) } else { format!("{}{}", before, after) };
  (text, before.len()..before.len() + under)
}

fn reason_field(field: ReasonField, accent: u32) -> AnyElement {
  let (text, at) = caret(&field.before, &field.after);
  let block = HighlightStyle {
    color: Some(rgb(PANEL).into()),
    background_color: Some(rgb(TEXT).into()),
    ..HighlightStyle::default()
  };
  let written = match (field.focused, field.before.is_empty() && field.after.is_empty()) {
    (false, true) => div().text_color(rgb(MUTED)).child(PLACEHOLDER),
    (true, true) => div().flex().child(StyledText::new(text).with_highlights([(at, block)])).child(div().text_color(rgb(MUTED)).child(PLACEHOLDER)),
    (true, false) => div().child(StyledText::new(text).with_highlights([(at, block)])),
    (false, false) => div().child(text),
  };
  let shown = div().id("dialog-reason").px_3().py_2().rounded(px(DIALOG_RADIUS)).bg(rgb(PANEL));
  let shown = shown.border_1().border_color(rgb(if field.focused { accent } else { LINE })).cursor_text().child(written);
  shown.on_click(move |_, window, cx| (field.on_focus)(window, cx)).into_any_element()
}

const LINES_HEIGHT: f32 = 320.;

fn listed_lines(lines: Vec<String>) -> AnyElement {
  let shown = lines.into_iter().map(|line| div().text_color(rgb(MUTED)).child(line));
  div().id("dialog-listed").flex().flex_col().gap(px(4.)).max_h(px(LINES_HEIGHT)).overflow_y_scroll().children(shown).into_any_element()
}

fn dialog_lines(lines: Vec<String>) -> AnyElement {
  let shown = lines.into_iter().map(|line| div().text_color(rgb(TEXT)).child(line));
  div().id("dialog-lines").flex().flex_col().gap_2().max_h(px(LINES_HEIGHT)).overflow_y_scroll().children(shown).into_any_element()
}

const CARD_INSET: f32 = 24.;
const FACT_KEY_WIDTH: f32 = 108.;

fn facts_table(facts: Vec<Fact>) -> AnyElement {
  let rows = facts.into_iter().enumerate().map(|(index, fact)| {
    let key = div().flex_none().w(px(FACT_KEY_WIDTH)).text_color(rgb(MUTED)).child(fact.key);
    let value = div().id(("fact", index)).flex_1().min_w_0().overflow_hidden().text_color(rgb(fact.color));
    let value = match fact.open {
      Some(open) => value.child(file_name::cut(fact.value)).cursor_pointer().on_click(move |_, window, cx| open(window, cx)),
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

  #[test]
  fn the_caret_covers_the_letter_after_it_or_a_space_past_the_end() {
    assert_eq!(caret("too ", "é b"), (String::from("too é b"), 4..6));
    assert_eq!(caret("too", ""), (String::from("too "), 3..4));
  }

  #[test]
  fn a_busy_button_sits_on_the_quiet_fill_with_a_muted_label() {
    let blue = crate::style::BLUE;
    assert_eq!(
      [button_colors(true, false, blue), button_colors(false, false, blue), button_colors(true, true, blue), button_colors(false, true, blue)],
      [(blue, BACKGROUND), (LINE, TEXT), (LINE, MUTED), (LINE, MUTED)]
    );
  }
  use gpui::{AppContext, Bounds, Context, Pixels, Render, canvas, point, size};
  use std::cell::RefCell;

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

  #[gpui::test]
  fn busy_and_idle_band_buttons_each_draw(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let drawn: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
    struct Shown(Rc<RefCell<usize>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let buttons = |busy: bool| SignOffButtons {
          rejectable: true,
          busy,
          on_press: Rc::new(|_, _, _| {}),
          title: None,
          labels: ("Reject", "Accept"),
          row: Some(1),
          accent: crate::style::BLUE,
          ringed: None,
        };
        *self.0.borrow_mut() = 2;
        div().flex().flex_col().child(band_buttons(&buttons(true))).child(band_buttons(&buttons(false)))
      }
    }
    let view = drawn.clone();
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(400.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert_eq!(*drawn.borrow(), 2);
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

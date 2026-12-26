use crate::columns;
use crate::columns::Columns;
use crate::components::chapter_row;
use crate::components::finding;
use crate::components::long_text;
use crate::components::long_text::TextAt;
use crate::components::scroll::Scroll;
use crate::components::tabs;
use crate::components::tabs::TabState;
use crate::icons;
use crate::icons::{BIG_ICON, UNCHECKED_PATH};
use crate::parse;
use crate::parse::{ChapterLine, Current, Mark};
use crate::sign_off;
use crate::style;
use crate::style::{BLUE, COLUMN_GAP, EDGE, GREEN, ICON_BOX, LINE, MUTED, RED, TEXT};
use gpui::{AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px, relative, rgb};

const BAND_TEXT: f32 = 14.;

fn shown_label(label: &str) -> &str {
  match label {
    "step" => "active step",
    "gate" => "step gate",
    "next" => "next action",
    other => other,
  }
}

fn band_icon(label: &str, marked: Option<Mark>, going: TabState) -> AnyElement {
  let shown = match label {
    "step" => tabs::state_icon(&going, BIG_ICON),
    "next" => icons::icon(UNCHECKED_PATH, BIG_ICON).text_color(rgb(MUTED)).into_any_element(),
    _ => return chapter_row::mark_glyph(marked, BIG_ICON),
  };
  div().flex_none().size(px(ICON_BOX)).flex().items_center().justify_center().child(shown).into_any_element()
}

pub struct BandInput<'a> {
  pub current: Option<&'a Current>,
  pub chapters: &'a [ChapterLine],
  pub active: usize,
  pub mark: Option<Mark>,
  pub going: TabState,
  pub failure: Option<String>,
  pub opened: bool,
  pub open: long_text::Open,
}

pub fn band_view(input: BandInput, scroll: &Scroll, columns: Columns, key: &dyn Fn(&str) -> f32) -> impl IntoElement {
  let BandInput {
    current,
    chapters,
    active,
    mark,
    going,
    failure,
    opened,
    open,
  } = input;
  let mut listed = sign_off::band(current, chapters, mark);
  if let Some(current) = current {
    listed.insert(0, (String::from("step"), String::from(current.prompt.lines().next().unwrap_or_default())));
  }
  if let Some(failure) = failure {
    listed.push((String::from("dirty"), failure));
  }
  let first = listed.first().filter(|(label, _)| label == "step").map(|_| active);
  let columns = Columns {
    key: columns::widest(listed.iter().map(|(label, _)| String::from(shown_label(label))), key),
    ..columns
  };
  let rows = sign_off::band_rows(listed, first).into_iter().map(|(label, shown_number, value)| {
    let marked = mark.filter(|mark| label == parse::mark_word(*mark));
    let step: Option<usize> = shown_number.parse().ok().filter(|_| label == "step");
    let listed_step = step.and_then(|step| chapters.iter().find(|chapter| chapter.number == step));
    if let Some(chapter) = listed_step
      && !columns.narrow
    {
      let line = chapter_row::band_line(chapter, shown_label(&label), columns, opened, going);
      return opening(line, &chapter.title, chapter.number, columns, &open);
    }
    let weight = if label == "step" { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
    let (label_color, value_color) = match label.as_str() {
      "dirty" | "finding" => (rgb(RED), rgb(RED)),
      "state" => (rgb(GREEN), rgb(GREEN)),
      _ => (rgb(MUTED), rgb(TEXT)),
    };
    if columns.narrow {
      let caption = Caption {
        text: shown_label(&label),
        color: label_color,
        icon: (marked.is_some() || matches!(label.as_str(), "step" | "next")).then(|| band_icon(&label, marked, going)),
        number: shown_number,
      };
      let value = listed_step.map_or(value, |chapter| chapter.title.clone());
      let title = value.clone();
      let text = if step.is_some() {
        long_text::long_text(value, chapter_row::band_text_width(columns), opened)
      } else {
        shown_value(&label, value)
      };
      let text = text.debug_selector(|| format!("band-{}", label));
      let row = captioned(caption, text.text_size(px(BAND_TEXT)).font_weight(weight).text_color(value_color));
      let Some(number) = step else { return row.into_any_element() };
      return opening(row.into_any_element(), &title, number, columns, &open);
    }
    let behind = style::band_shade();
    div()
      .w_full()
      .flex()
      .line_height(px(ICON_BOX))
      .gap(px(COLUMN_GAP))
      .px(px(EDGE))
      .py_1()
      .child(div().flex_none().w(px(columns.key)).text_color(label_color).child(chapter_row::clipped(String::from(shown_label(&label)), behind)))
      .child(div().flex_none().w(px(columns.number)).flex().justify_end().font_weight(FontWeight::SEMIBOLD).text_color(rgb(BLUE)).child(shown_number))
      .child(band_icon(&label, marked, going))
      .child(
        div()
          .debug_selector(|| format!("band-{}", label))
          .flex_1()
          .min_w(px(0.))
          .text_size(px(BAND_TEXT))
          .font_weight(weight)
          .text_color(value_color)
          .child(shown_value(&label, value)),
      )
      .into_any_element()
  });
  let rows = div().flex_1().min_w(px(0.)).flex().flex_col().children(rows);
  let content = div().w_full().flex().py_2().max_h_full().child(rows);
  scroll.area("band", content).flex().flex_none().max_h(relative(0.45)).bg(style::band_shade()).border_t_1().border_color(rgb(LINE))
}

fn shown_value(label: &str, value: String) -> gpui::Div {
  match label {
    "finding" => finding::finding(&value),
    _ => div().child(value),
  }
}

fn opening(row: AnyElement, title: &str, number: usize, columns: Columns, open: &long_text::Open) -> AnyElement {
  if !long_text::is_long(title, chapter_row::band_text_width(columns)) {
    return row;
  }
  let open = open.clone();
  div().id("band-step").w_full().child(row).on_click(move |_, window, cx| open(TextAt::Band(number), window, cx)).into_any_element()
}

struct Caption<'a> {
  text: &'a str,
  color: gpui::Rgba,
  icon: Option<AnyElement>,
  number: String,
}

fn captioned(caption: Caption, text: gpui::Div) -> gpui::Div {
  let words = div().text_color(caption.color).child(String::from(caption.text));
  let number = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(BLUE)).child(caption.number);
  let head = div().flex().items_center().gap_2().children(caption.icon).child(words).child(number);
  div().w_full().flex().flex_col().line_height(px(ICON_BOX)).px(px(EDGE)).py_1().child(head).child(text.w_full())
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Context, Render, Window, point, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  #[gpui::test]
  fn an_active_band_draws_its_spinner(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let drawn: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
    struct Shown(Rc<RefCell<usize>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        *self.0.borrow_mut() = 1;
        div().flex().child(band_icon("step", None, TabState::Running))
      }
    }
    let view = drawn.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(100.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert_eq!(*drawn.borrow(), 1);
  }

  struct Reviewed {
    findings: usize,
    scroll: Scroll,
  }

  impl Render for Reviewed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
      let findings: String = (1..=self.findings)
        .map(|number| format!("finding: {}. high harm, likely: src/export.rs:{}: {} (rule: it works)\n", number, number, "a long finding ".repeat(self.findings)))
        .collect();
      let printed = format!(
        "S: stopped at step 1 of 1, for the agent, round 2\nstop: review rejected\nprompt: Review it\ncheck: an approving unlock from its opener\n{}next: fix it\n",
        findings
      );
      let current = parse::parse_current(&printed);
      let input = BandInput {
        current: current.as_ref(),
        chapters: &[],
        active: 1,
        mark: None,
        going: TabState::Quiet,
        failure: None,
        opened: false,
        open: Rc::new(|_: TextAt, _: &mut Window, _: &mut gpui::App| {}),
      };
      let band = band_view(input, &self.scroll, columns::list_columns(cx, &[], columns::Widths { window: 720., list: 720. }), &|_| 80.);
      let list = div().debug_selector(|| String::from("list")).flex_1().min_h_0();
      div().w(px(720.)).h(px(480.)).flex().flex_col().child(list).child(band)
    }
  }

  fn list_height(findings: usize, cx: &mut gpui::TestAppContext) -> Option<f32> {
    let (_, cx) = cx.add_window_view(move |_, _| Reviewed { findings, scroll: Scroll::new(rgb(LINE)) });
    cx.run_until_parked();
    cx.debug_bounds("list").map(|bounds| f32::from(bounds.size.height))
  }

  #[gpui::test]
  fn a_review_too_long_for_the_band_leaves_the_list_over_half_the_window(cx: &mut gpui::TestAppContext) {
    assert_eq!(list_height(40, cx), Some(264.));
  }

  #[gpui::test]
  fn a_finding_in_the_band_draws_its_marks_under_its_words(cx: &mut gpui::TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Reviewed { findings: 1, scroll: Scroll::new(rgb(LINE)) });
    cx.run_until_parked();
    let [words, harm] = ["band-finding", "finding-harm"].map(|name| cx.debug_bounds(name).unwrap());

    assert!(harm.top() > words.top() && harm.left() == words.left(), "{:?} {:?}", words, harm);
  }

  #[gpui::test]
  fn a_review_of_one_finding_takes_less_than_the_most_the_band_may(cx: &mut gpui::TestAppContext) {
    assert!(list_height(1, cx).is_some_and(|height| height > 264.));
  }
}

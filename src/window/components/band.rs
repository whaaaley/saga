// The band under the list: the active chapter's gate and what it waits on, its findings and next step.

use crate::components::agent_sidebar;
use crate::components::chapter_row;
use crate::components::markdown;
use crate::components::markdown::{Block, Span, Style};
use crate::components::scroll::Scroll;
use crate::icons::{HELD_PATH, UNCHECKED_PATH};
use crate::parse;
use crate::parse::{ChapterLine, Current, Mark};
use crate::sign_off;
use crate::style;
use crate::style::{AMBER, BLUE, COLUMN_GAP, EDGE, GLYPH_SIZE, GREEN, ICON_SIZE, LABEL_WIDTH, LINE, MUTED, NUMBER_WIDTH, RED, TEXT};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Styled, black, div, px, relative, rgb, svg};

// The band's values at the window's 14px text, their inline code 1px smaller.
const BAND_TEXT: agent_sidebar::Sizes = agent_sidebar::Sizes { text: 14., code: 13. };

// The band's row names as the user reads them, each row keyed by its short name.
fn shown_label(label: &str) -> &str {
  match label {
    "step" => "active step",
    "gate" => "step gate",
    "next" => "next action",
    other => other,
  }
}

// Each row's icon in the list's own terms: a spinner on an active step, the gate's mark on the gate, and the empty
// circle of a step still to do on the next action.
fn band_icon(label: &str, marked: Option<Mark>) -> AnyElement {
  let shown = match label {
    "step" | "also active" => chapter_row::spinner(),
    "held" => svg().path(String::from(HELD_PATH)).size(px(GLYPH_SIZE)).text_color(rgb(AMBER)).into_any_element(),
    "next" => svg().path(String::from(UNCHECKED_PATH)).size(px(GLYPH_SIZE)).text_color(rgb(MUTED)).into_any_element(),
    _ => return chapter_row::mark_glyph(marked, GLYPH_SIZE),
  };
  div().flex_none().size(px(ICON_SIZE)).flex().items_center().justify_center().child(shown).into_any_element()
}

pub struct BandInput<'a> {
  pub current: Option<&'a Current>,
  // The list's own lines, so a step the band names draws exactly as the list draws it.
  pub chapters: &'a [ChapterLine],
  pub total: usize,
  pub active: usize,
  pub mark: Option<Mark>,
  pub failure: Option<String>,
  // A drop request waiting on the user, whose gate and next lines replace the active step's.
  pub dropping: bool,
  // A chapter's drop waiting on the user, whose gate and next lines replace the active step's.
  // The chapters a waiting drop names, written `chapter 3` or `chapters 2, 3`.
  pub dropping_chapter: Option<String>,
}

// A band line as the spans its markdown draws, so a command in backticks shows in mono; a line markdown reads as
// anything but one line, such as a goal starting with a list marker, stays plain.
fn written(value: &str) -> Vec<Span> {
  match markdown::blocks(&[String::from(value)]).as_slice() {
    [Block::Line(spans)] => spans.clone(),
    _ => vec![Span {
      text: String::from(value),
      style: Style::Plain,
    }],
  }
}

pub fn band_view(input: BandInput, scroll: &Scroll) -> impl IntoElement {
  let BandInput {
    current,
    chapters,
    total,
    active,
    mark,
    failure,
    dropping,
    dropping_chapter,
  } = input;
  let mut listed = sign_off::band(current, total, mark);
  if dropping {
    listed = vec![
      (String::from("gate"), String::from("drop requested; the drop key waits for your press")),
      (String::from("next"), String::from("press Drop to discard the run, or Keep to carry on")),
    ];
  }
  if let Some(named) = &dropping_chapter {
    listed = vec![
      (String::from("gate"), format!("drop of {}; the drop key waits for your press", named)),
      (String::from("next"), format!("press Drop to drop {}, or Keep to carry on", named)),
    ];
  }
  let dropping = dropping || dropping_chapter.is_some();
  // The active step's goal leads the band, carrying its number, so the band names what the gate and next lines are about.
  if let Some(current) = current.filter(|current| !current.waiting && current.held.is_empty()) {
    listed.insert(0, (String::from("step"), current.goal.clone()));
  }
  if let Some(failure) = failure {
    listed.push((String::from("dirty"), failure));
  }
  // Only the active step's row carries its number, and each other active step its own.
  let first = listed.first().filter(|(label, _)| label == "step").map(|_| active);
  let rows = sign_off::band_rows(listed, first).into_iter().map(|(label, shown_number, value)| {
    let (shown_number, value) = match value.split_once(". ") {
      Some((number, goal)) if label == "also active" || label == "held" => (String::from(number), String::from(goal)),
      _ => (shown_number, value),
    };
    let marked = mark.filter(|mark| label == parse::mark_word(*mark) && !dropping);
    let is_step = matches!(label.as_str(), "step" | "also active" | "held");
    let listed_step = chapters.iter().find(|chapter| is_step && chapter.number.to_string() == shown_number);
    if let Some(chapter) = listed_step {
      return chapter_row::band_line(chapter, shown_label(&label));
    }
    let weight = if label == "step" { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
    let (label_color, value_color) = match label.as_str() {
      "dirty" | "finding" => (rgb(RED), rgb(RED)),
      "state" => (rgb(GREEN), rgb(GREEN)),
      "held" => (rgb(MUTED), rgb(AMBER)),
      _ => (rgb(MUTED), rgb(TEXT)),
    };
    let number_color = if label == "held" { rgb(AMBER) } else { rgb(BLUE) };
    let behind = style::band_shade();
    div()
      .w_full()
      .flex()
      .line_height(px(ICON_SIZE))
      .gap(px(COLUMN_GAP))
      .px(px(EDGE))
      .py(px(6.))
      .child(div().flex_none().w(px(LABEL_WIDTH)).text_color(label_color).child(chapter_row::clipped(String::from(shown_label(&label)), behind)))
      .child(div().flex_none().w(px(NUMBER_WIDTH)).flex().justify_end().font_weight(FontWeight::SEMIBOLD).text_color(number_color).child(shown_number))
      .child(band_icon(&label, marked))
      .child(agent_sidebar::spans(written(&value), weight, value_color, BAND_TEXT).flex_1().min_w(px(0.)))
      .into_any_element()
  });
  let rows = div().flex_1().min_w(px(0.)).flex().flex_col().children(rows);
  let content = div().w_full().flex().py(px(10.)).max_h_full().child(rows);
  scroll.area("band", content).flex().flex_none().max_h(relative(0.45)).bg(black().opacity(0.25)).border_t_1().border_color(rgb(LINE))
}

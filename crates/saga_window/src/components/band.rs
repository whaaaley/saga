use crate::columns;
use crate::columns::Columns;
use crate::components::chapter_row;
use crate::components::scroll::Scroll;
use crate::icons::{HELD_PATH, UNCHECKED_PATH};
use crate::parse;
use crate::parse::{ChapterLine, Current, Mark};
use crate::sign_off;
use crate::style;
use crate::style::{AMBER, BLUE, COLUMN_GAP, EDGE, GLYPH_SIZE, GREEN, ICON_SIZE, LINE, MUTED, RED, TEXT};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Styled, div, px, relative, rgb, svg};

const BAND_TEXT: f32 = 14.;

fn shown_label(label: &str) -> &str {
  match label {
    "step" => "active step",
    "gate" => "step gate",
    "next" => "next action",
    other => other,
  }
}

fn band_icon(label: &str, marked: Option<Mark>) -> AnyElement {
  let shown = match label {
    "step" | "also active" => chapter_row::spinner(GLYPH_SIZE).into_any_element(),
    "held" => svg().path(String::from(HELD_PATH)).size(px(GLYPH_SIZE)).text_color(rgb(AMBER)).into_any_element(),
    "next" => svg().path(String::from(UNCHECKED_PATH)).size(px(GLYPH_SIZE)).text_color(rgb(MUTED)).into_any_element(),
    _ => return chapter_row::mark_glyph(marked, GLYPH_SIZE),
  };
  div().flex_none().size(px(ICON_SIZE)).flex().items_center().justify_center().child(shown).into_any_element()
}

pub struct BandInput<'a> {
  pub current: Option<&'a Current>,
  pub chapters: &'a [ChapterLine],
  pub total: usize,
  pub active: usize,
  pub mark: Option<Mark>,
  pub failure: Option<String>,
  pub dropping: bool,
  pub dropping_chapter: Option<String>,
}

pub fn band_view(input: BandInput, scroll: &Scroll, columns: Columns, key: &dyn Fn(&str) -> f32) -> impl IntoElement {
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
  if let Some(current) = current.filter(|current| !current.waiting && current.held.is_empty()) {
    listed.insert(0, (String::from("step"), current.goal.clone()));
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
    let (shown_number, value) = match value.split_once(". ") {
      Some((number, goal)) if label == "also active" || label == "held" => (String::from(number), String::from(goal)),
      _ => (shown_number, value),
    };
    let marked = mark.filter(|mark| label == parse::mark_word(*mark) && !dropping);
    let is_step = matches!(label.as_str(), "step" | "also active" | "held");
    let step: Option<usize> = shown_number.parse().ok().filter(|_| is_step);
    let listed_step = step.and_then(|step| chapters.iter().find(|chapter| chapter.number == step));
    if let Some(chapter) = listed_step {
      return chapter_row::band_line(chapter, shown_label(&label), columns);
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
      .py_1()
      .child(div().flex_none().w(px(columns.key)).text_color(label_color).child(chapter_row::clipped(String::from(shown_label(&label)), behind)))
      .child(div().flex_none().w(px(columns.number)).flex().justify_end().font_weight(FontWeight::SEMIBOLD).text_color(number_color).child(shown_number))
      .child(band_icon(&label, marked))
      .child(div().flex_1().min_w(px(0.)).text_size(px(BAND_TEXT)).font_weight(weight).text_color(value_color).child(value))
      .into_any_element()
  });
  let rows = div().flex_1().min_w(px(0.)).flex().flex_col().children(rows);
  let content = div().w_full().flex().py_2().max_h_full().child(rows);
  scroll.area("band", content).flex().flex_none().max_h(relative(0.45)).bg(style::band_shade()).border_t_1().border_color(rgb(LINE))
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Context, InteractiveElement, Render, Window, point, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  #[gpui::test]
  fn an_active_band_draws_its_spinner(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let drawn: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
    struct Shown(Rc<RefCell<usize>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        *self.0.borrow_mut() = 2;
        div().flex().child(band_icon("step", None)).child(band_icon("also active", None))
      }
    }
    let view = drawn.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(100.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert_eq!(*drawn.borrow(), 2);
  }

  struct Reviewed {
    findings: usize,
    scroll: Scroll,
  }

  impl Render for Reviewed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
      let findings: String = (1..=self.findings)
        .map(|number| format!("finding: {}. src/export.rs:{}: {} (open)\n", number, number, "a long finding ".repeat(self.findings)))
        .collect();
      let printed = format!("S: step 1 of 1\nround: 2\ngoal: Review it\ncheck: an approving unlock from its opener\n{}next: fix it\n", findings);
      let current = parse::parse_current(&printed);
      let input = BandInput {
        current: current.as_ref(),
        chapters: &[],
        total: 1,
        active: 1,
        mark: None,
        failure: None,
        dropping: false,
        dropping_chapter: None,
      };
      let band = band_view(input, &self.scroll, columns::list_columns(cx, &[]), &|_| 80.);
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
  fn a_review_of_one_finding_takes_less_than_the_most_the_band_may(cx: &mut gpui::TestAppContext) {
    assert!(list_height(1, cx).is_some_and(|height| height > 264.));
  }
}

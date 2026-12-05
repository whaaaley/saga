// The band under the list: the active chapter's gate and what it waits on, its findings and next step.

use crate::components::chapter_row::{clipped, mark_glyph, mark_word};
use crate::components::scroll::Scroll;
use crate::{BLUE, COLUMN_GAP, Current, GLYPH_SIZE, GREEN, INSET, LABEL_WIDTH, LINE, MUTED, Mark, NUMBER_WIDTH, RED, TEXT, band, band_rows};
use gpui::{FontWeight, IntoElement, ParentElement, Styled, black, div, px, relative, rgb};

pub struct BandInput<'a> {
  pub current: Option<&'a Current>,
  pub total: usize,
  pub active: usize,
  pub mark: Option<Mark>,
  pub failure: Option<String>,
  // A drop request waiting on the user, whose gate and next lines replace the active step's.
  pub dropping: bool,
}

pub fn band_view(input: BandInput, scroll: &Scroll) -> impl IntoElement {
  let BandInput {
    current,
    total,
    active,
    mark,
    failure,
    dropping,
  } = input;
  let mut listed = band(current, total);
  if dropping {
    listed = vec![
      (String::from("gate"), String::from("drop requested; the drop key waits for your press")),
      (String::from("next"), String::from("press Drop to discard the run, or Keep to carry on")),
    ];
  }
  if let Some(failure) = failure {
    listed.push((String::from("dirty"), failure));
  }
  // A saga waiting to begin has no active step, so no row carries a number.
  let first = current.filter(|current| !current.waiting).map(|_| active);
  let rows = band_rows(listed, first).into_iter().map(|(label, shown_number, value)| {
    let marked = match mark {
      Some(mark) if label == "gate" && !dropping => Some(mark),
      _ => None,
    };
    let (label_color, value_color) = match label.as_str() {
      "dirty" | "finding" => (rgb(RED), rgb(RED)),
      "state" => (rgb(GREEN), rgb(GREEN)),
      _ => (rgb(MUTED), rgb(TEXT)),
    };
    div()
      .w_full()
      .flex()
      .gap(px(COLUMN_GAP))
      .child(div().flex_none().w(px(LABEL_WIDTH)).text_color(label_color).child(clipped(label)))
      .child(div().flex_none().w(px(NUMBER_WIDTH)).flex().justify_end().font_weight(FontWeight::SEMIBOLD).text_color(rgb(BLUE)).child(shown_number))
      .child(mark_glyph(marked, GLYPH_SIZE))
      .child(div().flex_1().min_w(px(0.)).text_color(value_color).child(match marked {
        Some(mark) => format!("{}: {}", mark_word(mark), value),
        None => value,
      }))
  });
  let rows = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(8.)).children(rows);
  let content = div().w_full().flex().gap(px(COLUMN_GAP)).px(px(INSET)).py(px(16.)).max_h_full().child(rows);
  scroll.area("band", content).flex().flex_none().max_h(relative(0.45)).bg(black().opacity(0.25)).border_t_1().border_color(rgb(LINE))
}

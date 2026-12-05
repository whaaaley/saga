// The saga's header: its passed count, name and state above a bar of one segment per chapter.

use crate::{AMBER, BLUE, ChapterLine, GREEN, GROUP_GAP, INSET, LINE, Label, MUTED, PULSE_LOW, RED, SEGMENT_GAP, Status, eyebrow};
use gpui::{Animation, AnimationExt, AnyElement, FontWeight, IntoElement, ParentElement, Rgba, Styled, div, ease_in_out, px, rgb};
use std::time::Duration;

fn mix(low: u32, high: u32, amount: f32) -> Rgba {
  let (low, high) = (rgb(low), rgb(high));
  Rgba {
    r: low.r + (high.r - low.r) * amount,
    g: low.g + (high.g - low.g) * amount,
    b: low.b + (high.b - low.b) * amount,
    a: 1.,
  }
}

fn segments(status: &Status, complete: bool) -> impl IntoElement {
  let segment = |chapter: &ChapterLine| -> AnyElement {
    let bar = div().flex_1().h(px(6.)).rounded_full();
    match (complete, &chapter.label) {
      (true, _) => bar.bg(rgb(GREEN)).into_any_element(),
      (false, Label::Passed) => bar.bg(rgb(BLUE)).into_any_element(),
      (false, Label::Locked) => bar.bg(rgb(LINE)).into_any_element(),
      (false, Label::Held) => bar.bg(rgb(AMBER)).into_any_element(),
      (false, Label::Superseded | Label::Blocked | Label::Dropped) => bar.bg(rgb(LINE)).into_any_element(),
      (false, Label::Active) => bar
        .with_animation(("pulse", chapter.number), Animation::new(Duration::from_millis(1500)).repeat(), |bar, turn| {
          let rise = if turn < 0.5 { turn * 2. } else { 2. - turn * 2. };
          bar.bg(mix(PULSE_LOW, BLUE, ease_in_out(rise)))
        })
        .into_any_element(),
    }
  };
  let gaps = segment_gaps(status);
  let mut bar = div().flex();
  for (index, chapter) in status.chapters.iter().enumerate() {
    if chapter.label == Label::Dropped {
      continue;
    }
    if index > 0 {
      bar = bar.child(div().w(px(gaps[index - 1])));
    }
    bar = bar.child(segment(chapter));
  }
  bar
}

// The gap before each segment after the first, wider where a new group starts.
pub fn segment_gaps(status: &Status) -> Vec<f32> {
  let mut gaps = Vec::new();
  for chapter in status.chapters.iter().skip(1) {
    if chapter.group.is_some() {
      gaps.push(GROUP_GAP);
    } else {
      gaps.push(SEGMENT_GAP);
    }
  }
  gaps
}

// The header's state word and its color, a pending drop outranking every other state since its buttons decide the run.
pub fn header_state(complete: bool, held: bool, dropping: bool, waiting: bool) -> (&'static str, u32) {
  if dropping {
    ("DROP REQUESTED", AMBER)
  } else if waiting {
    ("WAITING", MUTED)
  } else if complete {
    ("COMPLETE", GREEN)
  } else if held {
    ("HELD", RED)
  } else {
    ("IN PROGRESS", MUTED)
  }
}

// `signing` is a sign-off about the whole saga, its line naming what it decides above its buttons.
pub fn header(status: &Status, complete: bool, held: bool, dropping: bool, waiting: bool, signing: Option<(String, AnyElement)>, beside: Option<AnyElement>) -> impl IntoElement {
  let (word, color) = header_state(complete, held, dropping, waiting);
  let state = div().text_color(rgb(color)).child(word);
  let title = div()
    .flex()
    .flex_col()
    .gap_1()
    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(MUTED)).child(eyebrow(status)))
    .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(status.name.clone()));
  let side = div().flex().items_center().gap_4().child(state.text_size(px(12.)).font_weight(FontWeight::SEMIBOLD)).children(beside);
  let mut shown = div()
    .flex()
    .flex_col()
    .gap(px(20.))
    .px(px(INSET))
    .pt(px(16.))
    .pb(px(20.))
    .child(div().flex().justify_between().items_end().child(title).child(side));
  if let Some((line, buttons)) = signing {
    shown = shown.child(div().flex().items_center().justify_between().gap_4().child(div().text_color(rgb(AMBER)).child(line)).child(buttons));
  }
  shown.child(segments(status, complete))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_drop_requested_of_a_waiting_saga_names_the_drop() {
    assert_eq!(header_state(false, false, true, true).0, "DROP REQUESTED");
  }

  #[test]
  fn a_waiting_saga_with_no_drop_says_waiting() {
    assert_eq!(header_state(false, false, false, true).0, "WAITING");
  }
}

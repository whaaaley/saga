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
      (false, Label::Superseded | Label::Blocked) => bar.bg(rgb(LINE)).into_any_element(),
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

// `signing` is a sign-off about the whole saga, its line naming what it decides above its buttons.
pub fn header(status: &Status, complete: bool, held: bool, dropping: bool, signing: Option<(String, AnyElement)>) -> impl IntoElement {
  let state = if dropping {
    div().text_color(rgb(AMBER)).child("DROP REQUESTED")
  } else if complete {
    div().text_color(rgb(GREEN)).child("COMPLETE")
  } else if held {
    div().text_color(rgb(RED)).child("HELD")
  } else {
    div().text_color(rgb(MUTED)).child("IN PROGRESS")
  };
  let title = div()
    .flex()
    .flex_col()
    .gap_1()
    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(MUTED)).child(eyebrow(status)))
    .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(status.name.clone()));
  let mut shown = div()
    .flex()
    .flex_col()
    .gap(px(20.))
    .px(px(INSET))
    .pt(px(16.))
    .pb(px(20.))
    .child(div().flex().justify_between().items_end().child(title).child(state.text_size(px(12.)).font_weight(FontWeight::SEMIBOLD)));
  if let Some((line, buttons)) = signing {
    shown = shown.child(div().flex().items_center().justify_between().gap_4().child(div().text_color(rgb(AMBER)).child(line)).child(buttons));
  }
  shown.child(segments(status, complete))
}

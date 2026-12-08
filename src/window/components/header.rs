// The saga's header: its passed count, name and state above a bar of one segment per chapter.

use crate::parse::{ChapterLine, Label, Status};
use crate::style::{AMBER, BLUE, GREEN, GROUP_GAP, INSET, LINE, MUTED, PULSE_LOW, RED, SEGMENT_GAP, TEXT};
use crate::{animation, parse, style};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Rgba, Styled, div, px, relative, rgb};

fn mix(low: u32, high: u32, amount: f32) -> Rgba {
  style::blend(rgb(low), rgb(high), amount)
}

fn segments(status: &Status, complete: bool) -> impl IntoElement {
  let segment = |chapter: &ChapterLine| -> AnyElement {
    let bar = div().flex_1().h(px(6.)).rounded_full();
    match (complete, &chapter.label) {
      (true, _) => bar.bg(rgb(GREEN)).into_any_element(),
      (false, Label::Passed) => bar.bg(rgb(BLUE)).into_any_element(),
      (false, Label::Held) => bar.bg(rgb(AMBER)).into_any_element(),
      (false, Label::Locked | Label::Superseded | Label::Blocked | Label::Dropped) => bar.bg(rgb(LINE)).into_any_element(),
      (false, Label::Active) => bar.bg(mix(PULSE_LOW, BLUE, animation::pulse_level(animation::animation_step()))).into_any_element(),
    }
  };
  let tick = |color: u32| div().flex_none().w(px(2.)).h(px(14.)).rounded_full().bg(rgb(color));
  let gaps = segment_gaps(status);
  let shares = gap_shares(&gaps);
  let ends = milestone_ends(status);
  let blocks = folded_blocks(status);
  let fold = blocks.last().copied().unwrap_or(0);
  // The folded blocks never take more than FOLD_SHARE of the bar, so unfinished segments keep room in a narrow window.
  let mut folded_part = div().flex().flex_shrink(1.).min_w_0().max_w(relative(FOLD_SHARE)).items_center();
  // Gaps and blocks shrink to their floors together, so every block stays visible inside the cap.
  let folded_gap = || div().flex_shrink(1.).w(px(GROUP_GAP)).min_w(px(2.));
  for (index, _) in blocks.iter().enumerate() {
    if index > 0 {
      folded_part = folded_part.child(folded_gap());
    }
    let block = div().flex_shrink(1.).w(px(40.)).min_w(px(4.)).h(px(6.)).rounded_full().bg(rgb(BLUE));
    folded_part = folded_part.child(block).child(folded_gap()).child(tick(BLUE));
  }
  let mut bar = div().flex().items_center().child(folded_part);
  for (index, chapter) in status.chapters.iter().enumerate().skip(fold) {
    if chapter.label != Label::Dropped {
      if index > 0 {
        bar = bar.child(div().w(px(gaps[index - 1])).max_w(relative(shares[index - 1])));
      }
      bar = bar.child(segment(chapter));
    }
    if let Some(passed) = ends.get(&index) {
      bar = bar.child(div().flex_none().w(px(GROUP_GAP))).child(tick(if *passed { BLUE } else { TEXT }));
    }
  }
  bar
}

// The index of each milestone's last segment, with whether its last step has passed, which passes the milestone.
pub fn milestone_ends(status: &Status) -> std::collections::HashMap<usize, bool> {
  let finished = |index: usize| matches!(status.chapters[index].label, Label::Passed | Label::Dropped);
  status.milestones.iter().map(|&last| (last, finished(last))).collect()
}

// How many leading segments fold into one passed block: those before the latest passed milestone's tick, only while
// every one of them is passed or dropped, so unfinished work before a milestone never hides in the block.
pub fn folded(status: &Status) -> usize {
  let mut ends: Vec<(usize, bool)> = milestone_ends(status).into_iter().collect();
  ends.sort_unstable();
  let settled = |end: usize| status.chapters[..=end].iter().all(|chapter| matches!(chapter.label, Label::Passed | Label::Dropped));
  ends.iter().rev().find(|(end, passed)| *passed && settled(*end)).map_or(0, |(end, _)| end + 1)
}

// The folded blocks the bar draws, one per passed milestone, each the count of leading segments through its tick.
pub fn folded_blocks(status: &Status) -> Vec<usize> {
  let fold = folded(status);
  let mut ends: Vec<usize> = status.milestones.iter().map(|&end| end + 1).filter(|&end| end <= fold).collect();
  ends.sort_unstable();
  ends
}

// The most of the bar's width every gap takes together, so the segments keep the rest at any window width.
pub const GAP_SHARE: f32 = 0.25;

// The most of the bar's width the passed milestones' blocks take together.
pub const FOLD_SHARE: f32 = 0.4;

// The gap before each segment after the first, wider where a new group starts.
pub fn segment_gaps(status: &Status) -> Vec<f32> {
  status.chapters.iter().skip(1).map(|chapter| if chapter.group.is_some() { GROUP_GAP } else { SEGMENT_GAP }).collect()
}

// The most of the bar's width each gap takes, its part of the gaps' share, so they shrink together once they would fill it.
pub fn gap_shares(gaps: &[f32]) -> Vec<f32> {
  let total: f32 = gaps.iter().sum();
  gaps.iter().map(|gap| GAP_SHARE * gap / total).collect()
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
    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(MUTED)).child(parse::eyebrow(status)))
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

  const RELEASED: &str =
    "Plan\nmilestone 1: Release\nchapter 1: Build\n  passed  1. Build it\nchapter 2: Ship\n  passed  2. Ship it\nmilestone 2: Again\nchapter 3: Next\n  active  3. Grow it\nchapter 4: Ship again\n  locked  4. Ship again\n";

  #[test]
  fn the_gaps_of_a_long_saga_stay_within_their_share_of_the_bar() {
    let heading = |number: usize| if number % 10 == 1 { format!("chapter {}: Part\n", number) } else { String::new() };
    let lines: Vec<String> = (1..=400).map(|number| format!("{}  locked  {}. Do it", heading(number), number)).collect();
    let status = parse::parse_status(&format!("Long\n{}\n", lines.join("\n")));

    let total: f32 = gap_shares(&segment_gaps(&status)).iter().sum();

    assert!(total <= GAP_SHARE + 1e-4, "{}", total);
  }

  #[test]
  fn the_segments_through_a_passed_milestone_fold() {
    assert_eq!(folded(&parse::parse_status(RELEASED)), 2);
  }

  #[test]
  fn an_unfinished_step_before_a_passed_milestone_keeps_the_bar_unfolded() {
    assert_eq!(folded(&parse::parse_status(&RELEASED.replace("passed  1. Build it", "held    1. Build it"))), 0);
  }

  #[test]
  fn the_segments_through_the_latest_passed_milestone_fold() {
    let both = RELEASED.replace("active  3. Grow it", "passed  3. Grow it").replace("locked  4. Ship again", "passed  4. Ship again");

    assert_eq!(folded(&parse::parse_status(&both)), 4);
  }

  #[test]
  fn each_passed_milestone_keeps_its_own_folded_block() {
    let both = RELEASED.replace("active  3. Grow it", "passed  3. Grow it").replace("locked  4. Ship again", "passed  4. Ship again");

    assert_eq!(folded_blocks(&parse::parse_status(&both)), vec![2, 4]);
  }

  #[test]
  fn unfinished_work_between_two_passed_milestones_folds_only_through_the_earlier() {
    let both = RELEASED.replace("active  3. Grow it", "held    3. Grow it").replace("locked  4. Ship again", "passed  4. Ship again");

    assert_eq!(folded(&parse::parse_status(&both)), 2);
  }

  #[test]
  fn an_unpassed_milestone_folds_nothing() {
    assert_eq!(folded(&parse::parse_status(&RELEASED.replace("passed  2. Ship it", "active  2. Ship it"))), 0);
  }

  #[test]
  fn a_drop_requested_of_a_waiting_saga_names_the_drop() {
    assert_eq!(header_state(false, false, true, true).0, "DROP REQUESTED");
  }

  #[test]
  fn a_waiting_saga_with_no_drop_says_waiting() {
    assert_eq!(header_state(false, false, false, true).0, "WAITING");
  }
}

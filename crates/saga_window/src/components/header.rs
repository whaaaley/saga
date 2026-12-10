// The saga's header: its passed count, name and state above a bar of one segment per chapter.

use crate::parse::{Label, Status};
use crate::style::{AMBER, BLUE, EDGE, GREEN, LINE, MILESTONE_DIM, MUTED, PULSE_LOW, RED, SEGMENT_GAP};
use crate::{animation, parse, style};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Rgba, Styled, div, px, relative, rgb};

fn mix(low: u32, high: u32, amount: f32) -> Rgba {
  style::blend(rgb(low), rgb(high), amount)
}

fn segments(status: &Status, complete: bool) -> impl IntoElement {
  let segment = |track: &Track| -> AnyElement {
    let share = |count: usize| relative(count as f32 / track.total.max(1) as f32);
    let fill = if complete {
      rgb(GREEN)
    } else if track.active {
      mix(PULSE_LOW, BLUE, animation::pulse_level(animation::animation_step()))
    } else {
      rgb(BLUE)
    };
    let filled = if complete { relative(1.) } else { share(track.passed) };
    div()
      .flex_1()
      .min_w(px(1.))
      .flex()
      .h(px(4.))
      .rounded_full()
      .overflow_hidden()
      .bg(rgb(LINE))
      .child(div().h_full().w(filled).bg(fill))
      .child(div().h_full().w(if complete { relative(0.) } else { share(track.held) }).bg(rgb(AMBER)))
      .into_any_element()
  };
  let tick = |color: u32| div().flex_none().w(px(2.)).h(px(16.)).rounded_full().bg(rgb(color));
  let ends = milestone_ends(status);
  let blocks = folded_blocks(status);
  let fold = blocks.last().copied().unwrap_or(0);
  // The folded blocks shrink toward half their resting width to keep within FOLD_SHARE of the bar, and past that floor
  // the part outgrows the share rather than hide a passed milestone's block or tick.
  // Every block at its floor, each with its gap and tick, and a gap between blocks, which the share never cuts below.
  let floor = blocks.len() as f32 * (FOLDED_BLOCK / 2. + 2. * SEGMENT_GAP + 2.) - SEGMENT_GAP;
  let mut folded_part = div().flex().flex_shrink(1.).max_w(relative(FOLD_SHARE)).min_w(px(floor.max(0.))).items_center();
  // Only the blocks shrink inside the cap, so every tick keeps the bar's one gap on both sides.
  let tick_gap = || div().flex_none().w(px(SEGMENT_GAP));
  for (index, _) in blocks.iter().enumerate() {
    if index > 0 {
      folded_part = folded_part.child(tick_gap());
    }
    let block = div().flex_shrink(1.).w(px(FOLDED_BLOCK)).min_w(px(FOLDED_BLOCK / 2.)).h(px(4.)).rounded_full().bg(rgb(BLUE));
    folded_part = folded_part.child(block).child(tick_gap()).child(tick(BLUE));
  }
  let shown: Vec<Track> = tracks(status).into_iter().filter(|track| track.first >= fold).collect();
  // Every gap together takes at most GAP_SHARE of the bar, so a saga of hundreds of chapters keeps its tracks visible.
  let gap = || div().flex_none().w(px(SEGMENT_GAP)).max_w(relative(GAP_SHARE / shown.len().max(1) as f32));
  let mut bar = div().flex().items_center().child(folded_part);
  // A gap beside a tick keeps the bar's one gap whatever the chapter count, so every tick sits evenly between its tracks.
  let mut after_tick = fold > 0;
  for (index, track) in shown.iter().enumerate() {
    if after_tick {
      bar = bar.child(tick_gap());
    } else if index > 0 {
      bar = bar.child(gap());
    }
    bar = bar.child(segment(track));
    let last = track.first + track.total - 1;
    after_tick = ends.contains_key(&last);
    if let Some(passed) = ends.get(&last) {
      bar = bar.child(tick_gap()).child(tick(if *passed { BLUE } else { MILESTONE_DIM }));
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

// One chapter's track in the bar: its steps passed, held and in all, whether it holds the active step, and the index
// of its first step, which milestone ends and folding count from.
#[derive(Default)]
pub struct Track {
  pub passed: usize,
  pub held: usize,
  pub total: usize,
  pub active: bool,
  pub first: usize,
}

// The bar's tracks, one per chapter, the steps before the first labeled chapter one of their own, a dropped chapter none.
pub fn tracks(status: &Status) -> Vec<Track> {
  let mut found: Vec<Track> = Vec::new();
  for (index, step) in status.chapters.iter().enumerate() {
    if index == 0 || step.group.is_some() {
      found.push(Track { first: index, ..Track::default() });
    }
    if let Some(track) = found.last_mut() {
      track.total += 1;
      match step.label {
        Label::Passed => track.passed += 1,
        Label::Held => track.held += 1,
        Label::Active => track.active = true,
        _ => {}
      }
    }
  }
  let dropped = |track: &Track| status.chapters[track.first..track.first + track.total].iter().all(|step| step.label == Label::Dropped);
  found.retain(|track| !dropped(track));
  found
}

// The most of the bar's width every gap between tracks takes together.
pub const GAP_SHARE: f32 = 0.25;

// The most of the bar's width the passed milestones' blocks take together while they can still shrink.
pub const FOLD_SHARE: f32 = 0.4;

// A passed milestone's folded block at rest, its widest, shrinking to half that before the bar gives it less room.
const FOLDED_BLOCK: f32 = 40.;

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
    .px(px(EDGE))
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
  fn each_chapter_is_one_track_filled_by_its_passed_steps() {
    let status = parse::parse_status("Plan\nchapter 1: Build\n  passed  1. A\n  active  2. B\nchapter 2: Ship\n  locked  3. C\n");

    let fills: Vec<(usize, usize, usize, bool, usize)> = tracks(&status).iter().map(|track| (track.passed, track.held, track.total, track.active, track.first)).collect();

    assert_eq!(fills, [(1, 0, 2, true, 0), (0, 0, 1, false, 2)]);
  }

  #[test]
  fn the_steps_before_the_first_chapter_form_one_track() {
    let status = parse::parse_status("Plan\n  passed  1. A\n  passed  2. B\nchapter 1: Build\n  active  3. C\n");

    assert_eq!(tracks(&status).iter().map(|track| track.total).collect::<Vec<_>>(), [2, 1]);
  }

  #[test]
  fn a_held_step_counts_toward_its_chapter_held_fill() {
    let status = parse::parse_status("Plan\nchapter 1: Build\n  passed  1. A\n  held    2. B\n  locked  3. C\n");

    let fills: Vec<(usize, usize, usize, bool)> = tracks(&status).iter().map(|track| (track.passed, track.held, track.total, track.active)).collect();

    assert_eq!(fills, [(1, 1, 3, false)]);
  }

  #[test]
  fn a_dropped_chapter_draws_no_track() {
    let status = parse::parse_status("Plan\nchapter 1: Build\n  dropped 1. A (gone)\nchapter 2: Ship\n  active  2. B\n");

    assert_eq!(tracks(&status).iter().map(|track| track.first).collect::<Vec<_>>(), [1]);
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

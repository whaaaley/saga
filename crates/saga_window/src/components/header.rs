use crate::components::moving;
use crate::parse::{Current, Kind, Label, Status};
use crate::style::{AMBER, BLUE, DING, EDGE, GREEN, LINE, MUTED, RULE, SEGMENT_GAP};
use crate::tabs::Lifecycle;
use crate::{animation, parse, style};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Rgba, Styled, div, px, relative, rgb};

fn mix(low: u32, high: u32, amount: f32) -> Rgba {
  style::blend(rgb(low), rgb(high), amount)
}

fn segments(status: &Status, complete: bool) -> impl IntoElement {
  let segment = |track: &Track| -> AnyElement {
    let share = |count: usize| relative(count as f32 / track.total.max(1) as f32);
    let filled = if complete { relative(1.) } else { share(track.passed) };
    let passed = if track.active && !complete {
      let pulse = || mix(DING, BLUE, animation::pulse_level(animation::animation_step()));
      moving::filled(pulse).h_full().w(filled).into_any_element()
    } else {
      div().h_full().w(filled).bg(rgb(if complete { GREEN } else { BLUE })).into_any_element()
    };
    div()
      .flex_1()
      .min_w(px(1.))
      .flex()
      .h(px(4.))
      .rounded_full()
      .overflow_hidden()
      .bg(rgb(LINE))
      .child(passed)
      .child(div().h_full().w(if complete { relative(0.) } else { share(track.waiting) }).bg(rgb(AMBER)))
      .into_any_element()
  };
  let tick = |color: u32| div().flex_none().w(px(2.)).h(px(16.)).rounded_full().bg(rgb(color));
  let ends = milestone_ends(status);
  let blocks = folded_blocks(status);
  let fold = blocks.last().copied().unwrap_or(0);
  let floor = blocks.len() as f32 * (FOLDED_BLOCK / 2. + 2. * SEGMENT_GAP + 2.) - SEGMENT_GAP;
  let mut folded_part = div().flex().flex_shrink(1.).max_w(relative(FOLD_SHARE)).min_w(px(floor.max(0.))).items_center();
  let tick_gap = || div().flex_none().w(px(SEGMENT_GAP));
  for (index, _) in blocks.iter().enumerate() {
    if index > 0 {
      folded_part = folded_part.child(tick_gap());
    }
    let block = div().flex_shrink(1.).w(px(FOLDED_BLOCK)).min_w(px(FOLDED_BLOCK / 2.)).h(px(4.)).rounded_full().bg(rgb(BLUE));
    folded_part = folded_part.child(block).child(tick_gap()).child(tick(BLUE));
  }
  let shown: Vec<Track> = tracks(status).into_iter().filter(|track| track.first >= fold).collect();
  let gap = || div().flex_none().w(px(SEGMENT_GAP)).max_w(relative(GAP_SHARE / shown.len().max(1) as f32));
  let mut bar = div().flex().items_center().child(folded_part);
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
      bar = bar.child(tick_gap()).child(tick(if *passed { BLUE } else { RULE }));
    }
  }
  bar
}

pub fn milestone_ends(status: &Status) -> std::collections::HashMap<usize, bool> {
  let finished = |index: usize| status.chapters[index].label == Label::Passed;
  status.milestones.iter().map(|&last| (last, finished(last))).collect()
}

pub fn folded(status: &Status) -> usize {
  let mut ends: Vec<(usize, bool)> = milestone_ends(status).into_iter().collect();
  ends.sort_unstable();
  let settled = |end: usize| status.chapters[..=end].iter().all(|chapter| chapter.label == Label::Passed);
  ends.iter().rev().find(|(end, passed)| *passed && settled(*end)).map_or(0, |(end, _)| end + 1)
}

pub fn folded_blocks(status: &Status) -> Vec<usize> {
  let fold = folded(status);
  let mut ends: Vec<usize> = status.milestones.iter().map(|&end| end + 1).filter(|&end| end <= fold).collect();
  ends.sort_unstable();
  ends
}

#[derive(Default)]
pub struct Track {
  pub passed: usize,
  pub waiting: usize,
  pub total: usize,
  pub active: bool,
  pub first: usize,
}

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
        Label::Waiting => track.waiting += 1,
        Label::Active => track.active = true,
        _ => {}
      }
    }
  }
  found
}

pub const GAP_SHARE: f32 = 0.25;

pub const FOLD_SHARE: f32 = 0.4;

const FOLDED_BLOCK: f32 = 40.;

pub fn header_state(state: Lifecycle, current: Option<&Current>) -> (&'static str, u32) {
  let kind = current.and_then(|current| current.question.as_ref()).map(|question| question.kind);
  match state {
    _ if kind == Some(Kind::End) => ("END REQUESTED", AMBER),
    _ if current.is_some_and(|current| current.waiting) => ("WAITING", MUTED),
    Lifecycle::Running | Lifecycle::Agent => ("IN PROGRESS", MUTED),
    Lifecycle::User => ("WAITING ON YOU", AMBER),
    Lifecycle::Paused => ("PAUSED", MUTED),
    Lifecycle::Complete => ("COMPLETE", GREEN),
  }
}

pub fn header(status: &Status, state: Lifecycle, current: Option<&Current>, signing: Option<(String, AnyElement)>, beside: Option<AnyElement>) -> impl IntoElement {
  framed(status, parse::eyebrow(status), header_state(state, current), state.complete(), signing, beside)
}

pub fn preview_header(status: &Status, eyebrow: String) -> impl IntoElement {
  framed(status, eyebrow, ("PREVIEW", MUTED), false, None, None)
}

fn framed(status: &Status, eyebrow: String, (word, color): (&'static str, u32), complete: bool, signing: Option<(String, AnyElement)>, beside: Option<AnyElement>) -> impl IntoElement {
  let state = div().text_color(rgb(color)).child(word);
  let title = div()
    .flex()
    .flex_col()
    .gap_1()
    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(MUTED)).child(eyebrow))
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
    shown = shown.child(
      div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(div().flex_1().min_w(px(0.)).text_color(rgb(AMBER)).child(line))
        .child(div().flex_none().child(buttons)),
    );
  }
  shown.child(segments(status, complete))
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::InteractiveElement;

  const RELEASED: &str =
    "Plan\nmilestone 1: Release\nchapter 1: Build\n  passed  1. Build it\nchapter 2: Ship\n  passed  2. Ship it\nmilestone 2: Again\nchapter 3: Next\n  active  3. Grow it\nchapter 4: Ship again\n  locked  4. Ship again\n";

  #[test]
  fn each_chapter_is_one_track_filled_by_its_passed_steps() {
    let status = parse::parse_status("Plan\nchapter 1: Build\n  passed  1. A\n  active  2. B\nchapter 2: Ship\n  locked  3. C\n");

    let fills: Vec<(usize, usize, usize, bool, usize)> = tracks(&status).iter().map(|track| (track.passed, track.waiting, track.total, track.active, track.first)).collect();

    assert_eq!(fills, [(1, 0, 2, true, 0), (0, 0, 1, false, 2)]);
  }

  #[test]
  fn the_steps_before_the_first_chapter_form_one_track() {
    let status = parse::parse_status("Plan\n  passed  1. A\n  passed  2. B\nchapter 1: Build\n  active  3. C\n");

    assert_eq!(tracks(&status).iter().map(|track| track.total).collect::<Vec<_>>(), [2, 1]);
  }

  #[test]
  fn a_waiting_step_counts_toward_its_chapter_s_waiting_fill() {
    let status = parse::parse_status("Plan\nchapter 1: Build\n  passed  1. A\n  active  2. B\n    stop     sign-off\n    asks     sign-off ab12\n  locked  3. C\n");

    let fills: Vec<(usize, usize, usize, bool)> = tracks(&status).iter().map(|track| (track.passed, track.waiting, track.total, track.active)).collect();

    assert_eq!(fills, [(1, 1, 3, false)]);
  }

  #[test]
  fn the_segments_through_a_passed_milestone_fold() {
    assert_eq!(folded(&parse::parse_status(RELEASED)), 2);
  }

  #[test]
  fn an_unfinished_step_before_a_passed_milestone_keeps_the_bar_unfolded() {
    assert_eq!(folded(&parse::parse_status(&RELEASED.replace("passed  1. Build it", "active  1. Build it"))), 0);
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
    let both = RELEASED
      .replace("active  3. Grow it", "active  3. Grow it\n    stop     sign-off\n    asks     sign-off ab12")
      .replace("locked  4. Ship again", "passed  4. Ship again");

    assert_eq!(folded(&parse::parse_status(&both)), 2);
  }

  #[test]
  fn an_unpassed_milestone_folds_nothing() {
    assert_eq!(folded(&parse::parse_status(&RELEASED.replace("passed  2. Ship it", "active  2. Ship it"))), 0);
  }

  #[test]
  fn a_saga_asked_to_end_names_the_end_whatever_its_state() {
    let asked = parse::parse_current("Plan: stopped at step 2 of 4, for the user\nstop: end: moved elsewhere\nid: ab12\n");

    assert_eq!(header_state(Lifecycle::User, asked.as_ref()).0, "END REQUESTED");
    assert_eq!(header_state(Lifecycle::Complete, asked.as_ref()).0, "END REQUESTED");
  }

  #[test]
  fn each_state_of_a_saga_has_its_own_word_and_one_not_yet_begun_says_waiting() {
    let unbegun = parse::parse_current("Plan: waits for the user to begin it\nid: ab12\n");
    let states = [Lifecycle::Running, Lifecycle::Agent, Lifecycle::User, Lifecycle::Paused, Lifecycle::Complete];

    assert_eq!(states.map(|state| header_state(state, None).0), ["IN PROGRESS", "IN PROGRESS", "WAITING ON YOU", "PAUSED", "COMPLETE"]);
    assert_eq!(header_state(Lifecycle::User, unbegun.as_ref()).0, "WAITING");
  }

  #[gpui::test]
  fn a_preview_header_stands_as_tall_as_a_waiting_saga_s(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let status = parse::parse_status(RELEASED);
    let shown = status.clone();
    cx.draw(gpui::point(px(0.), px(0.)), gpui::size(px(720.), px(900.)), move |_, _| {
      let preview = div()
        .debug_selector(|| String::from("preview"))
        .child(preview_header(&shown, String::from("PREVIEW / 4 STEPS / 0 WEAK CHECKS / NOTHING STARTED")));
      let waiting = div().debug_selector(|| String::from("waiting")).child(header(&status, Lifecycle::User, None, None, None));
      div().w(px(720.)).child(preview).child(waiting).into_any_element()
    });

    let (preview, waiting) = (cx.debug_bounds("preview").unwrap(), cx.debug_bounds("waiting").unwrap());
    assert_eq!(preview.size, waiting.size);
  }

  #[gpui::test]
  fn a_long_sign_off_line_wraps_and_leaves_its_buttons_whole(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let status = parse::parse_status(RELEASED);
    let line = "Show the user the design, make every test pass and leave the tree formatted and lint-clean ".repeat(2);
    let buttons = div().w(px(150.)).h(px(28.)).debug_selector(|| String::from("buttons")).into_any_element();

    cx.draw(gpui::point(px(0.), px(0.)), gpui::size(px(720.), px(900.)), move |_, _| {
      div().w(px(720.)).child(header(&status, Lifecycle::User, None, Some((line, buttons)), None)).into_any_element()
    });

    let shown = cx.debug_bounds("buttons").unwrap();
    assert_eq!((shown.size.width, shown.right()), (px(150.), px(720. - EDGE)));
  }
}

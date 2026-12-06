// One chapter's row in the list, its group label, number, state icon, goal, rounds and mark, with any fix steps or
// findings under it.

use crate::components::sign_off::{SignOffButtons, band_buttons};
use crate::{
  AMBER, BLUE, CHECKED_PATH, COLUMN_GAP, ChapterLine, DECLINED_PATH, GATE_PATH, GLYPH_SIZE, GREEN, HELD_PATH, ICON_SIZE, INSET, LABEL_WIDTH, LINE, LINE_RATIO, LOCK_PATH, Label, MARK_COLUMN, MARK_SIZE, MUTED, Mark, NUMBER_WIDTH,
  PERSON_PATH, RED, ROBOT_PATH, SPINNER_PATH, Step, StepLabel, TEXT, UNCHECKED_PATH, WARNING_PATH, locked,
};
use gpui::{Animation, AnimationExt, AnyElement, Div, ElementId, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled, Transformation, div, percentage, px, rgb, svg};
use std::time::Duration;

// Text cut to its column with an ellipsis: the text needs a width of its own to truncate, since a flex item grows to its
// text and is only clipped.
pub fn clipped(text: impl Into<SharedString>) -> Div {
  div().w_full().min_w(px(0.)).truncate().child(text.into())
}

// The active step's turning circle, named so each one on screen animates apart.
pub fn spinner(name: impl Into<SharedString>) -> AnyElement {
  let turning = Animation::new(Duration::from_secs(1)).repeat();
  let shape = svg().path(String::from(SPINNER_PATH)).size(px(GLYPH_SIZE)).text_color(rgb(BLUE));
  let turn = |svg: gpui::Svg, turn: f32| svg.with_transformation(Transformation::rotate(percentage(turn)));
  shape.with_animation(ElementId::Name(name.into()), turning, turn).into_any_element()
}

fn icon(chapter: &ChapterLine) -> AnyElement {
  let glyph = |path: &str, color: Hsla| svg().path(String::from(path)).size(px(GLYPH_SIZE)).text_color(color);
  let shown = match chapter.label {
    Label::Passed => glyph(CHECKED_PATH, rgb(GREEN).into()).into_any_element(),
    Label::Locked => glyph(UNCHECKED_PATH, locked()).into_any_element(),
    Label::Held if chapter.steps.iter().any(|step| step.label == StepLabel::Failed) => glyph(WARNING_PATH, rgb(RED).into()).into_any_element(),
    Label::Held if chapter.steps.iter().any(|step| step.label == StepLabel::Asked) => glyph(UNCHECKED_PATH, rgb(AMBER).into()).into_any_element(),
    Label::Held => glyph(HELD_PATH, rgb(AMBER).into()).into_any_element(),
    Label::Superseded => glyph(HELD_PATH, locked()).into_any_element(),
    Label::Dropped => glyph(HELD_PATH, rgb(TEXT).into()).into_any_element(),
    Label::Blocked => glyph(LOCK_PATH, locked()).into_any_element(),
    Label::Active => spinner("spinner"),
  };
  div().flex_none().size(px(ICON_SIZE)).flex().items_center().justify_center().child(shown).into_any_element()
}

pub fn row(chapter: &ChapterLine) -> AnyElement {
  step_line(chapter, None)
}

// A step's row as the band shows it: the list's own row, its chapter column naming the band's row instead.
pub fn band_line(chapter: &ChapterLine, label: &str) -> AnyElement {
  step_line(chapter, Some(label))
}

fn step_line(chapter: &ChapterLine, band_label: Option<&str>) -> AnyElement {
  let failed = chapter.steps.iter().any(|step| step.label == StepLabel::Failed);
  // A rejected step and a drop request name their state in the line under them, so the row itself stays plain.
  let explained = chapter.steps.iter().any(|step| matches!(step.label, StepLabel::Rejected | StepLabel::Asked));
  let (number, goal) = match chapter.label {
    Label::Passed => (Hsla::from(rgb(GREEN)), Hsla::from(rgb(GREEN))),
    Label::Active => (rgb(BLUE).into(), rgb(TEXT).into()),
    Label::Locked => (locked(), locked()),
    Label::Held if failed => (rgb(RED).into(), rgb(RED).into()),
    Label::Held if explained => (rgb(TEXT).into(), rgb(TEXT).into()),
    Label::Held => (rgb(AMBER).into(), rgb(AMBER).into()),
    Label::Superseded | Label::Blocked => (locked(), locked()),
    Label::Dropped => (rgb(TEXT).into(), rgb(TEXT).into()),
  };
  let mut text = div().flex_1().min_w(px(0.)).text_color(goal).child(chapter.goal.clone());
  if chapter.label == Label::Active {
    text = text.font_weight(FontWeight::SEMIBOLD);
  }
  let rounds = if chapter.rounds < 2 {
    String::new()
  } else if chapter.label == Label::Active {
    format!("round {}", chapter.rounds)
  } else {
    format!("{} rounds", chapter.rounds)
  };
  // Every column's text takes the icon's height as its line height and the row aligns to the top, so each first line
  // sits centered in the same band, its baseline shared across columns.
  let label_shown = match &chapter.group {
    Some((_, _, Label::Dropped)) => DROPPED_OPACITY,
    _ => 1.,
  };
  let (chapter_number, chapter_label, chapter_color, chapter_weight) = match (band_label, &chapter.group) {
    (Some(label), _) => (String::new(), String::from(label), rgb(MUTED).into(), FontWeight::NORMAL),
    (None, Some((number, label, state))) => {
      let (color, weight) = match state {
        Label::Passed => (Hsla::from(rgb(GREEN)), FontWeight::NORMAL),
        Label::Active => (rgb(TEXT).into(), FontWeight::SEMIBOLD),
        Label::Held if failed => (rgb(RED).into(), FontWeight::NORMAL),
        Label::Held if explained => (rgb(MUTED).into(), FontWeight::NORMAL),
        Label::Held => (rgb(AMBER).into(), FontWeight::NORMAL),
        _ => (rgb(MUTED).into(), FontWeight::NORMAL),
      };
      (number.to_string(), label.clone(), color, weight)
    }
    (None, None) => (String::new(), String::new(), rgb(MUTED).into(), FontWeight::NORMAL),
  };
  // A dropped step fades whole, keeping its number, icon and gate.
  let shown = if chapter.label == Label::Dropped { DROPPED_OPACITY } else { 1. };
  let mut leading = div().flex_none().w(px(LABEL_WIDTH)).h(px(ICON_SIZE)).flex().items_center().gap(px(COLUMN_GAP)).text_color(chapter_color).opacity(label_shown);
  // The band names its row where the list numbers its chapter, so only a list row keeps the chapter number's slot.
  if band_label.is_none() {
    leading = leading.child(div().flex_none().w(px(NUMBER_WIDTH)).flex().justify_end().font_weight(FontWeight::SEMIBOLD).child(chapter_number));
  }
  let mut line = div()
    .flex()
    .items_start()
    .line_height(px(ICON_SIZE))
    .gap(px(COLUMN_GAP))
    .px(px(INSET))
    .py(px(6.))
    .child(leading.child(clipped(chapter_label).font_weight(chapter_weight)))
    .child(
      div()
        .flex_none()
        .w(px(NUMBER_WIDTH))
        .h(px(ICON_SIZE))
        .flex()
        .items_center()
        .justify_end()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(number)
        .opacity(shown)
        .child(chapter.number.to_string()),
    )
    .child(div().flex_none().opacity(shown).child(icon(chapter)))
    .child(text.opacity(shown))
    .child(div().flex_none().relative().top(px(SMALL_DROP)).text_size(px(SMALL_TEXT)).text_color(rgb(MUTED)).child(rounds))
    .child(div().flex_none().opacity(shown).child(mark_column(chapter.mark)));
  // The highlight marks a spinning step in the list body alone, never the band's copy of it.
  if band_label.is_none() && highlighted(&chapter.label) {
    line = line.bg(Hsla::from(rgb(LINE)).opacity(0.5));
  }
  line.into_any_element()
}

// `size` is the shape's box, small at a row's end and at the state icons' size in the band.
pub fn mark_glyph(mark: Option<Mark>, size: f32) -> AnyElement {
  let Some(mark) = mark else { return div().flex_none().size(px(ICON_SIZE)).into_any_element() };
  let path = match mark {
    Mark::Check => GATE_PATH,
    Mark::Review => ROBOT_PATH,
    Mark::User => PERSON_PATH,
  };
  let glyph = svg().path(String::from(path)).size(px(size)).text_color(rgb(MUTED));
  div().flex_none().size(px(ICON_SIZE)).flex().items_center().justify_center().child(glyph).into_any_element()
}

// How far a dropped step fades, faint enough to read as set aside yet legible.
const DROPPED_OPACITY: f32 = 0.4;

// The size of a row's round count and gate word.
const SMALL_TEXT: f32 = 12.;

// A smaller font centered in the row's line sits higher by half its ascent less its descent per pixel of size, so it
// drops by that much to share the row's baseline.
const SMALL_DROP: f32 = (14. - SMALL_TEXT) * 0.363;

// A row's mark with its word beside it, in a column wide enough for either word so every mark lines up.
fn mark_column(mark: Option<Mark>) -> AnyElement {
  let word = mark.map(mark_word).unwrap_or_default();
  let label = div().relative().top(px(SMALL_DROP)).text_size(px(SMALL_TEXT)).text_color(rgb(MUTED)).child(word);
  div()
    .flex_none()
    .w(px(MARK_COLUMN))
    .h(px(ICON_SIZE))
    .flex()
    .items_center()
    .gap_1()
    .child(mark_glyph(mark, MARK_SIZE))
    .child(label)
    .into_any_element()
}

pub fn mark_meaning(mark: Mark) -> &'static str {
  match mark {
    Mark::Check => "Command gate: saga runs the command or file check, and only the result it expects opens it",
    Mark::Review => "Agent review gate: only the reviewer agent holds its key",
    Mark::User => "User gate: only you hold its key, pressed with Accept or Reject",
  }
}

pub fn mark_word(mark: Mark) -> &'static str {
  match mark {
    Mark::Check => "command gate",
    Mark::Review => "agent review gate",
    Mark::User => "user gate",
  }
}

// The line height of a fix step's or finding's text, so its icon can be placed against the first line.
const STEP_LINE: f32 = 13. * LINE_RATIO;

// A fix step drawn under the active row, past its label, number and icon columns, the running one highlighted.
pub fn step_row(step: &Step) -> AnyElement {
  let color: Hsla = match step.label {
    StepLabel::Done => rgb(GREEN).into(),
    StepLabel::Active => rgb(BLUE).into(),
    StepLabel::Locked => locked(),
    StepLabel::Open => rgb(TEXT).into(),
    StepLabel::Fixed => rgb(GREEN).into(),
    StepLabel::Round | StepLabel::Declined => rgb(MUTED).into(),
    StepLabel::Rejected | StepLabel::Asked => rgb(AMBER).into(),
    StepLabel::Failed => rgb(RED).into(),
  };
  let shown = match step.label {
    StepLabel::Rejected => format!("rejected: {}", step.goal),
    StepLabel::Failed => format!("failed {}", step.goal),
    _ => step.goal.clone(),
  };
  let mut goal = div().text_size(px(13.)).line_height(px(STEP_LINE)).text_color(color).child(shown);
  if step.label == StepLabel::Active {
    goal = goal.font_weight(FontWeight::SEMIBOLD);
  }
  let indent = INSET + LABEL_WIDTH + NUMBER_WIDTH + ICON_SIZE + COLUMN_GAP * 3.;
  // A finding carries its own state icon, so a review with findings reads as issues being resolved.
  let path = match step.label {
    StepLabel::Open => UNCHECKED_PATH,
    StepLabel::Fixed => CHECKED_PATH,
    StepLabel::Declined => DECLINED_PATH,
    _ => return div().pl(px(indent)).pr(px(INSET)).py(px(2.)).child(goal).into_any_element(),
  };
  // The icon centers on the first line's lowercase letters, which sit below the line's middle by the baseline's drop
  // less half the x-height.
  let x_middle = STEP_LINE / 2. + 13. * (0.363 - 0.546 / 2.);
  let glyph = svg().path(String::from(path)).flex_none().size(px(MARK_SIZE)).mt(px((x_middle - MARK_SIZE / 2.).round())).text_color(color);
  // The goal shrinks below its text's width, so a long finding wraps rather than running past the window.
  div().pl(px(indent)).pr(px(INSET)).py(px(2.)).flex().items_start().gap_2().child(glyph).child(goal.flex_1().min_w(px(0.))).into_any_element()
}

// Every step's row with its fix steps or findings under it, bottom-aligned by a spacer so a short list sits above the band.
// A begun saga's steps settle above the band, where the work moves, and a waiting saga's plan reads from the top.
pub fn step_list(chapters: &[ChapterLine], mut buttons: Vec<(usize, SignOffButtons)>, from_top: bool) -> Div {
  let indent = INSET + LABEL_WIDTH + NUMBER_WIDTH + ICON_SIZE + COLUMN_GAP * 3.;
  let mut rows = Vec::new();
  for chapter in chapters {
    let Some(index) = buttons.iter().position(|(number, _)| *number == chapter.number) else {
      rows.push(row(chapter));
      rows.extend(chapter.steps.iter().map(step_row));
      continue;
    };
    let (_, held) = buttons.remove(index);
    let inline = div().pl(px(indent)).pr(px(INSET)).pt(px(4.)).pb(px(8.)).child(band_buttons(&held));
    // A titled sign-off, as a drop request, keeps the step's own goal and gate, naming what it decides under its buttons.
    if let Some(title) = &held.title {
      let asked = Step {
        label: StepLabel::Asked,
        goal: title.clone(),
      };
      let mut shown = chapter.clone();
      shown.label = Label::Held;
      shown.steps = vec![asked.clone()];
      rows.push(div().child(row(&shown)).child(inline).child(step_row(&asked)).pb(px(6.)).into_any_element());
      continue;
    }
    rows.push(row(chapter));
    rows.push(inline.into_any_element());
    rows.extend(chapter.steps.iter().map(step_row));
  }
  let list = div().size_full().flex().flex_col().pb_2();
  let list = if from_top { list } else { list.child(div().flex_1()) };
  list.children(rows)
}

// Every spinning row, each active step, carries the line highlight, and no other row does.
fn highlighted(label: &Label) -> bool {
  matches!(label, Label::Active)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_active_row_is_highlighted() {
    assert!(highlighted(&Label::Active));
  }

  #[test]
  fn a_passed_held_locked_or_superseded_row_is_not_highlighted() {
    assert!(!highlighted(&Label::Passed));
    assert!(!highlighted(&Label::Held));
    assert!(!highlighted(&Label::Locked));
    assert!(!highlighted(&Label::Superseded));
  }
}

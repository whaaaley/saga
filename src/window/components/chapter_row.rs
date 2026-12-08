// One chapter's row in the list, its group label, number, state icon, goal, rounds and mark, with any fix steps or
// findings under it.

use crate::components::fade;
use crate::components::fade::Fill;
use crate::components::sign_off;
use crate::components::sign_off::SignOffButtons;
use crate::icons::{CHECKED_PATH, DECLINED_PATH, GATE_PATH, HELD_PATH, LOCK_PATH, PERSON_PATH, ROBOT_PATH, SPINNER_PATH, UNCHECKED_PATH, WARNING_PATH};
use crate::list_rows::{Header, ListRow};
use crate::parse;
use crate::parse::{ChapterLine, Label, Mark, Step, StepLabel};
use crate::style;
use crate::style::{AMBER, BACKGROUND, BAND, BLUE, COLUMN_GAP, GLYPH_SIZE, GREEN, ICON_SIZE, INSET, LABEL_WIDTH, LINE, LINE_RATIO, MARK_COLUMN, MARK_SIZE, MUTED, NUMBER_WIDTH, RED, TEXT};
use crate::{animation, locked};
use gpui::{AnyElement, Div, FontWeight, HighlightStyle, Hsla, IntoElement, ParentElement, Rgba, SharedString, Styled, StyledText, Transformation, div, percentage, px, rgb, svg};
use std::collections::HashMap;

// Wide enough for `999.9M +999.9B cached` in the small text, so no count runs into the rounds beside it.
const TOKENS_WIDTH: f32 = 168.;

const DETAIL_INDENT: f32 = INSET + NUMBER_WIDTH + ICON_SIZE + COLUMN_GAP * 2.;

// Text cut to its column, trailing off into `background`: the text needs a width of its own to cut, since a flex item
// grows to its text.
pub fn clipped(text: impl Into<SharedString>, background: Rgba) -> Div {
  fade::trailing(text.into(), Fill { background, hovered: None }).w_full()
}

// The active step's turning circle, at the shared timer's step.
pub fn spinner() -> AnyElement {
  let turn = Transformation::rotate(percentage(animation::spinner_turn(animation::animation_step())));
  svg().path(String::from(SPINNER_PATH)).size(px(GLYPH_SIZE)).text_color(rgb(BLUE)).with_transformation(turn).into_any_element()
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
    Label::Active => spinner(),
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
  // A dropped step fades whole, keeping its number, icon and gate.
  let shown = if chapter.label == Label::Dropped { DROPPED_OPACITY } else { 1. };
  // The band names its row in a label column, where the list names each chapter in a header above its steps.
  let leading = band_label.map(|label| div().flex_none().w(px(LABEL_WIDTH)).h(px(ICON_SIZE)).text_color(rgb(MUTED)).child(clipped(String::from(label), style::band_shade())));
  // The highlight marks a spinning step in the list body alone, never the band's copy of it.
  let lit = band_label.is_none() && highlighted(&chapter.label);
  let background = style::blend(rgb(BACKGROUND), rgb(LINE), 0.5);
  let mut line = div()
    .flex()
    .items_start()
    .line_height(px(ICON_SIZE))
    .gap(px(COLUMN_GAP))
    .px(px(INSET))
    .py(px(6.))
    .children(leading)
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
    .child(tokens_column(chapter.tokens).opacity(shown))
    .child(div().flex_none().opacity(shown).child(mark_column(chapter.mark, chapter.running)));
  if lit {
    line = line.bg(background);
  }
  line.into_any_element()
}

// The step's new tokens, then its cached ones dimmer, or an empty slot of the same width so the gates stay in line.
fn tokens_column(tokens: Option<(u64, u64)>) -> Div {
  let column = div().flex_none().w(px(TOKENS_WIDTH)).relative().top(px(SMALL_DROP)).flex().justify_end().gap(px(6.)).text_size(px(SMALL_TEXT));
  let Some((new, cached)) = tokens else { return column };
  column
    .child(div().text_color(rgb(TEXT)).opacity(0.8).child(parse::compact(new)))
    .child(div().text_color(rgb(MUTED)).opacity(0.7).child(format!("+{} cached", parse::compact(cached))))
}

// `size` is the shape's box, small at a row's end and at the state icons' size in the band.
pub fn mark_glyph(mark: Option<Mark>, size: f32) -> AnyElement {
  let Some(mark) = mark else { return div().flex_none().size(px(ICON_SIZE)).into_any_element() };
  let path = match mark {
    Mark::Check => GATE_PATH,
    Mark::Review | Mark::Build => ROBOT_PATH,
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
// `running` walks a shine along the word while the gate's check or reviewer runs.
fn mark_column(mark: Option<Mark>, running: bool) -> AnyElement {
  let word = mark.map(parse::mark_word).unwrap_or_default();
  let step = animation::animation_step();
  let lit = word.char_indices().filter(|_| running).map(|(index, letter)| {
    let level = animation::shine_level(step, index, word.len());
    let color = rgb(MUTED).blend(Rgba { a: level, ..rgb(0xffffff) });
    let style = HighlightStyle {
      color: Some(color.into()),
      ..HighlightStyle::default()
    };
    (index..index + letter.len_utf8(), style)
  });
  let text = StyledText::new(word).with_highlights(lit.collect::<Vec<_>>());
  let label = div().relative().top(px(SMALL_DROP)).text_size(px(SMALL_TEXT)).text_color(rgb(MUTED)).child(text);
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
    Mark::Check => "Command gate: saga runs the command or file check, and only a pass opens it",
    Mark::Review => "Agent review gate: only the reviewer agent holds its key",
    Mark::Build => "Agent builder gate: the builder writes the change, then saga runs its check",
    Mark::User => "User gate: only you hold its key, pressed with Accept or Reject",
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
  let inset = div().pl(px(DETAIL_INDENT)).pr(px(INSET)).py(px(2.));
  // A finding carries its own state icon, so a review with findings reads as issues being resolved.
  let path = match step.label {
    StepLabel::Open => UNCHECKED_PATH,
    StepLabel::Fixed => CHECKED_PATH,
    StepLabel::Declined => DECLINED_PATH,
    _ => return inset.child(goal).into_any_element(),
  };
  // The icon centers on the first line's lowercase letters, which sit below the line's middle by the baseline's drop
  // less half the x-height.
  let x_middle = STEP_LINE / 2. + 13. * (0.363 - 0.546 / 2.);
  let glyph = svg().path(String::from(path)).flex_none().size(px(MARK_SIZE)).mt(px((x_middle - MARK_SIZE / 2.).round())).text_color(color);
  // The goal shrinks below its text's width, so a long finding wraps rather than running past the window.
  inset.flex().items_start().gap_2().child(glyph).child(goal.flex_1().min_w(px(0.))).into_any_element()
}

// A chapter's header line above its steps: its number in the step-number column, its label lined up with the goals and
// fading out before the chips naming what it needs, both colored as its steps are.
fn header(header: &Header) -> AnyElement {
  let color = match header.state {
    Label::Passed => rgb(GREEN),
    Label::Active => rgb(TEXT),
    _ => rgb(MUTED),
  };
  let shown = if header.state == Label::Dropped { DROPPED_OPACITY } else { 1. };
  let number = div().flex_none().w(px(NUMBER_WIDTH)).flex().justify_end().child(header.number.to_string());
  let label = fade::trailing(header.label.clone(), Fill { background: rgb(BACKGROUND), hovered: None }).flex_1();
  let mut line = div().flex().items_center().gap(px(COLUMN_GAP)).px(px(INSET)).pt_4().pb_1().line_height(px(ICON_SIZE));
  line = line.font_weight(FontWeight::SEMIBOLD).text_color(color).opacity(shown).child(number).child(div().flex_none().w(px(ICON_SIZE))).child(label);
  if !header.needs.is_empty() {
    let named = div().flex_none().text_size(px(SMALL_TEXT)).font_weight(FontWeight::NORMAL).text_color(rgb(MUTED)).child("needs");
    line = line.child(named).children(header.needs.iter().map(|(name, state)| need_chip(name, state)));
  }
  line.into_any_element()
}

// One need's chip: a green dot once met, an amber dot and `held` while it holds a step, and a hollow dot otherwise.
fn need_chip(name: &str, state: &Label) -> AnyElement {
  // A need on an entry before any labeled chapter reads as its written id.
  let name = name.strip_prefix("id:").unwrap_or(name);
  let dot = div().flex_none().size(px(8.)).rounded_full();
  let (dot, text, color) = match state {
    Label::Passed => (dot.bg(rgb(GREEN)), String::from(name), rgb(TEXT)),
    Label::Held => (dot.bg(rgb(AMBER)), format!("{} held", name), rgb(AMBER)),
    _ => (dot.border_1().border_color(rgb(MUTED)), String::from(name), rgb(MUTED)),
  };
  let chip = div().flex_none().flex().items_center().gap_1().px_2().rounded(px(4.)).bg(rgb(BAND));
  chip.text_size(px(SMALL_TEXT)).font_weight(FontWeight::NORMAL).text_color(color).child(dot).child(text).into_any_element()
}

// One item of the list: a step's own row, the sign-off buttons under it, or one line under it.
pub fn list_row(row: &ListRow, buttons: &HashMap<usize, SignOffButtons>) -> AnyElement {
  // The list lays each item out at its own content width, so the item fills the list's width for its goal to truncate
  // and its highlight to reach both edges.
  let drawn = match row {
    ListRow::Header(header) => self::header(header),
    ListRow::Step(chapter) => self::row(chapter),
    ListRow::Detail(step) => step_row(step),
    ListRow::Buttons(number) => {
      let inline = div().pl(px(DETAIL_INDENT)).pr(px(INSET)).pt(px(4.)).pb(px(8.));
      match buttons.get(number) {
        Some(held) => inline.child(sign_off::band_buttons(held)).into_any_element(),
        None => inline.into_any_element(),
      }
    }
  };
  div().w_full().child(drawn).into_any_element()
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

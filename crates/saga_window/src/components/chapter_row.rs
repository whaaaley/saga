// One chapter's row in the list, its group label, number, state icon, goal and mark, with any fix steps or
// findings under it.

use crate::columns::{Columns, MARK_GAP};
use crate::components::fade;
use crate::components::fade::Fill;
use crate::components::section_heading;
use crate::components::shine;
use crate::components::sign_off;
use crate::components::sign_off::SignOffButtons;
use crate::icons::{CHECKED_PATH, DECLINED_PATH, GATE_PATH, HELD_PATH, LOCK_PATH, PERSON_PATH, ROBOT_PATH, SPINNER_PATH, UNCHECKED_PATH, WARNING_PATH};
use crate::list_rows::{Header, ListRow};
use crate::parse;
use crate::parse::{ChapterLine, Label, Mark, Step, StepLabel};
use crate::style;
use crate::style::{AMBER, BACKGROUND, BLUE, COLUMN_GAP, EDGE, FAINT, GLYPH_SIZE, GREEN, HEADING_GAP, ICON_SIZE, LINE, LINE_RATIO, LIT, MARK_SIZE, MUTED, RED, TEXT};
use crate::{animation, locked};
use gpui::{AnyElement, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Rgba, SharedString, StatefulInteractiveElement, Styled, Transformation, div, percentage, px, rgb, svg};
use std::collections::HashMap;
use std::rc::Rc;

// What a click on a step row calls with the step's number and whether it ran a run saga could keep.
pub type Pick = Rc<dyn Fn(usize, bool, &mut gpui::Window, &mut gpui::App)>;

// How far a chapter's needs and steps sit in from its header.
const CHAPTER_INDENT: f32 = 24.;

// Where a step's detail lines start: past its number and icon columns.
fn detail_indent(columns: Columns) -> f32 {
  EDGE + columns.number + ICON_SIZE + COLUMN_GAP * 2.
}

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
    Label::Dropped => glyph(HELD_PATH, locked()).into_any_element(),
    Label::Blocked => glyph(LOCK_PATH, locked()).into_any_element(),
    Label::Active => spinner(),
  };
  div().flex_none().size(px(ICON_SIZE)).flex().items_center().justify_center().child(shown).into_any_element()
}

// `indent` insets the row's content past the inset, so its highlight still spans the list.
pub fn row(chapter: &ChapterLine, indent: f32, selected: bool, pulsing: bool, columns: Columns) -> AnyElement {
  let line = step_line(chapter, None, indent, pulsing, columns);
  if !selected {
    return line;
  }
  div().bg(rgb(LIT)).child(line).into_any_element()
}

// Whether a step row ran a builder, reviewer or check whose run saga could have kept.
pub(crate) fn ran(chapter: &ChapterLine) -> bool {
  matches!(chapter.mark, Some(Mark::Check | Mark::Review | Mark::Build)) && chapter.label != Label::Locked
}

// A step's row as the band shows it: the list's own row, its chapter column naming the band's row instead.
pub fn band_line(chapter: &ChapterLine, label: &str, columns: Columns) -> AnyElement {
  step_line(chapter, Some(label), 0., false, columns)
}

// A step row's number and goal colors by its state.
fn tones(chapter: &ChapterLine, pulsing: bool) -> (Hsla, Hsla) {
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
    Label::Blocked => (locked(), locked()),
    Label::Dropped => (locked(), locked()),
  };
  // A pulsing row's number reads in the text color on the pulse's blue, whatever its state.
  if pulsing {
    return (rgb(TEXT).into(), goal);
  }
  (number, goal)
}

fn step_line(chapter: &ChapterLine, band_label: Option<&str>, indent: f32, pulsing: bool, columns: Columns) -> AnyElement {
  let (number, goal) = tones(chapter, pulsing);
  let mut text = div().flex_1().min_w(px(0.)).text_color(goal).child(chapter.goal.clone());
  if chapter.label == Label::Active {
    text = text.font_weight(FontWeight::SEMIBOLD);
  }
  // Every column's text takes the icon's height as its line height and the row aligns to the top, so each first line
  // sits centered in the same band, its baseline shared across columns.
  // The band names its row in a label column, where the list names each chapter in a header above its steps.
  let leading = band_label.map(|label| div().flex_none().w(px(columns.key)).h(px(ICON_SIZE)).text_color(rgb(MUTED)).child(clipped(String::from(label), style::band_shade())));
  // The highlight marks a spinning step in the list body alone, never the band's copy of it.
  let lit = band_label.is_none() && highlighted(&chapter.label);
  let background = style::blend(rgb(BACKGROUND), rgb(LINE), 0.5);
  let mut line = div()
    .flex()
    .items_start()
    .line_height(px(ICON_SIZE))
    .gap(px(COLUMN_GAP))
    .pl(px(EDGE + indent))
    .pr(px(EDGE))
    .py_1()
    .children(leading)
    .child(
      div()
        .flex_none()
        .w(px(columns.number))
        .h(px(ICON_SIZE))
        .flex()
        .items_center()
        .justify_end()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(number)
        .child(chapter.number.to_string()),
    )
    .child(div().flex_none().child(icon(chapter)))
    .child(text)
    .child(div().flex_none().child(mark_column(chapter.mark, chapter.running, columns.mark)));
  if lit {
    line = line.bg(background);
  }
  line.into_any_element()
}

// The step's new tokens, then its cached ones dimmer, or an empty slot of the same width so the gates stay in line.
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

// The size of a row's round count and gate word.
const SMALL_TEXT: f32 = 12.;

// A smaller font centered in the row's line sits higher by half its ascent less its descent per pixel of size, so it
// drops by that much to share the row's baseline.
const SMALL_DROP: f32 = (14. - SMALL_TEXT) * 0.363;

// A row's mark with its word beside it, in a column as wide as the widest word, so every mark lines up and the
// column ends at the list's right inset.
// `running` walks a shine along the word while the gate's check or reviewer runs.
fn mark_column(mark: Option<Mark>, running: bool, width: f32) -> AnyElement {
  let word = mark.map(parse::mark_word).unwrap_or_default();
  let text = shine::shine(String::from(word), rgb(MUTED), running);
  let label = div().relative().top(px(SMALL_DROP)).text_size(px(SMALL_TEXT)).text_color(rgb(MUTED)).child(text);
  div()
    .flex_none()
    .w(px(width))
    .h(px(ICON_SIZE))
    .flex()
    .items_center()
    .gap(px(MARK_GAP))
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

// A review round's heading, its tokens beside it as `<new> new, <cached> cached` one step dimmer.
fn round_row(step: &Step, tokens: Option<(u64, u64)>, inset: f32) -> AnyElement {
  let label = div().text_size(px(13.)).line_height(px(STEP_LINE)).text_color(rgb(MUTED)).child(step.goal.clone());
  let counts = tokens.map(|(new, cached)| {
    let written = format!("{} new, {} cached", parse::compact(new), parse::compact(cached));
    div().text_size(px(13.)).line_height(px(STEP_LINE)).text_color(rgb(FAINT)).child(written)
  });
  div().pl(px(inset)).pr(px(EDGE)).py_1().flex().items_center().gap_3().child(label).children(counts).into_any_element()
}

// A fix step drawn under the active row, past its label, number and icon columns, the running one highlighted.
pub fn step_row(step: &Step, inset: f32) -> AnyElement {
  let color: Hsla = match step.label {
    StepLabel::Done => rgb(GREEN).into(),
    StepLabel::Active => rgb(BLUE).into(),
    StepLabel::Locked => locked(),
    StepLabel::Open => rgb(TEXT).into(),
    StepLabel::Fixed => rgb(GREEN).into(),
    StepLabel::Round => rgb(MUTED).into(),
    StepLabel::Declined => rgb(MUTED).into(),
    StepLabel::Rejected | StepLabel::Asked | StepLabel::Waiting => rgb(AMBER).into(),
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
  let inset = div().pl(px(inset)).pr(px(EDGE)).py_1();
  // A finding carries its own state icon, so a review with findings reads as issues being resolved.
  let path = match step.label {
    StepLabel::Open | StepLabel::Waiting => UNCHECKED_PATH,
    StepLabel::Fixed => CHECKED_PATH,
    StepLabel::Declined => DECLINED_PATH,
    _ => return inset.child(goal).into_any_element(),
  };
  let glyph = svg().path(String::from(path)).flex_none().size(px(MARK_SIZE)).mt(px(style::first_line_icon_top(13., MARK_SIZE))).text_color(color);
  // The goal shrinks below its text's width, so a long finding wraps rather than running past the window.
  inset.flex().items_start().gap_2().child(glyph).child(goal.flex_1().min_w(px(0.))).into_any_element()
}

// Which heading the shared heading draws: a chapter's, colored as its steps are, or a milestone's, always muted and set
// further from the list above.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Heading {
  Chapter,
  Milestone,
}

// A heading's text color: a milestone's stays muted, as the run log's round headings do, and a chapter's follows its state.
pub(crate) fn heading_color(heading: Heading, state: &Label) -> Rgba {
  match (heading, state) {
    (Heading::Milestone, _) => rgb(MUTED),
    (Heading::Chapter, Label::Passed) => rgb(GREEN),
    (Heading::Chapter, Label::Active) => rgb(TEXT),
    _ => rgb(MUTED),
  }
}

// The space a heading keeps around its text, `gap` above it.
fn heading_block(text: AnyElement, gap: f32) -> Div {
  div().px(px(EDGE)).pt(px(gap)).pb_1().child(text)
}

// A chapter's or milestone's header: the shared heading over its label, which wraps.
fn header(header: &Header, heading: Heading) -> AnyElement {
  let color = heading_color(heading, &header.state);
  let gap = if heading == Heading::Milestone { HEADING_GAP * 2. } else { HEADING_GAP };
  heading_block(header_text(header, heading, color), gap).text_color(color).into_any_element()
}

fn header_text(header: &Header, heading: Heading, color: Rgba) -> AnyElement {
  let title = match heading {
    Heading::Chapter => format!("Chapter {}", header.number),
    Heading::Milestone => format!("Milestone {}", header.number),
  };
  let kicker = section_heading::section_heading(&title, header.kind.as_ref().map(section_heading::Aside::Kind), header.began, color, rgb(MUTED));
  let label = div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(header.label.clone());
  div().flex().flex_col().gap_1().child(kicker).child(label).into_any_element()
}

// One item of the list: a step's own row, the sign-off buttons under it, or one line under it.
// `chaptered` steps every row but a header one indent in, under the chapter that heads it.
// A step row picks itself with `pick(number, ran)` on a click.
pub struct Drawn {
  pub buttons: HashMap<usize, SignOffButtons>,
  // What a click on each held step's screenshot runs, by step number.
  pub opens: HashMap<usize, crate::screens::Open>,
  // Each step row's pulse fill, by step number, while its pass fades.
  pub pulses: HashMap<usize, Rgba>,
  pub chaptered: bool,
  pub selected: Option<usize>,
  pub columns: Columns,
}

pub fn list_row(row: &ListRow, drawing: &Drawn, pick: &Pick) -> AnyElement {
  let (buttons, pulses) = (&drawing.buttons, &drawing.pulses);
  let (chaptered, selected, columns) = (drawing.chaptered, drawing.selected, drawing.columns);
  let indent = if chaptered { CHAPTER_INDENT } else { 0. };
  // The list lays each item out at its own content width, so the item fills the list's width for its goal to truncate
  // and its highlight to reach both edges.
  let drawn = match row {
    ListRow::Milestone(milestone) => self::header(milestone, Heading::Milestone),
    ListRow::Header(chapter) => self::header(chapter, Heading::Chapter),
    ListRow::Step(chapter) => {
      let (number, ran, pick) = (chapter.number, ran(chapter), pick.clone());
      div()
        .id(("step", number))
        .child(self::row(chapter, indent, selected == Some(number), pulses.contains_key(&number), columns))
        .on_click(move |_, window, cx| pick(number, ran, window, cx))
        .into_any_element()
    }
    ListRow::Detail(step) | ListRow::Need(step) => step_row(step, content_inset(row, chaptered, columns)),
    ListRow::Round(step, tokens) => round_row(step, *tokens, content_inset(row, chaptered, columns)),
    ListRow::Buttons(number) => {
      let inline = div().pl(px(content_inset(row, chaptered, columns))).pr(px(EDGE)).pt(px(4.)).pb(px(8.));
      match buttons.get(number) {
        Some(held) => inline.child(sign_off::band_buttons(held)).into_any_element(),
        None => inline.into_any_element(),
      }
    }
    ListRow::Screens(number, paths) => {
      let inline = div().pl(px(content_inset(row, chaptered, columns))).pr(px(EDGE)).pb(px(10.));
      match drawing.opens.get(number) {
        Some(open) => inline.child(crate::screens::screens_strip(paths, open.clone())).into_any_element(),
        None => inline.into_any_element(),
      }
    }
  };
  // Each row insets its own content, so a step's highlight reaches the list's left edge.
  let mut item = div().w_full();
  if let ListRow::Step(chapter) = row
    && let Some(fill) = pulses.get(&chapter.number)
  {
    item = item.bg(*fill);
  }
  item.child(drawn).into_any_element()
}

// Where a list item's text starts from the list's left edge: a header's label and its needs at the edge, a step's number
// and its detail lines past the chapter indent.
pub(crate) fn content_inset(row: &ListRow, chaptered: bool, columns: Columns) -> f32 {
  let indent = if chaptered { CHAPTER_INDENT } else { 0. };
  match row {
    ListRow::Milestone(..) | ListRow::Header(_) | ListRow::Need(_) => EDGE,
    ListRow::Step(_) => EDGE + indent,
    ListRow::Detail(_) | ListRow::Round(..) | ListRow::Buttons(_) | ListRow::Screens(..) => detail_indent(columns) + indent,
  }
}

// Every spinning row, each active step, carries the line highlight, and no other row does.
fn highlighted(label: &Label) -> bool {
  matches!(label, Label::Active)
}

#[cfg(test)]
mod tests {
  use super::*;

  use crate::list_rows::Header;
  use crate::parse::StepLabel;
  use gpui::{AppContext, Bounds, Context, Pixels, Render, Window, canvas, point, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  #[test]
  fn a_pulsing_rows_number_draws_white_while_its_goal_keeps_its_states_color() {
    let chapter = crate::list_rows::tests::chapter(1, Label::Passed, 0);

    let drawn = (tones(&chapter, true), tones(&chapter, false).0);

    assert_eq!(drawn, ((rgb(TEXT).into(), rgb(GREEN).into()), rgb(GREEN).into()));
  }

  #[test]
  fn a_milestone_heading_stays_muted_whatever_its_state_while_a_passed_chapter_turns_green() {
    let drawn = (heading_color(Heading::Milestone, &Label::Passed), heading_color(Heading::Chapter, &Label::Passed));

    assert_eq!(drawn, (rgb(MUTED), rgb(GREEN)));
  }

  #[gpui::test]
  fn a_chapter_heading_sits_twice_a_sidebar_rounds_gap_below_the_row_above_it(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let text: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    struct Shown(Rc<RefCell<Option<Bounds<Pixels>>>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = self.0.clone();
        let marker = div().h(px(10.)).child(canvas(move |bounds, _, _| *text.borrow_mut() = Some(bounds), |_, _, _, _| {}).size_full());
        div().flex().flex_col().child(heading_block(marker.into_any_element(), HEADING_GAP))
      }
    }
    let view = text.clone();
    cx.draw(point(px(0.), px(0.)), size(px(600.), px(2_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let top = text.borrow().map(|bounds| f32::from(bounds.top()));

    assert_eq!(top, Some(HEADING_GAP));
  }

  #[gpui::test]
  fn a_milestone_header_sits_twice_as_far_below_the_row_above_as_a_chapter_header(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let tops: Rc<RefCell<Vec<f32>>> = Rc::new(RefCell::new(Vec::new()));
    struct Shown(Rc<RefCell<Vec<f32>>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut column = div().flex().flex_col();
        for (number, heading, state) in [(1, Heading::Milestone, Label::Passed), (2, Heading::Chapter, Label::Dropped)] {
          let named = Header {
            number,
            label: String::from("Release"),
            state,
            began: Some(0),
            kind: None,
          };
          let tops = self.0.clone();
          let marker = canvas(move |bounds, _, _| tops.borrow_mut().push(f32::from(bounds.top())), |_, _, _, _| {}).h(px(1.)).w_full();
          column = column.child(div().h(px(100.)).child(marker)).child(header(&named, heading));
        }
        column
      }
    }
    let view = tops.clone();
    cx.draw(point(px(0.), px(0.)), size(px(600.), px(2_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let drawn = tops.borrow().clone();

    assert_eq!(drawn.len(), 2);
    assert!(drawn[1] - drawn[0] > 100. + HEADING_GAP * 2.);
  }

  #[test]
  fn an_active_chapter_heading_draws_in_the_text_color() {
    assert_eq!(heading_color(Heading::Chapter, &Label::Active), rgb(TEXT));
  }

  #[gpui::test]
  fn a_dropped_step_a_round_with_tokens_and_both_headings_draw_as_list_rows(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let drawn: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
    struct Shown(Rc<RefCell<usize>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let heading = Header {
          number: 1,
          label: String::from("Release"),
          state: Label::Active,
          began: Some(0),
          kind: None,
        };
        let dropped = parse::ChapterLine {
          label: Label::Dropped,
          number: 3,
          goal: String::from("Ship"),
          group: None,
          needs: Vec::new(),
          began: None,
          rounds: 1,
          steps: Vec::new(),
          mark: Some(parse::Mark::Check),
          running: false,
          tokens: Vec::new(),
          milestone: None,
        };
        let rows = [
          ListRow::Milestone(heading.clone()),
          ListRow::Header(heading),
          ListRow::Step(dropped),
          ListRow::Round(line(StepLabel::Round), Some((84_000, 1_200_000))),
        ];
        let drawing = Drawn {
          opens: HashMap::new(),
          buttons: HashMap::new(),
          pulses: HashMap::new(),
          chaptered: true,
          selected: None,
          columns: COLUMNS,
        };
        let pick: Pick = Rc::new(|_, _, _, _| {});
        *self.0.borrow_mut() = rows.len();
        div().flex().flex_col().children(rows.iter().map(|row| list_row(row, &drawing, &pick)))
      }
    }
    let view = drawn.clone();
    cx.draw(point(px(0.), px(0.)), size(px(900.), px(2_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert_eq!(*drawn.borrow(), 4);
  }

  #[gpui::test]
  fn a_fixed_a_round_and_a_declined_line_each_draw_under_their_step(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let drawn: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
    struct Shown(Rc<RefCell<usize>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let labels = [StepLabel::Fixed, StepLabel::Round, StepLabel::Declined];
        *self.0.borrow_mut() = labels.len();
        div().flex().flex_col().children(labels.into_iter().map(|label| step_row(&line(label), 40.)))
      }
    }
    let view = drawn.clone();
    cx.draw(point(px(0.), px(0.)), size(px(900.), px(2_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert_eq!(*drawn.borrow(), 3);
  }

  const COLUMNS: Columns = Columns { number: 34., key: 90., mark: 120. };

  fn line(label: StepLabel) -> Step {
    Step { label, goal: String::from("needs") }
  }

  #[test]
  fn a_chapter_s_needs_start_under_its_header_s_label() {
    let header = ListRow::Header(Header {
      number: 1,
      label: String::from("Release"),
      state: Label::Locked,
      began: None,
      kind: None,
    });

    assert_eq!(content_inset(&ListRow::Need(line(StepLabel::Round)), true, COLUMNS), content_inset(&header, true, COLUMNS));
  }

  #[test]
  fn a_step_s_findings_start_past_its_measured_number_column_and_the_chapter_indent() {
    assert_eq!(content_inset(&ListRow::Detail(line(StepLabel::Open)), true, COLUMNS), EDGE + 34. + ICON_SIZE + COLUMN_GAP * 2. + CHAPTER_INDENT);
  }

  #[test]
  fn the_active_row_is_highlighted() {
    assert!(highlighted(&Label::Active));
  }

  #[test]
  fn a_passed_held_or_locked_row_is_not_highlighted() {
    assert!(!highlighted(&Label::Passed));
    assert!(!highlighted(&Label::Held));
    assert!(!highlighted(&Label::Locked));
  }
}

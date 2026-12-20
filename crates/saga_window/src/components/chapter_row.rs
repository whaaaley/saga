use crate::animation;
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
use gpui::{AnyElement, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Rgba, SharedString, StatefulInteractiveElement, Styled, Transformation, div, percentage, px, rgb, svg};
use std::collections::HashMap;
use std::rc::Rc;

pub type Pick = Rc<dyn Fn(usize, bool, &mut gpui::Window, &mut gpui::App)>;

const CHAPTER_INDENT: f32 = 24.;

fn detail_indent(columns: Columns) -> f32 {
  EDGE + columns.number + ICON_SIZE + COLUMN_GAP * 2.
}

pub fn clipped(text: impl Into<SharedString>, background: Rgba) -> Div {
  fade::trailing(text.into(), Fill { background, hovered: None }).w_full()
}

pub fn spinner(size: f32) -> gpui::Svg {
  let turn = Transformation::rotate(percentage(animation::spinner_turn(animation::animation_step())));
  svg().path(String::from(SPINNER_PATH)).flex_none().size(px(size)).text_color(rgb(BLUE)).with_transformation(turn)
}

fn icon(chapter: &ChapterLine) -> AnyElement {
  let glyph = |path: &str, color: Hsla| svg().path(String::from(path)).size(px(GLYPH_SIZE)).text_color(color);
  let shown = match chapter.label {
    Label::Passed => glyph(CHECKED_PATH, rgb(GREEN).into()).into_any_element(),
    Label::Locked => glyph(UNCHECKED_PATH, rgb(MUTED).into()).into_any_element(),
    Label::Held if chapter.steps.iter().any(|step| step.label == StepLabel::Failed) => glyph(WARNING_PATH, rgb(RED).into()).into_any_element(),
    Label::Held if chapter.steps.iter().any(|step| step.label == StepLabel::Asked) => glyph(UNCHECKED_PATH, rgb(AMBER).into()).into_any_element(),
    Label::Held => glyph(HELD_PATH, rgb(AMBER).into()).into_any_element(),
    Label::Dropped => glyph(HELD_PATH, rgb(MUTED).into()).into_any_element(),
    Label::Blocked => glyph(LOCK_PATH, rgb(MUTED).into()).into_any_element(),
    Label::Active => spinner(GLYPH_SIZE).into_any_element(),
  };
  div().flex_none().size(px(ICON_SIZE)).flex().items_center().justify_center().child(shown).into_any_element()
}

pub fn row(chapter: &ChapterLine, indent: f32, selected: bool, pulsing: bool, columns: Columns) -> AnyElement {
  let line = step_line(chapter, None, indent, pulsing, columns);
  if !selected {
    return line;
  }
  div().bg(rgb(LIT)).child(line).into_any_element()
}

pub(crate) fn ran(chapter: &ChapterLine) -> bool {
  matches!(chapter.mark, Some(Mark::Check | Mark::Review | Mark::Build)) && chapter.label != Label::Locked
}

pub fn band_line(chapter: &ChapterLine, label: &str, columns: Columns) -> AnyElement {
  step_line(chapter, Some(label), 0., false, columns)
}

fn tones(chapter: &ChapterLine, pulsing: bool) -> (Hsla, Hsla) {
  let failed = chapter.steps.iter().any(|step| step.label == StepLabel::Failed);
  let explained = chapter.steps.iter().any(|step| matches!(step.label, StepLabel::Rejected | StepLabel::Asked));
  let (number, goal) = match chapter.label {
    Label::Passed => (Hsla::from(rgb(GREEN)), Hsla::from(rgb(GREEN))),
    Label::Active => (rgb(BLUE).into(), rgb(TEXT).into()),
    Label::Locked => (rgb(MUTED).into(), rgb(MUTED).into()),
    Label::Held if failed => (rgb(RED).into(), rgb(RED).into()),
    Label::Held if explained => (rgb(TEXT).into(), rgb(TEXT).into()),
    Label::Held => (rgb(AMBER).into(), rgb(AMBER).into()),
    Label::Blocked => (rgb(MUTED).into(), rgb(MUTED).into()),
    Label::Dropped => (rgb(MUTED).into(), rgb(MUTED).into()),
  };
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
  let leading = band_label.map(|label| div().flex_none().w(px(columns.key)).h(px(ICON_SIZE)).text_color(rgb(MUTED)).child(clipped(String::from(label), style::band_shade())));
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

const SMALL_TEXT: f32 = 12.;

const SMALL_DROP: f32 = (14. - SMALL_TEXT) * 0.363;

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
    .justify_end()
    .gap(px(MARK_GAP))
    .child(label)
    .child(mark_glyph(mark, MARK_SIZE))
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

const STEP_LINE: f32 = 13. * LINE_RATIO;

fn round_label(step: &Step, tokens: Option<(u64, u64)>, inset: f32) -> AnyElement {
  let label = div().text_size(px(13.)).line_height(px(STEP_LINE)).text_color(rgb(MUTED)).child(step.goal.clone());
  let counts = tokens.map(|(new, cached)| {
    let written = format!("{} new, {} cached", parse::compact(new), parse::compact(cached));
    div().text_size(px(13.)).line_height(px(STEP_LINE)).text_color(rgb(FAINT)).child(written)
  });
  div().pl(px(inset)).pr(px(EDGE)).py_1().flex().items_center().gap_3().child(label).children(counts).into_any_element()
}

pub(crate) fn fix_mark(label: &StepLabel) -> Option<&'static str> {
  match label {
    StepLabel::Done => Some(CHECKED_PATH),
    StepLabel::Active => Some(SPINNER_PATH),
    StepLabel::Locked | StepLabel::Stopped => Some(UNCHECKED_PATH),
    _ => None,
  }
}

pub fn step_row(step: &Step, inset: f32) -> AnyElement {
  let color: Hsla = match step.label {
    StepLabel::Done => rgb(GREEN).into(),
    StepLabel::Active => rgb(TEXT).into(),
    StepLabel::Locked | StepLabel::Stopped => rgb(MUTED).into(),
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
  if step.label == StepLabel::Active {
    let turning = spinner(MARK_SIZE).mt(px(style::first_line_icon_top(13., MARK_SIZE))).into_any_element();
    return inset.flex().items_start().gap_2().child(turning).child(goal.flex_1().min_w(px(0.))).into_any_element();
  }
  let path = match step.label {
    _ if let Some(path) = fix_mark(&step.label) => path,
    StepLabel::Open | StepLabel::Waiting => UNCHECKED_PATH,
    StepLabel::Fixed => CHECKED_PATH,
    StepLabel::Declined => DECLINED_PATH,
    _ => return inset.child(goal).into_any_element(),
  };
  let glyph = svg().path(String::from(path)).flex_none().size(px(MARK_SIZE)).mt(px(style::first_line_icon_top(13., MARK_SIZE))).text_color(color);
  inset.flex().items_start().gap_2().child(glyph).child(goal.flex_1().min_w(px(0.))).into_any_element()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Heading {
  Chapter,
  Milestone,
}

pub(crate) fn heading_color(heading: Heading, state: &Label) -> Rgba {
  match (heading, state) {
    (Heading::Milestone, _) => rgb(MUTED),
    (Heading::Chapter, Label::Passed) => rgb(GREEN),
    (Heading::Chapter, Label::Active) => rgb(TEXT),
    _ => rgb(MUTED),
  }
}

fn heading_block(text: AnyElement, gap: f32) -> Div {
  div().px(px(EDGE)).pt(px(gap)).pb_1().child(text)
}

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

pub struct Drawn {
  pub buttons: HashMap<usize, SignOffButtons>,
  pub opens: HashMap<usize, crate::screens::Open>,
  pub pulses: HashMap<usize, Rgba>,
  pub chaptered: bool,
  pub selected: Option<usize>,
  pub columns: Columns,
}

pub fn list_row(row: &ListRow, drawing: &Drawn, pick: &Pick) -> AnyElement {
  let (buttons, pulses) = (&drawing.buttons, &drawing.pulses);
  let (chaptered, selected, columns) = (drawing.chaptered, drawing.selected, drawing.columns);
  let indent = if chaptered { CHAPTER_INDENT } else { 0. };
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
    ListRow::Round(step, tokens) => round_label(step, *tokens, content_inset(row, chaptered, columns)),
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
  let mut item = div().w_full();
  if let ListRow::Step(chapter) = row
    && let Some(fill) = pulses.get(&chapter.number)
  {
    item = item.bg(*fill);
  }
  item.child(drawn).into_any_element()
}

pub(crate) fn content_inset(row: &ListRow, chaptered: bool, columns: Columns) -> f32 {
  let indent = if chaptered { CHAPTER_INDENT } else { 0. };
  match row {
    ListRow::Milestone(..) | ListRow::Header(_) | ListRow::Need(_) => EDGE,
    ListRow::Step(_) => EDGE + indent,
    ListRow::Detail(_) | ListRow::Round(..) | ListRow::Buttons(_) | ListRow::Screens(..) => detail_indent(columns) + indent,
  }
}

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
        let labeled = |label: Label| parse::ChapterLine { label, ..dropped.clone() };
        let rows = [
          ListRow::Milestone(heading.clone()),
          ListRow::Header(heading),
          ListRow::Step(labeled(Label::Locked)),
          ListRow::Step(labeled(Label::Blocked)),
          ListRow::Step(labeled(Label::Active)),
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

    assert_eq!(*drawn.borrow(), 7);
  }

  #[gpui::test]
  fn a_fixed_a_round_and_a_declined_line_each_draw_under_their_step(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let drawn: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
    struct Shown(Rc<RefCell<usize>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let labels = [StepLabel::Fixed, StepLabel::Round, StepLabel::Declined, StepLabel::Active, StepLabel::Stopped];
        *self.0.borrow_mut() = labels.len();
        div().flex().flex_col().children(labels.into_iter().map(|label| step_row(&line(label), 40.)))
      }
    }
    let view = drawn.clone();
    cx.draw(point(px(0.), px(0.)), size(px(900.), px(2_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert_eq!(*drawn.borrow(), 5);
  }

  #[test]
  fn a_fix_draws_its_mark_by_its_state() {
    assert_eq!(fix_mark(&StepLabel::Done), Some(CHECKED_PATH));
    assert_eq!(fix_mark(&StepLabel::Active), Some(SPINNER_PATH));
    assert_eq!(fix_mark(&StepLabel::Locked), Some(UNCHECKED_PATH));
    assert_eq!(fix_mark(&StepLabel::Stopped), Some(UNCHECKED_PATH));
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

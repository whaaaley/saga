use crate::columns::{Columns, MARK_GAP};
use crate::components::fade;
use crate::components::fade::Fill;
use crate::components::finding;
use crate::components::long_text;
use crate::components::long_text::TextAt;
use crate::components::section_heading;
use crate::components::shine;
use crate::components::sign_off;
use crate::components::sign_off::SignOffButtons;
use crate::components::tabs;
use crate::components::tabs::TabState;
use crate::icons;
use crate::icons::{ARROW_DOWN_PATH, ARROW_UP_PATH, BIG_ICON, CHECKED_PATH, GATE_PATH, IconSize, PERSON_PATH, ROBOT_PATH, SKIPPED_PATH, SMALL_ICON, SPINNER_PATH, TRIANGLE_PATH, UNCHECKED_PATH, WARNING_PATH};
use crate::list_rows::{Header, ListRow, Need, NeedState, Skips};
use crate::parse;
use crate::parse::{ChapterLine, Label, Mark, Ran, Step, StepLabel};
use crate::style;
use crate::style::{AMBER, BLUE, COLUMN_GAP, EDGE, FAINT, GREEN, HEADING_GAP, ICON_BOX, LINE, LINE_RATIO, LIT, MUTED, PANEL, RED, TEXT};
use crate::tabs::Row;
use gpui::{AnyElement, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Rgba, SharedString, StatefulInteractiveElement, Styled, div, px, rgb};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub type Pick = Rc<dyn Fn(usize, bool, &mut gpui::Window, &mut gpui::App)>;

pub type Fold = Rc<dyn Fn((usize, usize), &mut gpui::Window, &mut gpui::App)>;

pub type Glide = Rc<dyn Fn(Row, &mut gpui::Window, &mut gpui::App)>;

const CHAPTER_INDENT: f32 = 24.;

fn detail_indent(columns: Columns) -> f32 {
  if columns.narrow {
    return EDGE + CHAPTER_INDENT;
  }
  EDGE + columns.number + ICON_BOX + COLUMN_GAP * 2.
}

pub fn clipped(text: impl Into<SharedString>, background: Rgba) -> Div {
  fade::trailing(text.into(), Fill { background, hovered: None }).w_full()
}

fn detail_path(label: &StepLabel) -> Option<&'static str> {
  match label {
    _ if let Some(path) = fix_mark(label) => Some(path),
    StepLabel::Open => Some(UNCHECKED_PATH),
    StepLabel::Answered => Some(CHECKED_PATH),
    StepLabel::Warned => Some(TRIANGLE_PATH),
    _ => None,
  }
}

fn holds(chapter: &ChapterLine, label: &StepLabel) -> bool {
  chapter.steps.iter().any(|step| step.label == *label)
}

fn glyph(chapter: &ChapterLine) -> Option<(&'static str, u32)> {
  match chapter.label {
    Label::Passed => Some((CHECKED_PATH, GREEN)),
    Label::Locked => Some((UNCHECKED_PATH, MUTED)),
    Label::Skipped => Some((SKIPPED_PATH, MUTED)),
    Label::Active if holds(chapter, &StepLabel::Stuck) => Some((WARNING_PATH, RED)),
    Label::Waiting => Some((UNCHECKED_PATH, AMBER)),
    Label::Active => None,
  }
}

fn icon(chapter: &ChapterLine, going: TabState) -> AnyElement {
  let shown = match glyph(chapter) {
    Some((path, color)) => icons::icon(path, BIG_ICON).text_color(rgb(color)).into_any_element(),
    None => tabs::state_icon(&going, BIG_ICON),
  };
  div().flex_none().size(px(ICON_BOX)).flex().items_center().justify_center().child(shown).into_any_element()
}

fn row(chapter: &ChapterLine, indent: f32, drawing: &Drawn, opened: bool) -> AnyElement {
  let (pulsing, columns, going) = (drawing.pulses.contains_key(&chapter.number), drawing.columns, drawing.going);
  let line = if columns.narrow {
    narrow_line(chapter, pulsing, columns, opened, going)
  } else {
    step_line(chapter, None, indent, pulsing, columns, opened, going)
  };
  if drawing.selected != Some(chapter.number) {
    return line;
  }
  div().bg(rgb(LIT)).child(line).into_any_element()
}

pub(crate) fn ran(chapter: &ChapterLine) -> bool {
  matches!(chapter.mark, Some(Mark::Check | Mark::Review | Mark::Build)) && !matches!(chapter.label, Label::Locked | Label::Skipped)
}

pub fn band_line(chapter: &ChapterLine, label: &str, columns: Columns, opened: bool, going: TabState) -> AnyElement {
  step_line(chapter, Some(label), 0., false, columns, opened, going)
}

fn text_width(columns: Columns, indent: f32) -> f32 {
  let mark = if columns.narrow { ICON_BOX } else { columns.mark };
  columns.list - EDGE * 2. - indent - columns.number - ICON_BOX - mark - COLUMN_GAP * 3.
}

pub(crate) fn band_text_width(columns: Columns) -> f32 {
  if columns.narrow { columns.list - EDGE * 2. } else { text_width(columns, columns.key + COLUMN_GAP) }
}

fn narrow_line(chapter: &ChapterLine, pulsing: bool, columns: Columns, opened: bool, going: TabState) -> AnyElement {
  let (number, title) = tones(chapter, pulsing);
  let mut text = long_text::long_text(chapter.title.clone(), text_width(columns, 0.), opened).flex_1().min_w(px(0.)).text_color(title);
  let mut line = div().flex().items_start().line_height(px(ICON_BOX)).gap(px(COLUMN_GAP)).px(px(EDGE)).py_1();
  if highlighted(&chapter.label) {
    text = text.font_weight(FontWeight::SEMIBOLD);
    line = line.bg(rgb(style::BAND));
  }
  line
    .child(number_column(chapter.number.to_string(), number, columns))
    .child(icon(chapter, going))
    .child(text.debug_selector(|| format!("step-text-{}", chapter.number)))
    .child(mark_glyph(chapter.mark, SMALL_ICON))
    .into_any_element()
}

fn number_column(number: String, color: Hsla, columns: Columns) -> Div {
  div()
    .flex_none()
    .w(px(columns.number))
    .h(px(ICON_BOX))
    .flex()
    .items_center()
    .justify_end()
    .font_weight(FontWeight::SEMIBOLD)
    .text_color(color)
    .child(number)
}

fn tones(chapter: &ChapterLine, pulsing: bool) -> (Hsla, Hsla) {
  let (number, title) = match chapter.label {
    Label::Passed => (Hsla::from(rgb(GREEN)), Hsla::from(rgb(GREEN))),
    Label::Active if holds(chapter, &StepLabel::Stuck) => (rgb(RED).into(), rgb(RED).into()),
    Label::Active => (rgb(BLUE).into(), rgb(TEXT).into()),
    Label::Locked | Label::Skipped => (rgb(MUTED).into(), rgb(MUTED).into()),
    Label::Waiting => (rgb(AMBER).into(), rgb(AMBER).into()),
  };
  if pulsing {
    return (rgb(TEXT).into(), title);
  }
  (number, title)
}

fn step_line(chapter: &ChapterLine, band_label: Option<&str>, indent: f32, pulsing: bool, columns: Columns, opened: bool, going: TabState) -> AnyElement {
  let (number, title) = tones(chapter, pulsing);
  let width = if band_label.is_some() { band_text_width(columns) } else { text_width(columns, indent) };
  let mut text = long_text::long_text(chapter.title.clone(), width, opened).flex_1().min_w(px(0.)).text_color(title);
  if chapter.label == Label::Active {
    text = text.font_weight(FontWeight::SEMIBOLD);
  }
  let marked = band_label.map_or_else(|| format!("step-text-{}", chapter.number), |_| String::from("band-step"));
  let text = text.debug_selector(|| marked);
  let leading = band_label.map(|label| div().flex_none().w(px(columns.key)).h(px(ICON_BOX)).text_color(rgb(MUTED)).child(clipped(String::from(label), style::band_shade())));
  let lit = band_label.is_none() && highlighted(&chapter.label);
  let background = rgb(style::BAND);
  let mut line = div()
    .flex()
    .items_start()
    .line_height(px(ICON_BOX))
    .gap(px(COLUMN_GAP))
    .pl(px(EDGE + indent))
    .pr(px(EDGE))
    .py_1()
    .children(leading)
    .child(number_column(chapter.number.to_string(), number, columns))
    .child(div().flex_none().child(icon(chapter, going)))
    .child(text)
    .child(div().flex_none().child(mark_column(chapter.mark, chapter.running, columns.mark)));
  if lit {
    line = line.bg(background);
  }
  line.into_any_element()
}

pub fn mark_glyph(mark: Option<Mark>, size: IconSize) -> AnyElement {
  let Some(mark) = mark else { return div().flex_none().size(px(ICON_BOX)).into_any_element() };
  let path = match mark {
    Mark::Check | Mark::File => GATE_PATH,
    Mark::Review | Mark::Build => ROBOT_PATH,
    Mark::User => PERSON_PATH,
  };
  let glyph = icons::icon(path, size).text_color(rgb(MUTED));
  div().flex_none().size(px(ICON_BOX)).flex().items_center().justify_center().child(glyph).into_any_element()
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
    .h(px(ICON_BOX))
    .flex()
    .items_center()
    .justify_end()
    .gap(px(MARK_GAP))
    .child(label)
    .child(mark_glyph(mark, SMALL_ICON))
    .into_any_element()
}

pub fn mark_meaning(mark: Mark) -> &'static str {
  match mark {
    Mark::Check | Mark::File => "Command gate: saga runs the command or file check, and only a pass opens it",
    Mark::Review => "Agent review gate: only the reviewer agent holds its key",
    Mark::Build => "Agent builder gate: the builder writes the change, then saga runs its check",
    Mark::User => "User gate: only you open it, with Accept or Reject",
  }
}

const STEP_LINE: f32 = 13. * LINE_RATIO;

fn round_label(step: &Step, ran: Option<&Ran>, inset: f32) -> AnyElement {
  let part = |text: String, color: u32| div().max_w_full().text_size(px(13.)).line_height(px(STEP_LINE)).text_color(rgb(color)).child(text);
  let who = ran.and_then(Ran::who).map(|who| part(String::from(who), MUTED).debug_selector(|| format!("round-reviewer {}", who)));
  let spent = ran.map(|ran| ran.tokens).filter(|(new, cached)| new + cached > 0);
  let spent = spent.map(|(new, cached)| part(format!("{} new, {} cached", parse::compact(new), parse::compact(cached)), FAINT));
  let row = div().pl(px(inset)).pr(px(EDGE)).py_1().flex().flex_wrap().items_center().gap_x_3();
  row.child(part(step.title.clone(), MUTED)).children(who).children(spent).into_any_element()
}

pub(crate) fn fix_mark(label: &StepLabel) -> Option<&'static str> {
  match label {
    StepLabel::Done => Some(CHECKED_PATH),
    StepLabel::Active => Some(SPINNER_PATH),
    StepLabel::Locked | StepLabel::Stopped => Some(UNCHECKED_PATH),
    _ => None,
  }
}

pub(crate) fn step_color(label: &StepLabel) -> u32 {
  match label {
    StepLabel::Done | StepLabel::Active => BLUE,
    StepLabel::Locked | StepLabel::Stopped | StepLabel::Round | StepLabel::Skipped | StepLabel::Reason => MUTED,
    StepLabel::Open => TEXT,
    StepLabel::Answered => GREEN,
    StepLabel::Warned | StepLabel::NoOpinion => AMBER,
    StepLabel::Stuck => RED,
  }
}

fn detail_words(step: &Step) -> Div {
  match step.label {
    StepLabel::Open | StepLabel::Answered | StepLabel::Skipped => finding::finding(&step.title),
    _ => div().child(step.title.clone()),
  }
}

pub fn step_row(step: &Step, inset: f32, going: TabState) -> AnyElement {
  let color: Hsla = rgb(step_color(&step.label)).into();
  let mut title = div().text_size(px(13.)).line_height(px(STEP_LINE)).text_color(color).child(detail_words(step));
  if step.label == StepLabel::Active {
    title = title.font_weight(FontWeight::SEMIBOLD);
  }
  let inset = div().pl(px(inset)).pr(px(EDGE)).py_1();
  if step.label == StepLabel::Active {
    let turning = div().flex_none().mt(px(style::first_line_icon_top(13., SMALL_ICON))).child(tabs::state_icon(&going, SMALL_ICON));
    return inset.flex().items_start().gap_2().child(turning).child(title.flex_1().min_w(px(0.))).into_any_element();
  }
  let Some(path) = detail_path(&step.label) else { return inset.child(title).into_any_element() };
  let glyph = icons::icon(path, SMALL_ICON).flex_none().mt(px(style::first_line_icon_top(13., SMALL_ICON))).text_color(color);
  inset.flex().items_start().gap_2().child(glyph).child(title.flex_1().min_w(px(0.))).into_any_element()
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

fn header(header: &Header, heading: Heading, glide: &Glide) -> AnyElement {
  let color = heading_color(heading, &header.state);
  let gap = if heading == Heading::Milestone { HEADING_GAP * 2. } else { HEADING_GAP };
  heading_block(header_text(header, heading, color, glide), gap).text_color(color).into_any_element()
}

#[derive(Debug, PartialEq)]
pub(crate) enum NeedsShown {
  Nothing,
  Folded(String),
  Chips,
}

pub(crate) fn needs_shown(needs: &[Need]) -> NeedsShown {
  if needs.is_empty() {
    return NeedsShown::Nothing;
  }
  if needs.iter().all(|need| need.state == NeedState::Passed) {
    let names: Vec<&str> = needs.iter().map(|need| need.name.as_str()).collect();
    return NeedsShown::Folded(format!("needs {}", names.join(", ")));
  }
  NeedsShown::Chips
}

pub(crate) fn chip_text(need: &Need) -> String {
  match need.state {
    NeedState::Waiting => format!("{} waits on you", need.name),
    _ => need.name.clone(),
  }
}

pub(crate) fn chip_card(need: &Need) -> Vec<(String, u32)> {
  let mut lines = vec![(need.entry.clone(), TEXT)];
  if need.state == NeedState::Waiting {
    lines.push((String::from("waits on you"), AMBER));
  }
  lines
}

const NEED_DOT: f32 = 8.;

const NEED_CARD_WIDTH: f32 = 360.;

fn need_dot(color: u32, filled: bool) -> Div {
  let dot = div().flex_none().size(px(NEED_DOT)).rounded_full().border_1().border_color(rgb(color));
  if filled { dot.bg(rgb(color)) } else { dot }
}

struct NeedCard(Vec<(String, u32)>);

impl gpui::Render for NeedCard {
  fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
    let lines = self.0.iter().map(|(line, color)| div().max_w(px(NEED_CARD_WIDTH - 20.)).text_color(rgb(*color)).child(line.clone()));
    div()
      .debug_selector(|| String::from("need-card"))
      .max_w(px(NEED_CARD_WIDTH))
      .flex()
      .flex_col()
      .gap_0p5()
      .py_1p5()
      .px_2p5()
      .rounded(px(6.))
      .bg(rgb(PANEL))
      .border_1()
      .border_color(rgb(LINE))
      .font_family(style::SANS_FAMILY)
      .text_size(px(12.))
      .children(lines)
  }
}

fn need_chip(header: usize, at: usize, need: &Need, glide: &Glide) -> AnyElement {
  let color = match need.state {
    NeedState::Passed => GREEN,
    NeedState::Waiting => AMBER,
    NeedState::Coming => MUTED,
  };
  let name = format!("need-chip-{}-{}", header, at);
  let card = chip_card(need);
  let chip = div()
    .id(SharedString::from(name.clone()))
    .debug_selector(move || name.clone())
    .flex()
    .flex_none()
    .items_center()
    .gap_1()
    .text_color(rgb(color))
    .cursor_pointer()
    .hover(|style| style.underline())
    .child(need_dot(color, need.state == NeedState::Passed))
    .child(chip_text(need))
    .tooltip(move |_, cx| gpui::AppContext::new(cx, |_| NeedCard(card.clone())).into());
  match need.target {
    Some(target) => {
      let glide = glide.clone();
      chip.on_click(move |_, window, cx| glide(target, window, cx)).into_any_element()
    }
    None => chip.into_any_element(),
  }
}

fn needs_aside(header: &Header, glide: &Glide) -> Option<AnyElement> {
  let shown = match needs_shown(&header.needs) {
    NeedsShown::Nothing => return None,
    NeedsShown::Folded(text) => div()
      .debug_selector(|| String::from("needs-folded"))
      .flex_shrink(1.)
      .min_w(px(0.))
      .flex()
      .items_center()
      .gap_1()
      .text_color(rgb(GREEN))
      .child(need_dot(GREEN, true))
      .child(div().min_w(px(0.)).child(text)),
    NeedsShown::Chips => {
      let chips = header.needs.iter().enumerate().map(|(at, need)| need_chip(header.number, at, need, glide));
      div()
        .flex_shrink(1.)
        .min_w(px(0.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_2()
        .gap_y_1()
        .child(div().flex_none().text_color(rgb(MUTED)).child("needs"))
        .children(chips)
    }
  };
  Some(shown.pl_3().into_any_element())
}

fn header_text(header: &Header, heading: Heading, color: Rgba, glide: &Glide) -> AnyElement {
  let title = match heading {
    Heading::Chapter => format!("Chapter {}", header.number),
    Heading::Milestone => format!("Milestone {}", header.number),
  };
  let kicker = section_heading::section_heading(&title, header.kind.as_ref().map(section_heading::Aside::Kind), needs_aside(header, glide), header.began, color, rgb(MUTED));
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
  pub going: TabState,
  pub glide: Glide,
  pub fold: Fold,
  pub opened: HashSet<TextAt>,
  pub open: long_text::Open,
}

fn skipped_row(skips: &Skips, inset: f32, fold: &Fold) -> AnyElement {
  let (key, fold) = ((skips.step, skips.round), fold.clone());
  let words = div().text_size(px(13.)).line_height(px(STEP_LINE)).text_color(rgb(MUTED)).child(format!("{} skipped", skips.count));
  let path = if skips.open { ARROW_UP_PATH } else { ARROW_DOWN_PATH };
  let arrow = icons::icon(path, SMALL_ICON).flex_none().text_color(rgb(MUTED));
  let row = div().id(SharedString::from(format!("skipped-{}-{}", key.0, key.1))).debug_selector(move || format!("skipped-{}-{}", key.0, key.1));
  row
    .pl(px(inset))
    .pr(px(EDGE))
    .py_1()
    .flex()
    .items_center()
    .gap_2()
    .cursor_pointer()
    .child(arrow)
    .child(words)
    .on_click(move |_, window, cx| fold(key, window, cx))
    .into_any_element()
}

pub fn list_row(row: &ListRow, drawing: &Drawn, pick: &Pick) -> AnyElement {
  let (buttons, chaptered, columns) = (&drawing.buttons, drawing.chaptered, drawing.columns);
  let indent = step_indent(chaptered, columns);
  let drawn = match row {
    ListRow::Milestone(milestone) => self::header(milestone, Heading::Milestone, &drawing.glide),
    ListRow::Header(chapter) => self::header(chapter, Heading::Chapter, &drawing.glide),
    ListRow::Step(chapter) => {
      let (number, ran, pick) = (chapter.number, ran(chapter), pick.clone());
      let at = TextAt::List(number);
      let open = long_text::is_long(&chapter.title, text_width(columns, indent)).then(|| drawing.open.clone());
      div()
        .id(("step", number))
        .child(self::row(chapter, indent, drawing, drawing.opened.contains(&at)))
        .on_click(move |_, window, cx| {
          pick(number, ran, window, cx);
          if let Some(open) = &open {
            open(at, window, cx);
          }
        })
        .into_any_element()
    }
    ListRow::Detail(step) => step_row(step, content_inset(row, chaptered, columns), drawing.going),
    ListRow::Round(step, ran) => round_label(step, ran.as_ref(), content_inset(row, chaptered, columns)),
    ListRow::Skipped(skips) => skipped_row(skips, content_inset(row, chaptered, columns), &drawing.fold),
    ListRow::Buttons(number) => {
      let inline = div().pl(px(content_inset(row, chaptered, columns))).pr(px(EDGE)).pt(px(4.)).pb(px(8.));
      match buttons.get(number) {
        Some(pair) => inline.child(sign_off::band_buttons(pair)).into_any_element(),
        None => inline.into_any_element(),
      }
    }
    ListRow::Screens(number, paths) => {
      let inline = div().pl(px(content_inset(row, chaptered, columns))).pr(px(EDGE)).pb(px(10.));
      match drawing.opens.get(number) {
        Some(open) => inline.child(crate::screens::screens_strip(*number, paths, open.clone())).into_any_element(),
        None => inline.into_any_element(),
      }
    }
  };
  let mut item = div().w_full();
  if let ListRow::Step(chapter) = row
    && let Some(fill) = drawing.pulses.get(&chapter.number)
  {
    item = item.bg(*fill);
  }
  item.child(drawn).into_any_element()
}

fn step_indent(chaptered: bool, columns: Columns) -> f32 {
  if chaptered && !columns.narrow { CHAPTER_INDENT } else { 0. }
}

pub(crate) fn content_inset(row: &ListRow, chaptered: bool, columns: Columns) -> f32 {
  let indent = step_indent(chaptered, columns);
  match row {
    ListRow::Milestone(..) | ListRow::Header(_) => EDGE,
    ListRow::Step(_) => EDGE + indent,
    ListRow::Detail(_) | ListRow::Round(..) | ListRow::Skipped(_) | ListRow::Buttons(_) | ListRow::Screens(..) => detail_indent(columns) + indent,
  }
}

fn highlighted(label: &Label) -> bool {
  matches!(label, Label::Active)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures::ran;

  fn unglided() -> Glide {
    Rc::new(|_: Row, _: &mut gpui::Window, _: &mut gpui::App| {})
  }

  use crate::list_rows::Header;
  use crate::parse::StepLabel;
  use gpui::{AppContext, Bounds, Context, Pixels, Render, Window, canvas, point, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  #[test]
  fn a_pulsing_rows_number_draws_white_while_its_title_keeps_its_states_color() {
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
        for (number, heading, state) in [(1, Heading::Milestone, Label::Passed), (2, Heading::Chapter, Label::Locked)] {
          let named = Header {
            number,
            label: String::from("Release"),
            state,
            began: Some(0),
            kind: None,
            needs: Vec::new(),
          };
          let tops = self.0.clone();
          let marker = canvas(move |bounds, _, _| tops.borrow_mut().push(f32::from(bounds.top())), |_, _, _, _| {}).h(px(1.)).w_full();
          column = column.child(div().h(px(100.)).child(marker)).child(header(&named, heading, &unglided()));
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
  fn a_round_names_its_reviewer_beside_its_label_and_under_it_where_the_window_is_narrow(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let mut place = |width: f32, model: Option<&str>, tokens: (u64, u64)| {
      let round = ran(1, "reviewer", tokens, model);
      cx.draw(point(px(0.), px(0.)), size(px(width), px(200.)), move |_, _| div().w(px(width)).child(round_label(&line(StepLabel::Round), Some(&round), 20.)));
      cx.debug_bounds(format!("round-reviewer {}", model.unwrap_or("unknown reviewer")).leak()).unwrap()
    };

    let (wide, narrow) = (place(600., Some("gemini-4-neon-medium"), (84_000, 1_200_000)), place(160., Some("gemini-4-neon-medium"), (84_000, 1_200_000)));

    assert!(narrow.top() > wide.top() && narrow.right() <= px(160.), "{:?} {:?}", wide, narrow);
    assert!(place(600., None, (0, 0)).size.width > px(0.));
  }

  #[gpui::test]
  fn a_locked_step_a_round_with_tokens_and_both_headings_draw_as_list_rows(cx: &mut gpui::TestAppContext) {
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
          needs: Vec::new(),
        };
        let locked = parse::ChapterLine {
          label: Label::Locked,
          number: 3,
          title: String::from("Ship"),
          group: None,
          needs: Vec::new(),
          began: None,
          rounds: 1,
          steps: Vec::new(),
          mark: Some(parse::Mark::Check),
          running: false,
          runs: Vec::new(),
          milestone: None,
        };
        let labeled = |label: Label| parse::ChapterLine { label, ..locked.clone() };
        let rows = [
          ListRow::Milestone(heading.clone()),
          ListRow::Header(heading),
          ListRow::Step(labeled(Label::Locked)),
          ListRow::Step(labeled(Label::Waiting)),
          ListRow::Step(labeled(Label::Active)),
          ListRow::Step(locked),
          ListRow::Round(line(StepLabel::Round), Some(ran(1, "reviewer", (84_000, 1_200_000), Some("one")))),
        ];
        let drawing = Drawn {
          opens: HashMap::new(),
          buttons: HashMap::new(),
          pulses: HashMap::new(),
          chaptered: true,
          selected: None,
          columns: COLUMNS,
          going: TabState::Running,
          glide: unglided(),
          fold: Rc::new(|_: (usize, usize), _: &mut gpui::Window, _: &mut gpui::App| {}),
          opened: HashSet::new(),
          open: Rc::new(|_: TextAt, _: &mut gpui::Window, _: &mut gpui::App| {}),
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
  fn each_round_in_the_step_list_names_its_own_builder_or_reviewer_or_an_unknown_one(cx: &mut gpui::TestAppContext) {
    let counts = "1 1 builder 50 600 Codex high\n1 1 reviewer 6000 120000 one\n1 1 second-opinion 900 4000 two\n1 2 reviewer 0 0 unknown\n1 3 reviewer 800 7000 three\n";
    let status = crate::fixtures::polled("Saga\n  active  1. Review it (round 3)\n", crate::fixtures::CURRENT);
    let view = parse::with_tokens(status, crate::fixtures::exited(0, counts));
    let parse::View::Saga { status, .. } = view else { panic!("no saga view") };
    let rows: Vec<ListRow> = crate::list_rows::list_rows(&status.chapters, None);
    let drawing = Drawn {
      opens: HashMap::new(),
      buttons: HashMap::new(),
      pulses: HashMap::new(),
      chaptered: false,
      selected: None,
      columns: COLUMNS,
      going: TabState::Running,
      glide: unglided(),
      fold: Rc::new(|_: (usize, usize), _: &mut gpui::Window, _: &mut gpui::App| {}),
      opened: HashSet::new(),
      open: Rc::new(|_: TextAt, _: &mut gpui::Window, _: &mut gpui::App| {}),
    };
    let pick: Pick = Rc::new(|_, _, _, _| {});
    let cx = cx.add_empty_window();
    cx.draw(point(px(0.), px(0.)), size(px(900.), px(2_000.)), move |_, _| {
      div().flex().flex_col().children(rows.iter().map(|row| list_row(row, &drawing, &pick)))
    });

    assert!(cx.debug_bounds("round-reviewer two").is_none());
    let tops = ["Codex high", "one", "unknown reviewer", "three"].map(|who| cx.debug_bounds(format!("round-reviewer {}", who).leak()).map(|bounds| bounds.top()));

    assert!(tops.iter().all(Option::is_some) && tops.is_sorted_by(|above, below| above < below), "{:?}", tops);
  }

  #[gpui::test]
  fn an_answered_a_round_and_a_stuck_line_each_draw_under_their_step(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let drawn: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
    struct Shown(Rc<RefCell<usize>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let labels = [StepLabel::Answered, StepLabel::Round, StepLabel::Stuck, StepLabel::Active, StepLabel::Stopped];
        *self.0.borrow_mut() = labels.len();
        div().flex().flex_col().children(labels.into_iter().map(|label| step_row(&line(label), 40., TabState::Running)))
      }
    }
    let view = drawn.clone();
    cx.draw(point(px(0.), px(0.)), size(px(900.), px(2_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert_eq!(*drawn.borrow(), 5);
  }

  #[test]
  fn a_fix_draws_in_blue_done_or_running_while_an_answered_finding_stays_green() {
    assert_eq!(step_color(&StepLabel::Done), BLUE);
    assert_eq!(step_color(&StepLabel::Active), BLUE);
    assert_eq!(step_color(&StepLabel::Answered), GREEN);
    assert_eq!(step_color(&StepLabel::Open), TEXT);
    assert_eq!(step_color(&StepLabel::Stopped), MUTED);
  }

  #[test]
  fn a_fix_draws_its_mark_by_its_state() {
    assert_eq!(fix_mark(&StepLabel::Done), Some(CHECKED_PATH));
    assert_eq!(fix_mark(&StepLabel::Active), Some(SPINNER_PATH));
    assert_eq!(fix_mark(&StepLabel::Locked), Some(UNCHECKED_PATH));
    assert_eq!(fix_mark(&StepLabel::Stopped), Some(UNCHECKED_PATH));
  }

  const COLUMNS: Columns = Columns {
    list: 600.,
    narrow: false,
    number: 34.,
    key: 90.,
    mark: 120.,
  };

  fn line(label: StepLabel) -> Step {
    Step { label, title: String::from("needs") }
  }

  #[gpui::test]
  fn only_a_finding_in_the_step_list_draws_marks_and_a_fix_keeps_its_title(cx: &mut gpui::TestAppContext) {
    let marked = |label: StepLabel, cx: &mut gpui::TestAppContext| {
      let cx = cx.add_empty_window();
      let step = Step {
        label,
        title: String::from("1. high harm, likely: a.rs:3: wrong (rule: it works)"),
      };
      cx.draw(point(px(0.), px(0.)), size(px(600.), px(200.)), move |_, _| step_row(&step, 20., TabState::Running));
      cx.debug_bounds("finding-harm").is_some() && cx.debug_bounds("finding-level").is_some()
    };

    let drawn = [StepLabel::Open, StepLabel::Answered, StepLabel::Skipped, StepLabel::Active, StepLabel::Done, StepLabel::Stopped].map(|label| marked(label, cx));

    assert_eq!(drawn, [true, true, true, false, false, false]);
  }

  fn needed(name: &str, state: NeedState) -> Need {
    Need {
      name: String::from(name),
      entry: format!("chapter {}, Label", name),
      state,
      target: Some(Row::Chapter(1)),
    }
  }

  #[test]
  fn a_chapter_with_no_needs_shows_nothing_in_its_heading() {
    assert_eq!(needs_shown(&[]), NeedsShown::Nothing);
  }

  #[test]
  fn needs_all_passed_fold_to_one_line_naming_each() {
    let needs = [needed("150", NeedState::Passed), needed("153", NeedState::Passed), needed("154", NeedState::Passed)];

    assert_eq!(needs_shown(&needs), NeedsShown::Folded(String::from("needs 150, 153, 154")));
  }

  #[test]
  fn a_need_not_yet_passed_keeps_every_chip() {
    for state in [NeedState::Waiting, NeedState::Coming] {
      let needs = [needed("150", NeedState::Passed), needed("153", state)];

      assert_eq!(needs_shown(&needs), NeedsShown::Chips, "{:?}", state);
    }
  }

  #[test]
  fn a_waiting_chip_reads_waits_on_you_and_the_others_their_name() {
    assert_eq!(chip_text(&needed("153", NeedState::Waiting)), "153 waits on you");
    assert_eq!(chip_text(&needed("150", NeedState::Passed)), "150");
    assert_eq!(chip_text(&needed("setup", NeedState::Coming)), "setup");
  }

  #[test]
  fn a_hovered_chip_names_its_entry_and_a_waiting_one_whom_it_waits_on() {
    assert_eq!(chip_card(&needed("154", NeedState::Coming)), vec![(String::from("chapter 154, Label"), TEXT)]);
    assert_eq!(chip_card(&needed("153", NeedState::Waiting)), vec![(String::from("chapter 153, Label"), TEXT), (String::from("waits on you"), AMBER)]);
  }

  fn chips_header(needs: Vec<Need>) -> Header {
    Header {
      number: 4,
      label: String::from("Release"),
      state: Label::Locked,
      began: None,
      kind: None,
      needs,
    }
  }

  struct Heading4(Header);

  impl gpui::Render for Heading4 {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      div().size_full().child(header(&self.0, Heading::Chapter, &unglided()))
    }
  }

  #[gpui::test]
  fn a_weak_check_s_warning_draws_with_its_icon_as_a_stuck_step_s_reason_does(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let row = |label: StepLabel| Step {
      label,
      title: String::from("an empty file at .saga/probe.md passes"),
    };
    cx.draw(gpui::point(px(0.), px(0.)), gpui::size(px(600.), px(200.)), move |_, _| {
      let warned = div().debug_selector(|| String::from("warned")).child(step_row(&row(StepLabel::Warned), 0., TabState::Running));
      let stuck = div().debug_selector(|| String::from("stuck")).child(step_row(&row(StepLabel::Stuck), 0., TabState::Running));
      div().w(px(600.)).child(warned).child(stuck).into_any_element()
    });

    assert_eq!(cx.debug_bounds("warned").unwrap().size, cx.debug_bounds("stuck").unwrap().size);
    assert_eq!(fix_mark(&StepLabel::Warned), None);
    assert_eq!(detail_path(&StepLabel::Warned), Some(TRIANGLE_PATH));
  }

  #[gpui::test]
  fn hovering_a_need_chip_shows_its_card_under_the_pointer(cx: &mut gpui::TestAppContext) {
    let needs = vec![needed("150", NeedState::Passed), needed("153", NeedState::Waiting)];
    let (_, cx) = cx.add_window_view(|_, _| Heading4(chips_header(needs)));
    cx.run_until_parked();
    let chip = cx.debug_bounds("need-chip-4-1").expect("the waiting chip");

    cx.simulate_mouse_move(chip.center(), None, gpui::Modifiers::none());
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();

    let card = cx.debug_bounds("need-card").expect("the card shows on hover");
    assert!(card.top() >= chip.center().y, "{:?} {:?}", card, chip);
  }

  #[gpui::test]
  fn needs_past_a_narrow_heading_wrap_inside_it(cx: &mut gpui::TestAppContext) {
    let needs: Vec<Need> = (150..158).map(|number| needed(&number.to_string(), NeedState::Coming)).collect();
    let (_, cx) = cx.add_window_view(|_, _| Heading4(chips_header(needs)));
    cx.simulate_resize(gpui::size(px(360.), px(800.)));
    cx.run_until_parked();

    let chips: Vec<gpui::Bounds<gpui::Pixels>> = (0..8).filter_map(|at| cx.debug_bounds(Box::leak(format!("need-chip-4-{}", at).into_boxed_str()))).collect();

    assert_eq!(chips.len(), 8);
    assert!(chips.iter().all(|chip| chip.right() <= px(360.)), "{:?}", chips);
    assert!(chips[7].top() > chips[0].top(), "{:?}", chips);
  }

  #[gpui::test]
  fn a_long_chapter_label_wraps_inside_the_hover_card(cx: &mut gpui::TestAppContext) {
    let mut long = needed("153", NeedState::Waiting);
    long.entry = format!("chapter 153, {}", "a label that runs on and on ".repeat(14));
    let (_, cx) = cx.add_window_view(|_, _| Heading4(chips_header(vec![long])));
    cx.run_until_parked();
    let chip = cx.debug_bounds("need-chip-4-0").expect("the chip");

    cx.simulate_mouse_move(chip.center(), None, gpui::Modifiers::none());
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();

    let card = cx.debug_bounds("need-card").expect("the card");
    assert!(card.size.width <= px(NEED_CARD_WIDTH), "{:?}", card);
    assert!(card.size.height > px(60.), "{:?}", card);
  }

  #[gpui::test]
  fn folded_needs_stay_inside_a_narrow_heading_beside_its_time(cx: &mut gpui::TestAppContext) {
    let needs: Vec<Need> = (150..158).map(|number| needed(&number.to_string(), NeedState::Passed)).collect();
    let mut header = chips_header(needs);
    header.began = Some(1_797_738_023_289);
    let (_, cx) = cx.add_window_view(|_, _| Heading4(header));
    cx.simulate_resize(gpui::size(px(360.), px(800.)));
    cx.run_until_parked();

    let folded = cx.debug_bounds("needs-folded").expect("the folded needs");
    let time = cx.debug_bounds("heading-time").expect("the time");

    assert!(folded.right() <= time.left(), "{:?} {:?}", folded, time);
    assert!(time.right() <= px(360.), "{:?}", time);
  }

  #[test]
  fn a_step_s_findings_start_past_its_measured_number_column_and_the_chapter_indent() {
    assert_eq!(content_inset(&ListRow::Detail(line(StepLabel::Open)), true, COLUMNS), EDGE + 34. + ICON_BOX + COLUMN_GAP * 2. + CHAPTER_INDENT);
  }

  #[test]
  fn the_active_row_is_highlighted() {
    assert!(highlighted(&Label::Active));
  }

  #[test]
  fn a_passed_waiting_or_locked_row_is_not_highlighted() {
    assert!(!highlighted(&Label::Passed));
    assert!(!highlighted(&Label::Waiting));
    assert!(!highlighted(&Label::Locked));
  }

  #[gpui::test]
  fn a_click_on_the_skipped_row_folds_its_round(cx: &mut gpui::TestAppContext) {
    let folded: Rc<RefCell<Vec<(usize, usize)>>> = Rc::new(RefCell::new(Vec::new()));
    let told = folded.clone();
    let fold: Fold = Rc::new(move |round, _, _| told.borrow_mut().push(round));
    struct Shown(Fold);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let skips = |round: usize, open: bool| Skips { step: 6, round, count: 2, open };
        div().flex().flex_col().child(skipped_row(&skips(1, false), 40., &self.0)).child(skipped_row(&skips(2, true), 40., &self.0))
      }
    }
    let (_, cx) = cx.add_window_view(move |_, _| Shown(fold));
    cx.run_until_parked();

    let row = cx.debug_bounds("skipped-6-2").unwrap();
    cx.simulate_click(row.center(), gpui::Modifiers::default());

    assert_eq!(*folded.borrow(), [(6, 2)]);
  }

  #[test]
  fn a_skipped_step_is_muted_with_a_skip_icon_and_its_reason_under_the_title() {
    let status = parse::parse_status("Saga\n  passed  1. One\n  skipped 2. Two\n    reason   nothing from: true\n");
    let rows = crate::list_rows::list_rows(&status.chapters, None);

    let [_, ListRow::Step(skipped), ListRow::Detail(reason)] = &rows[..] else { panic!("{rows:?}") };
    assert_eq!((glyph(skipped), tones(skipped, false)), (Some(("skipped.svg", MUTED)), (rgb(MUTED).into(), rgb(MUTED).into())));
    assert_eq!((reason.title.as_str(), step_color(&reason.label), detail_path(&reason.label)), ("nothing from: true", MUTED, None));
  }
}

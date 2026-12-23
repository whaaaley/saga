use crate::columns;
use crate::columns::Columns;
use crate::components::scroll::Scroll;
use crate::components::scroll_fade::fade_height;
use crate::parse;
use crate::parse::{ChapterLine, Label, Status, Step, StepLabel};
use crate::screens::Screen;
use crate::style::LINE;
use crate::tabs::Row;
use gpui::{AnyElement, App, List, ListAlignment, ListOffset, ListState, Pixels, Window, list, px, rgb};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum ListRow {
  Milestone(Header),
  Header(Header),
  Step(ChapterLine),
  Buttons(usize),
  Screens(usize, Vec<crate::screens::Screen>),
  Detail(Step),
  Round(Step, Option<(u64, u64)>),
  Skipped(Skips),
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Skips {
  pub(crate) step: usize,
  pub(crate) round: usize,
  pub(crate) count: usize,
  pub(crate) open: bool,
}

pub(crate) fn folded(rows: Vec<ListRow>, open: &HashSet<(usize, usize)>) -> Vec<ListRow> {
  let mut shown = Vec::new();
  let mut showing = true;
  for row in rows {
    match row {
      ListRow::Skipped(skips) => {
        showing = open.contains(&(skips.step, skips.round));
        shown.push(ListRow::Skipped(Skips { open: showing, ..skips }));
      }
      ListRow::Detail(step) if step.label == StepLabel::Skipped => shown.extend(showing.then_some(ListRow::Detail(step))),
      other => shown.push(other),
    }
  }
  shown
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Header {
  pub(crate) number: usize,
  pub(crate) label: String,
  pub(crate) state: Label,
  pub(crate) began: Option<u64>,
  pub(crate) kind: Option<(String, String)>,
  pub(crate) needs: Vec<Need>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum NeedState {
  Passed,
  Waiting,
  Coming,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Need {
  pub(crate) name: String,
  pub(crate) entry: String,
  pub(crate) state: NeedState,
  pub(crate) target: Option<Row>,
}

pub(crate) fn buttons_item(rows: &[ListRow], number: usize) -> Option<usize> {
  rows.iter().position(|row| *row == ListRow::Buttons(number))
}

pub(crate) const OVERDRAW: f32 = 400.;

const ROW_ESTIMATE: f32 = 36.;

pub(crate) struct Estimate {
  height: f32,
  width: Pixels,
}

impl Estimate {
  pub(crate) fn new(height: f32) -> Estimate {
    Estimate { height, width: px(0.) }
  }

  pub(crate) fn keep(&mut self, state: &ListState, changed: bool) {
    let width = state.viewport_bounds().size.width;
    if changed || width != self.width {
      self.width = width;
      let _ = state.clone().with_uniform_item_height(px(self.height));
    }
  }
}

pub(crate) fn splice_in_place(state: &ListState, range: Range<usize>, count: usize, place_after: impl Fn(usize) -> usize) {
  let top = state.logical_scroll_top();
  let read = range.contains(&top.item_ix) && (top.item_ix > 0 || top.offset_in_item > px(0.));
  state.splice(range, count);
  if read {
    state.scroll_to(ListOffset {
      item_ix: place_after(top.item_ix),
      offset_in_item: top.offset_in_item,
    });
  }
}

pub(crate) struct LazyList {
  pub(crate) from_top: bool,
  pub(crate) state: ListState,
  pub(crate) scroll: Scroll,
  pub(crate) rows: Rc<Vec<ListRow>>,
  estimate: Estimate,
  made: Option<Made>,
  open: HashSet<(usize, usize)>,
}

struct Made {
  status: Arc<Status>,
  titled: Vec<(usize, Option<String>)>,
  screens: Vec<(usize, Vec<Screen>)>,
  columns: Columns,
  open: HashSet<(usize, usize)>,
}

impl LazyList {
  pub(crate) fn new(from_top: bool) -> LazyList {
    let alignment = if from_top { ListAlignment::Top } else { ListAlignment::Bottom };
    let state = ListState::new(0, alignment, px(OVERDRAW));
    let scroll = Scroll::over_list(state.clone(), rgb(LINE));
    LazyList {
      from_top,
      state,
      scroll,
      rows: Rc::new(Vec::new()),
      estimate: Estimate::new(ROW_ESTIMATE),
      made: None,
      open: HashSet::new(),
    }
  }

  pub(crate) fn fold(&mut self, round: (usize, usize)) {
    if !self.open.remove(&round) {
      self.open.insert(round);
    }
  }

  pub(crate) fn sync_saga(&mut self, status: &Arc<Status>, titled: &[(usize, Option<String>)], screens: &[(usize, Vec<Screen>)], from_top: bool, cx: &App) -> Columns {
    if self.made.as_ref().is_some_and(|made| made.status.name != status.name) {
      self.open.clear();
    }
    let current = |made: &&Made| Arc::ptr_eq(&made.status, status) && made.titled == titled && made.screens == screens && made.open == self.open;
    if let Some(made) = self.made.as_ref().filter(current)
      && from_top == self.from_top
    {
      self.estimate.keep(&self.state, false);
      return made.columns;
    }
    let rows = folded(saga_rows(status, titled), &self.open);
    self.sync(crate::screens::with_screens(rows, screens), from_top);
    let columns = columns::list_columns(cx, &status.chapters);
    self.made = Some(Made {
      status: status.clone(),
      titled: titled.to_vec(),
      screens: screens.to_vec(),
      columns,
      open: self.open.clone(),
    });
    columns
  }

  pub(crate) fn sync(&mut self, rows: Vec<ListRow>, from_top: bool) {
    let rebuilt = from_top != self.from_top;
    if rebuilt {
      *self = LazyList {
        open: std::mem::take(&mut self.open),
        ..LazyList::new(from_top)
      };
    }
    let (range, count) = changed_range(&self.rows, &rows);
    if range.is_empty() && count == 0 {
      return self.estimate.keep(&self.state, false);
    }
    self.state.splice(range, count);
    if rebuilt {
      self.state.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: gpui::px(0.) });
    }
    self.estimate.keep(&self.state, true);
    self.rows = Rc::new(rows);
  }
}

fn needs_of(chapters: &[ChapterLine], needs: &[String]) -> Vec<Need> {
  let named = |need: &String| match need.strip_prefix("id:") {
    Some(id) => (String::from(id), String::from(id)),
    None => {
      let heads = |chapter: &ChapterLine| chapter.group.as_ref().filter(|(number, _, _)| need.parse() == Ok(*number)).map(|(_, label, _)| label.clone());
      let label = chapters.iter().find_map(heads);
      (need.clone(), label.map_or_else(|| format!("chapter {}", need), |label| format!("chapter {}, {}", need, label)))
    }
  };
  let state = |need: &String| match parse::need_state(chapters, need) {
    Label::Passed => NeedState::Passed,
    Label::Waiting => NeedState::Waiting,
    _ => NeedState::Coming,
  };
  let target = |need: &String| match need.parse::<usize>() {
    Ok(number) => chapters.iter().any(|chapter| chapter.group.as_ref().is_some_and(|(at, _, _)| *at == number)).then_some(Row::Chapter(number)),
    Err(_) => chapters.first().filter(|chapter| chapter.group.is_none()).map(|chapter| Row::Step(chapter.number)),
  };
  needs
    .iter()
    .map(|need| {
      let (name, entry) = named(need);
      Need {
        name,
        entry,
        state: state(need),
        target: target(need),
      }
    })
    .collect()
}

pub(crate) fn milestone_done(from: &[ChapterLine]) -> bool {
  let end = from.iter().skip(1).position(|line| line.milestone.is_some()).map_or(from.len(), |at| at + 1);
  from[..end].iter().all(|line| line.label == Label::Passed)
}

pub(crate) fn list_rows(chapters: &[ChapterLine], buttons: &[(usize, Option<String>)]) -> Vec<ListRow> {
  let mut rows = Vec::new();
  for (index, chapter) in chapters.iter().enumerate() {
    if let Some((number, label)) = &chapter.milestone {
      let state = if milestone_done(&chapters[index..]) { Label::Passed } else { Label::Locked };
      let heading = Header {
        number: *number,
        label: label.clone(),
        state,
        began: chapter.began,
        kind: None,
        needs: Vec::new(),
      };
      rows.push(ListRow::Milestone(heading));
    }
    if let Some((number, label, state)) = &chapter.group {
      let header = Header {
        number: *number,
        label: label.clone(),
        state: state.clone(),
        began: None,
        kind: None,
        needs: needs_of(chapters, &chapter.needs),
      };
      rows.push(ListRow::Header(header));
    }
    let Some((number, title)) = buttons.iter().find(|(number, _)| *number == chapter.number) else {
      rows.push(ListRow::Step(chapter.clone()));
      rows.extend(details(chapter));
      continue;
    };
    if let Some(title) = title {
      let asked = Step {
        label: StepLabel::Asked,
        goal: title.clone(),
      };
      let mut shown = chapter.clone();
      shown.label = Label::Waiting;
      shown.steps = vec![asked.clone()];
      rows.extend([ListRow::Step(shown), ListRow::Buttons(*number), ListRow::Detail(asked)]);
      continue;
    }
    rows.extend([ListRow::Step(chapter.clone()), ListRow::Buttons(*number)]);
    rows.extend(details(chapter));
  }
  rows
}

pub(crate) fn clean_rounds(steps: &[Step]) -> Vec<String> {
  let finding = |step: &Step| matches!(step.label, StepLabel::Open | StepLabel::Answered);
  steps
    .iter()
    .enumerate()
    .filter(|(_, step)| step.label == StepLabel::Round)
    .filter(|(at, _)| !steps[at + 1..].iter().take_while(|step| step.label != StepLabel::Round).any(finding))
    .map(|(_, step)| step.goal.clone())
    .collect()
}

pub(crate) fn under_their_rounds(steps: &[Step]) -> impl Iterator<Item = &Step> {
  let running = steps.iter().take_while(|step| matches!(step.label, StepLabel::Done | StepLabel::Active | StepLabel::Locked)).count();
  let split = if steps[running..].iter().any(|step| step.label == StepLabel::Round) { running } else { 0 };
  steps[split..].iter().chain(&steps[..split])
}

fn skipped_in(steps: &[Step], round: usize, numbered: impl Fn(&Step) -> Option<usize>) -> usize {
  let under = steps.iter().skip_while(|step| step.label != StepLabel::Round || numbered(step) != Some(round)).skip(1);
  under.take_while(|step| step.label != StepLabel::Round).filter(|step| step.label == StepLabel::Skipped).count()
}

fn details(chapter: &ChapterLine) -> Vec<ListRow> {
  let heading = |round: usize| Step {
    label: StepLabel::Round,
    goal: format!("round {}", round),
  };
  let numbered = |step: &Step| step.goal.strip_prefix("round ").and_then(|round| round.split(' ').next()?.parse::<usize>().ok());
  let headed: Vec<usize> = chapter.steps.iter().filter(|step| step.label == StepLabel::Round).filter_map(numbered).collect();
  let mut unheaded = chapter.tokens.iter().filter(|(round, _)| !headed.contains(round)).peekable();
  let clean = clean_rounds(&chapter.steps);
  let mut rows = Vec::new();
  let mut round = 0;
  let mut counted = false;
  for step in under_their_rounds(&chapter.steps) {
    if step.label == StepLabel::Skipped && !counted {
      counted = true;
      rows.push(ListRow::Skipped(Skips {
        step: chapter.number,
        round,
        count: skipped_in(&chapter.steps, round, numbered),
        open: false,
      }));
    }
    if step.label != StepLabel::Round {
      rows.push(ListRow::Detail(step.clone()));
      continue;
    }
    round = numbered(step).unwrap_or(usize::MAX);
    counted = false;
    while let Some((earlier, counts)) = unheaded.next_if(|(earlier, _)| *earlier < round) {
      rows.push(ListRow::Round(heading(*earlier), Some(*counts)));
    }
    let tokens = parse::round_tokens(chapter, &step.goal);
    rows.push(ListRow::Round(step.clone(), tokens));
    let clean_row = || {
      ListRow::Detail(Step {
        label: StepLabel::Answered,
        goal: String::from("no findings"),
      })
    };
    rows.extend(clean.contains(&step.goal).then(clean_row));
  }
  rows.extend(unheaded.map(|(round, counts)| ListRow::Round(heading(*round), Some(*counts))));
  rows
}

#[derive(Debug, PartialEq)]
pub(crate) enum Placing {
  Reveal(usize),
  Shift(f32),
}

pub(crate) fn key_glides(measured: Option<(f32, f32)>, view: f32, scrolled: f32, landing: f32) -> bool {
  !measured.is_some_and(|(top, size)| shown_at_rest(RowSpot { top, size, view, scrolled, landing }))
}

pub(crate) fn placing(target: usize, measured: Option<(f32, f32)>, view: f32) -> Placing {
  match measured {
    Some((top, height)) => Placing::Shift(centering_shift(top, height, view)),
    None => Placing::Reveal(target),
  }
}

pub(crate) fn shown_item(rows: &[ListRow], row: Row) -> Result<usize, String> {
  let found = rows.iter().position(|item| match (item, row) {
    (ListRow::Step(line), Row::Step(number)) => line.number == number,
    (ListRow::Header(header), Row::Chapter(number)) | (ListRow::Milestone(header), Row::Milestone(number)) => header.number == number,
    _ => false,
  });
  let kind = match row {
    Row::Step(number) => format!("step {}", number),
    Row::Chapter(number) => format!("chapter {}", number),
    Row::Milestone(number) => format!("milestone {}", number),
  };
  found.ok_or_else(|| format!("holds no {}", kind))
}

pub(crate) fn showing(target: usize, measured: Option<(f32, f32)>, view: f32) -> Placing {
  match measured {
    Some((top, _)) => Placing::Shift(top - fade_height(view)),
    None => Placing::Reveal(target),
  }
}

pub(crate) fn settled(shift: f32, distance: f32, overflow: f32) -> bool {
  shift.abs() < 1. || distance <= 0. || distance >= overflow
}

pub(crate) fn glide_target(placed: bool, active: Option<usize>) -> Option<usize> {
  active.filter(|_| !placed)
}

pub(crate) fn centering_shift(top: f32, height: f32, view: f32) -> f32 {
  top + height / 2. - view / 2.
}

pub(crate) struct RowSpot {
  pub(crate) top: f32,
  pub(crate) size: f32,
  pub(crate) view: f32,
  pub(crate) scrolled: f32,
  pub(crate) landing: f32,
}

pub(crate) fn shown_at_rest(spot: RowSpot) -> bool {
  let RowSpot { top, size, view, scrolled, landing } = spot;
  let resting = top + scrolled - landing;
  resting >= fade_height(view) && resting + size <= view
}

pub(crate) fn saga_rows(status: &Status, titled: &[(usize, Option<String>)]) -> Vec<ListRow> {
  let mut rows = list_rows(&status.chapters, titled);
  let began: HashMap<usize, u64> = status.chapters.iter().filter_map(|chapter| Some((chapter.group.as_ref()?.0, chapter.began?))).collect();
  let kinds: HashMap<usize, &(String, String)> = status.kinds.iter().map(|(number, kind)| (*number, kind)).collect();
  for row in &mut rows {
    let ListRow::Header(header) = row else { continue };
    header.began = began.get(&header.number).copied();
    header.kind = kinds.get(&header.number).map(|kind| (*kind).clone());
  }
  rows
}

pub(crate) fn changed_range<T: PartialEq>(old: &[T], new: &[T]) -> (Range<usize>, usize) {
  let kept = old.iter().zip(new).take_while(|(was, now)| was == now).count();
  let shorter = old.len().min(new.len()) - kept;
  let tail = old.iter().rev().zip(new.iter().rev()).take(shorter).take_while(|(was, now)| was == now).count();
  (kept..old.len() - tail, new.len() - kept - tail)
}

pub(crate) fn rows_list(state: &ListState, rows: Rc<Vec<ListRow>>, draw: impl Fn(&ListRow) -> AnyElement + 'static) -> List {
  list(state.clone(), move |index, _: &mut Window, _: &mut App| draw(&rows[index]))
}

#[cfg(test)]
pub(crate) mod tests {
  use super::*;

  #[test]
  fn a_clean_round_draws_no_findings_as_a_passed_row_under_its_label() {
    let mut chapter = parse::chapter_line(Label::Passed, "1", String::from("Review it"), 1).expect("a line");
    chapter.steps = vec![Step {
      label: StepLabel::Round,
      goal: String::from("round 1 / codex"),
    }];

    let rows = details(&chapter);

    assert_eq!(
      rows,
      vec![
        ListRow::Round(
          Step {
            label: StepLabel::Round,
            goal: String::from("round 1 / codex")
          },
          None
        ),
        ListRow::Detail(Step {
          label: StepLabel::Answered,
          goal: String::from("no findings")
        })
      ]
    );
  }

  #[test]
  fn a_running_round_s_fixes_draw_under_its_label_after_its_findings_never_above_it() {
    let step = |label: StepLabel, goal: &str| Step { label, goal: String::from(goal) };
    let mut chapter = parse::chapter_line(Label::Active, "1", String::from("Review the export"), 2).expect("a line");
    chapter.steps = vec![
      step(StepLabel::Done, "Reproduce each finding in a test"),
      step(StepLabel::Active, "Fix each finding"),
      step(StepLabel::Locked, "Commit it"),
      step(StepLabel::Round, "round 1 / review"),
      step(StepLabel::Open, "1. src/export.rs:12: the header row is missing"),
    ];

    let rows = details(&chapter);

    assert_eq!(
      rows,
      vec![
        ListRow::Round(step(StepLabel::Round, "round 1 / review"), None),
        ListRow::Detail(step(StepLabel::Open, "1. src/export.rs:12: the header row is missing")),
        ListRow::Detail(step(StepLabel::Done, "Reproduce each finding in a test")),
        ListRow::Detail(step(StepLabel::Active, "Fix each finding")),
        ListRow::Detail(step(StepLabel::Locked, "Commit it")),
      ]
    );
  }

  #[test]
  fn kept_rounds_keep_their_own_fixes_while_the_running_fixes_go_under_the_last_round() {
    let step = |label: StepLabel, goal: &str| Step { label, goal: String::from(goal) };
    let mut chapter = parse::chapter_line(Label::Active, "1", String::from("Review the export"), 3).expect("a line");
    chapter.steps = vec![
      step(StepLabel::Active, "Fix again"),
      step(StepLabel::Round, "round 1 / review"),
      step(StepLabel::Answered, "1. first"),
      step(StepLabel::Done, "Fix it"),
      step(StepLabel::Round, "round 2 / review"),
      step(StepLabel::Open, "1. second"),
    ];

    let rows = details(&chapter);

    assert_eq!(
      rows,
      vec![
        ListRow::Round(step(StepLabel::Round, "round 1 / review"), None),
        ListRow::Detail(step(StepLabel::Answered, "1. first")),
        ListRow::Detail(step(StepLabel::Done, "Fix it")),
        ListRow::Round(step(StepLabel::Round, "round 2 / review"), None),
        ListRow::Detail(step(StepLabel::Open, "1. second")),
        ListRow::Detail(step(StepLabel::Active, "Fix again")),
      ]
    );
  }

  #[test]
  fn a_round_with_no_finding_under_it_reads_as_clean() {
    let step = |label: StepLabel, goal: &str| Step { label, goal: String::from(goal) };
    let steps = [
      step(StepLabel::Round, "round 1 / codex"),
      step(StepLabel::Answered, "1. one"),
      step(StepLabel::Done, "Fix it"),
      step(StepLabel::Round, "round 2 / codex"),
    ];

    assert_eq!(clean_rounds(&steps), vec![String::from("round 2 / codex")]);
  }

  #[test]
  fn a_round_with_only_fixes_under_it_reads_as_clean() {
    let step = |label: StepLabel, goal: &str| Step { label, goal: String::from(goal) };
    let steps = [step(StepLabel::Round, "round 1 / codex"), step(StepLabel::Done, "Fix it")];

    assert_eq!(clean_rounds(&steps), vec![String::from("round 1 / codex")]);
  }

  #[test]
  fn a_row_in_view_now_is_not_in_view_once_a_glide_carries_the_list_past_it() {
    let shown = shown_at_rest(RowSpot {
      top: 300.,
      size: 40.,
      view: 600.,
      scrolled: 0.,
      landing: 500.,
    });

    assert!(!shown);
  }

  #[test]
  fn a_row_the_glide_lands_in_view_is_in_view() {
    let shown = shown_at_rest(RowSpot {
      top: 900.,
      size: 40.,
      view: 600.,
      scrolled: 0.,
      landing: 500.,
    });

    assert!(shown);
  }

  pub(crate) fn chapter(number: usize, label: Label, findings: usize) -> ChapterLine {
    let finding = |index: usize| Step {
      label: StepLabel::Open,
      goal: format!("finding {}", index),
    };
    ChapterLine {
      label,
      number,
      goal: format!("step {}", number),
      group: None,
      needs: Vec::new(),
      began: None,
      rounds: 1,
      steps: (1..=findings).map(finding).collect(),
      mark: None,
      running: false,
      tokens: Vec::new(),
      milestone: None,
    }
  }

  fn shown_list() -> Vec<ListRow> {
    let mut first = chapter(1, Label::Passed, 1);
    first.milestone = Some((2, String::from("Release")));
    first.group = Some((3, String::from("Export"), Label::Passed));
    let second = chapter(2, Label::Active, 0);
    list_rows(&[first, second], &[])
  }

  #[test]
  fn show_finds_a_step_s_own_row_by_its_number() {
    let rows = shown_list();

    assert_eq!(shown_item(&rows, Row::Step(2)), Ok(4));
  }

  #[test]
  fn show_finds_a_chapter_s_header_by_its_number() {
    let rows = shown_list();

    assert_eq!(shown_item(&rows, Row::Chapter(3)), Ok(1));
  }

  #[test]
  fn show_finds_a_milestone_s_header_by_its_number() {
    let rows = shown_list();

    assert_eq!(shown_item(&rows, Row::Milestone(2)), Ok(0));
  }

  #[test]
  fn show_refuses_a_row_the_saga_does_not_hold() {
    let rows = shown_list();

    assert_eq!(shown_item(&rows, Row::Step(9)), Err(String::from("holds no step 9")));
    assert_eq!(shown_item(&rows, Row::Chapter(4)), Err(String::from("holds no chapter 4")));
    assert_eq!(shown_item(&rows, Row::Milestone(1)), Err(String::from("holds no milestone 1")));
  }

  #[test]
  fn a_shown_row_is_placed_just_below_the_top_fade() {
    assert_eq!(showing(3, Some((240., 40.)), 800.), Placing::Shift(240. - fade_height(800.)));
    assert_eq!(showing(3, None, 800.), Placing::Reveal(3));
  }

  #[test]
  fn a_shown_row_is_settled_once_within_a_pixel_of_its_spot_or_held_at_either_end() {
    assert!(settled(0.5, 300., 900.));
    assert!(!settled(40., 300., 900.));
    assert!(settled(40., 0., 900.));
    assert!(settled(40., 900., 900.));
  }

  #[test]
  fn a_placed_row_keeps_the_list_from_gliding_to_the_active_step_on_a_refresh() {
    assert_eq!(glide_target(true, Some(7)), None);
    assert_eq!(glide_target(false, Some(7)), Some(7));
  }

  #[test]
  fn each_step_s_row_is_its_own_item_with_its_findings_as_items_after_it() {
    let first = chapter(1, Label::Active, 2);
    let second = chapter(2, Label::Locked, 0);

    let rows = list_rows(&[first.clone(), second.clone()], &[]);

    let expected = vec![ListRow::Step(first.clone()), ListRow::Detail(first.steps[0].clone()), ListRow::Detail(first.steps[1].clone()), ListRow::Step(second)];
    assert_eq!(rows, expected);
  }

  #[test]
  fn a_milestone_heads_its_first_chapter_above_the_chapter_s_own_header() {
    let mut first = grouped(1, "Build", Label::Active, &[]);
    first.milestone = Some((1, String::from("Release")));

    let rows = list_rows(std::slice::from_ref(&first), &[]);

    let milestone = Header {
      number: 1,
      label: String::from("Release"),
      state: Label::Locked,
      began: None,
      kind: None,
      needs: Vec::new(),
    };

    assert_eq!(rows[..2], [ListRow::Milestone(milestone), header(&first)]);
  }

  #[test]
  fn a_milestone_header_takes_its_first_chapters_start_time_once_it_began() {
    let mut first = grouped(1, "Build", Label::Active, &[]);
    first.milestone = Some((1, String::from("Release")));
    first.began = Some(5);

    let rows = list_rows(std::slice::from_ref(&first), &[]);

    let milestone = Header {
      number: 1,
      label: String::from("Release"),
      state: Label::Locked,
      began: Some(5),
      kind: None,
      needs: Vec::new(),
    };
    assert_eq!(rows[0], ListRow::Milestone(milestone));
  }

  #[test]
  fn a_milestone_is_done_once_every_step_up_to_the_next_milestone_passed() {
    let mut first = chapter(1, Label::Passed, 0);
    first.milestone = Some((1, String::from("Release")));
    let second = chapter(2, Label::Passed, 0);
    let mut next = chapter(3, Label::Locked, 0);
    next.milestone = Some((2, String::from("Next")));

    assert!(milestone_done(&[first, second, next]));
  }

  #[test]
  fn a_milestone_with_a_step_not_yet_passed_is_not_done() {
    let mut first = chapter(1, Label::Passed, 0);
    first.milestone = Some((1, String::from("Release")));

    assert!(!milestone_done(&[first, chapter(2, Label::Active, 0)]));
  }

  fn grouped(number: usize, label: &str, state: Label, needs: &[&str]) -> ChapterLine {
    let mut line = chapter(number * 10, state.clone(), 0);
    line.group = Some((number, String::from(label), state));
    line.needs = needs.iter().map(|need| String::from(*need)).collect();
    line
  }

  fn header(line: &ChapterLine) -> ListRow {
    let Some((number, label, state)) = line.group.clone() else { panic!("ungrouped fixture") };
    ListRow::Header(Header {
      number,
      label,
      state,
      began: None,
      kind: None,
      needs: Vec::new(),
    })
  }

  fn needs_at(rows: &[ListRow], number: usize) -> (usize, Vec<Need>) {
    let at = rows.iter().position(|row| matches!(row, ListRow::Header(header) if header.number == number)).unwrap_or(usize::MAX);
    match rows.get(at) {
      Some(ListRow::Header(header)) => (at, header.needs.clone()),
      _ => (at, Vec::new()),
    }
  }

  fn need(name: &str, entry: &str, state: NeedState, target: Option<Row>) -> Need {
    Need {
      name: String::from(name),
      entry: String::from(entry),
      state,
      target,
    }
  }

  #[test]
  fn a_round_that_reported_tokens_but_kept_no_findings_gets_its_own_heading() {
    let mut clean = parse::chapter_line(Label::Passed, "1", String::from("Review it"), 1).expect("a line");
    clean.tokens = vec![(1, (6_000, 1_200_000))];
    let mut later = parse::chapter_line(Label::Passed, "2", String::from("Review again"), 3).expect("a line");
    later.steps = vec![Step {
      label: StepLabel::Round,
      goal: String::from("round 2"),
    }];
    later.tokens = vec![(1, (1, 2)), (2, (3, 4)), (3, (5, 6))];

    let rounds = |chapter: &ChapterLine| -> Vec<(String, Option<(u64, u64)>)> {
      let round = |row: ListRow| match row {
        ListRow::Round(step, tokens) => Some((step.goal, tokens)),
        _ => None,
      };
      details(chapter).into_iter().filter_map(round).collect()
    };

    assert_eq!(rounds(&clean), vec![(String::from("round 1"), Some((6_000, 1_200_000)))]);
    let expected = vec![(String::from("round 1"), Some((1, 2))), (String::from("round 2"), Some((3, 4))), (String::from("round 3"), Some((5, 6)))];
    assert_eq!(rounds(&later), expected);
  }

  #[test]
  fn a_chapter_header_carries_every_need_with_its_state_and_no_row_under_it() {
    let met = grouped(1, "Contract", Label::Passed, &[]);
    let held = grouped(2, "Sign-off", Label::Waiting, &[]);
    let coming = grouped(3, "Fade", Label::Locked, &[]);
    let release = grouped(4, "Release", Label::Locked, &["1", "2", "3"]);
    let chapters = [met, held, coming, release.clone()];

    let rows = list_rows(&chapters, &[(20, None)]);

    let (at, needs) = needs_at(&rows, 4);
    let expected = vec![
      need("1", "chapter 1, Contract", NeedState::Passed, Some(Row::Chapter(1))),
      need("2", "chapter 2, Sign-off", NeedState::Waiting, Some(Row::Chapter(2))),
      need("3", "chapter 3, Fade", NeedState::Coming, Some(Row::Chapter(3))),
    ];
    assert_eq!(needs, expected);
    assert_eq!(rows.get(at + 1), Some(&ListRow::Step(release.clone())));
  }

  #[test]
  fn a_chapter_whose_needs_have_all_passed_keeps_each_as_passed() {
    let first = grouped(1, "Contract", Label::Passed, &[]);
    let second = grouped(2, "Sign-off", Label::Passed, &[]);
    let release = grouped(3, "Release", Label::Active, &["1", "2"]);

    let rows = list_rows(&[first, second, release.clone()], &[]);

    let (at, needs) = needs_at(&rows, 3);
    let states: Vec<NeedState> = needs.iter().map(|need| need.state).collect();
    assert_eq!(states, vec![NeedState::Passed, NeedState::Passed]);
    assert_eq!(rows.get(at + 1), Some(&ListRow::Step(release.clone())));
  }

  #[test]
  fn a_chapter_with_implicit_needs_carries_none() {
    let first = grouped(1, "Contract", Label::Passed, &[]);
    let second = grouped(2, "Release", Label::Active, &[]);

    let rows = list_rows(&[first, second.clone()], &[]);

    let (at, needs) = needs_at(&rows, 2);
    assert_eq!(needs, Vec::new());
    assert_eq!(rows.get(at + 1), Some(&ListRow::Step(second.clone())));
  }

  #[test]
  fn a_need_on_steps_before_any_chapter_names_its_written_id_and_targets_the_first_step() {
    let setup = chapter(1, Label::Active, 0);
    let release = grouped(2, "Release", Label::Locked, &["id:setup"]);

    let rows = list_rows(&[setup, release], &[]);

    let (_, needs) = needs_at(&rows, 2);
    assert_eq!(needs, vec![need("setup", "setup", NeedState::Coming, Some(Row::Step(1)))]);
  }

  #[test]
  fn a_need_s_target_is_found_after_screens_rows_shift_the_list() {
    let held = grouped(1, "Sign-off", Label::Waiting, &[]);
    let middle = grouped(2, "Fade", Label::Locked, &[]);
    let release = grouped(3, "Release", Label::Locked, &["2"]);
    let rows = list_rows(&[held.clone(), middle, release], &[(held.number, None)]);
    let before = rows.iter().position(|row| matches!(row, ListRow::Header(header) if header.number == 2)).expect("chapter 2");
    let screen = crate::screens::Screen {
      path: std::path::PathBuf::from("shot.png"),
      image: None,
    };
    let shifted = crate::screens::with_screens(rows, &[(held.number, vec![screen])]);

    let (_, needs) = needs_at(&shifted, 3);
    let target = needs.first().and_then(|need| need.target).expect("a target");

    assert_eq!(shown_item(&shifted, target), Ok(before + 1));
  }

  #[test]
  fn a_waiting_step_s_buttons_are_found_as_their_own_item_after_its_row() {
    let rows = list_rows(&[chapter(1, Label::Passed, 0), chapter(2, Label::Waiting, 1)], &[(2, None)]);

    assert_eq!(buttons_item(&rows, 2), Some(2));
    assert_eq!(buttons_item(&rows, 1), None);
  }

  #[test]
  fn a_waiting_step_s_buttons_follow_its_row_before_its_findings() {
    let held = chapter(1, Label::Waiting, 1);

    let rows = list_rows(std::slice::from_ref(&held), &[(1, None)]);

    assert_eq!(rows, vec![ListRow::Step(held.clone()), ListRow::Buttons(1), ListRow::Detail(held.steps[0].clone())]);
  }

  #[test]
  fn a_titled_request_keeps_its_step_s_own_row_then_its_buttons_then_its_title() {
    let held = chapter(1, Label::Active, 1);

    let rows = list_rows(std::slice::from_ref(&held), &[(1, Some(String::from("end plan asked: stale")))]);

    let asked = Step {
      label: StepLabel::Asked,
      goal: String::from("end plan asked: stale"),
    };
    let mut shown = held.clone();
    shown.label = Label::Waiting;
    shown.steps = vec![asked.clone()];
    assert_eq!(rows, vec![ListRow::Step(shown), ListRow::Buttons(1), ListRow::Detail(asked)]);
  }

  #[test]
  fn an_unmeasured_target_is_revealed_first() {
    assert_eq!(placing(40, None, 400.), Placing::Reveal(40));
  }

  #[test]
  fn a_measured_target_is_shifted_to_the_center() {
    assert_eq!(placing(40, Some((364., 36.)), 400.), Placing::Shift(182.));
  }

  #[test]
  fn a_row_below_the_center_scrolls_down_by_its_distance_from_it() {
    assert_eq!(centering_shift(300., 36., 400.), 118.);
  }

  #[test]
  fn a_row_the_list_backfilled_near_its_end_scrolls_by_where_it_sits() {
    assert_eq!(centering_shift(364., 36., 400.), 182.);
  }

  #[test]
  fn a_row_above_the_center_scrolls_up() {
    assert_eq!(centering_shift(0., 36., 400.), -182.);
  }

  #[test]
  fn a_poll_changing_one_row_replaces_only_that_row() {
    let old = list_rows(&[chapter(1, Label::Passed, 0), chapter(2, Label::Active, 0), chapter(3, Label::Locked, 0)], &[]);
    let new = list_rows(&[chapter(1, Label::Passed, 0), chapter(2, Label::Active, 1), chapter(3, Label::Locked, 0)], &[]);

    assert_eq!(changed_range(&old, &new), (1..2, 2));
  }

  #[test]
  fn an_unchanged_poll_replaces_nothing() {
    let rows = list_rows(&[chapter(1, Label::Passed, 0), chapter(2, Label::Active, 0)], &[]);

    assert_eq!(changed_range(&rows, &rows), (2..2, 0));
  }

  #[test]
  fn a_key_glides_to_a_row_in_view_now_that_a_running_glide_carries_off() {
    assert!(key_glides(Some((300., 40.)), 600., 0., 500.));
  }

  #[test]
  fn a_key_leaves_the_list_on_a_row_the_running_glide_lands_in_view() {
    assert!(!key_glides(Some((900., 40.)), 600., 0., 500.));
  }

  #[test]
  fn a_poll_appending_rows_replaces_none_of_the_old_ones() {
    let old = list_rows(&[chapter(1, Label::Active, 0)], &[]);
    let new = list_rows(&[chapter(1, Label::Active, 0), chapter(2, Label::Locked, 0)], &[]);

    assert_eq!(changed_range(&old, &new), (1..1, 1));
  }

  #[gpui::test]
  fn the_list_draws_only_rows_near_its_view_and_draws_new_ones_once_scrolled_to(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext, Context, IntoElement, Render, Styled, div, point, px, size};
    use std::cell::RefCell;
    let cx = cx.add_empty_window();
    let rows: Vec<ListRow> = (1..=200).map(|number| ListRow::Step(chapter(number, Label::Locked, 0))).collect();
    let state = ListState::new(rows.len(), gpui::ListAlignment::Top, px(20.));
    let drawn = Rc::new(RefCell::new(Vec::new()));
    struct Shown(ListState, Rc<Vec<ListRow>>, Rc<RefCell<Vec<usize>>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.2.clone();
        let draw = move |row: &ListRow| {
          if let ListRow::Step(line) = row {
            drawn.borrow_mut().push(line.number);
          }
          div().h(px(20.)).into_any_element()
        };
        rows_list(&self.0, self.1.clone(), draw).size_full()
      }
    }
    let rows = Rc::new(rows);
    let view = (state.clone(), rows.clone(), drawn.clone());
    cx.draw(point(px(0.), px(0.)), size(px(100.), px(100.)), move |_, cx| cx.new(|_| Shown(view.0, view.1, view.2)).into_any_element());

    let first: Vec<usize> = drawn.borrow_mut().drain(..).collect();
    state.scroll_to(gpui::ListOffset { item_ix: 150, offset_in_item: px(0.) });
    let view = (state.clone(), rows.clone(), drawn.clone());
    cx.draw(point(px(0.), px(0.)), size(px(100.), px(100.)), move |_, cx| cx.new(|_| Shown(view.0, view.1, view.2)).into_any_element());
    let scrolled: Vec<usize> = drawn.borrow().clone();

    assert!(!first.is_empty() && first.len() < 20, "{:?}", first);
    assert!(scrolled.contains(&151) && !scrolled.contains(&1), "{:?}", scrolled);
  }

  #[gpui::test]
  fn rows_not_yet_laid_out_count_toward_the_scroll_at_their_estimate(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext, Context, IntoElement, Render, Styled, div, point, px, size};
    let cx = cx.add_empty_window();
    let rows: Vec<ListRow> = (1..=200).map(|number| ListRow::Step(chapter(number, Label::Locked, 0))).collect();
    let mut lazy = LazyList::new(true);
    lazy.sync(rows.clone(), true);
    struct Shown(ListState, Rc<Vec<ListRow>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        rows_list(&self.0, self.1.clone(), |_| div().h(px(ROW_ESTIMATE)).into_any_element()).size_full()
      }
    }
    let view = (lazy.state.clone(), lazy.rows.clone());
    cx.draw(point(px(0.), px(0.)), size(px(100.), px(100.)), move |_, cx| cx.new(|_| Shown(view.0, view.1)).into_any_element());
    lazy.sync(rows, true);
    let view = (lazy.state.clone(), lazy.rows.clone());
    cx.draw(point(px(0.), px(0.)), size(px(100.), px(100.)), move |_, cx| cx.new(|_| Shown(view.0, view.1)).into_any_element());

    let overflow = lazy.scroll.overflow();

    assert_eq!(overflow, 200. * ROW_ESTIMATE - 100.);
  }

  #[gpui::test]
  fn a_list_made_wider_still_counts_each_row_not_laid_out_at_its_estimate(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext, Context, IntoElement, Render, Styled, div, point, px, size};
    let cx = cx.add_empty_window();
    let status = Arc::new(Status {
      name: String::from("Release"),
      chapters: (1..=200).map(|number| chapter(number, Label::Locked, 0)).collect(),
      milestones: Vec::new(),
      kinds: Vec::new(),
    });
    let mut lazy = LazyList::new(true);
    struct Shown(ListState, Rc<Vec<ListRow>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        rows_list(&self.0, self.1.clone(), |_| div().h(px(ROW_ESTIMATE)).into_any_element()).size_full()
      }
    }
    for width in [100., 100., 300., 300.] {
      cx.update(|_, cx| lazy.sync_saga(&status, &[], &[], true, cx));
      let view = (lazy.state.clone(), lazy.rows.clone());
      cx.draw(point(px(0.), px(0.)), size(px(width), px(100.)), move |_, cx| cx.new(|_| Shown(view.0, view.1)).into_any_element());
    }

    assert_eq!(lazy.scroll.overflow(), 200. * ROW_ESTIMATE - 100.);
  }

  #[gpui::test]
  fn a_saga_s_rows_are_made_again_only_when_it_or_its_buttons_change(cx: &mut gpui::TestAppContext) {
    let held = |goal: &str| {
      let mut line = chapter(1, Label::Waiting, 0);
      line.goal = String::from(goal);
      Arc::new(Status {
        name: String::from("Release"),
        chapters: vec![line],
        milestones: Vec::new(),
        kinds: Vec::new(),
      })
    };
    let (first, second) = (held("Sign off"), held("Sign off again"));
    let mut lazy = LazyList::new(true);
    let mut rows = |status: &Arc<Status>, titled: &[(usize, Option<String>)]| {
      cx.update(|cx| lazy.sync_saga(status, titled, &[], true, cx));
      lazy.rows.clone()
    };
    let (made, kept, pressed, read) = (rows(&first, &[]), rows(&first, &[]), rows(&first, &[(1, None)]), rows(&second, &[(1, None)]));

    assert!(Rc::ptr_eq(&made, &kept));
    assert_eq!((made.len(), pressed.len()), (1, 2));
    assert_eq!(read[..], list_rows(&second.chapters, &[(1, None)])[..]);
  }

  #[gpui::test]
  fn the_first_frame_after_begin_still_draws_the_top_of_the_list(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext, Context, IntoElement, Render, Styled, div, point, px, size};
    use std::cell::RefCell;
    let cx = cx.add_empty_window();
    let rows: Vec<ListRow> = (1..=200).map(|number| ListRow::Step(chapter(number, Label::Locked, 0))).collect();
    let drawn = Rc::new(RefCell::new(Vec::new()));
    struct Shown(ListState, Rc<Vec<ListRow>>, Rc<RefCell<Vec<usize>>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.2.clone();
        let draw = move |row: &ListRow| {
          if let ListRow::Step(line) = row {
            drawn.borrow_mut().push(line.number);
          }
          div().h(px(ROW_ESTIMATE)).into_any_element()
        };
        rows_list(&self.0, self.1.clone(), draw).size_full()
      }
    }
    let mut lazy = LazyList::new(true);
    lazy.sync(rows.clone(), true);
    let view = (lazy.state.clone(), lazy.rows.clone(), drawn.clone());
    cx.draw(point(px(0.), px(0.)), size(px(100.), px(100.)), move |_, cx| cx.new(|_| Shown(view.0, view.1, view.2)).into_any_element());
    drawn.borrow_mut().clear();

    lazy.sync(rows, false);
    let view = (lazy.state.clone(), lazy.rows.clone(), drawn.clone());
    cx.draw(point(px(0.), px(0.)), size(px(100.), px(100.)), move |_, cx| cx.new(|_| Shown(view.0, view.1, view.2)).into_any_element());
    let after: Vec<usize> = drawn.borrow().clone();

    assert!(after.contains(&1), "{:?}", after);
  }

  fn skipping() -> Vec<ChapterLine> {
    let lines = [
      "S",
      "  active  6. Review it (round 2)",
      "    round 1",
      "      answered 1. one",
      "      skipped  1. two: doubtful",
      "      skipped  2. three: doubtful",
      "    round 2",
      "      skipped  1. four: doubtful",
      "      failed   second opinion: it timed out",
    ];
    parse::parse_status(&lines.join("\n")).chapters
  }

  fn words(rows: &[ListRow]) -> Vec<String> {
    let word = |row: &ListRow| match row {
      ListRow::Detail(step) | ListRow::Round(step, _) => step.goal.clone(),
      ListRow::Skipped(skips) => format!("{} {} {} {}", skips.step, skips.round, skips.count, skips.open),
      _ => String::from("step"),
    };
    rows.iter().map(word).collect()
  }

  #[test]
  fn a_round_s_skipped_findings_fold_into_one_row_that_opens() {
    let rows = list_rows(&skipping(), &[]);

    let shut = folded(rows.clone(), &HashSet::new());
    let open = folded(rows, &HashSet::from([(6, 1)]));

    let failed = "second opinion: it timed out";
    assert_eq!(words(&shut), ["step", "round 1", "1. one", "6 1 2 false", "round 2", "no findings", "6 2 1 false", failed]);
    let expected = ["step", "round 1", "1. one", "6 1 2 true", "1. two: doubtful", "2. three: doubtful", "round 2", "no findings", "6 2 1 false", failed];
    assert_eq!(words(&open), expected);
  }

  #[test]
  fn folding_a_round_twice_shuts_it_again() {
    let mut lazy = LazyList::new(false);

    lazy.fold((6, 1));
    let opened = lazy.open.clone();
    lazy.fold((6, 1));

    assert_eq!(opened, HashSet::from([(6, 1)]));
    assert!(lazy.open.is_empty());
  }

  #[gpui::test]
  fn another_saga_opens_with_its_rounds_folded(cx: &mut gpui::TestAppContext) {
    let status = |name: &str| {
      Arc::new(Status {
        name: String::from(name),
        chapters: skipping(),
        milestones: Vec::new(),
        kinds: Vec::new(),
      })
    };
    let mut lazy = LazyList::new(true);
    let first = status("first");
    cx.update(|cx| lazy.sync_saga(&first, &[], &[], true, cx));
    let shut = lazy.rows.len();

    lazy.fold((6, 1));
    cx.update(|cx| lazy.sync_saga(&first, &[], &[], true, cx));
    let open = lazy.rows.len();
    cx.update(|cx| lazy.sync_saga(&status("second"), &[], &[], true, cx));

    assert_eq!((open, lazy.rows.len()), (shut + 2, shut));
  }
}

// The chapter list as the items the lazily laid out list draws, and the pure decisions about them.

use crate::components::scroll::Scroll;
use crate::components::scroll_fade::fade_height;
use crate::parse;
use crate::parse::{ChapterLine, Label, Step, StepLabel};
use crate::style::LINE;
use crate::tabs::Row;
use gpui::{AnyElement, App, List, ListAlignment, ListState, Window, list, px, rgb};
use std::ops::Range;
use std::rc::Rc;

// One item of the list: a chapter's header, a step's own row, its sign-off buttons, or one line under it, a fix, a
// finding or the request its buttons decide.
#[derive(Debug, PartialEq, Clone)]
pub(crate) enum ListRow {
  // A milestone's header above its first chapter's, passed once all its steps are done and locked until then.
  Milestone(Header),
  Header(Header),
  Step(ChapterLine),
  Buttons(usize),
  // The screenshots a held step's chapter captured, as thumbnails under its buttons.
  Screens(usize, Vec<crate::screens::Screen>),
  Detail(Step),
  // A review round's heading under its step, with the tokens that round reported.
  Round(Step, Option<(u64, u64)>),
  // One line of a chapter's needs, drawn under its header's label rather than at a step's detail column.
  Need(Step),
}

// A chapter's number, label and state.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Header {
  pub(crate) number: usize,
  pub(crate) label: String,
  pub(crate) state: Label,
  // When the chapter's first step became active, in epoch milliseconds, none before it has.
  pub(crate) began: Option<u64>,
  // The chapter's kind and the color its `chapter` line names, none for a chapter with no kind.
  pub(crate) kind: Option<(String, String)>,
}

// The item holding step `number`'s own buttons, which sit below its row as an item of their own.
pub(crate) fn buttons_item(rows: &[ListRow], number: usize) -> Option<usize> {
  rows.iter().position(|row| *row == ListRow::Buttons(number))
}

// How far past its view the list lays rows out, so a glide or notch meets rows already measured.
const OVERDRAW: f32 = 400.;

// The height a row not yet laid out is taken to have, one line's row, until it is measured.
const ROW_ESTIMATE: f32 = 36.;

// The list the window shows: its rows as last drawn, the state laying them out, and the scroll over it. A saga waiting
// to begin reads from the top and a begun one settles its rows above the band, so each keeps a state of its own.
pub(crate) struct LazyList {
  pub(crate) from_top: bool,
  pub(crate) state: ListState,
  pub(crate) scroll: Scroll,
  pub(crate) rows: Rc<Vec<ListRow>>,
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
    }
  }

  // Takes a poll's rows, laying out again only the range that changed, so unchanged rows keep their measured heights.
  pub(crate) fn sync(&mut self, rows: Vec<ListRow>, from_top: bool) {
    // Begin rebuilds the list with its other alignment, which would draw a bottom-aligned list's last rows until the
    // window centers its active step, so the rebuilt list starts at its top, where the list just stood.
    let rebuilt = from_top != self.from_top;
    if rebuilt {
      *self = LazyList::new(from_top);
    }
    let (range, count) = changed_range(&self.rows, &rows);
    self.state.splice(range, count);
    if rebuilt {
      self.state.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: gpui::px(0.) });
    }
    // Spliced rows arrive with no height, and the list forgets every height when its width changes, its first layout
    // included, so each sync gives every row without one the estimate, measured rows keeping theirs as their hint.
    let _ = self.state.clone().with_uniform_item_height(px(ROW_ESTIMATE));
    self.rows = Rc::new(rows);
  }
}

// A chapter's written needs drawn as a round draws its findings: a `needs` line over one line per need, marked met,
// held for the user or still to come, folded to one met line once every need has passed.
fn need_rows(chapters: &[ChapterLine], needs: &[String]) -> Vec<Step> {
  let states: Vec<Label> = needs.iter().map(|need| parse::need_state(chapters, need)).collect();
  let named = |need: &String| match need.strip_prefix("id:") {
    Some(id) => String::from(id),
    None => {
      let heads = |chapter: &ChapterLine| chapter.group.as_ref().filter(|(number, _, _)| number.to_string() == *need).map(|(_, label, _)| label.clone());
      let label = chapters.iter().find_map(heads);
      label.map_or_else(|| need.clone(), |label| format!("{} {}", need, label))
    }
  };
  if needs.is_empty() {
    return Vec::new();
  }
  if states.iter().all(|state| *state == Label::Passed) {
    let met: Vec<&str> = needs.iter().map(|need| need.strip_prefix("id:").unwrap_or(need)).collect();
    return vec![Step {
      label: StepLabel::Fixed,
      goal: format!("needs {}", met.join(", ")),
    }];
  }
  let mut rows = vec![Step {
    label: StepLabel::Round,
    goal: String::from("needs"),
  }];
  let paired = needs.iter().zip(states);
  for (need, state) in paired {
    let row = match state {
      Label::Passed => Step { label: StepLabel::Fixed, goal: named(need) },
      Label::Held => Step {
        label: StepLabel::Waiting,
        goal: format!("{}, held for you", named(need)),
      },
      _ => Step { label: StepLabel::Open, goal: named(need) },
    };
    rows.push(row);
  }
  rows
}

// Whether every step of the milestone starting at `from`'s first line, up to the next milestone, passed or was dropped.
pub(crate) fn milestone_done(from: &[ChapterLine]) -> bool {
  let end = from.iter().skip(1).position(|line| line.milestone.is_some()).map_or(from.len(), |at| at + 1);
  from[..end].iter().all(|line| matches!(line.label, Label::Passed | Label::Dropped))
}

// `buttons` names each step with sign-off buttons and the request title they carry, as a drop request's.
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
      };
      rows.push(ListRow::Header(header));
      rows.extend(need_rows(chapters, &chapter.needs).into_iter().map(ListRow::Need));
    }
    let Some((number, title)) = buttons.iter().find(|(number, _)| *number == chapter.number) else {
      rows.push(ListRow::Step(chapter.clone()));
      rows.extend(details(chapter));
      continue;
    };
    // A titled request, as a drop's, draws its step as held, naming what it decides under its buttons.
    if let Some(title) = title {
      let asked = Step {
        label: StepLabel::Asked,
        goal: title.clone(),
      };
      let mut shown = chapter.clone();
      shown.label = Label::Held;
      shown.steps = vec![asked.clone()];
      rows.extend([ListRow::Step(shown), ListRow::Buttons(*number), ListRow::Detail(asked)]);
      continue;
    }
    rows.extend([ListRow::Step(chapter.clone()), ListRow::Buttons(*number)]);
    rows.extend(details(chapter));
  }
  rows
}

// The lines under a step's row, each round heading carrying its own round's tokens, and a heading of its own for a
// round that reported tokens but kept no findings, placed in round order.
fn details(chapter: &ChapterLine) -> Vec<ListRow> {
  let heading = |round: usize| Step {
    label: StepLabel::Round,
    goal: format!("round {}", round),
  };
  let numbered = |step: &Step| step.goal.strip_prefix("round ").and_then(|round| round.parse::<usize>().ok());
  let headed: Vec<usize> = chapter.steps.iter().filter(|step| step.label == StepLabel::Round).filter_map(numbered).collect();
  let mut unheaded = chapter.tokens.iter().filter(|(round, _)| !headed.contains(round)).peekable();
  let mut rows = Vec::new();
  for step in &chapter.steps {
    if step.label != StepLabel::Round {
      rows.push(ListRow::Detail(step.clone()));
      continue;
    }
    let round = numbered(step).unwrap_or(usize::MAX);
    while let Some((earlier, counts)) = unheaded.next_if(|(earlier, _)| *earlier < round) {
      rows.push(ListRow::Round(heading(*earlier), Some(*counts)));
    }
    rows.push(ListRow::Round(step.clone(), parse::round_tokens(chapter, &step.goal)));
  }
  rows.extend(unheaded.map(|(round, counts)| ListRow::Round(heading(*round), Some(*counts))));
  rows
}

// The next move in placing item `target`: reveal it so the list lays it out, or, once measured at `top` below the
// view's top and `height` tall, the shift that centers it in a view `view` tall.
#[derive(Debug, PartialEq)]
pub(crate) enum Placing {
  Reveal(usize),
  Shift(f32),
}

pub(crate) fn placing(target: usize, measured: Option<(f32, f32)>, view: f32) -> Placing {
  match measured {
    Some((top, height)) => Placing::Shift(centering_shift(top, height, view)),
    None => Placing::Reveal(target),
  }
}

// The item `--show` names: a step's own row, a chapter's header or a milestone's header.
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

// The next move in placing a shown row just below the top fade of a view `view` tall, so the row draws at full strength.
pub(crate) fn showing(target: usize, measured: Option<(f32, f32)>, view: f32) -> Placing {
  match measured {
    Some((top, _)) => Placing::Shift(top - fade_height(view)),
    None => Placing::Reveal(target),
  }
}

// Whether a shown row stays where placing it puts it: it is within a pixel of its spot, or the list's scroll is held at
// either end, where no further shift can move it.
pub(crate) fn settled(shift: f32, distance: f32, overflow: f32) -> bool {
  shift.abs() < 1. || distance <= 0. || distance >= overflow
}

// The item a refresh glides to: the active one, unless `--show` placed a row the list keeps.
pub(crate) fn glide_target(placed: bool, active: Option<usize>) -> Option<usize> {
  active.filter(|_| !placed)
}

// How far to scroll down so a row whose top sits `top` below the view's top, `height` tall, centers in a view `view` tall.
pub(crate) fn centering_shift(top: f32, height: f32, view: f32) -> f32 {
  top + height / 2. - view / 2.
}

// Where a measured row sits: its `top` below the view's top and `size` tall, in a view `view` tall, scrolled
// `scrolled` now and coming to rest at `landing`.
pub(crate) struct RowSpot {
  pub(crate) top: f32,
  pub(crate) size: f32,
  pub(crate) view: f32,
  pub(crate) scrolled: f32,
  pub(crate) landing: f32,
}

// Whether the row will sit wholly below the top fade and above the view's foot once the list comes to rest, since a
// glide still running carries a row in view now out of it.
pub(crate) fn shown_at_rest(spot: RowSpot) -> bool {
  let RowSpot { top, size, view, scrolled, landing } = spot;
  let resting = top + scrolled - landing;
  resting >= fade_height(view) && resting + size <= view
}

// The range of `old` a poll replaced and how many items replace it, the rows both share at either end kept, so their
// measured heights stay.
pub(crate) fn changed_range<T: PartialEq>(old: &[T], new: &[T]) -> (Range<usize>, usize) {
  let kept = old.iter().zip(new).take_while(|(was, now)| was == now).count();
  let shorter = old.len().min(new.len()) - kept;
  let tail = old.iter().rev().zip(new.iter().rev()).take(shorter).take_while(|(was, now)| was == now).count();
  (kept..old.len() - tail, new.len() - kept - tail)
}

// The list element over `rows`, drawing each row with `draw` only when the list lays it out.
pub(crate) fn rows_list(state: &ListState, rows: Rc<Vec<ListRow>>, draw: impl Fn(&ListRow) -> AnyElement + 'static) -> List {
  list(state.clone(), move |index, _: &mut Window, _: &mut App| draw(&rows[index]))
}

#[cfg(test)]
pub(crate) mod tests {
  use super::*;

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
    };
    assert_eq!(rows[0], ListRow::Milestone(milestone));
  }

  #[test]
  fn a_milestone_is_done_once_every_step_up_to_the_next_milestone_passed_or_was_dropped() {
    let mut first = chapter(1, Label::Passed, 0);
    first.milestone = Some((1, String::from("Release")));
    let dropped = chapter(2, Label::Dropped, 0);
    let mut next = chapter(3, Label::Locked, 0);
    next.milestone = Some((2, String::from("Next")));

    assert!(milestone_done(&[first, dropped, next]));
  }

  #[test]
  fn a_milestone_with_a_step_not_yet_passed_is_not_done() {
    let mut first = chapter(1, Label::Passed, 0);
    first.milestone = Some((1, String::from("Release")));

    assert!(!milestone_done(&[first, chapter(2, Label::Active, 0)]));
  }

  // A one-step chapter headed `label`, its step `state`, needing `needs`.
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
    })
  }

  fn need(label: StepLabel, goal: &str) -> ListRow {
    ListRow::Need(Step { label, goal: String::from(goal) })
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
  fn a_chapter_whose_entry_writes_needs_lists_them_under_its_header_as_a_round_lists_findings() {
    let met = grouped(1, "Contract", Label::Passed, &[]);
    let held = grouped(2, "Sign-off", Label::Held, &[]);
    let coming = grouped(3, "Fade", Label::Locked, &[]);
    let release = grouped(4, "Release", Label::Locked, &["1", "2", "3"]);
    let chapters = [met, held, coming, release.clone()];

    let rows = list_rows(&chapters, &[(20, None)]);

    let at = rows.iter().position(|row| *row == header(&release)).unwrap_or(0);
    let expected = [
      header(&release),
      need(StepLabel::Round, "needs"),
      need(StepLabel::Fixed, "1 Contract"),
      need(StepLabel::Waiting, "2 Sign-off, held for you"),
      need(StepLabel::Open, "3 Fade"),
      ListRow::Step(release.clone()),
    ];
    assert_eq!(rows[at..], expected[..]);
  }

  #[test]
  fn a_chapter_whose_needs_have_all_passed_folds_them_to_one_line() {
    let first = grouped(1, "Contract", Label::Passed, &[]);
    let second = grouped(2, "Sign-off", Label::Passed, &[]);
    let release = grouped(3, "Release", Label::Active, &["1", "2"]);

    let rows = list_rows(&[first, second, release.clone()], &[]);

    let at = rows.iter().position(|row| *row == header(&release)).unwrap_or(0);
    assert_eq!(rows[at..], [header(&release), need(StepLabel::Fixed, "needs 1, 2"), ListRow::Step(release.clone())][..]);
  }

  #[test]
  fn a_chapter_with_implicit_needs_lists_none() {
    let first = grouped(1, "Contract", Label::Passed, &[]);
    let second = grouped(2, "Release", Label::Active, &[]);

    let rows = list_rows(&[first, second.clone()], &[]);

    let at = rows.iter().position(|row| *row == header(&second)).unwrap_or(0);
    assert_eq!(rows[at..], [header(&second), ListRow::Step(second.clone())][..]);
  }

  #[test]
  fn a_need_on_steps_before_any_chapter_reads_as_its_written_id() {
    let setup = chapter(1, Label::Passed, 0);
    let release = grouped(2, "Release", Label::Locked, &["id:setup", "id:setup"]);

    let rows = list_rows(&[setup, release.clone()], &[]);

    let at = rows.iter().position(|row| *row == header(&release)).unwrap_or(0);
    assert_eq!(rows[at..], [header(&release), need(StepLabel::Fixed, "needs setup, setup"), ListRow::Step(release.clone())][..]);
  }

  #[test]
  fn a_held_step_s_buttons_are_found_as_their_own_item_after_its_row() {
    let rows = list_rows(&[chapter(1, Label::Passed, 0), chapter(2, Label::Held, 1)], &[(2, None)]);

    assert_eq!(buttons_item(&rows, 2), Some(2));
    assert_eq!(buttons_item(&rows, 1), None);
  }

  #[test]
  fn a_held_step_s_buttons_follow_its_row_before_its_findings() {
    let held = chapter(1, Label::Held, 1);

    let rows = list_rows(std::slice::from_ref(&held), &[(1, None)]);

    assert_eq!(rows, vec![ListRow::Step(held.clone()), ListRow::Buttons(1), ListRow::Detail(held.steps[0].clone())]);
  }

  #[test]
  fn a_titled_request_keeps_its_step_s_own_row_then_its_buttons_then_its_title() {
    let held = chapter(1, Label::Active, 1);

    let rows = list_rows(std::slice::from_ref(&held), &[(1, Some(String::from("drop plan asked: stale")))]);

    let asked = Step {
      label: StepLabel::Asked,
      goal: String::from("drop plan asked: stale"),
    };
    let mut shown = held.clone();
    shown.label = Label::Held;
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
}

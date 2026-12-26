use crate::list_rows;
use crate::list_rows::ListRow;
use crate::parse;
use crate::parse::{ChapterLine, Label, StepLabel, View};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Toward {
  Up,
  Down,
}

pub(crate) fn centered_index(chapters: &[ChapterLine]) -> Option<usize> {
  let active = parse::active_place(chapters);
  let unreached = chapters.iter().position(|chapter| chapter.label == Label::Locked);
  active.or(unreached).or(chapters.len().checked_sub(1))
}

/// Where the work was when the rows were made: its step, its row, and how many rows there are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Work {
  pub(crate) step: usize,
  pub(crate) row: usize,
  pub(crate) rows: usize,
}

pub(crate) fn work(chapters: &[ChapterLine], rows: &[ListRow]) -> Option<Work> {
  let index = centered_index(chapters)?;
  Some(Work {
    step: chapters[index].number,
    row: worked_on(rows, index),
    rows: rows.len(),
  })
}

/// Whether the same step of the same saga has its work in another row, or has other rows around it.
pub(crate) fn work_moved<T: PartialEq>(before: Option<&(T, Work)>, after: Option<&(T, Work)>) -> bool {
  before.zip(after).is_some_and(|((saga, was), (shown, now))| saga == shown && was.step == now.step && was != now)
}

/// The row of a step where its work is: the buttons that ask the user, else the fix under way, else its last row.
pub(crate) fn worked_on(rows: &[ListRow], index: usize) -> usize {
  let step = row_of(rows, index);
  let under: Vec<&ListRow> = rows.iter().skip(step + 1).take_while(|row| !row.heads()).collect();
  let now = under.iter().position(|row| match row {
    ListRow::Buttons(_) => true,
    ListRow::Detail(fix) => fix.label == StepLabel::Active,
    _ => false,
  });
  now.map_or(step + under.len(), |at| step + 1 + at)
}

pub(crate) fn row_of(rows: &[ListRow], index: usize) -> usize {
  let mut steps = rows.iter().enumerate().filter(|(_, row)| matches!(row, ListRow::Step(_)));
  steps.nth(index).map_or(0, |(item, _)| item)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Move {
  Jump,
  Glide,
  /// The same step has other rows, so only a list that rests on it goes along.
  Follow,
  /// The list got another height, from the window or from the band under it, so only a list that rests on the step is placed again.
  Resize,
}

pub(crate) fn placement(before: Option<&View>, after: &View) -> Option<Move> {
  let Some(before) = before else { return Some(Move::Jump) };
  if parse::restarted(before, after) {
    return Some(Move::Jump);
  }
  let View::Saga { status, state, .. } = after else { return None };
  let View::Saga { status: was, state: was_state, .. } = before else { return Some(Move::Jump) };
  let (complete, was_complete) = (state.complete(), was_state.complete());
  let another = complete != was_complete || parse::active_number(status, complete) != parse::active_number(was, was_complete);
  another.then_some(Move::Glide)
}

pub(crate) fn pill_label(chapters: &[ChapterLine]) -> Option<String> {
  let index = centered_index(chapters)?;
  let chapter = &chapters[index];
  let named = match chapter.label {
    Label::Active | Label::Waiting => "Active step",
    _ => "Step",
  };
  Some(format!("{} {}", named, chapter.number))
}

pub(crate) fn first_waiting(chapters: &[ChapterLine]) -> Option<usize> {
  chapters.iter().position(|chapter| chapter.label == Label::Waiting)
}

pub(crate) fn list_pill(lazy: &list_rows::LazyList, chapters: &[ChapterLine]) -> Option<Toward> {
  let view = lazy.scroll.view();
  let height = f32::from(view.size.height);
  let target = centered_index(chapters).map(|index| worked_on(&lazy.rows, index)).filter(|_| height > 0. && !lazy.from_top)?;
  let measured = lazy.scroll.item(target).map(|row| (f32::from(row.top() - view.top()), f32::from(row.size.height)));
  pill_toward(target, measured, height, first_shown(lazy.state.logical_scroll_top().item_ix, lazy.rows.len()))
}

pub(crate) fn first_shown(top_item: usize, items: usize) -> Option<usize> {
  Some(top_item).filter(|&top| top < items)
}

pub(crate) fn pill_toward(target: usize, measured: Option<(f32, f32)>, view_height: f32, first_shown: Option<usize>) -> Option<Toward> {
  let above = match measured {
    Some((top, _)) if top < 0. => true,
    Some(_) => false,
    None => target < first_shown?,
  };
  if let Some((top, height)) = measured
    && top + height > 0.
    && top < view_height
  {
    return None;
  }
  Some(if above { Toward::Up } else { Toward::Down })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

  fn numbered(number: usize, label: Label) -> ChapterLine {
    ChapterLine { number, ..fixtures::chapter(label, 0) }
  }

  fn under(label: StepLabel) -> ListRow {
    ListRow::Detail(crate::parse::Step { label, title: String::from("a line") })
  }

  #[test]
  fn a_step_s_work_is_at_its_buttons_then_at_the_fix_under_way_then_at_its_last_row() {
    let steps = [ListRow::Step(numbered(1, Label::Active)), ListRow::Step(numbered(2, Label::Locked))];
    let cases = [
      ("nothing under it", vec![], 0),
      ("findings", vec![under(StepLabel::Open), under(StepLabel::Open)], 2),
      ("a fix under way", vec![under(StepLabel::Done), under(StepLabel::Active), under(StepLabel::Locked)], 2),
      ("the user is asked", vec![ListRow::Buttons(1), under(StepLabel::Open), under(StepLabel::Active)], 1),
    ];

    for (name, rows, expected) in cases {
      let rows = [&steps[..1], &rows, &steps[1..]].concat();
      assert_eq!(worked_on(&rows, 0), expected, "{}", name);
    }
  }

  #[test]
  fn the_pill_names_the_active_step() {
    let chapters = [numbered(10, Label::Passed), numbered(11, Label::Active), numbered(12, Label::Locked)];

    assert_eq!(pill_label(&chapters), Some(String::from("Active step 11")));
    assert_eq!(pill_label(&[numbered(4, Label::Waiting)]), Some(String::from("Active step 4")));
  }

  #[test]
  fn with_no_active_step_the_pill_names_the_last_step() {
    let chapters = [numbered(1, Label::Passed), numbered(2, Label::Passed)];

    assert_eq!(pill_label(&chapters), Some(String::from("Step 2")));
  }

  #[test]
  fn a_saga_with_no_steps_shows_no_pill() {
    assert_eq!(pill_label(&[]), None);
  }

  #[test]
  fn a_row_with_any_part_in_the_view_shows_no_pill() {
    assert_eq!(pill_toward(5, Some((-20., 30.)), 400., Some(3)), None);
    assert_eq!(pill_toward(5, Some((390., 30.)), 400., Some(3)), None);
  }

  #[test]
  fn a_measured_row_wholly_above_the_view_points_up_and_wholly_below_points_down() {
    assert_eq!(pill_toward(5, Some((-30., 30.)), 400., Some(3)), Some(Toward::Up));
    assert_eq!(pill_toward(5, Some((400., 30.)), 400., Some(3)), Some(Toward::Down));
  }

  #[test]
  fn an_unmeasured_row_of_a_list_resting_at_its_end_shows_no_pill() {
    assert_eq!(pill_toward(0, None, 217., first_shown(1, 1)), None);
  }

  #[test]
  fn an_unmeasured_row_points_by_its_item_against_the_first_shown() {
    assert_eq!(pill_toward(2, None, 400., Some(3)), Some(Toward::Up));
    assert_eq!(pill_toward(40, None, 400., Some(3)), Some(Toward::Down));
  }

  #[test]
  fn a_waiting_toast_glides_to_the_step_waiting_on_the_user() {
    let chapters = [numbered(1, Label::Passed), numbered(2, Label::Waiting), numbered(3, Label::Locked)];

    assert_eq!(first_waiting(&chapters), Some(1));
  }

  #[test]
  fn a_saga_with_no_step_waiting_has_nothing_to_glide_to() {
    let chapters = [numbered(1, Label::Passed), numbered(2, Label::Active)];

    assert_eq!(first_waiting(&chapters), None);
  }
}

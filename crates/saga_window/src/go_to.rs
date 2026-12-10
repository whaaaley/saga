use crate::parse::{ChapterLine, Label};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Toward {
  Up,
  Down,
}

// What the pill names: the active step, else the first held one, else the last step, the row the list centers.
pub(crate) fn pill_label(chapters: &[ChapterLine]) -> Option<String> {
  let index = crate::centered_index(chapters)?;
  let chapter = &chapters[index];
  let named = match chapter.label {
    Label::Active => "Active step",
    Label::Held => "Held step",
    _ => "Step",
  };
  Some(format!("{} {}", named, chapter.number))
}

// The first held step, the one a waiting toast's click glides the list to so its Accept and Reject are in view.
pub(crate) fn first_held(chapters: &[ChapterLine]) -> Option<usize> {
  chapters.iter().position(|chapter| chapter.label == Label::Held)
}

// The first item the list shows, from its logical top: the item there, or none once the top sits past the last item, as
// a bottom-aligned list rests before any scroll, when no row reports its bounds.
pub(crate) fn first_shown(top_item: usize, items: usize) -> Option<usize> {
  Some(top_item).filter(|&top| top < items)
}

// Which way the centered row lies while no part of it is in the view, from its top and height measured against the
// view's top, or, before it is laid out, from its item against the first item shown; none while any of it shows.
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

  #[test]
  fn the_pill_names_the_active_step() {
    let chapters = [numbered(10, Label::Passed), numbered(11, Label::Active), numbered(12, Label::Locked)];

    assert_eq!(pill_label(&chapters), Some(String::from("Active step 11")));
  }

  #[test]
  fn with_no_active_step_the_pill_names_the_first_held_step() {
    let chapters = [numbered(3, Label::Passed), numbered(4, Label::Held), numbered(5, Label::Held)];

    assert_eq!(pill_label(&chapters), Some(String::from("Held step 4")));
  }

  #[test]
  fn with_no_active_or_held_step_the_pill_names_the_last_step() {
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
  fn a_waiting_toast_glides_to_the_first_held_step_even_with_a_step_active() {
    let chapters = [numbered(1, Label::Passed), numbered(2, Label::Held), numbered(3, Label::Active), numbered(4, Label::Held)];

    assert_eq!(first_held(&chapters), Some(1));
  }

  #[test]
  fn a_saga_with_no_held_step_has_nothing_to_glide_to() {
    let chapters = [numbered(1, Label::Passed), numbered(2, Label::Active)];

    assert_eq!(first_held(&chapters), None);
  }
}

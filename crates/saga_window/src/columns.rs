use crate::style::{ICON_SIZE, SANS_FAMILY};
use gpui::{App, FontWeight, font, px};

// The list's and band's columns, each as wide as the widest text it holds this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Columns {
  pub(crate) number: f32,
  pub(crate) key: f32,
  pub(crate) mark: f32,
}

// The gap between a gate's mark and its word, as `gap_1` sets it.
pub(crate) const MARK_GAP: f32 = 4.;

// The width the widest of `texts` takes, rounded up to a whole pixel so no text in the column wraps.
pub(crate) fn widest(texts: impl IntoIterator<Item = String>, width: &dyn Fn(&str) -> f32) -> f32 {
  texts.into_iter().map(|text| width(&text)).fold(0., f32::max).ceil()
}

// A gate column holds its mark and its word, so it is the mark's box, the gap, and the widest word.
pub(crate) fn mark_column(word: f32) -> f32 {
  if word == 0. {
    return ICON_SIZE;
  }
  ICON_SIZE + MARK_GAP + word
}

// How wide `text` draws in Inter at `size` and `weight`, summing each character's advance.
pub(crate) fn measure(cx: &App, text: &str, size: f32, weight: FontWeight) -> f32 {
  let system = cx.text_system();
  let mut face = font(SANS_FAMILY);
  face.weight = weight;
  let id = system.resolve_font(&face);
  text.chars().filter_map(|ch| system.advance(id, px(size), ch).ok()).map(|advance| f32::from(advance.width)).sum()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_column_is_as_wide_as_its_widest_text() {
    let width = |text: &str| text.len() as f32 * 8.5;

    assert_eq!(widest([String::from("9"), String::from("1443"), String::from("12")], &width), 34.);
  }

  #[test]
  fn a_column_rounds_its_width_up_to_a_whole_pixel() {
    assert_eq!(widest([String::from("ab")], &|_| 16.2), 17.);
  }

  #[test]
  fn a_gate_column_holds_its_mark_the_gap_and_its_widest_word() {
    assert_eq!(mark_column(90.), ICON_SIZE + MARK_GAP + 90.);
  }

  #[test]
  fn a_gate_column_with_no_word_holds_its_mark_alone() {
    assert_eq!(mark_column(0.), ICON_SIZE);
  }

  #[gpui::test]
  fn a_wider_number_measures_wider(cx: &mut gpui::TestAppContext) {
    let (one, four) = cx.update(|cx| (measure(cx, "1", 14., FontWeight::SEMIBOLD), measure(cx, "1443", 14., FontWeight::SEMIBOLD)));

    assert!(four > one);
  }
}

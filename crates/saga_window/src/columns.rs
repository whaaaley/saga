use crate::parse;
use crate::parse::ChapterLine;
use crate::style::{ICON_SIZE, SANS_FAMILY};
use gpui::{App, FontWeight, font, px};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Columns {
  pub(crate) list: f32,
  pub(crate) narrow: bool,
  pub(crate) number: f32,
  pub(crate) key: f32,
  pub(crate) mark: f32,
}

pub(crate) const MARK_GAP: f32 = 4.;

pub(crate) const NARROW_WINDOW: f32 = 720.;

pub(crate) const NARROW_LIST: f32 = 600.;

pub(crate) fn narrow(window: f32, list: f32) -> bool {
  window < NARROW_WINDOW || list < NARROW_LIST
}

pub(crate) fn widest(texts: impl IntoIterator<Item = String>, width: &dyn Fn(&str) -> f32) -> f32 {
  texts.into_iter().map(|text| width(&text)).fold(0., f32::max).ceil()
}

pub(crate) fn mark_column(word: f32) -> f32 {
  if word == 0. {
    return ICON_SIZE;
  }
  ICON_SIZE + MARK_GAP + word
}

pub(crate) fn measure(cx: &App, text: &str, size: f32, weight: FontWeight) -> f32 {
  let system = cx.text_system();
  let mut face = font(SANS_FAMILY);
  face.weight = weight;
  let id = system.resolve_font(&face);
  text.chars().filter_map(|ch| system.advance(id, px(size), ch).ok()).map(|advance| f32::from(advance.width)).sum()
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Widths {
  pub(crate) window: f32,
  pub(crate) list: f32,
}

impl Columns {
  pub(crate) fn within(self, widths: Widths) -> Columns {
    Columns {
      list: widths.list,
      narrow: narrow(widths.window, widths.list),
      ..self
    }
  }
}

pub(crate) fn list_columns(cx: &App, chapters: &[ChapterLine], widths: Widths) -> Columns {
  let numbers = chapters.iter().map(|chapter| chapter.number.to_string());
  let words = chapters.iter().filter_map(|chapter| chapter.mark).map(|mark| String::from(parse::mark_word(mark)));
  Columns {
    list: widths.list,
    narrow: narrow(widths.window, widths.list),
    number: widest(numbers, &|text| measure(cx, text, 14., FontWeight::SEMIBOLD)),
    key: 0.,
    mark: mark_column(widest(words, &|text| measure(cx, text, 12., FontWeight::NORMAL))),
  }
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

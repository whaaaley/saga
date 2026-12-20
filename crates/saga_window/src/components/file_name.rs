use gpui::{App, Bounds, Div, ParentElement, Pixels, SharedString, Styled, TextAlign, Window, canvas, div};

const DOTS: &str = "…";

fn cut_at(name: &str, room: f32, dots: f32, x_at: impl Fn(usize) -> f32) -> Option<(usize, usize)> {
  let whole = x_at(name.len());
  if whole <= room {
    return None;
  }
  let side = ((room - dots) / 2.).max(0.);
  let edges = || name.char_indices().map(|(index, _)| index).chain([name.len()]);
  let front = edges().take_while(|index| x_at(*index) <= side).last().unwrap_or(0);
  let back = edges().find(|index| whole - x_at(*index) <= side).unwrap_or(name.len());
  Some((front, back))
}

fn paint(name: &SharedString, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
  let style = window.text_style();
  let size = style.font_size.to_pixels(window.rem_size());
  let shape = |text: SharedString, window: &Window| {
    let run = style.to_run(text.len());
    window.text_system().shape_line(text, size, &[run], None)
  };
  let whole = shape(name.clone(), window);
  let dots = f32::from(shape(SharedString::from(DOTS), window).width());
  let line = match cut_at(name, f32::from(bounds.size.width), dots, |index| f32::from(whole.x_for_index(index))) {
    Some((front, back)) => shape(SharedString::from(format!("{}{}{}", &name[..front], DOTS, &name[back..])), window),
    None => whole,
  };
  let _ = line.paint(bounds.origin, bounds.size.height, TextAlign::Left, None, window, cx);
}

pub fn cut(name: impl Into<SharedString>) -> Div {
  let name = name.into();
  let drawn = canvas(|_, _, _| (), move |bounds, _, window, cx| paint(&name, bounds, window, cx));
  let height = div().invisible().child(DOTS);
  div().relative().w_full().overflow_hidden().whitespace_nowrap().child(height).child(drawn.absolute().top_0().left_0().size_full())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn shown(name: &str, room: f32) -> String {
    match cut_at(name, room, 10., |index| name[..index].chars().count() as f32 * 10.) {
      Some((front, back)) => format!("{}{}{}", &name[..front], DOTS, &name[back..]),
      None => String::from(name),
    }
  }

  #[test]
  fn a_long_name_keeps_as_much_of_its_start_as_of_its_end_around_the_dots() {
    assert_eq!(shown("abcdefghijklmnop.png", 110.), "abcde…p.png");
    assert_eq!(shown("abcdefghijklmnop.png", 119.), "abcde…p.png");
    assert_eq!(shown("ééééééééé.png", 70.), "ééé…png");
  }

  #[test]
  fn a_name_that_fits_is_left_whole_and_one_with_no_room_is_its_dots() {
    assert_eq!((shown("short.png", 90.), shown("short.png", 5.)), (String::from("short.png"), String::from(DOTS)));
  }
}

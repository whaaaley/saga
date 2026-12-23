use crate::animation;
use crate::components::moving;
use crate::style::SHINE;
use gpui::{AnyElement, IntoElement, ParentElement, Rgba, Styled, StyledText, TextAlign, TextRun, TextStyle, div, px, rgb, transparent_black};
use std::rc::Rc;

fn lit(text: &str, base: Rgba, step: f64, opacity: f32, style: &TextStyle) -> Vec<TextRun> {
  let run = |(index, letter): (usize, char)| {
    let level = animation::shine_level(step, index, text.len());
    let color: gpui::Hsla = base.blend(Rgba { a: level, ..rgb(SHINE) }).into();
    TextRun {
      color: color.opacity(opacity),
      ..style.to_run(letter.len_utf8())
    }
  };
  text.char_indices().map(run).collect()
}

pub fn shine(text: String, base: Rgba, running: bool) -> AnyElement {
  if !running {
    return StyledText::new(text).into_any_element();
  }
  let shown = text.clone();
  let draw: moving::Draw = Rc::new(move |bounds, style, opacity, window, cx| {
    let runs = lit(&shown, base, animation::animation_step(), opacity, style);
    let size = style.font_size.to_pixels(window.rem_size());
    let height = style.line_height_in_pixels(window.rem_size());
    let lines = window.text_system().shape_text(shown.clone().into(), size, &runs, Some(bounds.size.width + px(1.)), None).unwrap_or_default();
    let mut origin = bounds.origin;
    for line in lines {
      let _ = line.paint(origin, height, TextAlign::Left, Some(bounds), window, cx);
      origin.y += line.size(height).height;
    }
  });
  let room = div().text_color(transparent_black()).child(StyledText::new(text));
  div().relative().child(room).child(moving::mark(draw).absolute().top_0().left_0().size_full()).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::style::MUTED;
  use gpui::{AvailableSpace, InteractiveElement, TestAppContext, point, size};

  #[test]
  fn the_shine_lights_the_letters_near_its_center_and_leaves_the_rest_in_the_base_color() {
    let runs = lit("agent review gate", rgb(MUTED), 9., 1., &TextStyle::default());
    let base: gpui::Hsla = rgb(MUTED).into();

    assert_eq!(runs.len(), 17);
    assert_ne!(runs[7].color, base);
    assert_eq!(runs[0].color, base);
  }

  #[test]
  fn a_dimmed_shine_dims_every_letter() {
    let runs = lit("gate", rgb(MUTED), 2., 0.5, &TextStyle::default());

    assert!(runs.iter().all(|run| run.color.a == 0.5), "{:?}", runs);
  }

  #[gpui::test]
  fn a_shining_text_takes_the_room_of_the_same_text_at_rest(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let mut room = |running: bool| {
      let drawn = |_: &mut gpui::Window, _: &mut gpui::App| div().flex().child(div().debug_selector(|| String::from("text")).child(shine(String::from("Running. Lines stream in"), rgb(MUTED), running)));
      cx.draw(point(px(0.), px(0.)), size(AvailableSpace::Definite(px(90.)), AvailableSpace::MinContent), drawn);
      cx.debug_bounds("text").map(|bounds| bounds.size)
    };

    assert_eq!(room(true), room(false));
  }
}

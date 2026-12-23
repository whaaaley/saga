use crate::components::moving;
use gpui::Rgba;

use gpui::{Div, ParentElement, Styled, div, linear_color_stop, linear_gradient, px};

pub const FADE_SHARE: f32 = 0.25;

pub fn fade_height(view: f32) -> f32 {
  view * FADE_SHARE
}
const FADE_DISTANCE: f32 = 48.;

pub fn fade_box(scrolled: f32, background: Rgba, height: f32) -> Option<(f32, Rgba)> {
  let strength = (scrolled / FADE_DISTANCE).clamp(0., 1.);
  if strength <= 0. {
    return None;
  }
  Some((height, Rgba { a: background.a * strength, ..background }))
}

pub fn scroll_fade(area: Div, scrolled: f32, background: Rgba, height: f32) -> Div {
  let wrapper = div().relative().flex().flex_col().min_h(px(0.)).overflow_hidden().child(area.flex_1().min_h(px(0.)));
  let Some((height, shown)) = fade_box(scrolled, background, height) else { return wrapper };
  let clear = Rgba { a: 0., ..background };
  let gradient = linear_gradient(180., linear_color_stop(shown, 0.), linear_color_stop(clear, 1.));
  let cover = moving::fading_cover(shown.a);
  wrapper.child(div().absolute().top_0().left_0().right_0().h(px(height)).bg(gradient).child(cover))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::style::PANEL;
  use gpui::rgb;

  #[test]
  fn the_gradient_covers_a_quarter_of_the_list_s_view() {
    assert_eq!(fade_height(560.), 560. * FADE_SHARE);
  }

  #[test]
  fn an_area_at_its_top_draws_no_gradient() {
    assert!(fade_box(0., rgb(PANEL), 140.).is_none());
  }

  #[test]
  fn an_area_scrolled_down_draws_one_box_as_tall_as_asked() {
    let (height, top) = fade_box(200., rgb(PANEL), 140.).unwrap();

    assert_eq!(height, 140.);
    assert_eq!(top, rgb(PANEL));
  }

  #[test]
  fn an_area_part_way_back_to_its_top_draws_the_box_fainter_at_the_same_height() {
    let (height, top) = fade_box(12., rgb(PANEL), 140.).unwrap();

    assert_eq!(height, 140.);
    assert!(top.a > 0. && top.a < 1.);
  }
}

use gpui::Rgba;

use gpui::{Div, ParentElement, Styled, div, linear_color_stop, linear_gradient, px};

// How tall the gradient over the top of a scroll area is, the same over every area whatever its height.
pub const FADE_HEIGHT: f32 = 64.;
// How far the content scrolls before the gradient shows in full, so it fades out over the last of the way back to the top.
const FADE_DISTANCE: f32 = 48.;

// The gradient box over a scroll area scrolled down by `scrolled`: its height and its top color, or none at the top.
pub fn fade_box(scrolled: f32, background: Rgba) -> Option<(f32, Rgba)> {
  let strength = (scrolled / FADE_DISTANCE).clamp(0., 1.);
  if strength <= 0. {
    return None;
  }
  Some((FADE_HEIGHT, Rgba { a: background.a * strength, ..background }))
}

// Lays the gradient box over the top of `area`, a scroll area scrolled down by `scrolled`, in `background`.
pub fn scroll_fade(area: Div, scrolled: f32, background: Rgba) -> Div {
  let wrapper = div().relative().flex().flex_col().min_h(px(0.)).overflow_hidden().child(area.flex_1().min_h(px(0.)));
  let Some((height, shown)) = fade_box(scrolled, background) else { return wrapper };
  let clear = Rgba { a: 0., ..background };
  let gradient = linear_gradient(180., linear_color_stop(shown, 0.), linear_color_stop(clear, 1.));
  wrapper.child(div().absolute().top_0().left_0().right_0().h(px(height)).bg(gradient))
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::rgb;

  #[test]
  fn an_area_at_its_top_draws_no_gradient() {
    assert!(fade_box(0., rgb(0x0c0f11)).is_none());
  }

  #[test]
  fn an_area_scrolled_down_draws_one_box_fade_height_tall() {
    let (height, top) = fade_box(200., rgb(0x0c0f11)).unwrap();

    assert_eq!(height, FADE_HEIGHT);
    assert_eq!(top, rgb(0x0c0f11));
  }

  #[test]
  fn an_area_part_way_back_to_its_top_draws_the_box_fainter_at_the_same_height() {
    let (height, top) = fade_box(12., rgb(0x0c0f11)).unwrap();

    assert_eq!(height, FADE_HEIGHT);
    assert!(top.a > 0. && top.a < 1.);
  }
}

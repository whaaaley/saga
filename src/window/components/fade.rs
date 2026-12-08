use gpui::{Div, InteractiveElement, IntoElement, ParentElement, Rgba, SharedString, Styled, div, linear_color_stop, linear_gradient, px};

// How far before its edge cut text starts to fade.
const FADE_WIDTH: f32 = 48.;

// The color behind cut text, and the color a hovered group gives it.
pub struct Fill {
  pub background: Rgba,
  pub hovered: Option<(SharedString, Rgba)>,
}

fn gradient(color: Rgba) -> gpui::Background {
  linear_gradient(90., linear_color_stop(Rgba { a: 0., ..color }, 0.), linear_color_stop(color, 1.))
}

// Text on one line that trails off into a fade at its edge instead of an ellipsis. The fade covers padding the text
// does not reach unless it is cut, so text that fits shows whole.
pub fn trailing(content: impl IntoElement, fill: Fill) -> Div {
  let mut fade = div().absolute().top_0().bottom_0().right_0().w(px(FADE_WIDTH)).bg(gradient(fill.background));
  if let Some((group, color)) = fill.hovered {
    fade = fade.group_hover(group, move |style| style.bg(gradient(color)));
  }
  div().relative().min_w(px(0.)).overflow_hidden().whitespace_nowrap().pr(px(FADE_WIDTH)).child(content).child(fade)
}

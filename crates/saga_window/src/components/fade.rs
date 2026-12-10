use gpui::{
  AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, Rgba, SharedString, Styled, Window, div, linear_color_stop, linear_gradient, px,
};
use std::cell::Cell;
use std::panic::Location;
use std::rc::Rc;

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

// An element painted only once its text is found cut, which layout settles before any paint.
struct Gate {
  fade: AnyElement,
  cut: Rc<Cell<bool>>,
}

impl IntoElement for Gate {
  type Element = Self;

  fn into_element(self) -> Self {
    self
  }
}

impl Element for Gate {
  type RequestLayoutState = ();
  type PrepaintState = ();

  fn id(&self) -> Option<ElementId> {
    None
  }

  fn source_location(&self) -> Option<&'static Location<'static>> {
    None
  }

  fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
    (self.fade.request_layout(window, cx), ())
  }

  fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
    self.fade.prepaint(window, cx);
  }

  fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
    if self.cut.get() {
      self.fade.paint(window, cx);
    }
  }
}

// Text on one line that trails off into a fade at its edge instead of an ellipsis, the fade drawn only when the text runs
// past its box, so text that fits shows whole.
pub fn trailing(content: impl IntoElement, fill: Fill) -> Div {
  let mut fade = div().absolute().top_0().bottom_0().right_0().w(px(FADE_WIDTH)).bg(gradient(fill.background));
  if let Some((group, color)) = fill.hovered {
    fade = fade.group_hover(group, move |style| style.bg(gradient(color)));
  }
  let cut = Rc::new(Cell::new(false));
  let gate = Gate {
    fade: fade.into_any_element(),
    cut: cut.clone(),
  };
  // The text keeps its own width and the fade sits at the box's edge, so the text is cut when it ends past the fade.
  let measure = move |bounds: Vec<Bounds<Pixels>>, _: &mut Window, _: &mut App| {
    if let [text, fade] = bounds[..] {
      cut.set(text.right() > fade.right());
    }
  };
  let text = div().flex_none().child(content);
  div().relative().flex().min_w(px(0.)).overflow_hidden().whitespace_nowrap().child(text).child(gate).on_children_prepainted(measure)
}

use crate::components::moving;
use gpui::{
  AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, Rgba, SharedString, Styled, Window, div, fill, linear_color_stop, linear_gradient,
  px,
};
use std::cell::Cell;
use std::panic::Location;
use std::rc::Rc;

const FADE_WIDTH: f32 = 48.;

pub struct Fill {
  pub background: Rgba,
  pub hovered: Option<(SharedString, Rgba)>,
}

pub type Shade = Rc<dyn Fn() -> Rgba>;

fn gradient(color: Rgba) -> gpui::Background {
  linear_gradient(90., linear_color_stop(Rgba { a: 0., ..color }, 0.), linear_color_stop(color, 1.))
}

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

fn strip() -> Div {
  div().absolute().top_0().bottom_0().right_0().w(px(FADE_WIDTH))
}

pub fn trailing(content: impl IntoElement, fill: Fill) -> Div {
  let mut fade = strip().bg(gradient(fill.background));
  if let Some((group, color)) = fill.hovered {
    fade = fade.group_hover(group, move |style| style.bg(gradient(color)));
  }
  cut_by(content, fade)
}

pub fn trailing_pulse(content: impl IntoElement, shade: Shade, hovered: Option<(SharedString, Rgba)>) -> Div {
  let draw: moving::Draw = Rc::new(move |bounds, _, opacity, window, _| {
    window.paint_quad(fill(bounds, gradient(Rgba { a: opacity, ..shade() })));
  });
  let mut pulse = div().size_full().child(moving::mark(draw).size_full());
  let mut fade = strip();
  if let Some((group, color)) = hovered {
    pulse = pulse.group_hover(group.clone(), |style| style.invisible());
    fade = fade.group_hover(group, move |style| style.bg(gradient(color)));
  }
  cut_by(content, fade.child(pulse))
}

fn cut_by(content: impl IntoElement, fade: Div) -> Div {
  let cut = Rc::new(Cell::new(false));
  let gate = Gate {
    fade: fade.into_any_element(),
    cut: cut.clone(),
  };
  let measure = move |bounds: Vec<Bounds<Pixels>>, _: &mut Window, _: &mut App| {
    if let [text, fade] = bounds[..] {
      cut.set(text.right() > fade.right());
    }
  };
  let text = div().flex_none().child(content);
  div().relative().flex().min_w(px(0.)).overflow_hidden().whitespace_nowrap().child(text).child(gate).on_children_prepainted(measure)
}

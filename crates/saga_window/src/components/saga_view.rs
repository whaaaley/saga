// A started saga's view: its header, any requests strip, the scrolling list of steps, and the band under it.

use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};

pub fn saga_view(header: impl IntoElement, strip: Option<AnyElement>, list: impl IntoElement, band: impl IntoElement, toasts: Option<AnyElement>) -> AnyElement {
  // The toasts float over the list and band alone, so they never cover the header's buttons or the request strip.
  let below = div().relative().flex_1().min_h(px(0.)).flex().flex_col().child(list).child(band).children(toasts);
  div().flex_1().min_h(px(0.)).flex().flex_col().child(header).children(strip).child(below).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Bounds, Context, Pixels, Render, Window, canvas, point, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  type Placed = Rc<RefCell<Vec<(&'static str, Bounds<Pixels>)>>>;

  fn part(name: &'static str, height: f32, placed: &Placed) -> AnyElement {
    let placed = placed.clone();
    div()
      .h(px(height))
      .w_full()
      .child(canvas(move |bounds, _, _| placed.borrow_mut().push((name, bounds)), |_, _, _, _| {}).size_full())
      .into_any_element()
  }

  #[gpui::test]
  fn a_request_strip_draws_under_the_saga_header_and_above_the_list(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let placed: Placed = Rc::new(RefCell::new(Vec::new()));
    struct Shown(Placed);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let placed = &self.0;
        saga_view(part("header", 40., placed), Some(part("strip", 30., placed)), part("list", 100., placed), part("band", 20., placed), None)
      }
    }
    let view = placed.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(300.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let placed = placed.borrow();
    let top = |name: &str| placed.iter().find(|(part, _)| *part == name).map(|(_, bounds)| bounds.top()).unwrap_or_default();
    let bottom = |name: &str| placed.iter().find(|(part, _)| *part == name).map(|(_, bounds)| bounds.bottom()).unwrap_or_default();

    assert!(top("strip") >= bottom("header"), "{:?}", placed);
    assert!(top("list") >= bottom("strip"), "{:?}", placed);
  }

  #[gpui::test]
  fn toasts_start_below_a_header_holding_buttons_and_the_strip(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let placed: Placed = Rc::new(RefCell::new(Vec::new()));
    struct Shown(Placed);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let placed = &self.0;
        let toasts = div().absolute().top(px(0.)).child(part("toasts", 50., placed)).into_any_element();
        saga_view(part("header", 150., placed), Some(part("strip", 30., placed)), part("list", 100., placed), part("band", 20., placed), Some(toasts))
      }
    }
    let view = placed.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(400.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let placed = placed.borrow();
    let top = |name: &str| placed.iter().find(|(part, _)| *part == name).map(|(_, bounds)| bounds.top()).unwrap_or_default();
    let bottom = |name: &str| placed.iter().find(|(part, _)| *part == name).map(|(_, bounds)| bounds.bottom()).unwrap_or_default();

    assert!(top("toasts") >= bottom("strip"), "{:?}", placed);
  }
}

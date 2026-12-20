use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};

pub fn saga_view(header: impl IntoElement, strip: Option<AnyElement>, list: impl IntoElement, band: impl IntoElement, toasts: Option<AnyElement>) -> AnyElement {
  let area = div().relative().flex_1().min_h(px(0.)).overflow_hidden().flex().flex_col().child(list).children(toasts);
  div().flex_1().min_h(px(0.)).flex().flex_col().child(header).child(area).children(strip).child(band).into_any_element()
}

pub fn plain_view(body: AnyElement, strip: Option<AnyElement>, toasts: Option<AnyElement>) -> AnyElement {
  let body = div().relative().flex_1().min_h(px(0.)).overflow_hidden().flex().flex_col().child(body).children(toasts);
  div().flex_1().min_h(px(0.)).flex().flex_col().child(body).children(strip).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Bounds, Context, Pixels, Render, Window, canvas, point, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  type Placed = Rc<RefCell<Vec<(&'static str, Bounds<Pixels>)>>>;

  fn masked(name: &'static str, height: f32, placed: &Placed) -> AnyElement {
    let placed = placed.clone();
    div()
      .h(px(height))
      .w_full()
      .child(canvas(move |_, window, _| placed.borrow_mut().push((name, window.content_mask().bounds)), |_, _, _, _| {}).size_full())
      .into_any_element()
  }

  fn grown(list: AnyElement) -> AnyElement {
    div().flex_1().min_h(px(0.)).child(list).into_any_element()
  }

  fn part(name: &'static str, height: f32, placed: &Placed) -> AnyElement {
    let placed = placed.clone();
    div()
      .h(px(height))
      .w_full()
      .child(canvas(move |bounds, _, _| placed.borrow_mut().push((name, bounds)), |_, _, _, _| {}).size_full())
      .into_any_element()
  }

  fn edges(placed: &Placed) -> (impl Fn(&str) -> f32 + '_, impl Fn(&str) -> f32 + '_) {
    let find = move |name: &str| placed.borrow().iter().find(|(part, _)| *part == name).map(|(_, bounds)| *bounds).unwrap_or_else(|| panic!("{} was not drawn", name));
    (move |name: &str| f32::from(find(name).top()), move |name: &str| f32::from(find(name).bottom()))
  }

  #[gpui::test]
  fn a_request_strip_draws_between_the_list_and_the_band(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let placed: Placed = Rc::new(RefCell::new(Vec::new()));
    struct Shown(Placed);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let placed = &self.0;
        div()
          .size_full()
          .flex()
          .flex_col()
          .child(saga_view(part("header", 40., placed), Some(part("strip", 30., placed)), grown(part("list", 100., placed)), part("band", 20., placed), None))
      }
    }
    let view = placed.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(300.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let (top, bottom) = edges(&placed);

    assert_eq!(top("header"), 0., "{:?}", placed.borrow());
    assert!(top("list") >= bottom("header"), "{:?}", placed.borrow());
    assert!(top("strip") >= bottom("list"), "{:?}", placed.borrow());
    assert!(top("band") >= bottom("strip"), "{:?}", placed.borrow());
    assert_eq!(bottom("band"), 300., "{:?}", placed.borrow());
  }

  #[gpui::test]
  fn a_strip_coming_leaves_the_header_and_the_list_top_where_they_were(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let placed: Placed = Rc::new(RefCell::new(Vec::new()));
    struct Shown(Placed, bool);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let placed = &self.0;
        let strip = self.1.then(|| part("strip", 30., placed));
        div()
          .size_full()
          .flex()
          .flex_col()
          .child(saga_view(part("header", 40., placed), strip, grown(part("list", 100., placed)), part("band", 20., placed), None))
      }
    }
    let without = placed.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(300.)), move |_, cx| cx.new(|_| Shown(without, false)).into_any_element());
    let before = edges(&placed).0("list");
    placed.borrow_mut().clear();
    let with = placed.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(300.)), move |_, cx| cx.new(|_| Shown(with, true)).into_any_element());

    assert_eq!(edges(&placed).0("list"), before, "{:?}", placed.borrow());
  }

  #[gpui::test]
  fn toasts_start_below_the_header_and_are_clipped_above_the_strip_and_band(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let placed: Placed = Rc::new(RefCell::new(Vec::new()));
    struct Shown(Placed);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let placed = &self.0;
        let toasts = div().absolute().top(px(0.)).child(masked("toasts", 400., placed)).into_any_element();
        div().size_full().flex().flex_col().child(saga_view(
          part("header", 150., placed),
          Some(part("strip", 30., placed)),
          grown(part("list", 100., placed)),
          part("band", 20., placed),
          Some(toasts),
        ))
      }
    }
    let view = placed.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(400.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let (top, bottom) = edges(&placed);

    assert!(top("toasts") >= bottom("header"), "{:?}", placed.borrow());
    assert!(bottom("toasts") > top("toasts"), "{:?}", placed.borrow());
    assert!(bottom("toasts") <= top("strip"), "{:?}", placed.borrow());
    assert!(bottom("toasts") <= top("band"), "{:?}", placed.borrow());
  }

  #[gpui::test]
  fn a_tab_with_no_band_draws_its_strip_at_the_foot_under_its_body(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let placed: Placed = Rc::new(RefCell::new(Vec::new()));
    struct Shown(Placed);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let placed = &self.0;
        let body = div().flex_1().child(part("body", 50., placed)).into_any_element();
        div().size_full().flex().flex_col().child(plain_view(body, Some(part("strip", 30., placed)), None))
      }
    }
    let view = placed.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(300.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let (top, bottom) = edges(&placed);

    assert_eq!(top("body"), 0., "{:?}", placed.borrow());
    assert!(top("strip") >= bottom("body"), "{:?}", placed.borrow());
    assert_eq!(bottom("strip"), 300., "{:?}", placed.borrow());
  }

  #[gpui::test]
  fn a_tab_with_no_band_clips_its_toasts_above_its_strip(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let placed: Placed = Rc::new(RefCell::new(Vec::new()));
    struct Shown(Placed);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let placed = &self.0;
        let body = div().flex_1().child(part("body", 50., placed)).into_any_element();
        let toasts = div().absolute().top(px(0.)).child(masked("toasts", 400., placed)).into_any_element();
        div().size_full().flex().flex_col().child(plain_view(body, Some(part("strip", 30., placed)), Some(toasts)))
      }
    }
    let view = placed.clone();
    cx.draw(point(px(0.), px(0.)), size(px(200.), px(300.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let (top, bottom) = edges(&placed);

    assert_eq!(top("toasts"), 0., "{:?}", placed.borrow());
    assert!(bottom("toasts") > top("toasts"), "{:?}", placed.borrow());
    assert!(bottom("toasts") <= top("strip"), "{:?}", placed.borrow());
  }
}

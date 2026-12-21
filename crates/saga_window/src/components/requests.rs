use crate::components::fade::Fill;
use crate::components::sign_off::SignOffButtons;
use crate::components::{fade, sign_off};
use crate::style::{BACKGROUND, EDGE, LINE, RED};
use gpui::{AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb};

const STRIP_HEIGHT: f32 = 132.;

pub struct RequestRow {
  pub tool: String,
  pub title: String,
  pub buttons: SignOffButtons,
}

pub fn requests_strip(rows: Vec<RequestRow>, failure: Option<String>) -> AnyElement {
  let mut strip = div().id("requests-strip").flex().flex_col().flex_none().gap_2().px(px(EDGE)).py_2().max_h(px(STRIP_HEIGHT)).overflow_y_scroll();
  for (index, row) in rows.into_iter().enumerate() {
    let behind = Fill { background: rgb(BACKGROUND), hovered: None };
    let named = fade::trailing(format!("{}: {}", row.tool, row.title), behind).flex_1();
    let line = div().debug_selector(move || format!("requests-line-{}", index)).flex().items_center().gap_3();
    strip = strip.child(line.child(named).child(sign_off::band_buttons(&row.buttons)));
  }
  let strip = strip.children(failure.map(|line| div().debug_selector(|| String::from("requests-failure")).text_color(rgb(RED)).child(line)));
  div().debug_selector(|| String::from("requests-strip-edge")).flex_none().border_t_1().border_color(rgb(LINE)).child(strip).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Context, Render, Window, point, size};
  use std::rc::Rc;

  fn row(title: &str) -> RequestRow {
    RequestRow {
      tool: String::from("other, demo"),
      title: String::from(title),
      buttons: SignOffButtons {
        rejectable: true,
        busy: false,
        on_press: Rc::new(|_, _, _| {}),
        title: None,
        labels: ("Reject", "Accept"),
        row: Some(7),
        accent: crate::style::BLUE,
        ringed: None,
      },
    }
  }

  #[gpui::test]
  fn the_strip_draws_each_request_line_with_its_buttons_then_its_failure_at_the_foot(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    struct Shown;
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let failure = Some(String::from("the request is stale: the window shows the current one"));
        div().size_full().flex().flex_col().justify_end().child(requests_strip(vec![row("first change"), row("second change")], failure))
      }
    }
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(300.)), |_, cx| cx.new(|_| Shown).into_any_element());

    let edge = cx.debug_bounds("requests-strip-edge").expect("the strip draws");
    let first = cx.debug_bounds("requests-line-0").expect("the first line draws");
    let second = cx.debug_bounds("requests-line-1").expect("the second line draws");
    let failure = cx.debug_bounds("requests-failure").expect("the failure draws");

    assert_eq!(f32::from(edge.bottom()), 300.);
    assert_eq!(f32::from(first.size.height), 28.);
    assert!(second.top() > first.bottom());
    assert!(failure.top() > second.bottom());
    assert!(failure.bottom() <= edge.bottom());
  }

  #[gpui::test]
  fn a_strip_with_no_failure_draws_no_failure_line(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    struct Shown;
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().flex_col().justify_end().child(requests_strip(vec![row("first change")], None))
      }
    }
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(300.)), |_, cx| cx.new(|_| Shown).into_any_element());

    assert!(cx.debug_bounds("requests-line-0").is_some());
    assert!(cx.debug_bounds("requests-failure").is_none());
  }
}

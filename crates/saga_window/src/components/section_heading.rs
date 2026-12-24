use crate::style::{AMBER, BLUE, GREEN, MUTED, RED, RULE, SANS_FAMILY};
use gpui::{AnyElement, Div, FontWeight, InteractiveElement, ParentElement, Rgba, Styled, div, px, rgb};

const HEADING_SIZE: f32 = 12.;

fn kind_color(name: &str) -> Rgba {
  rgb(match name {
    "blue" => BLUE,
    "green" => GREEN,
    "red" => RED,
    "amber" => AMBER,
    _ => MUTED,
  })
}

pub enum Aside<'a> {
  Kind(&'a (String, String)),
  Names(String),
}

pub fn section_heading(title: &str, aside: Option<Aside>, after_rule: Option<AnyElement>, began: Option<u64>, color: Rgba, time_color: Rgba) -> Div {
  let label = div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(color).child(title.to_uppercase());
  let kind = aside.map(|aside| {
    let slash = div().px_2().text_color(rgb(MUTED)).child("/");
    let named = match aside {
      Aside::Kind((name, tint)) => div().font_weight(FontWeight::SEMIBOLD).text_color(kind_color(tint)).child(name.to_uppercase()),
      Aside::Names(names) => div().font_weight(FontWeight::NORMAL).text_color(rgb(MUTED)).child(names),
    };
    div().flex().flex_none().font_weight(FontWeight::SEMIBOLD).child(slash).child(named)
  });
  let rule = div().w_full().h(px(1.)).relative().top(px(-1.)).bg(rgb(RULE));
  let rule = div().flex_1().flex().flex_col().child(rule);
  let time = began.map(|began| {
    div()
      .debug_selector(|| String::from("heading-time"))
      .flex_none()
      .pl_3()
      .text_color(time_color)
      .child(crate::local_time::Moment::at(began).to_minute())
  });
  let named = div().flex().pr_3().child(label).children(kind);
  div().flex().items_center().font_family(SANS_FAMILY).text_size(px(HEADING_SIZE)).child(named).child(rule).children(after_rule).children(time)
}

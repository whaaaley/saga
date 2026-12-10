use crate::components::agent_output;
use crate::style::LINE;
use gpui::{Div, FontWeight, ParentElement, Rgba, Styled, div, px, rgb};

// A chapter's or round's heading: its title in capitals, a rule running right and, when it has begun, its start time.
pub fn section_heading(title: &str, began: Option<u64>, size: f32, color: Rgba, time_color: Rgba) -> Div {
  let label = div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(color).child(title.to_uppercase());
  // The rule sits 1px above the box's middle, level with the label's capitals rather than its descenders.
  let rule = div().w_full().h(px(1.)).relative().top(px(-1.)).bg(rgb(LINE));
  let rule = div().flex_1().flex().flex_col().child(rule);
  let time = began.map(|began| div().flex_none().pl_3().text_color(time_color).child(agent_output::clock(began)));
  div().flex().items_center().text_size(px(size)).child(div().pr_3().child(label)).child(rule).children(time)
}

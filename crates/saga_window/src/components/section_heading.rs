use crate::components::agent_output;
use crate::style::{AMBER, BLUE, GREEN, LINE, MUTED, RED, SANS_FAMILY};
use gpui::{Div, FontWeight, ParentElement, Rgba, Styled, div, px, rgb};

// The heading text's size, one for chapters and rounds alike.
const HEADING_SIZE: f32 = 12.;

// The window color a kind's color name stands for, muted for a name the window does not know.
fn kind_color(name: &str) -> Rgba {
  rgb(match name {
    "blue" => BLUE,
    "green" => GREEN,
    "red" => RED,
    "amber" => AMBER,
    _ => MUTED,
  })
}

// A chapter's or round's heading: its title in capitals, then any kind after a muted slash in the kind's color, a rule
// running right and, when it has begun, its start time.
pub fn section_heading(title: &str, kind: Option<&(String, String)>, began: Option<u64>, color: Rgba, time_color: Rgba) -> Div {
  let label = div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(color).child(title.to_uppercase());
  let kind = kind.map(|(name, tint)| {
    let slash = div().px_2().text_color(rgb(MUTED)).child("/");
    div().flex().flex_none().font_weight(FontWeight::SEMIBOLD).child(slash).child(div().text_color(kind_color(tint)).child(name.to_uppercase()))
  });
  // The rule sits 1px above the box's middle, level with the label's capitals rather than its descenders.
  let rule = div().w_full().h(px(1.)).relative().top(px(-1.)).bg(rgb(LINE));
  let rule = div().flex_1().flex().flex_col().child(rule);
  let time = began.map(|began| div().flex_none().pl_3().text_color(time_color).child(agent_output::clock(began)));
  let named = div().flex().pr_3().child(label).children(kind);
  div().flex().items_center().font_family(SANS_FAMILY).text_size(px(HEADING_SIZE)).child(named).child(rule).children(time)
}

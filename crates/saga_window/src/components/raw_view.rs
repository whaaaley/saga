// Raw mode's panel: the text the agent reads, newest line at the foot, following it while the view sits at the foot.

use crate::components::agent_sidebar::MONO_SIZE;
use crate::components::raw_text::{self, RawLine};
use crate::style::{EDGE, LINE_RATIO, MONO_FAMILY, MUTED, SANS_FAMILY, TEXT};
use gpui::{AnyElement, InteractiveElement, IntoElement, ParentElement, ScrollHandle, StatefulInteractiveElement, Styled, div, px, rgb};

pub fn raw_view(current: &str, output: &str, scroll: &ScrollHandle) -> AnyElement {
  let rows = raw_text::raw_lines(current, output).into_iter().map(|line| match line {
    RawLine::Label(label) => div().pt(px(12.)).font_family(SANS_FAMILY).text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(rgb(MUTED)).child(label),
    RawLine::Printed(printed) => div().min_h(px(MONO_SIZE * LINE_RATIO)).whitespace_normal().child(printed),
  });
  let mono = div().font_family(MONO_FAMILY).text_size(px(MONO_SIZE)).line_height(px(MONO_SIZE * LINE_RATIO));
  // The text fills the view at least, its lines at the foot, so the newest line sits at the bottom as in the run log.
  let text = mono.min_h_full().flex().flex_col().justify_end().px(px(EDGE)).pb(px(EDGE)).text_color(rgb(TEXT)).children(rows);
  div().id("raw").flex_1().min_h_0().overflow_y_scroll().track_scroll(scroll).child(text).into_any_element()
}

// Whether the view sits at its foot, where new lines keep it following, as the run log follows its newest line.
pub fn at_foot(offset: f32, max: f32) -> bool {
  -offset >= max - 1.
}

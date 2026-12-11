// A unified diff drawn as one block: hunk headers in blue, and each line a row of its sign and its text, added lines in
// green and removed lines in red on a tint of their color, edge to edge across the panel that holds it.

use crate::components::diff;
use crate::components::diff::{Kind, Row};
use crate::style::{LINE, MUTED};
use gpui::{AnyElement, FontFeatures, IntoElement, ParentElement, Styled, div, px, rgb, rgba};

// The block's background, the window's own, and the hunk header's blue.
const BACKGROUND: u32 = 0x101315;
const HUNK: u32 = 0x2aa4e0;

// A line's code, in its spans' colors when its language is known.
fn code(text: String, spans: Option<&[crate::components::highlight::Span]>) -> AnyElement {
  match spans {
    Some(spans) => crate::components::highlight::styled(text, spans).into_any_element(),
    None => text.into_any_element(),
  }
}

// One diff's rows, `inset` the side padding of the panel it spans, its text keeping that inset while its background
// runs to both edges, and `sign_width` the width of one monospace character.
pub fn diff_block(rows: &[Row], inset: f32, sign_width: f32) -> AnyElement {
  let rows = rows.iter().map(|row| {
    let line = div().flex().px(px(inset));
    match row {
      Row::Hunk(text) => line.text_color(rgb(HUNK)).child(text.clone()),
      Row::NoNewline(text) => line.text_color(rgb(MUTED)).child(div().w(px(sign_width)).flex_none()).child(text.clone()),
      Row::Line(kind, text, spans) => {
        let (sign, color) = match kind {
          Kind::Added => ("+", diff::color(*kind)),
          Kind::Removed => ("-", diff::color(*kind)),
          Kind::Context => (" ", MUTED),
        };
        let line = match diff::tint(*kind) {
          Some(tint) => line.bg(rgba(tint)),
          None => line,
        };
        let text = if text.is_empty() { String::from(" ") } else { text.clone() };
        line
          .text_color(rgb(color))
          .child(div().w(px(sign_width)).flex_none().child(sign))
          .child(div().flex_1().min_w(px(0.)).whitespace_normal().child(code(text, spans.as_deref())))
      }
    }
  });
  div()
    .py_1()
    .flex()
    .flex_col()
    .bg(rgb(BACKGROUND))
    .border_t_1()
    .border_b_1()
    .border_color(rgb(LINE))
    .font_features(FontFeatures::disable_ligatures())
    .children(rows)
    .into_any_element()
}

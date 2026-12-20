use crate::animation;
use crate::style::SHINE;
use gpui::{HighlightStyle, Rgba, StyledText, rgb};

pub fn shine(text: String, base: Rgba, running: bool) -> StyledText {
  let step = animation::animation_step();
  let length = text.len();
  let lit = text.char_indices().filter(|_| running).map(|(index, letter)| {
    let level = animation::shine_level(step, index, length);
    let color = base.blend(Rgba { a: level, ..rgb(SHINE) });
    let style = HighlightStyle {
      color: Some(color.into()),
      ..HighlightStyle::default()
    };
    (index..index + letter.len_utf8(), style)
  });
  let highlights: Vec<_> = lit.collect();
  StyledText::new(text).with_highlights(highlights)
}

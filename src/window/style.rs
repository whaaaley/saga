use gpui::FontFeatures;
use std::sync::Arc;

pub(crate) const BACKGROUND: u32 = 0x101315;

pub(crate) const TEXT: u32 = 0xdcdee0;

pub(crate) const MUTED: u32 = 0x9499a0;

pub(crate) const LINE: u32 = 0x22272b;

pub(crate) const SURFACE: u32 = 0x1c1f23;

pub(crate) const HOVERED: u32 = 0x16191c;

pub(crate) const BLUE: u32 = 0x0ea5e9;

// The pill leading back to the active step, a blue-gray that stands off the list.
pub(crate) const PILL: u32 = 0x1f2937;

pub(crate) const PULSE_LOW: u32 = 0x3c6071;

pub(crate) const GREEN: u32 = 0x34d399;

pub(crate) const RED: u32 = 0xf87171;

// A step held for the user, waiting on a verdict rather than failed.
pub(crate) const AMBER: u32 = 0xfbbf24;

// Every line's height over its font size, so wrapped text reads with the same spacing at any size.
pub(crate) const LINE_RATIO: f32 = 24. / 14.;

pub(crate) const ICON_SIZE: f32 = 24.;

pub(crate) const GLYPH_SIZE: f32 = 18.;

pub(crate) const MARK_SIZE: f32 = 14.;

pub(crate) const MARK_COLUMN: f32 = 136.;

pub(crate) const INSET: f32 = 32.;

pub(crate) const LABEL_WIDTH: f32 = 200.;

pub(crate) const COLUMN_GAP: f32 = 12.;

pub(crate) const NUMBER_WIDTH: f32 = 20.;

pub(crate) const SEGMENT_GAP: f32 = 3.;

pub(crate) const GROUP_GAP: f32 = 10.;

// Inter's tabular figures give every digit one width, so chapter numbers line up without a monospace font.
pub(crate) fn tabular_figures() -> FontFeatures {
  FontFeatures(Arc::new(vec![(String::from("tnum"), 1)]))
}

use gpui::{FontFeatures, Rgba};
use std::sync::Arc;

pub(crate) const BACKGROUND: u32 = 0x101315;

pub(crate) const TEXT: u32 = 0xdcdee0;

pub(crate) const MUTED: u32 = 0x9499a0;
pub(crate) const FAINT: u32 = 0x6b7178;

pub(crate) const LINE: u32 = 0x22272b;

pub(crate) const SURFACE: u32 = 0x1c1f23;
pub(crate) const BAND: u32 = 0x191d20;

pub(crate) const HOVERED: u32 = 0x16191c;
pub(crate) const LIT: u32 = 0x262a2f;
pub(crate) const RULE: u32 = 0x454b52;

pub(crate) const BLUE: u32 = 0x0ea5e9;

pub(crate) const PULSE_LOW: u32 = 0x3c6071;

pub(crate) const ATTENTION: u32 = 0x733d2e;

pub(crate) const DING: u32 = 0x25506e;

pub(crate) const WAITING: u32 = 0x6b5418;

pub(crate) const GREEN: u32 = 0x34d399;

pub(crate) const RED: u32 = 0xf87171;

pub(crate) const AMBER: u32 = 0xfbbf24;

pub(crate) const ADDED: u32 = 0x3dd68c;

pub(crate) const REMOVED: u32 = 0xf2555a;

pub(crate) const HUNK: u32 = 0x2aa4e0;

pub(crate) const CODE_KEYWORD: u32 = 0xc678dd;

pub(crate) const CODE_STRING: u32 = 0x98c379;

pub(crate) const CODE_COMMENT: u32 = 0x5c6370;

pub(crate) const CODE_NUMBER: u32 = 0xd19a66;

pub(crate) const CODE_FUNCTION: u32 = 0x61afef;

pub(crate) const CODE_TYPE: u32 = 0xe5c07b;

pub(crate) const SHINE: u32 = 0xffffff;

pub(crate) const SCRIM: u32 = 0x000000;

pub(crate) const SCRIM_ALPHA: f32 = 0.5;

pub(crate) const VIEWER_SCRIM_ALPHA: f32 = 0.85;

pub(crate) const LINE_RATIO: f32 = 24. / 14.;

pub(crate) fn first_line_icon_top(size: f32, icon: f32) -> f32 {
  let x_middle = size * LINE_RATIO / 2. + size * (0.363 - 0.546 / 2.);
  (x_middle - icon / 2.).round()
}

pub(crate) const ICON_SIZE: f32 = 24.;

pub(crate) const GLYPH_SIZE: f32 = 20.;

pub(crate) const MARK_SIZE: f32 = 16.;

pub(crate) const COLUMN_GAP: f32 = 12.;

pub(crate) const SEGMENT_GAP: f32 = 6.;

pub(crate) const MILESTONE_DIM: u32 = 0x4a5057;

pub(crate) const TOP_BAR_HEIGHT: f32 = 48.;

pub(crate) const EDGE: f32 = 12.;

pub(crate) const FOOT_HEIGHT: f32 = 33.;

pub(crate) const PANEL: u32 = 0x0c0f11;

pub const MONO_FAMILY: &str = "JetBrains Mono";

pub const SANS_FAMILY: &str = "Inter";

pub(crate) fn tabular_figures() -> FontFeatures {
  FontFeatures(Arc::new(vec![(String::from("tnum"), 1)]))
}

pub(crate) fn band_shade() -> Rgba {
  gpui::rgb(PANEL)
}

pub(crate) fn active_row() -> Rgba {
  blend(gpui::rgb(BACKGROUND), gpui::rgb(LINE), 0.5)
}

pub(crate) fn scrim(alpha: f32) -> Rgba {
  Rgba { a: alpha, ..gpui::rgb(SCRIM) }
}

pub(crate) fn blend(low: Rgba, high: Rgba, amount: f32) -> Rgba {
  let rest = 1. - amount;
  Rgba {
    r: low.r * rest + high.r * amount,
    g: low.g * rest + high.g * amount,
    b: low.b * rest + high.b * amount,
    a: 1.,
  }
}

pub const HEADING_GAP: f32 = 24.;

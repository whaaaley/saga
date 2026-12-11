use gpui::{FontFeatures, Rgba};
use std::sync::Arc;

pub(crate) const BACKGROUND: u32 = 0x101315;

pub(crate) const TEXT: u32 = 0xdcdee0;

pub(crate) const MUTED: u32 = 0x9499a0;
// A detail under muted text, such as a round's token count, one step dimmer than MUTED.
pub(crate) const FAINT: u32 = 0x6b7178;

pub(crate) const LINE: u32 = 0x22272b;

pub(crate) const SURFACE: u32 = 0x1c1f23;
// The fill of the sidebar's command bands and result, matching the active step row's line over the background.
pub(crate) const BAND: u32 = 0x191d20;

pub(crate) const HOVERED: u32 = 0x16191c;
// A toast that takes a click, under the pointer: lighter than its surface, where a hovered tab darkens.
pub(crate) const LIT: u32 = 0x262a2f;
// A heading's rule, a step brighter than LIT so the line reads without standing out.
pub(crate) const RULE: u32 = 0x454b52;

pub(crate) const BLUE: u32 = 0x0ea5e9;

pub(crate) const PULSE_LOW: u32 = 0x3c6071;

// A finished saga's unseen tab pulses toward this dark orange, and a tab whose step just passed turns this dark blue.
pub(crate) const ATTENTION: u32 = 0x733d2e;

pub(crate) const DING: u32 = 0x25506e;

// A tab whose saga waits on the user pulses toward this dark amber, shown or not, until the user acts.
pub(crate) const WAITING: u32 = 0x6b5418;

pub(crate) const GREEN: u32 = 0x34d399;

pub(crate) const RED: u32 = 0xf87171;

// A step held for the user, waiting on a verdict rather than failed.
pub(crate) const AMBER: u32 = 0xfbbf24;

// Every line's height over its font size, so wrapped text reads with the same spacing at any size.
pub(crate) const LINE_RATIO: f32 = 24. / 14.;

// The top margin that centers an icon of `icon` px on the first line of text at `size` px, on its lowercase letters,
// which sit below the line's middle by the baseline's drop less half the x-height.
pub(crate) fn first_line_icon_top(size: f32, icon: f32) -> f32 {
  let x_middle = size * LINE_RATIO / 2. + size * (0.363 - 0.546 / 2.);
  (x_middle - icon / 2.).round()
}

pub(crate) const ICON_SIZE: f32 = 24.;

pub(crate) const GLYPH_SIZE: f32 = 20.;

pub(crate) const MARK_SIZE: f32 = 16.;

pub(crate) const COLUMN_GAP: f32 = 12.;

// The one gap in the header bar: between chapter tracks, and between a milestone tick and the tracks beside it.
pub(crate) const SEGMENT_GAP: f32 = 6.;

// A milestone tick not yet passed, dim beside the tracks so it marks a point rather than competing with the fill.
pub(crate) const MILESTONE_DIM: u32 = 0x4a5057;

// The tab bar and the agent sidebar's top bar share one height, so the sidebar's bottom line continues the tab bar's.
pub(crate) const TOP_BAR_HEIGHT: f32 = 48.;

// Every area of the window, its main content and band included, insets its text this far, so text in each starts the
// same distance from its edge.
pub(crate) const EDGE: f32 = 12.;

// The status bar and the sidebar's footer share one height, so their top lines meet.
pub(crate) const FOOT_HEIGHT: f32 = 32.;

// The agent sidebar's panel, darker than the list's surface.
pub(crate) const PANEL: u32 = 0x0c0f11;

// The bundled monospace family the agent output, diffs and refusals draw in, since GPUI reads "monospace" as a literal name.
pub const MONO_FAMILY: &str = "JetBrains Mono";

// The bundled sans family the window draws its text in, the agent's prose in the sidebar included.
pub const SANS_FAMILY: &str = "Inter";

// Inter's tabular figures give every digit one width, so chapter numbers line up without a monospace font.
pub(crate) fn tabular_figures() -> FontFeatures {
  FontFeatures(Arc::new(vec![(String::from("tnum"), 1)]))
}

// The band and the status bar sit on the sidebar's dark panel, so text cut in either fades into this shade.
pub(crate) fn band_shade() -> Rgba {
  gpui::rgb(PANEL)
}

// The color `amount` of the way from `low` to `high`, landing on each end exactly at 0 and 1.
pub(crate) fn blend(low: Rgba, high: Rgba, amount: f32) -> Rgba {
  let rest = 1. - amount;
  Rgba {
    r: low.r * rest + high.r * amount,
    g: low.g * rest + high.g * amount,
    b: low.b * rest + high.b * amount,
    a: 1.,
  }
}

// The space above a heading, every sidebar round after the first and every chapter in the list, wider than the lines
// under one.
pub const HEADING_GAP: f32 = 24.;

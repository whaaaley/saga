use gpui::{AssetSource, SharedString, Styled, Svg, px, svg};
use std::borrow::Cow;

/// The size of an icon, a spinner or a mark. Only this file can make one, so there are no others than the two below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct IconSize(f32);

impl IconSize {
  pub(crate) const fn pixels(self) -> f32 {
    self.0
  }
}

pub(crate) const BIG_ICON: IconSize = IconSize(20.);

pub(crate) const SMALL_ICON: IconSize = IconSize(16.);

pub(crate) fn icon(path: impl Into<SharedString>, size: IconSize) -> Svg {
  svg().path(path).size(px(size.pixels()))
}

pub(crate) const SPINNER_PATH: &str = "spinner.svg";

pub(crate) const CHECKED_PATH: &str = "checked.svg";

pub(crate) const UNCHECKED_PATH: &str = "unchecked.svg";

pub(crate) const WARNING_PATH: &str = "warning.svg";

pub(crate) const TRIANGLE_PATH: &str = "warning-triangle.svg";

pub(crate) const SEARCH_PATH: &str = "search.svg";

pub(crate) const LOCK_PATH: &str = "lock.svg";

pub(crate) const GATE_PATH: &str = "gate.svg";

pub(crate) const ROBOT_PATH: &str = "robot.svg";

pub(crate) const PERSON_PATH: &str = "person.svg";

pub(crate) const BELL_PATH: &str = "bell.svg";

pub(crate) const SIDEBAR_PATH: &str = "sidebar.svg";

pub(crate) const SIDEBAR_OPEN_PATH: &str = "sidebar-open.svg";

pub(crate) const TOAST_FAILED_PATH: &str = "toast-failed.svg";

pub(crate) const TOAST_WAITING_PATH: &str = "toast-waiting.svg";

pub(crate) const TOAST_CHAPTER_PATH: &str = "toast-chapter.svg";

pub(crate) const TOAST_SAGA_PATH: &str = "toast-saga.svg";

pub(crate) const CLOSE_PATH: &str = "close.svg";

pub(crate) const ARROW_UP_PATH: &str = "arrow-up.svg";

pub(crate) const ARROW_DOWN_PATH: &str = "arrow-down.svg";

pub(crate) const ISSUES_PATH: &str = "issues.svg";

pub(crate) const ISSUES_OPEN_PATH: &str = "issues-open.svg";

pub(crate) const LOG_PATH: &str = "log.svg";

pub(crate) const CHECK_PATH: &str = "check.svg";

pub(crate) const RETURNED_PATH: &str = "returned.svg";

pub(crate) const FIXED_PATH: &str = "fixed.svg";

pub(crate) const CLOCK_PATH: &str = "clock.svg";

pub(crate) const SKIPPED_PATH: &str = "skipped.svg";

pub(crate) const PAUSE_PATH: &str = "pause.svg";

pub(crate) const ICONS: [(&str, &[u8]); 29] = [
  (SPINNER_PATH, include_bytes!("../../../assets/icons/spinner.svg")),
  (CHECKED_PATH, include_bytes!("../../../assets/icons/check-circle-fill.svg")),
  (UNCHECKED_PATH, include_bytes!("../../../assets/icons/circle.svg")),
  (WARNING_PATH, include_bytes!("../../../assets/icons/warning-circle.svg")),
  (TRIANGLE_PATH, include_bytes!("../../../assets/icons/warning.svg")),
  (SEARCH_PATH, include_bytes!("../../../assets/icons/magnifying-glass.svg")),
  (LOCK_PATH, include_bytes!("../../../assets/icons/lock.svg")),
  (GATE_PATH, include_bytes!("../../../assets/icons/terminal-window.svg")),
  (ROBOT_PATH, include_bytes!("../../../assets/icons/robot.svg")),
  (PERSON_PATH, include_bytes!("../../../assets/icons/user.svg")),
  (BELL_PATH, include_bytes!("../../../assets/icons/bell.svg")),
  (SIDEBAR_PATH, include_bytes!("../../../assets/icons/sidebar-simple.svg")),
  (SIDEBAR_OPEN_PATH, include_bytes!("../../../assets/icons/sidebar-simple-fill.svg")),
  (TOAST_FAILED_PATH, include_bytes!("../../../assets/icons/x-circle.svg")),
  (TOAST_WAITING_PATH, include_bytes!("../../../assets/icons/hand.svg")),
  (TOAST_CHAPTER_PATH, include_bytes!("../../../assets/icons/check-circle.svg")),
  (TOAST_SAGA_PATH, include_bytes!("../../../assets/icons/flag-checkered.svg")),
  (CLOSE_PATH, include_bytes!("../../../assets/icons/x.svg")),
  (ARROW_UP_PATH, include_bytes!("../../../assets/icons/arrow-up.svg")),
  (ARROW_DOWN_PATH, include_bytes!("../../../assets/icons/arrow-down.svg")),
  (ISSUES_PATH, include_bytes!("../../../assets/icons/sidebar.svg")),
  (ISSUES_OPEN_PATH, include_bytes!("../../../assets/icons/sidebar-fill.svg")),
  (LOG_PATH, include_bytes!("../../../assets/icons/list-bullets-bold.svg")),
  (CHECK_PATH, include_bytes!("../../../assets/icons/check-bold.svg")),
  (RETURNED_PATH, include_bytes!("../../../assets/icons/arrow-u-up-left-bold.svg")),
  (FIXED_PATH, include_bytes!("../../../assets/icons/arrow-u-up-right-bold.svg")),
  (CLOCK_PATH, include_bytes!("../../../assets/icons/clock-bold.svg")),
  (SKIPPED_PATH, include_bytes!("../../../assets/icons/skip-forward-bold.svg")),
  (PAUSE_PATH, include_bytes!("../../../assets/icons/pause.svg")),
];

pub(crate) const INTER_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.otf");

pub(crate) const INTER_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.otf");

pub(crate) const JETBRAINS_MONO_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");

pub(crate) struct Assets;

impl AssetSource for Assets {
  fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
    Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
  }

  fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
    Ok(ICONS.iter().map(|(name, _)| SharedString::from(*name)).collect())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_icon_path_loads_its_file() {
    for (path, _) in ICONS {
      let loaded = Assets.load(path).unwrap();

      assert!(loaded.is_some_and(|bytes| bytes.starts_with(b"<svg")), "{}", path);
    }
  }

  #[test]
  fn an_unknown_path_loads_nothing() {
    assert!(Assets.load("missing.svg").unwrap().is_none());
  }
}

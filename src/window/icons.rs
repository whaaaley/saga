use crate::*;

pub(crate) const SPINNER_PATH: &str = "spinner.svg";

pub(crate) const CHECKED_PATH: &str = "checked.svg";

pub(crate) const UNCHECKED_PATH: &str = "unchecked.svg";

pub(crate) const WARNING_PATH: &str = "warning.svg";

pub(crate) const SEARCH_PATH: &str = "search.svg";

pub(crate) const HELD_PATH: &str = "held.svg";

pub(crate) const LOCK_PATH: &str = "lock.svg";

pub(crate) const GATE_PATH: &str = "gate.svg";

pub(crate) const ROBOT_PATH: &str = "robot.svg";

pub(crate) const PERSON_PATH: &str = "person.svg";

pub(crate) const BELL_PATH: &str = "bell.svg";

// Each icon the window draws by its path, read from `assets/icons/`: Phosphor's own files, unchanged, and the spinner.
// GPUI draws an SVG as a mask in the text color, so only each file's shapes matter, never its colors.
pub(crate) const ICONS: [(&str, &[u8]); 11] = [
  (SPINNER_PATH, include_bytes!("../../assets/icons/spinner.svg")),
  (CHECKED_PATH, include_bytes!("../../assets/icons/check-circle-fill.svg")),
  (UNCHECKED_PATH, include_bytes!("../../assets/icons/circle.svg")),
  (WARNING_PATH, include_bytes!("../../assets/icons/warning-circle.svg")),
  (SEARCH_PATH, include_bytes!("../../assets/icons/magnifying-glass.svg")),
  (HELD_PATH, include_bytes!("../../assets/icons/x-circle.svg")),
  (LOCK_PATH, include_bytes!("../../assets/icons/lock.svg")),
  (GATE_PATH, include_bytes!("../../assets/icons/terminal-window.svg")),
  (ROBOT_PATH, include_bytes!("../../assets/icons/robot.svg")),
  (PERSON_PATH, include_bytes!("../../assets/icons/user.svg")),
  (BELL_PATH, include_bytes!("../../assets/icons/bell.svg")),
];

pub(crate) const INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.otf");

pub(crate) const INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.otf");

// The OFL requires its full text to travel with every copy of the fonts, and an installed binary travels alone.
pub(crate) const INTER_LICENSE: &str = include_str!("../../assets/fonts/OFL.txt");

// The MIT license requires its notice to travel with every copy of Phosphor's icons.
pub(crate) const PHOSPHOR_LICENSE: &str = include_str!("../../assets/icons/LICENSE");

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

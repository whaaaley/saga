use crate::system;
use std::ffi::OsStr;
use std::path::Path;

pub(crate) fn configured_shortcuts(config_home: Option<&OsStr>, home: Option<&OsStr>) -> (bool, Option<String>) {
  let Some(path) = crate::layout::config_path(config_home, home) else {
    return (true, None);
  };
  let (shown, warning) = shortcuts_on_start(std::fs::read_to_string(&path));
  (shown, warning.map(|_| malformed(&system::shown(&path))))
}

fn malformed(file: &str) -> String {
  format!("warning: shortcuts_on_start in {} is not true or false; the window opens with the shortcuts", file)
}

pub(crate) fn shortcuts_on_start(read: std::io::Result<String>) -> (bool, Option<String>) {
  let setting = read
    .ok()
    .and_then(|text| toml::from_str::<toml::Table>(&text).ok())
    .and_then(|table| table.get("saga-window")?.get("shortcuts_on_start").cloned());
  match setting {
    None | Some(toml::Value::Boolean(true)) => (true, None),
    Some(toml::Value::Boolean(false)) => (false, None),
    Some(_) => (true, Some(malformed("config.toml"))),
  }
}

pub(crate) fn setting_line(global: &Path, home: Option<&OsStr>) -> String {
  let under_home = home.and_then(|home| global.strip_prefix(home).ok());
  let shown = under_home.map_or_else(|| system::shown(global), |rest| format!("~/{}", system::shown(rest)));
  format!("Set shortcuts_on_start = false in [saga-window] of {} to open without this", shown)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn warning(file: &str) -> Option<String> {
    Some(format!("warning: shortcuts_on_start in {} is not true or false; the window opens with the shortcuts", file))
  }

  #[test]
  fn shortcuts_on_start_off_opens_with_no_dialog() {
    assert_eq!(shortcuts_on_start(Ok(String::from("[saga-window]\nshortcuts_on_start = false\n"))), (false, None));
  }

  #[test]
  fn shortcuts_on_start_on_opens_with_the_dialog() {
    assert_eq!(shortcuts_on_start(Ok(String::from("[saga-window]\nshortcuts_on_start = true\n"))), (true, None));
  }

  #[test]
  fn no_key_no_table_no_file_or_no_toml_opens_with_the_dialog() {
    for read in [
      Ok(String::new()),
      Ok(String::from("[saga-window]\nsubpixel_text = false\n")),
      Ok(String::from("[saga]\nshortcuts_on_start = false\n")),
      Ok(String::from("[saga-window]\nshortcuts_on_start = ")),
      Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
      Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
    ] {
      assert_eq!(shortcuts_on_start(read), (true, None));
    }
  }

  #[test]
  fn a_value_that_is_not_true_or_false_opens_with_the_dialog_and_a_warning() {
    for text in ["[saga-window]\nshortcuts_on_start = \"no\"\n", "[saga-window]\nshortcuts_on_start = 0\n", "[saga-window]\nshortcuts_on_start = []\n"] {
      assert_eq!(shortcuts_on_start(Ok(String::from(text))), (true, warning("config.toml")), "{}", text);
    }
  }

  #[test]
  fn the_setting_is_read_from_the_config_folder_then_home_and_its_warning_names_the_file() {
    let root = std::env::temp_dir().join(format!("saga-start-shortcuts-{}", std::process::id()));
    for folder in ["config/saga", "home/.config/saga"] {
      std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::fs::write(root.join("config/saga/config.toml"), "[saga-window]\nshortcuts_on_start = false\n").unwrap();
    std::fs::write(root.join("home/.config/saga/config.toml"), "[saga-window]\nshortcuts_on_start = \"off\"\n").unwrap();

    let configured = configured_shortcuts(Some(root.join("config").as_os_str()), Some(root.join("home").as_os_str()));
    let from_home = configured_shortcuts(None, Some(root.join("home").as_os_str()));
    let nowhere = configured_shortcuts(None, None);

    assert_eq!(configured, (false, None));
    assert_eq!(from_home, (true, warning(&root.join("home/.config/saga/config.toml").display().to_string())));
    assert_eq!(nowhere, (true, None));
    std::fs::remove_dir_all(&root).unwrap();
  }

  #[test]
  fn the_setting_line_names_the_global_file_with_home_written_as_a_tilde() {
    let line = setting_line(Path::new("/home/someone/.config/saga/config.toml"), Some(OsStr::new("/home/someone")));

    assert_eq!(line, "Set shortcuts_on_start = false in [saga-window] of ~/.config/saga/config.toml to open without this");
  }

  #[test]
  fn the_setting_line_keeps_a_global_file_outside_home_whole() {
    let line = setting_line(Path::new("/etc/xdg/saga/config.toml"), Some(OsStr::new("/home/someone")));

    assert_eq!(line, "Set shortcuts_on_start = false in [saga-window] of /etc/xdg/saga/config.toml to open without this");
  }

  #[test]
  fn the_setting_line_with_no_home_keeps_the_path_whole() {
    let line = setting_line(Path::new("/srv/config/saga/config.toml"), None);

    assert_eq!(line, "Set shortcuts_on_start = false in [saga-window] of /srv/config/saga/config.toml to open without this");
  }
}

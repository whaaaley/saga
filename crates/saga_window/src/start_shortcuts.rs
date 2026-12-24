use crate::system;
use std::ffi::OsStr;

pub(crate) fn configured_shortcuts(config_home: Option<&OsStr>, home: Option<&OsStr>) -> (bool, Option<String>) {
  let Some(path) = crate::layout::config_path(config_home, home) else {
    return (false, None);
  };
  let (shown, warning) = shortcuts_on_start(std::fs::read_to_string(&path));
  (shown, warning.map(|_| malformed(&system::shown(&path))))
}

fn malformed(file: &str) -> String {
  format!("warning: shortcuts_on_start in {} is not true or false; the window opens without the shortcuts", file)
}

pub(crate) fn shortcuts_on_start(read: std::io::Result<String>) -> (bool, Option<String>) {
  let setting = read
    .ok()
    .and_then(|text| toml::from_str::<toml::Table>(&text).ok())
    .and_then(|table| table.get("saga-window")?.get("shortcuts_on_start").cloned());
  match setting {
    None => (false, None),
    Some(toml::Value::Boolean(shown)) => (shown, None),
    Some(_) => (false, Some(malformed("config.toml"))),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn warning(file: &str) -> Option<String> {
    Some(format!("warning: shortcuts_on_start in {} is not true or false; the window opens without the shortcuts", file))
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
  fn no_key_no_table_no_file_or_no_toml_opens_without_the_dialog() {
    for read in [
      Ok(String::new()),
      Ok(String::from("[saga-window]\nsubpixel_text = false\n")),
      Ok(String::from("[saga]\nshortcuts_on_start = false\n")),
      Ok(String::from("[saga-window]\nshortcuts_on_start = ")),
      Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
      Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
    ] {
      assert_eq!(shortcuts_on_start(read), (false, None));
    }
  }

  #[test]
  fn a_value_that_is_not_true_or_false_opens_without_the_dialog_and_with_a_warning() {
    for text in ["[saga-window]\nshortcuts_on_start = \"no\"\n", "[saga-window]\nshortcuts_on_start = 0\n", "[saga-window]\nshortcuts_on_start = []\n"] {
      assert_eq!(shortcuts_on_start(Ok(String::from(text))), (false, warning("config.toml")), "{}", text);
    }
  }

  #[test]
  fn the_setting_is_read_from_the_config_folder_then_home_and_its_warning_names_the_file() {
    let root = std::env::temp_dir().join(format!("saga-start-shortcuts-{}", std::process::id()));
    for folder in ["config/saga", "home/.config/saga"] {
      std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::fs::write(root.join("config/saga/config.toml"), "[saga-window]\nshortcuts_on_start = true\n").unwrap();
    std::fs::write(root.join("home/.config/saga/config.toml"), "[saga-window]\nshortcuts_on_start = \"off\"\n").unwrap();

    let configured = configured_shortcuts(Some(root.join("config").as_os_str()), Some(root.join("home").as_os_str()));
    let from_home = configured_shortcuts(None, Some(root.join("home").as_os_str()));
    let nowhere = configured_shortcuts(None, None);

    assert_eq!(configured, (true, None));
    assert_eq!(from_home, (false, warning(&root.join("home/.config/saga/config.toml").display().to_string())));
    assert_eq!(nowhere, (false, None));
    std::fs::remove_dir_all(&root).unwrap();
  }
}

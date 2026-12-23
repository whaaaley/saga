use crate::system;
use gpui::TextRenderingMode;

pub(crate) fn configured_smoothing(config_home: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> (TextRenderingMode, Option<String>) {
  let Some(path) = crate::layout::config_path(config_home, home) else {
    return (TextRenderingMode::PlatformDefault, None);
  };
  let (mode, warning) = text_smoothing(std::fs::read_to_string(&path));
  (mode, warning.map(|_| malformed(&system::shown(&path))))
}

fn malformed(file: &str) -> String {
  format!("warning: subpixel_text in {} is not true or false; text keeps the platform's smoothing", file)
}

pub(crate) fn text_smoothing(read: std::io::Result<String>) -> (TextRenderingMode, Option<String>) {
  let setting = read.ok().and_then(|text| toml::from_str::<toml::Table>(&text).ok()).and_then(|table| table.get("saga-window")?.get("subpixel_text").cloned());
  match setting {
    None | Some(toml::Value::Boolean(true)) => (TextRenderingMode::PlatformDefault, None),
    Some(toml::Value::Boolean(false)) => (TextRenderingMode::Grayscale, None),
    Some(_) => (TextRenderingMode::PlatformDefault, Some(malformed("config.toml"))),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn warning(file: &str) -> Option<String> {
    Some(format!("warning: subpixel_text in {} is not true or false; text keeps the platform's smoothing", file))
  }

  #[test]
  fn subpixel_text_off_draws_every_glyph_grayscale() {
    assert_eq!(text_smoothing(Ok(String::from("[saga-window]\nsubpixel_text = false\n"))), (TextRenderingMode::Grayscale, None));
  }

  #[test]
  fn subpixel_text_on_keeps_the_platform_smoothing() {
    assert_eq!(text_smoothing(Ok(String::from("[saga-window]\nsubpixel_text = true\n"))), (TextRenderingMode::PlatformDefault, None));
  }

  #[test]
  fn no_key_no_table_or_no_file_keeps_the_platform_smoothing() {
    for read in [
      Ok(String::new()),
      Ok(String::from("[saga-window]\nsound_command = [\"paplay\"]\n")),
      Ok(String::from("[saga]\nsubpixel_text = false\n")),
      Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
      Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
    ] {
      assert_eq!(text_smoothing(read), (TextRenderingMode::PlatformDefault, None));
    }
  }

  #[test]
  fn a_config_that_is_not_toml_keeps_the_platform_smoothing() {
    assert_eq!(text_smoothing(Ok(String::from("[saga-window]\nsubpixel_text = "))), (TextRenderingMode::PlatformDefault, None));
  }

  #[test]
  fn a_value_that_is_not_true_or_false_keeps_the_platform_smoothing_with_a_warning() {
    for text in ["[saga-window]\nsubpixel_text = \"no\"\n", "[saga-window]\nsubpixel_text = 0\n", "[saga-window]\nsubpixel_text = []\n"] {
      assert_eq!(text_smoothing(Ok(String::from(text))), (TextRenderingMode::PlatformDefault, warning("config.toml")), "{}", text);
    }
  }

  #[test]
  fn the_setting_is_read_from_the_config_folder_then_home_and_its_warning_names_the_file() {
    let root = std::env::temp_dir().join(format!("saga-smoothing-{}", std::process::id()));
    for folder in ["config/saga", "home/.config/saga"] {
      std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::fs::write(root.join("config/saga/config.toml"), "[saga-window]\nsubpixel_text = false\n").unwrap();
    std::fs::write(root.join("home/.config/saga/config.toml"), "[saga-window]\nsubpixel_text = \"off\"\n").unwrap();

    let configured = configured_smoothing(Some(root.join("config").as_os_str()), Some(root.join("home").as_os_str()));
    let from_home = configured_smoothing(None, Some(root.join("home").as_os_str()));
    let nowhere = configured_smoothing(None, None);

    assert_eq!(configured, (TextRenderingMode::Grayscale, None));
    assert_eq!(from_home, (TextRenderingMode::PlatformDefault, warning(&root.join("home/.config/saga/config.toml").display().to_string())));
    assert_eq!(nowhere, (TextRenderingMode::PlatformDefault, None));
    std::fs::remove_dir_all(&root).unwrap();
  }
}

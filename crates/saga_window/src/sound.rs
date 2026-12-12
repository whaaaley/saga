use std::io::Write;
use std::process::{Command, Stdio};

// Listed weakest first, since a poll plays only its strongest cue, so two sounds never overlap.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub(crate) enum Ding {
  Step,
  Chapter,
  Held,
  Saga,
}

pub(crate) fn ding_command() -> Vec<String> {
  vec![String::from("paplay")]
}

// The player the `window.toml` under the config folders names, and its warning naming that file, as `play` runs them.
pub(crate) fn configured_player(config_home: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> (Vec<String>, Option<String>) {
  let Some(path) = crate::layout::layout_path(config_home, home) else { return (ding_command(), None) };
  let (player, warning) = sound_player(std::fs::read_to_string(&path));
  (player, warning.map(|_| malformed(&path.display().to_string())))
}

// The warning for a malformed `sound_command` in the file `file` names.
fn malformed(file: &str) -> String {
  format!("warning: sound_command in {} is not a list of nonempty strings; sounds play through paplay", file)
}

// The player `window.toml` names, and a warning when its `sound_command` is malformed; a file that is missing, unreadable
// or not TOML, or that sets no `sound_command`, plays through paplay with no warning.
pub(crate) fn sound_player(read: std::io::Result<String>) -> (Vec<String>, Option<String>) {
  let Ok(text) = read else { return (ding_command(), None) };
  let Ok(table) = toml::from_str::<toml::Table>(&text) else { return (ding_command(), None) };
  let Some(setting) = table.get("sound_command") else { return (ding_command(), None) };
  let named: Option<Vec<String>> = setting.as_array().and_then(|items| items.iter().map(|item| item.as_str().filter(|text| !text.is_empty()).map(String::from)).collect());
  match named {
    Some(player) if !player.is_empty() => (player, None),
    _ => (ding_command(), Some(malformed("window.toml"))),
  }
}

pub(crate) fn sound(ding: Ding) -> &'static [u8] {
  match ding {
    Ding::Step => include_bytes!("../assets/sounds/step.wav"),
    Ding::Chapter => include_bytes!("../assets/sounds/chapter.wav"),
    Ding::Saga => include_bytes!("../assets/sounds/saga.wav"),
    Ding::Held => include_bytes!("../assets/sounds/held.wav"),
  }
}

// Runs `player` with the ding's sound on its standard input, returning how it exited.
pub(crate) fn played_through(player: &[String], ding: Ding) -> std::io::Result<std::process::ExitStatus> {
  let mut child = Command::new(&player[0]).args(&player[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
  // A player that exits without reading fails the write, which is ignored, so the child is reaped either way.
  if let Some(mut input) = child.stdin.take() {
    let _ = input.write_all(sound(ding));
  }
  child.wait()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

  #[test]
  fn with_no_window_toml_or_no_key_sounds_play_through_paplay() {
    let missing = sound_player(Err(std::io::Error::from(std::io::ErrorKind::NotFound)));
    let unset = sound_player(Ok(String::from("order = []\n")));

    assert_eq!((missing, unset), ((ding_command(), None), (ding_command(), None)));
  }

  #[test]
  fn a_sound_command_names_the_player_and_its_arguments() {
    let named = sound_player(Ok(String::from("sound_command = [\"pw-play\", \"-\"]\n")));

    assert_eq!(named, (fixtures::args(&["pw-play", "-"]), None));
  }

  #[test]
  fn a_malformed_sound_command_plays_through_paplay_with_a_warning_naming_the_file() {
    for text in [
      "sound_command = []\n",
      "sound_command = [\"\"]\n",
      "sound_command = \"paplay\"\n",
      "sound_command = [\"pw-play\", \"\"]\n",
      "sound_command = [\"pw-play\", 1]\n",
    ] {
      let (player, warning) = sound_player(Ok(String::from(text)));

      assert_eq!(player, ding_command(), "{}", text);
      assert!(warning.is_some_and(|line| line.starts_with("warning: ") && line.contains("window.toml")), "{}", text);
    }
  }

  #[test]
  fn the_player_is_read_from_the_config_folder_then_home() {
    let root = std::env::temp_dir().join(format!("saga-sound-{}", std::process::id()));
    for folder in ["config/saga", "home/.config/saga"] {
      std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::fs::write(root.join("config/saga/window.toml"), "sound_command = [\"pw-play\", \"-\"]\n").unwrap();
    std::fs::write(root.join("home/.config/saga/window.toml"), "sound_command = []\n").unwrap();

    let configured = configured_player(Some(root.join("config").as_os_str()), Some(root.join("home").as_os_str()));
    let (player, warning) = configured_player(None, Some(root.join("home").as_os_str()));

    assert_eq!(configured, (fixtures::args(&["pw-play", "-"]), None));
    assert_eq!(player, ding_command());
    assert!(warning.is_some_and(|line| line.contains(".config/saga/window.toml")));
    std::fs::remove_dir_all(&root).unwrap();
  }

  #[test]
  fn an_unreadable_window_toml_plays_through_paplay() {
    assert_eq!(sound_player(Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))), (ding_command(), None));
  }

  #[test]
  fn a_window_toml_that_is_not_toml_plays_through_paplay() {
    assert_eq!(sound_player(Ok(String::from("sound_command = ["))), (ding_command(), None));
  }

  #[test]
  fn a_chapter_passing_plays_the_bundled_chapter_sound() {
    assert_eq!(sound(Ding::Chapter), fixtures::bundled("chapter.wav").as_slice());
  }

  #[test]
  fn a_chapter_passing_pipes_the_whole_chapter_sound_to_the_player() {
    assert_eq!(fixtures::heard(Ding::Chapter), fixtures::bundled("chapter.wav"));
  }

  #[test]
  fn a_step_passing_plays_the_bundled_step_sound() {
    assert_eq!(sound(Ding::Step), fixtures::bundled("step.wav").as_slice());
  }

  #[test]
  fn a_completion_plays_the_bundled_complete_sound() {
    assert_eq!(sound(Ding::Saga), fixtures::bundled("saga.wav").as_slice());
  }

  #[test]
  fn a_held_chapter_plays_the_bundled_held_sound() {
    assert_eq!(sound(Ding::Held), fixtures::bundled("held.wav").as_slice());
  }

  #[test]
  fn a_player_that_exits_without_reading_is_still_waited_on() {
    let played = played_through(&fixtures::args(&["sh", "-c", "exit 3"]), Ding::Saga);

    assert_eq!(played.ok().and_then(|status| status.code()), Some(3));
  }

  #[test]
  fn a_completion_pipes_the_whole_complete_sound_to_the_player() {
    assert_eq!(fixtures::heard(Ding::Saga), fixtures::bundled("saga.wav"));
  }

  #[test]
  fn a_held_chapter_pipes_the_whole_held_sound_to_the_player() {
    assert_eq!(fixtures::heard(Ding::Held), fixtures::bundled("held.wav"));
  }

  #[test]
  fn a_sound_plays_through_paplay_reading_standard_input() {
    assert_eq!(ding_command(), fixtures::args(&["paplay"]));
  }
}

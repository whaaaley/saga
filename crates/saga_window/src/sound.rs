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

// A sound plays off the window's thread, and a missing player plays nothing.
pub(crate) fn play(ding: Ding) {
  std::thread::spawn(move || {
    let _ = played_through(&ding_command(), ding);
  });
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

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

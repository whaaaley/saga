use crate::sound;
use std::ffi::OsString;
use std::process::{Command, ExitStatus};
use std::{env, fs, io};

pub(crate) const PLAYER: &str = "afplay";
pub(super) const OPENER: &str = "open";

pub(super) fn before_window() {}

pub(super) fn no_display() -> Option<&'static str> {
  None
}

/// The folder only this user can read, for the sockets of open windows. macOS gives each user one, and names it in TMPDIR.
pub(super) fn runtime() -> Option<OsString> {
  env::var_os("XDG_RUNTIME_DIR").or_else(|| env::var_os("TMPDIR"))
}

/// afplay reads a file and never its input, so the sound is written to one for as long as it plays.
pub(super) fn play(player: &[String], sound: &[u8]) -> io::Result<ExitStatus> {
  let mut command = Command::new(&player[0]);
  command.args(&player[1..]);
  if player != [PLAYER] {
    return sound::piped(command, sound);
  }
  let file = env::temp_dir().join(format!("saga-window-{}.wav", std::process::id()));
  let played = fs::write(&file, sound).and_then(|()| command.arg(&file).status());
  let _ = fs::remove_file(&file);
  played
}

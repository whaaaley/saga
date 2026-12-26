use crate::sound;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::process::{self, Command, ExitStatus};
use std::sync::atomic::{AtomicU64, Ordering};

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

static PLAYED: AtomicU64 = AtomicU64::new(0);

/// afplay reads a file and never its input, so each sound is written to a new one of its own for as long as it plays.
pub(super) fn play(player: &[String], sound: &[u8]) -> io::Result<ExitStatus> {
  let mut command = Command::new(&player[0]);
  command.args(&player[1..]);
  if player != [PLAYER] {
    return sound::piped(command, sound);
  }
  let name = format!("saga-window-{}-{}-{}.wav", process::id(), lib::process::now_millis(), PLAYED.fetch_add(1, Ordering::Relaxed));
  let path = env::temp_dir().join(name);
  let mut file = File::create_new(&path)?;
  let played = file.write_all(sound).and_then(|()| command.arg(&path).status());
  let _ = fs::remove_file(&path);
  played
}

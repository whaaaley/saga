use crate::{keymap, sound};
use std::ffi::OsString;
use std::io;
use std::process::{Command, ExitStatus};
use wayland_client::Connection;

pub(crate) const PLAYER: &str = "paplay";
pub(super) const OPENER: &str = "xdg-open";

pub(super) fn before_window() {
  if std::env::var_os("WAYLAND_SOCKET").is_some() {
    return;
  }
  if let Ok(connection) = Connection::connect_to_env() {
    let _ = keymap::wait_for_keymap(&connection);
  }
}

pub(super) fn no_display() -> Option<&'static str> {
  (gpui::guess_compositor() == "Headless").then_some("WAYLAND_DISPLAY and DISPLAY are not set")
}

/// The folder only this user can read, for the sockets of open windows.
pub(super) fn runtime() -> Option<OsString> {
  std::env::var_os("XDG_RUNTIME_DIR")
}

pub(super) fn play(player: &[String], sound: &[u8]) -> io::Result<ExitStatus> {
  let mut command = Command::new(&player[0]);
  command.args(&player[1..]);
  sound::piped(command, sound)
}

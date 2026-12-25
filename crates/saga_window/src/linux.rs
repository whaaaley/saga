use crate::socket::{preview_sockets, socket_path};
use crate::watch::{self, Batches, Sets};
use crate::{keymap, parse, sound};
use saga_format::launch::{Asked, add_bytes, launch_bytes, preview_bytes};
use saga_format::sockets;
use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, exit};
use std::sync::mpsc::{Receiver, channel};
use std::{env, fs};
use wayland_client::Connection;

pub(crate) type Reply = UnixStream;
pub(crate) type Link = ();

pub(crate) const PLAYER: &str = "paplay";
pub(crate) const PLAYER_NAME: &str = "paplay";

pub(crate) struct Shared {
  pub(crate) socket: Option<PathBuf>,
  pub(crate) received: Receiver<(Asked, Reply)>,
  pub(crate) link: Link,
}

pub(crate) fn before_window() {
  if env::var_os("WAYLAND_SOCKET").is_some() {
    return;
  }
  if let Ok(connection) = Connection::connect_to_env() {
    let _ = keymap::wait_for_keymap(&connection);
  }
}

pub(crate) fn entered(args: Vec<String>) -> Vec<String> {
  args
}

pub(crate) fn here() -> Vec<PathBuf> {
  vec![PathBuf::from(".")]
}

pub(crate) fn shown(path: &Path) -> String {
  path.display().to_string()
}

pub(crate) fn resolved(project: &Path) -> PathBuf {
  fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf())
}

pub(crate) fn is_project(project: &Path) -> bool {
  project.is_dir()
}

pub(crate) fn sagas() -> Vec<PathBuf> {
  env::current_exe().map_or_else(|_| vec![PathBuf::from("saga")], |executable| parse::candidates(&executable))
}

pub(crate) fn command(program: &Path, project: &Path) -> Option<Command> {
  let mut command = Command::new(program);
  command.current_dir(project).env("SAGA_WINDOW", "1");
  Some(command)
}

pub(crate) fn missing(_: &Output) -> bool {
  false
}

pub(crate) fn opens(_: &str) -> bool {
  true
}

pub(crate) fn open(target: &OsStr) {
  let _ = Command::new("xdg-open").arg(target).spawn();
}

pub(crate) fn opened_itself(path: &Path) -> io::Result<File> {
  OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
}

pub(crate) fn created_private(path: &Path) -> io::Result<File> {
  OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

pub(crate) fn replaced_by(mut command: Command) -> io::Error {
  let error = command.exec();
  unsafe {
    libc::signal(libc::SIGPIPE, libc::SIG_IGN);
  }
  error
}

pub(crate) fn build_of(metadata: &Metadata) -> Option<u64> {
  Some(metadata.ino())
}

pub(crate) fn play(player: &[String], sound: &[u8]) -> io::Result<ExitStatus> {
  let mut command = Command::new(&player[0]);
  command.args(&player[1..]);
  sound::piped(command, sound)
}

pub(crate) fn trouble() -> Option<String> {
  None
}

pub(crate) fn answer(replies: Vec<Reply>) {
  sockets::answer(replies);
}

pub(crate) fn added(projects: &[PathBuf]) -> bool {
  let bytes = add_bytes(projects);
  env::var_os("XDG_RUNTIME_DIR").is_some_and(|runtime| sockets::newest_first(Path::new(&runtime)).iter().any(|path| sockets::send_bytes(path, &bytes)))
}

pub(crate) fn dated(socket: &Option<PathBuf>) {
  if let Some(Err(error)) = socket.as_deref().map(sockets::date) {
    eprintln!("warning: cannot date this window: {}", error);
  }
}

pub(crate) fn shared(kept: Option<PathBuf>, all: bool, projects: &[PathBuf], previewing: Option<(&Path, &str)>, alone: bool) -> Shared {
  let runtime = env::var_os("XDG_RUNTIME_DIR");
  if let Some((project, argument)) = previewing {
    let bytes = preview_bytes(project, argument);
    if preview_sockets(runtime.as_deref(), project).iter().any(|path| sockets::send_bytes(path, &bytes)) {
      exit(0);
    }
  }
  let socket = kept.or_else(|| socket_path(runtime.as_deref(), all, projects)).filter(|_| !alone);
  let asking = launch_bytes(projects, previewing);
  let listener = match &socket {
    Some(path) if sockets::send_bytes(path, &asking) => exit(0),
    _ if gpui::guess_compositor() == "Headless" => {
      eprintln!("no display to open a window on: WAYLAND_DISPLAY and DISPLAY are not set");
      exit(2);
    }
    Some(path) => match sockets::listen(path) {
      Ok(listener) => Some(listener),
      Err(error) if error.kind() == ErrorKind::AddrInUse && sockets::send_bytes(path, &asking) => exit(0),
      Err(error) => {
        eprintln!("cannot share a window through {}: {}", path.display(), error);
        exit(2);
      }
    },
    None => None,
  };
  let (requests, received) = channel();
  if let Some(listener) = listener {
    std::thread::spawn(move || sockets::receive(listener, requests));
  }
  dated(&socket);
  Shared { received, link: (), socket }
}

pub(crate) fn start_watcher(_: Link, sets: Sets) -> Batches {
  watch::start_watcher(sets)
}

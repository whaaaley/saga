use crate::launch::{Asked, asked};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

pub fn date(socket: &Path) -> std::io::Result<()> {
  fs::OpenOptions::new().write(true).open(socket.with_extension("lock"))?.set_modified(SystemTime::now())
}

pub fn newest_first(runtime: &Path) -> Vec<PathBuf> {
  let entries = fs::read_dir(runtime).into_iter().flatten().flatten();
  let mut found: Vec<(SystemTime, PathBuf)> = entries
    .filter(|entry| entry.file_name().to_str().is_some_and(|name| name.starts_with("saga-window") && name.ends_with(".sock")))
    .map(|entry| {
      let dated = fs::metadata(entry.path().with_extension("lock")).and_then(|lock| lock.modified());
      (dated.unwrap_or(SystemTime::UNIX_EPOCH), entry.path())
    })
    .collect();
  found.sort();
  found.into_iter().rev().map(|(_, path)| path).collect()
}

pub fn listen(path: &Path) -> std::io::Result<UnixListener> {
  let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path.with_extension("lock"))?;
  lock.lock()?;
  match UnixListener::bind(path) {
    Err(error) if error.kind() == ErrorKind::AddrInUse => {
      let refused = match UnixStream::connect(path) {
        Ok(_) => return Err(error),
        Err(connecting) => connecting.kind() == ErrorKind::ConnectionRefused,
      };
      let is_socket = fs::symlink_metadata(path)?.file_type().is_socket();
      if !refused || !is_socket {
        return Err(std::io::Error::new(ErrorKind::AlreadyExists, format!("{} is not a window's socket", path.display())));
      }
      fs::remove_file(path)?;
      UnixListener::bind(path)
    }
    bound => bound,
  }
}

const REQUEST_PATIENCE: Duration = Duration::from_secs(5);
pub const RESEND_FOR: Duration = Duration::from_secs(30);

pub fn send_bytes(path: &Path, bytes: &[u8]) -> bool {
  send_within(path, bytes, RESEND_FOR)
}

fn send_within(path: &Path, bytes: &[u8], patience: Duration) -> bool {
  let Ok(first) = UnixStream::connect(path) else { return false };
  let started = std::time::Instant::now();
  let mut connected = Ok(first);
  loop {
    if let Ok(stream) = connected
      && answered(stream, bytes)
    {
      return true;
    }
    if started.elapsed() >= patience {
      return false;
    }
    std::thread::sleep(Duration::from_millis(100));
    connected = UnixStream::connect(path);
  }
}

pub fn answered(mut stream: UnixStream, bytes: &[u8]) -> bool {
  let written = stream.write_all(bytes).and_then(|_| stream.shutdown(std::net::Shutdown::Write));
  let timed = stream.set_read_timeout(Some(RESEND_FOR));
  let mut answer = [0u8; 1];
  written.is_ok() && timed.is_ok() && stream.read(&mut answer).is_ok_and(|count| count == 1)
}

pub fn request(stream: &mut UnixStream) -> std::io::Result<Vec<u8>> {
  stream.set_read_timeout(Some(REQUEST_PATIENCE))?;
  let mut bytes = Vec::new();
  stream.read_to_end(&mut bytes)?;
  Ok(bytes)
}

pub fn receive(listener: UnixListener, requests: mpsc::Sender<(Asked, UnixStream)>) {
  let mut connections = listener.incoming().flatten();
  let _ = connections.try_for_each(|mut stream| request(&mut stream).map_or(Ok(()), |bytes| requests.send((asked(&bytes), stream))));
}

pub fn answer(senders: Vec<UnixStream>) {
  for mut sender in senders {
    let _ = sender.write_all(b"\n");
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_window_that_hangs_up_without_an_answer_is_given_up_on() {
    let folder = std::env::temp_dir().join(format!("saga-sockets-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("window.sock");
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || listener.incoming().for_each(drop));

    let sent = send_within(&path, b"/a\0", Duration::from_millis(200));
    let _ = fs::remove_dir_all(&folder);

    assert!(!sent);
  }
}

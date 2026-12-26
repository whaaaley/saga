//! Tells when something in a folder changes: inotify on Linux, FSEvents on a Mac.

use std::os::fd::{AsRawFd, RawFd};
use std::time::Duration;

#[cfg(target_os = "linux")]
#[path = "folders/linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "folders/mac.rs"]
mod system;

pub use system::{ANY, CLOSED, Folders, TELLS_CLOSED, WRITTEN};

#[derive(Debug, PartialEq, Clone)]
pub enum Event {
  /// A file or folder called `name` in the folder `watch` was made, written, moved or removed.
  Changed { watch: i32, name: String },
  /// The folder `watch` itself is gone or moved, and is watched no more.
  Lost(i32),
  /// More happened than could be told, so everything has to be read again.
  Overflow,
}

impl Folders {
  /// Waits up to `timeout` and says whether `drain` has something to tell.
  pub fn ready(&self, timeout: Duration) -> bool {
    let mut poll = libc::pollfd {
      fd: self.as_raw_fd(),
      events: libc::POLLIN,
      revents: 0,
    };
    let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    unsafe { libc::poll(&mut poll, 1, millis) > 0 }
  }
}

fn read(fd: RawFd, buffer: &mut [u8]) -> Option<usize> {
  let read = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
  usize::try_from(read).ok().filter(|length| *length > 0)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;
  use std::path::PathBuf;
  use std::time::Instant;

  struct Scratch(PathBuf);

  impl Scratch {
    fn new(name: &str) -> Scratch {
      let root = std::env::temp_dir().join(format!("lib-folders-{}-{}", name, std::process::id()));
      let _ = fs::remove_dir_all(&root);
      fs::create_dir_all(root.join("watched/inner")).unwrap();
      Scratch(root)
    }
  }

  impl Drop for Scratch {
    fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
    }
  }

  const PATIENCE: Duration = Duration::from_secs(5);

  fn until(folders: &mut Folders, wanted: &Event) -> bool {
    let ends = Instant::now() + PATIENCE;
    while Instant::now() < ends {
      if folders.ready(Duration::from_millis(100)) && folders.drain().contains(wanted) {
        return true;
      }
    }
    false
  }

  fn quiet(folders: &mut Folders) {
    while folders.ready(Duration::from_millis(300)) {
      folders.drain();
    }
  }

  #[test]
  fn a_file_made_written_and_removed_is_told_by_its_name() {
    let scratch = Scratch::new("named");
    let watched = scratch.0.join("watched");
    let mut folders = Folders::new().unwrap();
    let watch = folders.add(&watched, ANY).unwrap();
    let changed = Event::Changed { watch, name: String::from("one") };

    fs::write(watched.join("one"), "a").unwrap();
    assert!(until(&mut folders, &changed));
    quiet(&mut folders);
    fs::write(watched.join("one"), "b").unwrap();
    assert!(until(&mut folders, &changed));
    quiet(&mut folders);
    fs::remove_file(watched.join("one")).unwrap();
    assert!(until(&mut folders, &changed));
  }

  #[test]
  fn a_folder_that_is_gone_is_lost() {
    let scratch = Scratch::new("lost");
    let mut folders = Folders::new().unwrap();
    let watch = folders.add(&scratch.0.join("watched"), ANY).unwrap();

    fs::remove_dir_all(scratch.0.join("watched")).unwrap();

    assert!(until(&mut folders, &Event::Lost(watch)));
  }

  #[test]
  fn nothing_is_told_of_a_folder_below_or_of_one_no_longer_watched() {
    let scratch = Scratch::new("quiet");
    let watched = scratch.0.join("watched");
    let mut folders = Folders::new().unwrap();
    let watch = folders.add(&watched, ANY).unwrap();
    quiet(&mut folders);

    fs::write(watched.join("inner/deep"), "a").unwrap();
    assert!(!folders.ready(Duration::from_millis(500)), "{:?}", folders.drain());
    folders.remove(watch);
    quiet(&mut folders);
    fs::write(watched.join("one"), "a").unwrap();

    assert!(!folders.ready(Duration::from_millis(500)), "{:?}", folders.drain());
  }

  #[test]
  fn a_folder_that_is_not_there_is_refused() {
    let scratch = Scratch::new("missing");

    assert!(Folders::new().unwrap().add(&scratch.0.join("missing"), ANY).is_err());
  }
}

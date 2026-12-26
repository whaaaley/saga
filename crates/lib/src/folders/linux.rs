use super::{Event, read};
use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;

pub const ANY: u32 = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MODIFY | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_ONLYDIR;
pub const WRITTEN: u32 = libc::IN_MODIFY | libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE;
pub const CLOSED: u32 = libc::IN_CLOSE_WRITE;
/// Whether `CLOSED` tells of a file that was closed. Where it does not, look again more often.
pub const TELLS_CLOSED: bool = true;

pub struct Folders(OwnedFd);

impl AsRawFd for Folders {
  fn as_raw_fd(&self) -> RawFd {
    self.0.as_raw_fd()
  }
}

impl Folders {
  pub fn try_new() -> io::Result<Folders> {
    let made = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    let raw = Some(made).filter(|made| *made >= 0).ok_or_else(io::Error::last_os_error)?;
    Ok(Folders(unsafe { OwnedFd::from_raw_fd(raw) }))
  }

  pub fn add(&mut self, folder: &Path, events: u32) -> io::Result<i32> {
    let path = CString::new(folder.as_os_str().as_encoded_bytes())?;
    let watch = unsafe { libc::inotify_add_watch(self.as_raw_fd(), path.as_ptr(), events) };
    Some(watch).filter(|watch| *watch >= 0).ok_or_else(io::Error::last_os_error)
  }

  pub fn remove(&mut self, watch: i32) {
    unsafe { libc::inotify_rm_watch(self.as_raw_fd(), watch) };
  }

  pub fn drain(&mut self) -> Vec<Event> {
    let mut heard = Vec::new();
    let mut buffer = [0u8; 16 * 1024];
    while let Some(length) = read(self.as_raw_fd(), &mut buffer) {
      let mut at = 0;
      let header = size_of::<libc::inotify_event>();
      while at + header <= length {
        let event: libc::inotify_event = unsafe { std::ptr::read_unaligned(buffer[at..].as_ptr().cast()) };
        let name_length = event.len as usize;
        let name = &buffer[at + header..at + header + name_length];
        at += header + name_length;
        heard.push(told(event.wd, event.mask, name));
      }
    }
    heard
  }
}

fn told(watch: i32, mask: u32, name: &[u8]) -> Event {
  if mask & libc::IN_Q_OVERFLOW != 0 {
    return Event::Overflow;
  }
  if mask & (libc::IN_IGNORED | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF) != 0 {
    return Event::Lost(watch);
  }
  let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
  Event::Changed {
    watch,
    name: std::str::from_utf8(name).unwrap_or_default().to_string(),
  }
}

use super::{Event, read};
use std::collections::HashMap;
use std::ffi::{CStr, CString, OsStr, c_char, c_void};
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};

/// FSEvents tells of every change alike, and never that a file was closed.
pub const ANY: u32 = 0;
pub const WRITTEN: u32 = 0;
pub const CLOSED: u32 = 0;

type Ref = *mut c_void;
type Callback = extern "C" fn(Ref, Ref, usize, *const *const c_char, *const u32, *const u64);

const SINCE_NOW: u64 = u64::MAX;
const LATENCY: f64 = 0.01;
/// kFSEventStreamCreateFlagNoDefer, WatchRoot and FileEvents.
const CREATE: u32 = 0x2 | 0x4 | 0x10;
/// kFSEventStreamEventFlagMustScanSubDirs, UserDropped and KernelDropped.
const DROPPED: u32 = 0x1 | 0x2 | 0x4;
/// kFSEventStreamEventFlagRootChanged.
const ROOT_CHANGED: u32 = 0x20;
/// kFSEventStreamEventFlagItemCreated, ItemRemoved, ItemRenamed and ItemModified.
const CHANGED: u32 = 0x100 | 0x200 | 0x800 | 0x1000;

#[repr(C)]
struct Context {
  version: isize,
  info: Ref,
  retain: *const c_void,
  release: *const c_void,
  describe: *const c_void,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
  static kCFTypeArrayCallBacks: c_void;
  fn CFStringCreateWithFileSystemRepresentation(allocator: Ref, path: *const c_char) -> Ref;
  fn CFArrayCreate(allocator: Ref, values: *const Ref, count: isize, callbacks: *const c_void) -> Ref;
  fn CFRelease(value: Ref);
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
  fn FSEventsGetCurrentEventId() -> u64;
  fn FSEventStreamCreate(allocator: Ref, callback: Callback, context: *const Context, paths: Ref, since: u64, latency: f64, flags: u32) -> Ref;
  fn FSEventStreamSetDispatchQueue(stream: Ref, queue: Ref);
  fn FSEventStreamStart(stream: Ref) -> u8;
  fn FSEventStreamStop(stream: Ref);
  fn FSEventStreamInvalidate(stream: Ref);
  fn FSEventStreamRelease(stream: Ref);
}

unsafe extern "C" {
  fn dispatch_queue_create(label: *const c_char, attributes: Ref) -> Ref;
  fn dispatch_sync_f(queue: Ref, context: Ref, work: extern "C" fn(Ref));
  fn dispatch_release(queue: Ref);
}

/// A Core Foundation value of ours, released once it is dropped.
struct Held(Ref);

impl Held {
  fn try_new(value: Ref) -> io::Result<Held> {
    made(value).map(Held)
  }
}

impl Drop for Held {
  fn drop(&mut self) {
    unsafe { CFRelease(self.0) };
  }
}

struct Told {
  watch: i32,
  folder: PathBuf,
  heard: Arc<Mutex<Vec<Event>>>,
  wake: RawFd,
  /// The newest change when the watch was placed. A stream still tells some from before it, and numbers the loss of its folder 0.
  since: u64,
}

struct Stream {
  stream: Ref,
  told: *mut Told,
}

/// Whether `CLOSED` tells of a file that was closed. Where it does not, look again more often.
pub const TELLS_CLOSED: bool = false;

pub struct Folders {
  woken: OwnedFd,
  wake: OwnedFd,
  heard: Arc<Mutex<Vec<Event>>>,
  queue: Ref,
  streams: HashMap<i32, Stream>,
  next: i32,
}

/// The queue and the streams are only touched through `&mut self`, and the system's own calls take them from any thread.
unsafe impl Send for Folders {}

impl AsRawFd for Folders {
  fn as_raw_fd(&self) -> RawFd {
    self.woken.as_raw_fd()
  }
}

impl Folders {
  pub fn try_new() -> io::Result<Folders> {
    let mut ends = [0; 2];
    done(unsafe { libc::pipe(ends.as_mut_ptr()) })?;
    let [woken, wake] = ends.map(|end| unsafe { OwnedFd::from_raw_fd(end) });
    for end in [&woken, &wake] {
      done(unsafe { libc::fcntl(end.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) })?;
      done(unsafe { libc::fcntl(end.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) })?;
    }
    Ok(Folders {
      woken,
      wake,
      heard: Arc::default(),
      queue: made(unsafe { dispatch_queue_create(c"saga.folders".as_ptr(), null_mut()) })?,
      streams: HashMap::new(),
      next: 0,
    })
  }

  pub fn add(&mut self, folder: &Path, _: u32) -> io::Result<i32> {
    let folder = fs::canonicalize(folder)?;
    if !folder.is_dir() {
      return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    if let Some(watch) = self.streams.iter().find(|(_, stream)| unsafe { &(*stream.told).folder } == &folder).map(|(watch, _)| *watch) {
      return Ok(watch);
    }
    let path = CString::new(folder.as_os_str().as_bytes())?;
    self.next += 1;
    let told = Box::into_raw(Box::new(Told {
      watch: self.next,
      folder,
      heard: self.heard.clone(),
      wake: self.wake.as_raw_fd(),
      since: unsafe { FSEventsGetCurrentEventId() },
    }));
    let stream = stream(&path, told).inspect_err(|_| drop(unsafe { Box::from_raw(told) }))?;
    unsafe { FSEventStreamSetDispatchQueue(stream, self.queue) };
    let placed = Stream { stream, told };
    if unsafe { FSEventStreamStart(stream) } == 0 {
      self.free(placed);
      return Err(io::Error::other("FSEvents did not start"));
    }
    self.streams.insert(self.next, placed);
    Ok(self.next)
  }

  pub fn remove(&mut self, watch: i32) {
    let Some(placed) = self.streams.remove(&watch) else { return };
    unsafe { FSEventStreamStop(placed.stream) };
    self.free(placed);
  }

  fn free(&self, Stream { stream, told }: Stream) {
    unsafe {
      FSEventStreamInvalidate(stream);
      FSEventStreamRelease(stream);
      dispatch_sync_f(self.queue, null_mut(), settled);
      drop(Box::from_raw(told));
    }
  }

  pub fn drain(&mut self) -> Vec<Event> {
    while read(self.as_raw_fd(), &mut [0; 256]).is_some() {}
    let heard = std::mem::take(&mut *self.heard.lock().expect("a change was only half told"));
    for event in &heard {
      if let Event::Lost(watch) = event {
        self.remove(*watch);
      }
    }
    heard
  }
}

impl Drop for Folders {
  fn drop(&mut self) {
    let watches: Vec<i32> = self.streams.keys().copied().collect();
    for watch in watches {
      self.remove(watch);
    }
    unsafe { dispatch_release(self.queue) };
  }
}

/// What a call of the system's made, or an error when it made nothing.
fn made(value: Ref) -> io::Result<Ref> {
  Some(value).filter(|value| !value.is_null()).ok_or_else(|| io::Error::other("macOS could not make what a watch needs"))
}

fn done(answer: i32) -> io::Result<()> {
  Some(()).filter(|()| answer != -1).ok_or_else(io::Error::last_os_error)
}

fn stream(path: &CStr, told: *mut Told) -> io::Result<Ref> {
  let context = Context {
    version: 0,
    info: told.cast(),
    retain: null(),
    release: null(),
    describe: null(),
  };
  let name = Held::try_new(unsafe { CFStringCreateWithFileSystemRepresentation(null_mut(), path.as_ptr()) })?;
  let paths = Held::try_new(unsafe { CFArrayCreate(null_mut(), &name.0, 1, &raw const kCFTypeArrayCallBacks) })?;
  made(unsafe { FSEventStreamCreate(null_mut(), tell, &context, paths.0, SINCE_NOW, LATENCY, CREATE) })
}

/// Runs last on the queue, so a stream's own call has ended before what it reads is freed.
extern "C" fn settled(_: Ref) {}

extern "C" fn tell(_: Ref, told: Ref, count: usize, paths: *const *const c_char, flags: *const u32, ids: *const u64) {
  let told = unsafe { &*told.cast::<Told>() };
  let events: Vec<Event> = (0..count)
    .filter(|at| unsafe { *ids.add(*at) > told.since || *flags.add(*at) & ROOT_CHANGED != 0 })
    .filter_map(|at| {
      let (path, flags) = unsafe { (CStr::from_ptr(*paths.add(at)), *flags.add(at)) };
      event(told, Path::new(OsStr::from_bytes(path.to_bytes())), flags)
    })
    .collect();
  if events.is_empty() {
    return;
  }
  let Ok(mut heard) = told.heard.lock() else { return };
  heard.extend(events);
  unsafe { libc::write(told.wake, [1u8].as_ptr().cast(), 1) };
}

fn event(told: &Told, path: &Path, flags: u32) -> Option<Event> {
  if flags & DROPPED != 0 {
    return Some(Event::Overflow);
  }
  if flags & ROOT_CHANGED != 0 {
    return Some(Event::Lost(told.watch));
  }
  let here = path.parent() == Some(&told.folder) && flags & CHANGED != 0;
  here.then(|| Event::Changed {
    watch: told.watch,
    name: path.file_name().and_then(OsStr::to_str).unwrap_or_default().to_string(),
  })
}

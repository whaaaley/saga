use crate::heard::{Heard, Wanted, changed_agent_logs, changed_projects};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const WATCH_SETTLE: std::time::Duration = std::time::Duration::from_millis(50);
pub const WATCH_SETTLE_LIMIT: std::time::Duration = std::time::Duration::from_millis(100);

pub fn armed_at(folder: &Path, exists: &dyn Fn(&Path) -> bool) -> PathBuf {
  folder.ancestors().find(|found| exists(found)).unwrap_or(Path::new("/")).to_path_buf()
}

pub struct Watcher {
  descriptor: std::os::fd::OwnedFd,
  wanted: Vec<(PathBuf, Wanted)>,
  watches: HashMap<i32, PathBuf>,
  pending: Vec<PathBuf>,
  place: Place,
  unwatched: Vec<PathBuf>,
  reread_at: Option<std::time::Instant>,
  pub agent_logs: Vec<(PathBuf, String)>,
  pub heard: Vec<Heard>,
}

pub const UNWATCHED_REREAD: std::time::Duration = std::time::Duration::from_secs(2);

type Place = fn(i32, &std::ffi::CStr, u32) -> i32;

fn add_watch(fd: i32, path: &std::ffi::CStr, mask: u32) -> i32 {
  unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) }
}

const WATCH_MASK: u32 = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MODIFY | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_ONLYDIR;

impl std::os::fd::AsRawFd for Watcher {
  fn as_raw_fd(&self) -> i32 {
    self.descriptor.as_raw_fd()
  }
}

impl Watcher {
  pub fn new() -> std::io::Result<Watcher> {
    use std::os::fd::FromRawFd;
    let made = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    let raw = Some(made).filter(|made| *made >= 0).ok_or_else(std::io::Error::last_os_error)?;
    let descriptor = unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) };
    Ok(Watcher {
      descriptor,
      wanted: Vec::new(),
      watches: HashMap::new(),
      pending: Vec::new(),
      place: add_watch,
      unwatched: Vec::new(),
      reread_at: None,
      agent_logs: Vec::new(),
      heard: Vec::new(),
    })
  }

  pub fn set(&mut self, sets: impl IntoIterator<Item = (PathBuf, Vec<Wanted>)>) {
    let mut changed = false;
    for (project, wanted) in sets {
      changed = true;
      let gained = wanted.iter().any(|want| !self.wanted.iter().any(|(found, had)| *found == project && had == want));
      if gained && !self.pending.contains(&project) {
        self.pending.push(project.clone());
      }
      self.wanted.retain(|(found, _)| *found != project);
      self.wanted.extend(wanted.into_iter().map(|want| (project.clone(), want)));
    }
    if !changed {
      return;
    }
    for moved in self.rearm() {
      if !self.pending.contains(&moved) {
        self.pending.push(moved);
      }
    }
  }

  pub fn reread_in(&self) -> Option<std::time::Duration> {
    self.reread_at.map(|at| at.saturating_duration_since(std::time::Instant::now()))
  }

  fn placements(&self) -> Vec<PathBuf> {
    self.wanted.iter().map(|(_, want)| armed_at(&want.folder, &|path| path.is_dir())).collect()
  }

  fn rearm(&mut self) -> Vec<PathBuf> {
    use std::os::fd::AsRawFd;
    let placements = self.placements();
    let fd = self.descriptor.as_raw_fd();
    let stale: Vec<i32> = self.watches.iter().filter(|(_, folder)| !placements.contains(folder)).map(|(watch, _)| *watch).collect();
    for watch in stale {
      unsafe { libc::inotify_rm_watch(fd, watch) };
      self.watches.remove(&watch);
    }
    let mut moved = Vec::new();
    let before: Vec<PathBuf> = self.watches.values().cloned().collect();
    let mut unwatched = Vec::new();
    for folder in &placements {
      if self.watches.values().any(|found| found == folder) || unwatched.contains(folder) {
        continue;
      }
      let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()) else { continue };
      let watch = (self.place)(fd, &path, WATCH_MASK);
      if watch >= 0 {
        self.watches.insert(watch, folder.clone());
        continue;
      }
      if !self.unwatched.contains(folder) {
        let reason = std::io::Error::last_os_error();
        eprintln!("warning: cannot watch {}: {}; reading it every {}s instead", folder.display(), reason, UNWATCHED_REREAD.as_secs());
      }
      unwatched.push(folder.clone());
    }
    self.unwatched = unwatched;
    if self.unwatched.is_empty() {
      self.reread_at = None;
    } else if self.reread_at.is_none() {
      self.reread_at = Some(std::time::Instant::now() + UNWATCHED_REREAD);
    }
    for ((project, _), folder) in self.wanted.iter().zip(&placements) {
      let placed = !before.contains(folder) && !self.unwatched.contains(folder);
      if placed && !moved.contains(project) {
        moved.push(project.clone());
      }
    }
    moved
  }

  fn ready(&self, timeout: std::time::Duration) -> bool {
    use std::os::fd::AsRawFd;
    let mut poll = libc::pollfd {
      fd: self.descriptor.as_raw_fd(),
      events: libc::POLLIN,
      revents: 0,
    };
    let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    unsafe { libc::poll(&mut poll, 1, millis) > 0 }
  }

  fn drain(&mut self) -> Vec<Heard> {
    use std::os::fd::AsRawFd;
    let mut heard = Vec::new();
    let mut buffer = [0u8; 16 * 1024];
    loop {
      let read = unsafe { libc::read(self.descriptor.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
      let Some(length) = usize::try_from(read).ok().filter(|length| *length > 0) else { break };
      let mut at = 0;
      let header = std::mem::size_of::<libc::inotify_event>();
      while at + header <= length {
        let event: libc::inotify_event = unsafe { std::ptr::read_unaligned(buffer[at..].as_ptr().cast()) };
        let name_length = event.len as usize;
        let name_bytes = &buffer[at + header..at + header + name_length];
        let name = std::str::from_utf8(name_bytes.split(|byte| *byte == 0).next().unwrap_or_default()).unwrap_or_default().to_string();
        at += header + name_length;
        if event.mask & libc::IN_Q_OVERFLOW != 0 {
          heard.push(Heard::Overflow);
          continue;
        }
        let Some(folder) = self.watches.get(&event.wd).cloned() else { continue };
        if event.mask & (libc::IN_IGNORED | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF) != 0 {
          self.watches.remove(&event.wd);
          heard.push(Heard::Lost(folder));
        } else {
          heard.push(Heard::Changed { folder, name });
        }
      }
    }
    heard
  }

  pub fn wait(&mut self, timeout: std::time::Duration) -> Vec<PathBuf> {
    self.heard.clear();
    if !self.pending.is_empty() {
      return std::mem::take(&mut self.pending);
    }
    let now = std::time::Instant::now();
    let until_reread = self.reread_at.map_or(timeout, |at| at.saturating_duration_since(now).min(timeout));
    if !self.ready(until_reread) {
      if let Some(at) = self.reread_at.filter(|at| *at <= now + timeout) {
        std::thread::sleep(at.saturating_duration_since(std::time::Instant::now()));
      }
      return self.reread_unwatched();
    }
    let mut heard = self.drain();
    let limit = std::time::Instant::now() + WATCH_SETTLE_LIMIT;
    while std::time::Instant::now() < limit && self.ready(WATCH_SETTLE.min(limit.saturating_duration_since(std::time::Instant::now()))) {
      heard.extend(self.drain());
    }
    let placements = self.placements();
    let mut reports = heard.clone();
    for ((_, want), placed) in self.wanted.iter().zip(&placements) {
      let stand_in = *placed != want.folder;
      let on_stand_in = heard.iter().any(|report| matches!(report, Heard::Changed { folder, .. } | Heard::Lost(folder) if folder == placed));
      if stand_in && on_stand_in {
        reports.push(Heard::Lost(want.folder.clone()));
      }
    }
    self.heard = heard;
    self.agent_logs = changed_agent_logs(&self.wanted, &reports);
    let mut changed = changed_projects(&self.wanted, &reports);
    for project in self.rearm().into_iter().chain(self.reread_unwatched()) {
      if !changed.contains(&project) {
        changed.push(project);
      }
    }
    changed
  }

  fn reread_unwatched(&mut self) -> Vec<PathBuf> {
    let due = self.reread_at.is_some_and(|at| std::time::Instant::now() >= at);
    if !due {
      return Vec::new();
    }
    self.reread_at = None;
    let mut found = self.rearm();
    let placements = self.placements();
    for ((project, _), folder) in self.wanted.iter().zip(&placements) {
      if self.unwatched.contains(folder) && !found.contains(project) {
        found.push(project.clone());
      }
    }
    found
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  fn wanted(folder: impl AsRef<Path>, name: Option<&str>) -> Wanted {
    Wanted {
      folder: folder.as_ref().to_path_buf(),
      name: name.map(String::from),
    }
  }

  struct Scratch(PathBuf);

  impl Scratch {
    fn new(name: &str) -> Scratch {
      let root = std::env::temp_dir().join(format!("saga-watcher-{}-{}", name, std::process::id()));
      let _ = fs::remove_dir_all(&root);
      fs::create_dir_all(&root).unwrap();
      Scratch(root)
    }
  }

  impl Drop for Scratch {
    fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
    }
  }

  const PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

  fn heard_project(watcher: &mut Watcher, project: &Path) -> bool {
    (0..5).any(|_| watcher.wait(PATIENCE).iter().any(|found| found == project))
  }

  #[test]
  fn a_state_folder_removed_and_recreated_still_reports_the_next_write() {
    let scratch = Scratch::new("rearm");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join(".saga/state")).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set([(project.clone(), vec![wanted(project.join(".saga/state"), None)])]);

    fs::remove_dir_all(project.join(".saga/state")).unwrap();
    assert!(heard_project(&mut watcher, &project));
    fs::create_dir_all(project.join(".saga/state")).unwrap();
    assert!(heard_project(&mut watcher, &project));
    fs::write(project.join(".saga/state/plan.toml"), "x").unwrap();

    assert!(heard_project(&mut watcher, &project));
  }

  #[test]
  fn a_folder_whose_watch_cannot_be_placed_is_still_read_on_a_slow_timer() {
    let scratch = Scratch::new("unwatched");
    let project = scratch.0.join("p");
    let state = project.join(".saga/state");
    fs::create_dir_all(&state).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.place = |_, _, _| -1;
    watcher.set([(project.clone(), vec![wanted(&state, None), wanted(&state, Some("plan.toml"))])]);
    let _ = watcher.wait(PATIENCE);

    let heard = heard_project(&mut watcher, &project);

    assert!(heard);
  }

  #[test]
  fn a_folder_whose_watch_cannot_be_placed_waits_for_the_slow_timer_when_set_again() {
    let scratch = Scratch::new("unwatched-again");
    let project = scratch.0.join("p");
    let state = project.join(".saga/state");
    fs::create_dir_all(&state).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.place = |_, _, _| -1;
    watcher.set([(project.clone(), vec![wanted(&state, None)])]);
    let _ = watcher.wait(PATIENCE);

    watcher.set([(project.clone(), vec![wanted(&state, None)])]);

    assert!(watcher.wait(std::time::Duration::from_millis(100)).is_empty());
  }

  #[test]
  fn several_writes_settle_into_one_batch_and_then_nothing() {
    let scratch = Scratch::new("settle");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join(".saga/state")).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set([(project.clone(), vec![wanted(project.join(".saga/state"), None)])]);

    watcher.wait(PATIENCE);
    for index in 0..3 {
      fs::write(project.join(format!(".saga/state/{}.toml", index)), "x").unwrap();
    }

    assert_eq!(watcher.wait(PATIENCE), vec![project]);
    assert_eq!(watcher.wait(std::time::Duration::from_millis(300)), Vec::<PathBuf>::new());
  }

  #[test]
  fn a_steady_stream_of_writes_reads_within_the_settle_limit() {
    let scratch = Scratch::new("stream");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join(".saga/agents")).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set([(project.clone(), vec![wanted(project.join(".saga/agents"), None)])]);
    watcher.wait(PATIENCE);
    let log = project.join(".saga/agents/plan.log");
    let writer = std::thread::spawn(move || {
      for index in 0..60 {
        fs::write(&log, index.to_string()).unwrap();
        std::thread::sleep(WATCH_SETTLE / 2);
      }
    });

    let started = std::time::Instant::now();
    let batch = watcher.wait(PATIENCE);
    let took = started.elapsed();
    writer.join().unwrap();

    assert_eq!((batch, watcher.agent_logs), (Vec::new(), vec![(project, String::from("plan"))]));
    assert!(took < WATCH_SETTLE_LIMIT * 3, "{:?}", took);
  }

  #[test]
  fn a_command_opening_the_lock_without_writing_wakes_nothing() {
    let scratch = Scratch::new("lock");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join(".saga")).unwrap();
    fs::write(project.join(".saga/lock"), "").unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set([(project.clone(), vec![wanted(project.join(".saga"), None)])]);
    watcher.wait(PATIENCE);

    drop(fs::OpenOptions::new().write(true).open(project.join(".saga/lock")).unwrap());

    assert_eq!(watcher.wait(std::time::Duration::from_millis(300)), Vec::<PathBuf>::new());
  }

  #[test]
  fn a_new_watch_reads_its_project_once_for_a_change_made_before_it_was_placed() {
    let scratch = Scratch::new("gap");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join(".saga/state")).unwrap();
    fs::write(project.join(".saga/state/plan.toml"), "changed after the read").unwrap();
    let mut watcher = Watcher::new().unwrap();

    watcher.set([(project.clone(), vec![wanted(project.join(".saga/state"), None)])]);

    assert_eq!(watcher.wait(std::time::Duration::ZERO), vec![project.clone()]);
    assert_eq!(watcher.wait(std::time::Duration::from_millis(300)), Vec::<PathBuf>::new());
  }

  #[test]
  fn a_new_input_in_a_folder_already_watched_reads_its_project_once() {
    let scratch = Scratch::new("subscribe");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join("sagas")).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set([(project.clone(), vec![wanted(project.join("sagas"), Some("plan.toml"))])]);
    watcher.wait(PATIENCE);

    watcher.set([(project.clone(), vec![wanted(project.join("sagas"), Some("plan.toml")), wanted(project.join("sagas"), Some("part.toml"))])]);

    assert_eq!(watcher.wait(std::time::Duration::ZERO), vec![project.clone()]);
    assert_eq!(watcher.wait(std::time::Duration::from_millis(300)), Vec::<PathBuf>::new());
  }

  #[test]
  fn an_input_whose_folder_appears_later_reports_its_creation() {
    let scratch = Scratch::new("input");
    let project = scratch.0.join("p");
    fs::create_dir_all(&project).unwrap();
    let mut watcher = Watcher::new().unwrap();
    let input = scratch.0.join("far/later/far.toml");
    watcher.set([(project.clone(), vec![wanted(scratch.0.join("far/later"), Some("far.toml"))])]);

    fs::create_dir_all(input.parent().unwrap()).unwrap();
    fs::write(&input, "x").unwrap();

    assert!(heard_project(&mut watcher, &project));
  }

  #[test]
  fn a_folder_that_exists_is_watched_itself() {
    assert_eq!(armed_at(Path::new("/a/b"), &|_| true), PathBuf::from("/a/b"));
  }

  #[test]
  fn a_missing_folder_is_watched_through_its_nearest_existing_ancestor() {
    assert_eq!(armed_at(Path::new("/a/b/c"), &|path| path == Path::new("/a")), PathBuf::from("/a"));
  }

  #[test]
  fn more_changes_than_the_queue_holds_read_every_project() {
    let scratch = Scratch::new("overflow");
    let project = scratch.0.join("p");
    fs::create_dir_all(&project).unwrap();
    let limit: usize = fs::read_to_string("/proc/sys/fs/inotify/max_queued_events").unwrap().trim().parse().unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set([(project.clone(), vec![wanted(&project, None)])]);
    watcher.wait(PATIENCE);

    fs::write(project.join("a"), "").unwrap();
    for _ in 0..limit {
      fs::rename(project.join("a"), project.join("b")).unwrap();
      fs::rename(project.join("b"), project.join("a")).unwrap();
    }

    assert_eq!(watcher.wait(PATIENCE), vec![project]);
    assert!(watcher.heard.contains(&Heard::Overflow));
  }

  #[test]
  fn a_change_beside_a_folder_still_missing_reads_its_project() {
    let scratch = Scratch::new("beside");
    let project = scratch.0.join("p");
    fs::create_dir_all(&project).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set([(project.clone(), vec![wanted(project.join("later"), None)])]);
    watcher.wait(PATIENCE);

    fs::write(project.join("other"), "").unwrap();

    assert_eq!(watcher.wait(PATIENCE), vec![project]);
  }

  #[test]
  fn a_folder_made_before_another_project_is_set_reads_its_own_project_too() {
    let scratch = Scratch::new("moved");
    let (first, second) = (scratch.0.join("first"), scratch.0.join("second"));
    fs::create_dir_all(&second).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set([(first.clone(), vec![wanted(&first, None)])]);
    watcher.wait(PATIENCE);
    fs::create_dir_all(&first).unwrap();

    watcher.set([(second.clone(), vec![wanted(&second, None)])]);

    assert_eq!(watcher.wait(std::time::Duration::ZERO), vec![second, first]);
  }
}

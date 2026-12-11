use crate::{projects, socket};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::{env, fs};

// How long the watcher gathers changes before reading, so one command's several writes cause one read.
pub(crate) const WATCH_SETTLE: std::time::Duration = std::time::Duration::from_millis(50);
// The longest a batch gathers after its first change, so a stream of writes still reads as it goes.
pub(crate) const WATCH_SETTLE_LIMIT: std::time::Duration = std::time::Duration::from_millis(100);

// A change the window wants to hear: any entry of `folder`, or only the one named `name` when set.
#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) struct Wanted {
  pub(crate) folder: PathBuf,
  pub(crate) name: Option<String>,
}

// What the kernel reported for a watch.
#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Heard {
  Changed { folder: PathBuf, name: String },
  // The folder was deleted, renamed or replaced, ending its watch.
  Lost(PathBuf),
  Overflow,
}

// Every change a project's reads depend on: its own folders, its requests under the state home, and each input its
// sagas read.
// Every tool's request folder is watched, and the folder holding them all, so a tool filing its first request wakes the
// read that then watches its folder too.
pub(crate) fn project_watches(home: &Path, project: &Path, inputs: &[PathBuf]) -> Vec<Wanted> {
  let relative = project.strip_prefix("/").unwrap_or(project);
  let folder = |path: PathBuf| Wanted { folder: path, name: None };
  let unlock = home.join("saga/unlock").join(relative);
  let mut tools: Vec<String> = fs::read_dir(&unlock)
    .map(|entries| {
      entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|tool| socket::plain_tool(tool) && tool != "saga")
        .collect()
    })
    .unwrap_or_default();
  tools.sort();
  let mut found = vec![
    folder(project.join(".saga")),
    folder(project.join(".saga/state")),
    folder(project.join(".saga/history")),
    folder(project.join(".saga/agents")),
    folder(unlock.clone()),
    folder(socket::request_folder(home, project, "saga")),
  ];
  for tool in tools {
    found.push(folder(unlock.join(tool)));
  }
  for input in inputs {
    let (Some(parent), Some(name)) = (input.parent(), input.file_name()) else { continue };
    found.push(Wanted {
      folder: parent.to_path_buf(),
      name: Some(name.to_string_lossy().into_owned()),
    });
  }
  found
}

// The folder a watch is placed on: the wanted folder once it exists, else its nearest existing ancestor.
pub(crate) fn armed_at(folder: &Path, exists: &dyn Fn(&Path) -> bool) -> PathBuf {
  folder.ancestors().find(|found| exists(found)).unwrap_or(Path::new("/")).to_path_buf()
}

// The projects a settled batch of reports changes, each project with what it wants; an overflow changes them all.
pub(crate) fn changed_projects(wanted: &[(PathBuf, Wanted)], heard: &[Heard]) -> Vec<PathBuf> {
  let mut found: Vec<PathBuf> = Vec::new();
  for (project, want) in wanted {
    let hit = heard.iter().any(|report| match report {
      Heard::Overflow => true,
      Heard::Lost(folder) => *folder == want.folder,
      Heard::Changed { folder, name } => *folder == want.folder && agent_log(folder, name).is_none() && want.name.as_ref().is_none_or(|wanted| wanted == name),
    });
    if hit && !found.contains(project) {
      found.push(project.clone());
    }
  }
  found
}

// The sagas whose agent log a settled batch changed, each with its project, so only their run output is read again.
pub(crate) fn changed_agent_logs(wanted: &[(PathBuf, Wanted)], heard: &[Heard]) -> Vec<(PathBuf, String)> {
  let mut found: Vec<(PathBuf, String)> = Vec::new();
  for (project, want) in wanted {
    for report in heard {
      let Heard::Changed { folder, name } = report else { continue };
      let Some(saga) = agent_log(folder, name) else { continue };
      let entry = (project.clone(), String::from(saga));
      if *folder == want.folder && !found.contains(&entry) {
        found.push(entry);
      }
    }
  }
  found
}

// The saga whose agent log or part log `name` in `folder` is, when `folder` is a project's `.saga/agents`.
fn agent_log<'a>(folder: &Path, name: &'a str) -> Option<&'a str> {
  if !folder.ends_with(".saga/agents") {
    return None;
  }
  name.strip_suffix(".log").or_else(|| name.strip_suffix(".part").and_then(|part| part.rsplit_once('.').map(|(saga, _)| saga)))
}

// A saga's inputs after an `--inputs` read: the list replaces the old one when it exits 0, and joins it when it exits 2.
pub(crate) fn inputs_after(old: &[PathBuf], listed: &[PathBuf], code: i32) -> Vec<PathBuf> {
  if code == 0 {
    return listed.to_vec();
  }
  let mut joined = old.to_vec();
  joined.extend(listed.iter().filter(|path| !old.contains(path)).cloned());
  joined
}

// One inotify descriptor holding every wanted change, each placed on its folder or nearest existing ancestor.
pub(crate) struct Watcher {
  descriptor: std::os::fd::OwnedFd,
  wanted: Vec<(PathBuf, Wanted)>,
  // Each watch's descriptor with the folder it sits on.
  watches: HashMap<i32, PathBuf>,
  // Projects whose watch was placed after their last read, so the next wait reads them for a change made in between.
  pending: Vec<PathBuf>,
  // Places one watch, returning its descriptor or -1, as inotify_add_watch does.
  place: Place,
  // Folders whose watch could not be placed, as when the user's inotify watches run out, each warned about once.
  unwatched: Vec<PathBuf>,
  // When the projects reading an unwatched folder are next read, so a change there still shows.
  reread_at: Option<std::time::Instant>,
  // The sagas whose agent log the last wait heard change, read again alone rather than with their whole project.
  agent_logs: Vec<(PathBuf, String)>,
}

// How often a project with a folder the watcher could not watch is read anyway.
pub(crate) const UNWATCHED_REREAD: std::time::Duration = std::time::Duration::from_secs(2);

type Place = fn(i32, &std::ffi::CStr, u32) -> i32;

fn add_watch(fd: i32, path: &std::ffi::CStr, mask: u32) -> i32 {
  // SAFETY: `path` is a valid NUL-terminated string for the length of the call.
  unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) }
}

// Every write, creation, removal or rename inside a folder, and the folder's own loss, which ends its watch; opening and
// closing a file unwritten is left out, since every saga command opens `.saga/lock` writable and its read would wake
// the window again.
const WATCH_MASK: u32 = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MODIFY | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_ONLYDIR;

impl Watcher {
  pub(crate) fn new() -> std::io::Result<Watcher> {
    use std::os::fd::FromRawFd;
    // SAFETY: inotify_init1 takes only flags and returns a new descriptor or -1.
    let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if raw < 0 {
      return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `raw` is a descriptor this call just opened and nothing else owns.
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
    })
  }

  // Replaces a project's wanted changes, placing a watch for each.
  pub(crate) fn set(&mut self, project: &Path, wanted: Vec<Wanted>) {
    // A new subscription on a folder already watched heard nothing before now, so its project is read once as well.
    let gained = wanted.iter().any(|want| !self.wanted.iter().any(|(found, had)| found == project && had == want));
    if gained && !self.pending.iter().any(|found| found == project) {
      self.pending.push(project.to_path_buf());
    }
    self.wanted.retain(|(found, _)| found != project);
    self.wanted.extend(wanted.into_iter().map(|want| (project.to_path_buf(), want)));
    for moved in self.rearm() {
      if !self.pending.contains(&moved) {
        self.pending.push(moved);
      }
    }
  }

  // The folder each wanted change sits on now.
  fn placements(&self) -> Vec<PathBuf> {
    self.wanted.iter().map(|(_, want)| armed_at(&want.folder, &|path| path.is_dir())).collect()
  }

  // Places a watch on every folder a wanted change sits on and removes the rest, returning the projects whose placement
  // moved, so each is read once in case a change landed while its watch was missing.
  fn rearm(&mut self) -> Vec<PathBuf> {
    use std::os::fd::AsRawFd;
    let placements = self.placements();
    let fd = self.descriptor.as_raw_fd();
    let stale: Vec<i32> = self.watches.iter().filter(|(_, folder)| !placements.contains(folder)).map(|(watch, _)| *watch).collect();
    for watch in stale {
      // SAFETY: `fd` is this watcher's open descriptor and `watch` one it gave out; a watch already gone fails harmlessly.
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
    // Every subscriber of a newly placed folder is read, not only the project that asked for it.
    for ((project, _), folder) in self.wanted.iter().zip(&placements) {
      let placed = !before.contains(folder) && !self.unwatched.contains(folder);
      if placed && !moved.contains(project) {
        moved.push(project.clone());
      }
    }
    moved
  }

  // Whether the descriptor has reports within `timeout`.
  fn ready(&self, timeout: std::time::Duration) -> bool {
    use std::os::fd::AsRawFd;
    let mut poll = libc::pollfd {
      fd: self.descriptor.as_raw_fd(),
      events: libc::POLLIN,
      revents: 0,
    };
    let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: `poll` is one valid pollfd for the length of the call.
    unsafe { libc::poll(&mut poll, 1, millis) > 0 }
  }

  // Every report waiting on the descriptor, each named by the folder its watch sits on.
  fn drain(&mut self) -> Vec<Heard> {
    use std::os::fd::AsRawFd;
    let mut heard = Vec::new();
    let mut buffer = [0u8; 16 * 1024];
    loop {
      // SAFETY: the buffer is writable for its whole length.
      let read = unsafe { libc::read(self.descriptor.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
      let Ok(length) = usize::try_from(read) else { break };
      if length == 0 {
        break;
      }
      let mut at = 0;
      let header = std::mem::size_of::<libc::inotify_event>();
      while at + header <= length {
        // SAFETY: the kernel wrote a whole event header at `at`, which may be unaligned.
        let event: libc::inotify_event = unsafe { std::ptr::read_unaligned(buffer[at..].as_ptr().cast()) };
        let name_length = event.len as usize;
        let name_bytes = &buffer[at + header..at + header + name_length];
        let name = String::from_utf8_lossy(name_bytes.split(|byte| *byte == 0).next().unwrap_or_default()).into_owned();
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

  // Blocks up to `timeout` for a change, then gathers changes for `WATCH_SETTLE`, at most `WATCH_SETTLE_LIMIT` in all,
  // and returns the projects they change, rearming any watch a folder's loss or arrival moved; empty when nothing changed.
  pub(crate) fn wait(&mut self, timeout: std::time::Duration) -> Vec<PathBuf> {
    if !self.pending.is_empty() {
      return std::mem::take(&mut self.pending);
    }
    let now = std::time::Instant::now();
    let until_reread = self.reread_at.map_or(timeout, |at| at.saturating_duration_since(now).min(timeout));
    if !self.ready(until_reread) {
      // A poll can return a little before its timeout, which would leave the reread not yet due.
      if let Some(at) = self.reread_at.filter(|at| *at <= now + timeout) {
        std::thread::sleep(at.saturating_duration_since(std::time::Instant::now()));
      }
      return self.reread_unwatched();
    }
    let mut heard = self.drain();
    let limit = std::time::Instant::now() + WATCH_SETTLE_LIMIT;
    while self.ready(WATCH_SETTLE.min(limit.saturating_duration_since(std::time::Instant::now()))) {
      heard.extend(self.drain());
      if std::time::Instant::now() >= limit {
        break;
      }
    }
    // A report on an ancestor standing in for a missing folder may be that folder appearing, so it reads the project.
    let placements = self.placements();
    let mut reports = heard.clone();
    for ((_, want), placed) in self.wanted.iter().zip(&placements) {
      let stand_in = *placed != want.folder;
      let on_stand_in = heard.iter().any(|report| matches!(report, Heard::Changed { folder, .. } | Heard::Lost(folder) if folder == placed));
      if stand_in && on_stand_in {
        reports.push(Heard::Lost(want.folder.clone()));
      }
    }
    self.agent_logs = changed_agent_logs(&self.wanted, &reports);
    let mut changed = changed_projects(&self.wanted, &reports);
    for project in self.rearm().into_iter().chain(self.reread_unwatched()) {
      if !changed.contains(&project) {
        changed.push(project);
      }
    }
    changed
  }

  // Once the slow timer comes due, retries every watch that could not be placed and returns each project reading an
  // unwatched folder, whose changes no report would bring.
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

// How long the watcher thread waits for a change before reporting an empty batch, so the loop sees projects sent over
// the socket without running any command.
const WATCH_IDLE: std::time::Duration = std::time::Duration::from_millis(250);

// Starts the thread that owns the watcher: it applies each project's wanted changes as they arrive and reports each
// settled batch of changed projects, an empty one when nothing changed; a watcher that cannot start reports nothing.
// One settled batch: the projects to read whole, and the sagas whose agent log alone changed.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Batch {
  pub(crate) projects: Vec<PathBuf>,
  pub(crate) agent_logs: Vec<(PathBuf, String)>,
}

pub(crate) fn start_watcher(sets: std::sync::mpsc::Receiver<(PathBuf, Vec<Wanted>)>) -> std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<Batch>>> {
  let (sender, batches) = std::sync::mpsc::channel();
  std::thread::spawn(move || {
    let Ok(mut watcher) = Watcher::new() else { return };
    loop {
      for (project, wanted) in sets.try_iter() {
        watcher.set(&project, wanted);
      }
      let projects = watcher.wait(WATCH_IDLE);
      let batch = Batch {
        projects,
        agent_logs: std::mem::take(&mut watcher.agent_logs),
      };
      if sender.send(batch).is_err() {
        break;
      }
    }
  });
  std::sync::Arc::new(std::sync::Mutex::new(batches))
}

// Every batch of changed projects queued since the last poll as one, blocking for the first, or `None` once the watcher
// is gone; the watcher sends a batch per change and per idle tick, so reading one per poll falls behind busy agents.
pub(crate) fn next_batches(batches: &std::sync::mpsc::Receiver<Batch>) -> Option<Batch> {
  let mut merged = batches.recv().ok()?;
  for batch in batches.try_iter() {
    for project in batch.projects {
      if !merged.projects.contains(&project) {
        merged.projects.push(project);
      }
    }
    for log in batch.agent_logs {
      if !merged.agent_logs.contains(&log) {
        merged.agent_logs.push(log);
      }
    }
  }
  Some(merged)
}

// The folders the window watches for itself: the registry's, so a newly registered project joins, and its executable's,
// so a new build replaces it.
pub(crate) fn window_folders() -> Vec<PathBuf> {
  let registry = projects::registry_under(env::var_os("XDG_STATE_HOME").as_deref(), env::var_os("HOME").as_deref());
  let executable = env::current_exe().ok();
  [registry, executable].into_iter().flatten().filter_map(|path| path.parent().map(Path::to_path_buf)).collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_batch_queued_during_a_poll_is_read_as_one() {
    let (sender, batches) = std::sync::mpsc::channel();
    let logs = |projects: Vec<PathBuf>, agent_logs: Vec<(PathBuf, String)>| Batch { projects, agent_logs };
    let plan = (PathBuf::from("/a"), String::from("plan"));
    for batch in [logs(vec![PathBuf::from("/a")], vec![plan.clone()]), Batch::default(), logs(vec![PathBuf::from("/b"), PathBuf::from("/a")], vec![plan.clone()])] {
      sender.send(batch).unwrap();
    }
    assert_eq!(next_batches(&batches), Some(logs(vec![PathBuf::from("/a"), PathBuf::from("/b")], vec![plan])));
    assert!(batches.try_recv().is_err());
  }

  fn wanted(folder: impl AsRef<Path>, name: Option<&str>) -> Wanted {
    Wanted {
      folder: folder.as_ref().to_path_buf(),
      name: name.map(String::from),
    }
  }

  fn changed(folder: &str, name: &str) -> Heard {
    Heard::Changed {
      folder: PathBuf::from(folder),
      name: String::from(name),
    }
  }

  #[test]
  fn a_project_watches_its_folders_requests_and_inputs() {
    let found = project_watches(Path::new("/home/state"), Path::new("/work/demo"), &[PathBuf::from("/work/demo/sagas/plan.toml")]);

    let expected = vec![
      wanted("/work/demo/.saga", None),
      wanted("/work/demo/.saga/state", None),
      wanted("/work/demo/.saga/history", None),
      wanted("/work/demo/.saga/agents", None),
      wanted("/home/state/saga/unlock/work/demo", None),
      wanted("/home/state/saga/unlock/work/demo/saga", None),
      wanted("/work/demo/sagas", Some("plan.toml")),
    ];
    assert_eq!(found, expected);
  }

  #[test]
  fn a_project_watches_every_other_tools_request_folder_it_finds() {
    let scratch = Scratch::new("tools");
    let unlock = scratch.0.join("saga/unlock/work/demo");
    for tool in ["another", "other", "saga", "Not A Tool"] {
      fs::create_dir_all(unlock.join(tool)).unwrap();
    }

    let found = project_watches(&scratch.0, Path::new("/work/demo"), &[]);

    let tools: Vec<&Wanted> = found.iter().filter(|want| want.folder.starts_with(&unlock) && want.folder != unlock).collect();
    let expected = [unlock.join("saga"), unlock.join("another"), unlock.join("other")].map(|folder| Wanted { folder, name: None });
    assert_eq!(tools, expected.iter().collect::<Vec<_>>());
  }

  // A fresh folder under the system temp folder, removed when dropped.
  struct Scratch(PathBuf);

  impl Scratch {
    fn new(name: &str) -> Scratch {
      let root = std::env::temp_dir().join(format!("saga-watch-{}-{}", name, std::process::id()));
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

  // Waits until a batch names `project`, so batches from earlier changes are passed over.
  fn heard_project(watcher: &mut Watcher, project: &Path) -> bool {
    (0..5).any(|_| watcher.wait(PATIENCE).iter().any(|found| found == project))
  }

  #[test]
  fn a_state_folder_removed_and_recreated_still_reports_the_next_write() {
    let scratch = Scratch::new("rearm");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join(".saga/state")).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set(&project, vec![wanted(project.join(".saga/state"), None)]);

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
    watcher.set(&project, vec![wanted(&state, None)]);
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
    watcher.set(&project, vec![wanted(&state, None)]);
    let _ = watcher.wait(PATIENCE);

    watcher.set(&project, vec![wanted(&state, None)]);

    assert!(watcher.wait(std::time::Duration::from_millis(100)).is_empty());
  }

  #[test]
  fn several_writes_settle_into_one_batch_and_then_nothing() {
    let scratch = Scratch::new("settle");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join(".saga/state")).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set(&project, vec![wanted(project.join(".saga/state"), None)]);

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
    watcher.set(&project, vec![wanted(project.join(".saga/agents"), None)]);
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
    watcher.set(&project, vec![wanted(project.join(".saga"), None)]);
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

    watcher.set(&project, vec![wanted(project.join(".saga/state"), None)]);

    assert_eq!(watcher.wait(std::time::Duration::ZERO), vec![project.clone()]);
    assert_eq!(watcher.wait(std::time::Duration::from_millis(300)), Vec::<PathBuf>::new());
  }

  #[test]
  fn a_new_input_in_a_folder_already_watched_reads_its_project_once() {
    let scratch = Scratch::new("subscribe");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join("sagas")).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set(&project, vec![wanted(project.join("sagas"), Some("plan.toml"))]);
    watcher.wait(PATIENCE);

    watcher.set(&project, vec![wanted(project.join("sagas"), Some("plan.toml")), wanted(project.join("sagas"), Some("part.toml"))]);

    assert_eq!(watcher.wait(std::time::Duration::ZERO), vec![project.clone()]);
    assert_eq!(watcher.wait(std::time::Duration::from_millis(300)), Vec::<PathBuf>::new());
  }

  #[test]
  fn a_project_with_no_saga_left_reports_a_saga_started_there() {
    let scratch = Scratch::new("dormant");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join(".saga")).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set(&project, project_watches(&scratch.0.join("home"), &project, &[]));

    fs::create_dir_all(project.join(".saga/state")).unwrap();
    fs::write(project.join(".saga/state/plan.toml"), "x").unwrap();

    assert!(heard_project(&mut watcher, &project));
  }

  #[test]
  fn an_input_whose_folder_appears_later_reports_its_creation() {
    let scratch = Scratch::new("input");
    let project = scratch.0.join("p");
    fs::create_dir_all(&project).unwrap();
    let mut watcher = Watcher::new().unwrap();
    let input = scratch.0.join("far/later/far.toml");
    watcher.set(&project, vec![wanted(scratch.0.join("far/later"), Some("far.toml"))]);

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
  fn a_change_to_a_named_file_changes_its_project_and_another_name_changes_none() {
    let watched = [(PathBuf::from("/p"), wanted("/p/sagas", Some("plan.toml")))];
    let heard = |name: &str| changed_projects(&watched, &[changed("/p/sagas", name)]);

    assert_eq!((heard("plan.toml"), heard("other.toml")), (vec![PathBuf::from("/p")], Vec::new()));
  }

  #[test]
  fn a_change_in_a_shared_folder_changes_every_project_subscribed_to_it() {
    let watched = [(PathBuf::from("/p"), wanted("/shared", None)), (PathBuf::from("/q"), wanted("/shared", None)), (PathBuf::from("/r"), wanted("/other", None))];

    let found = changed_projects(&watched, &[changed("/shared", "x")]);

    assert_eq!(found, vec![PathBuf::from("/p"), PathBuf::from("/q")]);
  }

  #[test]
  fn a_lost_watch_changes_its_projects() {
    let watched = [(PathBuf::from("/p"), wanted("/p/.saga/state", None))];

    assert_eq!(changed_projects(&watched, &[Heard::Lost(PathBuf::from("/p/.saga/state"))]), vec![PathBuf::from("/p")]);
  }

  #[test]
  fn an_agent_log_change_reads_no_project_whole() {
    let watched = [(PathBuf::from("/p"), wanted("/p/.saga/agents", None)), (PathBuf::from("/p"), wanted("/p/.saga/state", None))];

    let found = changed_projects(&watched, &[changed("/p/.saga/agents", "plan.log")]);

    assert_eq!(found, Vec::<PathBuf>::new());
  }

  #[test]
  fn an_agent_log_change_reads_only_that_sagas_run_output() {
    let watched = [(PathBuf::from("/p"), wanted("/p/.saga/agents", None)), (PathBuf::from("/p"), wanted("/p/.saga/state", None))];

    let found = changed_agent_logs(&watched, &[changed("/p/.saga/agents", "plan.log")]);

    assert_eq!(found, vec![(PathBuf::from("/p"), String::from("plan"))]);
  }

  #[test]
  fn an_overflow_changes_every_project_once() {
    let watched = [
      (PathBuf::from("/p"), wanted("/p/.saga", None)),
      (PathBuf::from("/p"), wanted("/p/.saga/state", None)),
      (PathBuf::from("/q"), wanted("/q/.saga", None)),
    ];

    assert_eq!(changed_projects(&watched, &[Heard::Overflow]), vec![PathBuf::from("/p"), PathBuf::from("/q")]);
  }

  #[test]
  fn a_whole_inputs_list_replaces_the_old_one() {
    let old = [PathBuf::from("/a"), PathBuf::from("/b")];

    assert_eq!(inputs_after(&old, &[PathBuf::from("/a"), PathBuf::from("/c")], 0), vec![PathBuf::from("/a"), PathBuf::from("/c")]);
  }

  #[test]
  fn a_failed_inputs_list_joins_the_old_one() {
    let old = [PathBuf::from("/a"), PathBuf::from("/b")];

    assert_eq!(inputs_after(&old, &[PathBuf::from("/a"), PathBuf::from("/c")], 2), vec![PathBuf::from("/a"), PathBuf::from("/b"), PathBuf::from("/c")]);
  }
}

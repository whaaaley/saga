use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

// How long a test's own processes get to end once its folder is gone.
const PATIENCE: Duration = Duration::from_secs(10);

/// Fails the test when a process still runs in the folder it deleted, and stops that process, so none outlives the tests.
pub fn nothing_in(folder: &Path) {
  nothing_in_within(folder, PATIENCE);
}

pub fn nothing_in_within(folder: &Path, patience: Duration) {
  let ends = Instant::now() + patience;
  // Linux names a process's folder by its real path, and the folder itself is gone, so its parent is what can still be resolved.
  let real = folder.parent().and_then(|parent| Some(parent.canonicalize().ok()?.join(folder.file_name()?)));
  let folder = real.as_deref().unwrap_or(folder);
  let mut found = running_in(folder);
  while !found.is_empty() && Instant::now() < ends {
    std::thread::sleep(Duration::from_millis(20));
    found = running_in(folder);
  }
  if found.is_empty() {
    return;
  }
  let _ = Command::new("kill").arg("-9").args(found.iter().map(|(pid, _)| pid)).output();
  let commands: Vec<&str> = found.iter().map(|(_, command)| command.trim()).collect();
  // A test that already fails says why itself, and a second panic would end the whole program.
  if !std::thread::panicking() {
    panic!("the test left running in {}: {}", folder.display(), commands.join(", "));
  }
}

// Each process whose folder is this one or below it, by its pid, with its command. Linux names a deleted folder `<path> (deleted)`.
#[cfg(target_os = "linux")]
fn running_in(folder: &Path) -> Vec<(String, String)> {
  let folder = folder.to_string_lossy();
  let inside = |path: &str| path.strip_prefix(folder.as_ref()).is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', ' ']));
  let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten();
  processes
    .filter(|process| std::fs::read_link(process.path().join("cwd")).is_ok_and(|path| inside(&path.to_string_lossy())))
    .map(|process| {
      let command = std::fs::read(process.path().join("cmdline")).unwrap_or_default();
      (process.file_name().to_string_lossy().into_owned(), String::from_utf8_lossy(&command).replace('\0', " "))
    })
    .collect()
}

// A Mac has no /proc, and lsof prints a process as three lines: its pid, its command and its folder.
#[cfg(target_os = "macos")]
fn running_in(folder: &Path) -> Vec<(String, String)> {
  let listed = Command::new("lsof").args(["-w", "-a", "-d", "cwd", "-F", "pcn"]).output().unwrap();
  // The test runs in a folder too, so a listing without the test itself shows nothing, and one that failed may miss any other.
  let own = format!("p{}", std::process::id());
  let complete = listed.status.success() && String::from_utf8_lossy(&listed.stdout).lines().any(|line| line == own);
  assert!(complete || std::thread::panicking(), "lsof did not list the running processes, {}: {}", listed.status, String::from_utf8_lossy(&listed.stderr));
  let (mut pid, mut command, mut found) = (String::new(), String::new(), Vec::new());
  for line in String::from_utf8_lossy(&listed.stdout).lines() {
    match line.split_at(1) {
      ("p", rest) => pid = rest.to_string(),
      ("c", rest) => command = rest.to_string(),
      ("n", rest) if Path::new(rest).starts_with(folder) => found.push((pid.clone(), command.clone())),
      _ => (),
    }
  }
  found
}

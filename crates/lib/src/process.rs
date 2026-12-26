use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "linux")]
#[path = "process/linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "process/mac.rs"]
mod system;

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub struct Identity {
  pub pid: u32,
  pub start: u64,
  pub boot: String,
}

pub fn now_millis() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
}

pub fn boot_id() -> String {
  system::boot_id()
}

pub fn start_time(pid: u32) -> Option<u64> {
  system::start_time(pid)
}

/// Whether a process has this pid, also one that has ended and is not reaped yet.
pub fn exists(pid: u32) -> bool {
  system::exists(pid)
}

/// The running program, by a path that on Linux holds even once an update has replaced its file.
pub fn this_program() -> std::io::Result<std::path::PathBuf> {
  system::this_program()
}

pub fn identity(pid: u32) -> Option<Identity> {
  Some(Identity {
    pid,
    start: start_time(pid)?,
    boot: boot_id(),
  })
}

pub fn alive(identity: &Identity) -> bool {
  identity.boot == boot_id() && start_time(identity.pid) == Some(identity.start)
}

pub fn exited_unreaped(pid: u32) -> bool {
  let id: libc::id_t = pid;
  unsafe {
    let mut info: libc::siginfo_t = std::mem::zeroed();
    libc::waitid(libc::P_PID, id, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) == 0 && info.si_pid() != 0
  }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Used {
  pub cpu: u64,
  pub memory: u64,
}

pub fn reap(pid: u32) -> std::io::Result<(std::process::ExitStatus, Used)> {
  use std::os::unix::process::ExitStatusExt;
  let id = i32::try_from(pid).map_err(std::io::Error::other)?;
  let mut status = 0;
  let mut used: libc::rusage = unsafe { std::mem::zeroed() };
  if unsafe { libc::wait4(id, &mut status, 0, &mut used) } != id {
    return Err(std::io::Error::last_os_error());
  }
  let millis = |time: libc::timeval| time.tv_sec as u64 * 1000 + time.tv_usec as u64 / 1000;
  let used = Used {
    cpu: millis(used.ru_utime) + millis(used.ru_stime),
    memory: used.ru_maxrss as u64 / system::PEAK_PER_KIB,
  };
  Ok((std::process::ExitStatus::from_raw(status), used))
}

fn started_by(pid: u32) -> Vec<u32> {
  let parents = system::parents();
  let mut tree = vec![pid];
  let mut next = 0;
  while next < tree.len() {
    let parent = tree[next];
    tree.extend(parents.iter().filter(|(_, of)| *of == parent).map(|(child, _)| *child));
    next += 1;
  }
  tree.split_off(1)
}

fn kill(id: i32) {
  unsafe {
    libc::kill(id, libc::SIGKILL);
  }
}

pub fn stop_group(pid: u32) {
  let Ok(group) = i32::try_from(pid) else { return };
  kill(-group);
}

/// Stops `pid`'s group and every process it started, also one that made a group of its own, as `timeout` does.
/// Once `pid` has exited, its group is all that can still be found.
pub fn stop_tree(pid: u32) {
  let below = started_by(pid);
  stop_group(pid);
  for id in below {
    stop_group(id);
    kill(id as i32);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::os::unix::process::CommandExt;
  use std::process::{Command, Stdio};

  fn started(run: &str) -> std::process::Child {
    Command::new("sh").args(["-c", run]).stdin(Stdio::null()).process_group(0).spawn().unwrap()
  }

  #[test]
  fn a_process_is_known_while_it_lives_and_not_after() {
    let mut child = started("sleep 60");
    let known = identity(child.id()).unwrap();

    assert!(!known.boot.is_empty());
    assert!(alive(&known));
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(!alive(&known));
  }

  #[test]
  fn a_process_exists_until_it_is_reaped() {
    let mut child = started("sleep 60");
    child.kill().unwrap();
    let id = child.id();
    let ended = (0..500).any(|_| (std::thread::sleep(std::time::Duration::from_millis(10)), exited_unreaped(id)).1);

    assert!(ended && exists(id));
    child.wait().unwrap();
    assert!(!exists(id));
  }

  #[test]
  fn another_process_under_the_same_pid_is_not_the_one_known() {
    let known = identity(std::process::id()).unwrap();

    assert!(!alive(&Identity { start: known.start + 1, ..known }));
  }

  #[test]
  fn a_process_is_found_below_the_one_that_started_it() {
    let mut child = started("sleep 60 & wait");
    let looked = std::iter::repeat_with(|| (std::thread::sleep(std::time::Duration::from_millis(10)), started_by(child.id())).1);

    let below = looked.take(500).find(|below| !below.is_empty()).unwrap_or_default();
    stop_tree(child.id());
    let (status, _) = reap(child.id()).unwrap();
    let _ = child.wait();

    assert_eq!(below.len(), 1);
    assert!(!status.success());
  }

  #[test]
  fn the_memory_a_process_took_is_told_in_kib() {
    let mut child = started("exec true");

    let (_, used) = reap(child.id()).unwrap();
    let _ = child.wait();

    assert!((100..100_000).contains(&used.memory), "{}", used.memory);
  }
}

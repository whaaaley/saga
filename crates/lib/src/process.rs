use serde::{Deserialize, Serialize};
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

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
  fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|id| id.trim().to_string()).unwrap_or_default()
}

fn stat(pid: u32, field: usize) -> Option<u64> {
  let stat = fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
  let (_, after) = stat.rsplit_once(')')?;
  after.split_whitespace().nth(field)?.parse().ok()
}

pub fn start_time(pid: u32) -> Option<u64> {
  stat(pid, 19)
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
  let millis = |time: libc::timeval| (time.tv_sec * 1000 + time.tv_usec / 1000) as u64;
  let used = Used {
    cpu: millis(used.ru_utime) + millis(used.ru_stime),
    memory: used.ru_maxrss as u64,
  };
  Ok((std::process::ExitStatus::from_raw(status), used))
}

fn started_by(pid: u32) -> Vec<u32> {
  let numbered = |entry: std::io::Result<fs::DirEntry>| entry.ok()?.file_name().to_str()?.parse().ok();
  let all: Vec<u32> = fs::read_dir("/proc").into_iter().flatten().filter_map(numbered).collect();
  let parents: Vec<(u32, u64)> = all.into_iter().filter_map(|child| Some((child, stat(child, 1)?))).collect();
  let mut tree = vec![pid];
  let mut next = 0;
  while next < tree.len() {
    let parent = u64::from(tree[next]);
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

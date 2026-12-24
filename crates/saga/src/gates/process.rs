use crate::progression::types::Identity;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn now_millis() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
}

pub(crate) fn boot_id() -> String {
  fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|id| id.trim().to_string()).unwrap_or_default()
}

pub(crate) fn start_time(pid: u32) -> Option<u64> {
  let stat = fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
  let (_, after) = stat.rsplit_once(')')?;
  after.split_whitespace().nth(19)?.parse().ok()
}

pub(crate) fn identity(pid: u32) -> Option<Identity> {
  Some(Identity {
    pid,
    start: start_time(pid)?,
    boot: boot_id(),
  })
}

pub(crate) fn own_identity() -> anyhow::Result<Identity> {
  identity(std::process::id()).ok_or_else(|| String::from("cannot read this process's start time from /proc")).map_err(anyhow::Error::msg)
}

pub(crate) fn alive(identity: &Identity) -> bool {
  identity.boot == boot_id() && start_time(identity.pid) == Some(identity.start)
}

pub(crate) fn exited_unreaped(pid: u32) -> bool {
  let id: libc::id_t = pid;
  unsafe {
    let mut info: libc::siginfo_t = std::mem::zeroed();
    libc::waitid(libc::P_PID, id, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) == 0 && info.si_pid() != 0
  }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Used {
  pub(crate) cpu: u64,
  pub(crate) memory: u64,
}

pub(crate) fn reap(pid: u32) -> std::io::Result<(std::process::ExitStatus, Used)> {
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

pub(crate) fn stop_group(pid: u32) {
  let Ok(group) = i32::try_from(pid) else { return };
  unsafe {
    libc::kill(-group, libc::SIGKILL);
  }
}

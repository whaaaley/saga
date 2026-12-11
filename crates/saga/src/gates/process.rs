use crate::state::types::Identity;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn now_millis() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
}

pub(crate) fn boot_id() -> String {
  fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|id| id.trim().to_string()).unwrap_or_default()
}

// A process's start time in clock ticks since boot, field 22 of /proc/<pid>/stat, read after the command name.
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

// Kills a runner's whole process group, which it leads.
// Whether a child has exited, leaving it unreaped so its pid, and the group id it leads, cannot be reused yet.
pub(crate) fn exited_unreaped(pid: u32) -> bool {
  let id: libc::id_t = pid;
  // SAFETY: waitid writes only into the zeroed siginfo it is given, and WNOWAIT leaves the child to be reaped later.
  unsafe {
    let mut info: libc::siginfo_t = std::mem::zeroed();
    libc::waitid(libc::P_PID, id, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) == 0 && info.si_pid() != 0
  }
}

pub(crate) fn stop_group(pid: u32) {
  let Ok(group) = i32::try_from(pid) else { return };
  // SAFETY: kill takes plain integers and touches no memory of this process.
  unsafe {
    libc::kill(-group, libc::SIGKILL);
  }
}

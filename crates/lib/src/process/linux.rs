use std::fs;
use std::path::PathBuf;

/// `ru_maxrss` counts in KiB.
pub(super) const PEAK_PER_KIB: u64 = 1;

pub(super) fn this_program() -> std::io::Result<PathBuf> {
  Ok(PathBuf::from("/proc/self/exe"))
}

pub(super) fn boot_id() -> String {
  fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|id| id.trim().to_string()).unwrap_or_default()
}

fn stat(pid: u32, field: usize) -> Option<u64> {
  let stat = fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
  let (_, after) = stat.rsplit_once(')')?;
  after.split_whitespace().nth(field)?.parse().ok()
}

pub(super) fn start_time(pid: u32) -> Option<u64> {
  stat(pid, 19)
}

pub(super) fn exists(pid: u32) -> bool {
  PathBuf::from("/proc").join(pid.to_string()).exists()
}

/// Every process with the one that started it.
pub(super) fn parents() -> Vec<(u32, u32)> {
  let numbered = |entry: std::io::Result<fs::DirEntry>| entry.ok()?.file_name().to_str()?.parse().ok();
  let all: Vec<u32> = fs::read_dir("/proc").into_iter().flatten().filter_map(numbered).collect();
  all.into_iter().filter_map(|child| Some((child, u32::try_from(stat(child, 1)?).ok()?))).collect()
}

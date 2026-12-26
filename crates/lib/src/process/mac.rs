use std::ffi::CStr;
use std::path::PathBuf;
use std::ptr::null_mut;

/// `ru_maxrss` counts in bytes.
pub(super) const PEAK_PER_KIB: u64 = 1024;

pub(super) fn this_program() -> std::io::Result<PathBuf> {
  std::env::current_exe()
}

pub(super) fn boot_id() -> String {
  let mut id = [0u8; 64];
  let mut length = id.len();
  let read = unsafe { libc::sysctlbyname(c"kern.bootsessionuuid".as_ptr(), id.as_mut_ptr().cast(), &mut length, null_mut(), 0) };
  let found = if read == 0 { CStr::from_bytes_until_nul(&id).ok() } else { None };
  found.map(|id| id.to_string_lossy().into_owned()).unwrap_or_default()
}

fn facts(pid: u32) -> Option<libc::proc_bsdinfo> {
  let mut facts: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
  let size = size_of::<libc::proc_bsdinfo>() as i32;
  let read = unsafe { libc::proc_pidinfo(i32::try_from(pid).ok()?, libc::PROC_PIDTBSDINFO, 0, (&raw mut facts).cast(), size) };
  (read == size).then_some(facts)
}

/// In microseconds since 1970.
pub(super) fn start_time(pid: u32) -> Option<u64> {
  facts(pid).map(|facts| facts.pbi_start_tvsec * 1_000_000 + facts.pbi_start_tvusec)
}

/// A process of another user refuses the signal, and is there all the same.
pub(super) fn exists(pid: u32) -> bool {
  let Some(id) = i32::try_from(pid).ok().filter(|id| *id > 0) else { return false };
  unsafe { libc::kill(id, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
}

/// Every process with the one that started it.
pub(super) fn parents() -> Vec<(u32, u32)> {
  let room = unsafe { libc::proc_listallpids(null_mut(), 0) }.max(0) as usize + 64;
  let mut all = vec![0i32; room];
  let found = unsafe { libc::proc_listallpids(all.as_mut_ptr().cast(), (room * size_of::<i32>()) as i32) };
  all.truncate(found.max(0) as usize);
  all.into_iter().filter_map(|pid| u32::try_from(pid).ok()).filter_map(|pid| Some((pid, facts(pid)?.pbi_ppid))).collect()
}

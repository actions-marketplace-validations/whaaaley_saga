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

fn stat<T: std::str::FromStr>(pid: u32, field: usize) -> Option<T> {
  let stat = fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
  let (_, after) = stat.rsplit_once(')')?;
  after.split_whitespace().nth(field)?.parse().ok()
}

/// A process that has ended keeps its entry until it is reaped, in state Z, and X while that happens.
pub(super) fn running(pid: u32) -> bool {
  stat::<char>(pid, 0).is_some_and(|state| !matches!(state, 'Z' | 'X'))
}

pub(super) fn start_time(pid: u32) -> Option<u64> {
  stat(pid, 19)
}

/// Every process with the one that started it.
pub(super) fn parents() -> Vec<(u32, u32)> {
  let numbered = |entry: std::io::Result<fs::DirEntry>| entry.ok()?.file_name().to_str()?.parse().ok();
  let all: Vec<u32> = fs::read_dir("/proc").into_iter().flatten().filter_map(numbered).collect();
  all.into_iter().filter_map(|child| Some((child, stat(child, 1)?))).collect()
}

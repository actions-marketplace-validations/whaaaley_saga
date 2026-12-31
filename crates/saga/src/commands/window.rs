use crate::Outcome;
use crate::commands::watch::windows_socket;
use saga_format::sockets::answers;
use std::path::PathBuf;
use std::process::Command;

pub(crate) fn window() -> Outcome {
  if windows_socket().is_some_and(|path| path.exists() && answers(&path)) {
    return Ok(0);
  }
  let mut found = Vec::new();
  if let Ok(executable) = std::env::current_exe() {
    found.push(executable.with_file_name("saga-window"));
  }
  found.push(PathBuf::from("saga-window"));
  for program in found {
    if let Ok(status) = Command::new(program).status() {
      return Ok(status.code().unwrap_or(1));
    }
  }
  Err(anyhow::Error::msg("saga-window not found; install it with cargo install --path crates/saga_window"))
}

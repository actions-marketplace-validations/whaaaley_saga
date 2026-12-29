use crate::gates::check::OUTPUT_GRACE;
use crate::state::agents::Log;
use lib::spawn;
use std::ffi::OsStr;
use std::io::Write;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const HOOK_TIMEOUT: Duration = Duration::from_secs(30);

/// What a hook's command printed on a piped standard output, or what went wrong, for a sentence that begins with the hook.
pub(crate) fn run(hook: &str, input: Option<&str>, env: &[(&str, &OsStr)], output: Stdio, limit: Duration) -> Result<String, String> {
  let mut command = spawn::command(hook, spawn::Start::Now, env, None);
  command.stdout(output).stderr(Stdio::piped());
  if input.is_some() {
    command.stdin(Stdio::piped());
  }
  let mut child = command.spawn().map_err(|error| format!("could not be started: {}", error))?;
  if let (Some(mut stream), Some(input)) = (child.stdin.take(), input.map(String::from)) {
    std::thread::spawn(move || stream.write_all(input.as_bytes()));
  }
  let (out, err) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
  let log = Log::none();
  let readers: Vec<_> = [
    child.stdout.take().map(|stream| log.follow(stream, Some(Arc::clone(&out)))),
    child.stderr.take().map(|stream| log.follow(stream, Some(Arc::clone(&err)))),
  ]
  .into_iter()
  .flatten()
  .collect();
  let waited = spawn::wait_for(&mut child, &readers, limit, Duration::from_millis(20)).map_err(|error| format!("could not be waited on: {}", error))?;
  let whole = spawn::drain(readers, OUTPUT_GRACE);
  let Some(status) = waited.exit.filter(|_| whole) else { return Err(String::from("timed out")) };
  let err = take(&err);
  if !status.success() {
    let code = status.code().map_or_else(|| String::from("by a signal"), |code| code.to_string());
    return Err(format!("exited {}: {}", code, String::from_utf8_lossy(&err).lines().next().unwrap_or_default()));
  }
  String::from_utf8(take(&out)).map_err(|_| String::from("printed text that is not UTF-8"))
}

fn take(held: &Arc<Mutex<Vec<u8>>>) -> Vec<u8> {
  held.lock().map(|mut bytes| std::mem::take(&mut *bytes)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_hook_past_its_limit_is_stopped() {
    let run = |limit: u64| run("sleep 0.3", Some("told"), &[], Stdio::null(), Duration::from_millis(limit));

    assert_eq!(run(50), Err(String::from("timed out")));
    assert_eq!(run(30_000), Ok(String::new()));
  }
}

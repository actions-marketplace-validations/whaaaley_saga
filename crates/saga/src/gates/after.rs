use crate::Outcome;
use crate::commands::hook;
use crate::config::{self, AFTER_READ, AFTER_WRITE};
use crate::gates::review;
use crate::output::warn;
use crate::output::wording::Sent;
use crate::progression::types::{Attempt, Gate};
use crate::requests::request;
use crate::state::{history, runners, store};
use anyhow::Context;
use lib::process;
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

/// How long a hook may run, in milliseconds.
const AFTER_LIMIT: u64 = 10 * 60 * 1000;

#[derive(Clone, Copy)]
pub(crate) enum Agent {
  Reviewer,
  Builder,
}

pub(crate) struct Ran {
  pub(crate) agent: Option<Agent>,
  pub(crate) step: usize,
}

/// The line a hook reads.
#[derive(Serialize, Deserialize)]
pub(crate) struct Line {
  project: PathBuf,
  saga: String,
  step: usize,
  hook: String,
  passed: bool,
}

pub(crate) fn agent_of(attempt: &Attempt) -> Option<Agent> {
  match attempt.gate {
    Gate::Review => Some(Agent::Reviewer),
    Gate::Check | Gate::Build | Gate::When => attempt.wrote.then_some(Agent::Builder),
  }
}

/// The file each hook holds a shared lock on for as long as it runs, however it ends.
fn held_by_hooks() -> anyhow::Result<fs::File> {
  let folder = request::project_state_folder().context("no folder to keep saga's state in")?;
  let path = folder.join("after-run.lock");
  let opened = fs::create_dir_all(&folder).and_then(|()| fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path));
  opened.with_context(|| format!("cannot open {}", path.display()))
}

pub(crate) fn runs() -> bool {
  held_by_hooks().is_ok_and(|file| matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)))
}

pub(crate) fn wait() {
  let _ = held_by_hooks().and_then(|file| file.lock().map_err(anyhow::Error::from));
}

/// Called under the project's lock, so no other agent starts before the hook does.
pub(crate) fn start(name: &str, ran: Ran, passed: bool) {
  let (key, hook) = match ran.agent {
    Some(Agent::Reviewer) => (AFTER_READ, "read"),
    Some(Agent::Builder) => (AFTER_WRITE, "write"),
    None => return,
  };
  let line = Line {
    project: config::project(),
    saga: String::from(name),
    step: ran.step,
    hook: String::from(hook),
    passed,
  };
  if let Err(problem) = begin(key, &line) {
    warn::warn(format!("saga.{} could not be started: {:#}", key, problem));
  }
}

/// Starts saga itself, which runs the hook and holds the lock as its standard output.
fn begin(key: &str, line: &Line) -> anyhow::Result<()> {
  let (path, read) = config::load();
  let Some(set) = review::hook_of(&path, &read, key)? else { return Ok(()) };
  let held = held_by_hooks()?;
  held.lock_shared().context("cannot lock the file its hooks hold")?;
  let mut command = std::process::Command::new(lib::process::this_program().context("cannot find the running saga")?);
  command.args(["after-run", &line.saga, &line.step.to_string(), key, &set.command, &serde_json::to_string(line)?, &AFTER_LIMIT.to_string()]);
  command.process_group(0).stdin(Stdio::null()).stdout(Stdio::from(held)).stderr(Stdio::null());
  let mut child = command.spawn()?;
  let recorded = process::identity(child.id()).map_or(Ok(()), |hook| runners::record_hook(&line.saga, &hook));
  std::thread::spawn(move || child.wait());
  recorded
}

pub(crate) fn run(name: &str, step: &str, key: &str, command: &str, line: &str, limit: &str) -> Outcome {
  let limit = Duration::from_millis(limit.parse().context("after-run takes its limit in milliseconds")?);
  let line = Sent::record(&serde_json::from_str(line).context("after-run takes the line of its hook")?)?;
  let Err(why) = hook::run(command, Some(&line), &[], Stdio::null(), limit) else { return Ok(0) };
  let _guard = store::lock()?;
  let state = store::read_state(name)?;
  history::record(&[format!("saga.{} failed after step {}: {}", key, step, why)]);
  store::write_state(name, &state)?;
  Ok(1)
}

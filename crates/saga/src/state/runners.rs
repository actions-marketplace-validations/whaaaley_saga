use crate::output::warn;
use crate::progression::types::STATES;
use crate::state::store;
use lib::process::{self, Identity};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Serialize, Deserialize, Default)]
struct Runners {
  #[serde(default)]
  runner: Vec<Identity>,
  /// The hooks that run after an agent, which nothing waits for before the saga ends.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  hook: Vec<Identity>,
}

pub(crate) fn runners_path(name: &str) -> String {
  format!("{}/{}.runners", STATES, name)
}

fn read_runners(name: &str) -> Runners {
  let Ok(bytes) = fs::read(runners_path(name)) else { return Runners::default() };
  String::from_utf8(bytes).ok().and_then(|body| toml::from_str(&body).ok()).unwrap_or_default()
}

fn write_runners(name: &str, runners: &Runners) -> anyhow::Result<()> {
  if runners.runner.is_empty() && runners.hook.is_empty() {
    return store::remove_present(Path::new(&runners_path(name)));
  }
  let text = toml::to_string(runners).map_err(anyhow::Error::from)?;
  store::write_file(&runners_path(name), &text)
}

pub(crate) fn record_runner(name: &str, runner: &Identity) -> anyhow::Result<()> {
  let mut runners = read_runners(name);
  runners.runner.retain(process::holds_pid);
  runners.runner.push(runner.clone());
  write_runners(name, &runners)
}

pub(crate) fn record_hook(name: &str, hook: &Identity) -> anyhow::Result<()> {
  let mut runners = read_runners(name);
  runners.hook.retain(process::alive);
  runners.hook.push(hook.clone());
  write_runners(name, &runners)
}

pub(crate) fn forget_runner(_guard: &fs::File, name: &str, pid: u32) {
  let mut runners = read_runners(name);
  runners.runner.retain(|runner| runner.pid != pid && process::holds_pid(runner));
  runners.hook.retain(process::alive);
  if let Err(problem) = write_runners(name, &runners) {
    warn::warn(format!("{:#}", problem));
  }
}

pub(crate) fn has_live_runners(name: &str) -> bool {
  read_runners(name).runner.iter().any(process::alive)
}

pub(crate) fn stop_runners(name: &str) {
  let runners = read_runners(name);
  for runner in runners.runner.iter().filter(|runner| process::holds_pid(runner)) {
    process::stop_group(runner.pid);
  }
  for hook in runners.hook.iter().filter(|hook| process::alive(hook)) {
    process::stop_tree(hook.pid);
  }
  let _ = fs::remove_file(runners_path(name));
}

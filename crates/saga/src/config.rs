use crate::gates::{placeholders, review};
use crate::rules;
use crate::state::agents::UNNAMED;
use anyhow::Context;
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

/// The hooks there are, with the places saga fills in each one's command.
const HOOKS: [(&str, &[&str]); 4] = [("read", &["review_dir"]), ("write", &["build_dir"]), ("issues", &[]), ("remind", &[])];

const LOCAL_CONFIG: &str = ".saga/config.toml";

pub(crate) const DEFAULT_ROUND_CAP: usize = 10;
const DEFAULT_MINUTES: u64 = 60;

type Table = Map<String, Value>;

/// A hook's command, and the name its agent is shown under. They are read together, so a name never goes to a run of another command.
#[derive(Clone)]
pub(crate) struct Hook {
  pub(crate) command: String,
  pub(crate) name: Option<String>,
}

/// What the config says of the project saga runs in.
#[derive(Default)]
pub(crate) struct Settings {
  saga: Table,
}

impl Settings {
  /// The hook with this name, if it has a command. A blank one turns off what the settings for every project name.
  pub(crate) fn hook(&self, name: &str) -> Option<Hook> {
    let hook = read_hook(name, self.saga.get("hooks")?.get(name)?).ok()?;
    Some(hook).filter(|hook| !hook.command.trim().is_empty())
  }

  pub(crate) fn reviewer(&self) -> anyhow::Result<Hook> {
    let missing = || file().map(|path| format!("no read hook set: run saga init or add saga.hooks.read to {}", path.display())).unwrap_or_default();
    self.hook("read").with_context(missing)
  }

  pub(crate) fn rule(&self, name: &str) -> Option<&Value> {
    self.saga.get("rules")?.get(name)
  }

  pub(crate) fn approve_for_me(&self) -> bool {
    self.saga.get("approve_for_me").and_then(Value::as_bool).unwrap_or(false)
  }

  pub(crate) fn round_cap(&self) -> usize {
    self.saga.get("round_cap").and_then(Value::as_u64).map_or(DEFAULT_ROUND_CAP, |cap| cap as usize)
  }

  pub(crate) fn remind_after(&self) -> u64 {
    self.saga.get("remind_after").and_then(Value::as_u64).unwrap_or(DEFAULT_MINUTES)
  }
}

pub(crate) fn global_dir() -> Option<PathBuf> {
  match std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
    Some(folder) => Some(PathBuf::from(folder).join("saga")),
    None => home().map(|home| home.join(".config/saga")),
  }
}

/// The one file that holds settings.
pub(crate) fn file() -> anyhow::Result<PathBuf> {
  global_dir().map(|folder| folder.join("config.toml")).context("no folder for config.toml: set XDG_CONFIG_HOME or HOME")
}

fn home() -> Option<PathBuf> {
  std::env::var_os("HOME").filter(|value| !value.is_empty()).map(PathBuf::from)
}

pub(crate) fn project() -> PathBuf {
  fs::canonicalize(".").unwrap_or_else(|_| PathBuf::from("."))
}

pub(crate) fn search_folders() -> Vec<PathBuf> {
  let mut folders = vec![project()];
  folders.extend(global_dir());
  folders
}

fn read_hook(name: &str, set: &Value) -> Result<Hook, String> {
  let not_a_command = || format!("saga.hooks.{} is not a command", name);
  let plain = |set: &Value| set.as_str().map(String::from).ok_or_else(not_a_command);
  let Some(table) = set.as_object().filter(|_| ["read", "write"].contains(&name)) else {
    return Ok(Hook { command: plain(set)?, name: None });
  };
  if let Some(key) = table.keys().find(|key| !["name", "run"].contains(&key.as_str())) {
    return Err(format!("saga.hooks.{} holds {}, and takes only name and run", name, key));
  }
  let command = plain(table.get("run").ok_or_else(|| format!("saga.hooks.{} has no run", name))?)?;
  let words = |called: &Value| called.as_str().map(|called| called.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|called| !called.is_empty());
  match table.get("name").map(words) {
    Some(None) => Err(format!("saga.hooks.{} has a name that is not a nonempty string", name)),
    Some(Some(called)) if called == UNNAMED => Err(format!("saga.hooks.{} has the name {}, which stands for no name", name, UNNAMED)),
    called => Ok(Hook { command, name: called.flatten() }),
  }
}

fn hooks_fault(hooks: &Value) -> Option<String> {
  let Some(hooks) = hooks.as_object() else { return Some(String::from("saga.hooks is not a table")) };
  hooks.iter().find_map(|(name, set)| {
    let Some((_, places)) = HOOKS.iter().find(|(hook, _)| hook == name) else {
      return Some(format!("saga.hooks.{} is not a hook", name));
    };
    match read_hook(name, set) {
      Ok(hook) => placeholders::refused(&hook.command, &format!("hooks.{}", name), places),
      Err(fault) => Some(fault),
    }
  })
}

/// What is wrong with one table of settings, if anything is.
fn fault(saga: &Table) -> Option<String> {
  let whole = |value: &Value| value.as_u64().is_some_and(|number| number >= 1);
  saga.iter().find_map(|(key, value)| match key.as_str() {
    "hooks" => hooks_fault(value),
    "rules" => value.as_object().map_or_else(|| Some(String::from("saga.rules is not a table")), rules::refused),
    "round_cap" | "remind_after" => (!whole(value)).then(|| format!("saga.{} is not a whole number of at least 1", key)),
    "approve_for_me" => (!value.is_boolean()).then(|| format!("saga.{} takes true or false", key)),
    _ => Some(format!("saga.{} is not a saga setting", key)),
  })
}

/// One table of settings, once nothing is wrong with it. A script a hook names is looked for beside the config.
fn table(saga: &Value, folder: &Path) -> anyhow::Result<Table> {
  let mut saga = saga.as_object().cloned().context("saga is not a table")?;
  if let Some(fault) = fault(&saga) {
    anyhow::bail!(fault);
  }
  for set in saga.get_mut("hooks").and_then(Value::as_object_mut).into_iter().flat_map(Map::values_mut) {
    let command = if set.is_object() { set.get_mut("run") } else { Some(set) };
    if let Some(Value::String(command)) = command {
      *command = review::rebase_command(command, folder);
    }
  }
  Ok(saga)
}

/// Hooks and rules are replaced one by one, any other setting whole.
fn overlay(into: &mut Table, over: Table) {
  for (key, value) in over {
    let own = if ["hooks", "rules"].contains(&key.as_str()) { into.get_mut(&key).and_then(Value::as_object_mut) } else { None };
    match (own, value) {
      (Some(own), Value::Object(over)) => own.extend(over),
      (_, value) => drop(into.insert(key, value)),
    }
  }
}

fn check_window(tables: &Table) -> anyhow::Result<()> {
  let Some(window) = tables.get("saga-window") else { return Ok(()) };
  let window = window.as_object().context("saga-window is not a table")?;
  let unknown = window.keys().find(|key| *key != "sound_command");
  unknown.map_or(Ok(()), |key| Err(anyhow::anyhow!("saga-window.{} is not a saga-window setting", key)))
}

fn expanded(key: &str) -> Option<PathBuf> {
  if let Some(rest) = key.strip_prefix("~/") {
    return home().map(|home| home.join(rest));
  }
  Path::new(key).is_absolute().then(|| PathBuf::from(key))
}

/// The folder a project's block names, and whether it means every project inside it.
fn named(key: &str) -> Option<(PathBuf, bool)> {
  let (folder, every) = key.strip_suffix("/**").map_or((key, false), |folder| (folder, true));
  let folder = folder.strip_suffix('/').filter(|folder| !folder.is_empty()).unwrap_or(folder);
  expanded(folder).map(|folder| (folder, every))
}

/// How closely a block names this project, if it does: its own path before a folder above it, and a longer path before a shorter.
pub(crate) fn rank(key: &str, here: &Path) -> Option<(bool, usize)> {
  let (folder, every) = named(key)?;
  let folder = fs::canonicalize(&folder).unwrap_or(folder);
  let matches = if every { here.starts_with(&folder) && here != folder } else { here == folder };
  matches.then(|| (!every, folder.as_os_str().len()))
}

/// The settings for this project alone, the closest last. Every block is checked, also another project's.
fn blocks(tables: &Table, folder: &Path) -> anyhow::Result<Vec<Table>> {
  let Some(projects) = tables.get("project") else { return Ok(Vec::new()) };
  let projects = projects.as_object().context("project is not a table")?;
  let here = project();
  let mut matched = Vec::new();
  for (key, block) in projects {
    let block = block.as_object().filter(|_| named(key).is_some()).with_context(|| format!("project.{} is not an absolute or ~/ path", key))?;
    if let Some(other) = block.keys().find(|name| *name != "saga") {
      anyhow::bail!("project.{} holds {}, and takes only saga", key, other);
    }
    let saga = block.get("saga").map(|saga| table(saga, folder)).transpose()?.unwrap_or_default();
    matched.extend(rank(key, &here).map(|rank| (rank, saga)));
  }
  matched.sort_by_key(|(rank, _)| *rank);
  Ok(matched.into_iter().map(|(_, saga)| saga).collect())
}

/// Settings from the config's text, its hooks' scripts looked for in this folder.
pub(crate) fn merged(text: &str, folder: &Path) -> anyhow::Result<Settings> {
  let tables: Table = toml::from_str(text).map_err(|error| anyhow::anyhow!("{}", error.message().trim()))?;
  check_window(&tables)?;
  let mut saga = tables.get("saga").map(|saga| table(saga, folder)).transpose()?.unwrap_or_default();
  blocks(&tables, folder)?.into_iter().for_each(|block| overlay(&mut saga, block));
  Ok(Settings { saga })
}

pub(crate) fn load() -> anyhow::Result<Settings> {
  let path = file()?;
  let own = format!("cannot read {}: settings stand in {} alone, this project's under [project.\"{}\".saga]", LOCAL_CONFIG, path.display(), project().display());
  anyhow::ensure!(!Path::new(LOCAL_CONFIG).exists(), own);
  let text = match fs::read_to_string(&path) {
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
    text => text.map_err(anyhow::Error::from),
  };
  let settings = text.and_then(|text| merged(&text, path.parent().unwrap_or(&path)));
  settings.map_err(|error| anyhow::anyhow!("cannot read {}: {:#}", path.display(), error))
}

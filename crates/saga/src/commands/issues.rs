use crate::commands::hook;
use crate::gates::review;
use crate::rules;
use crate::state::store;
use anyhow::Context;
use serde_json::{Map, Value};
use std::process::Stdio;

const KEYS: [&str; 7] = ["id", "title", "status", "priority", "labels", "deps", "link"];

pub(crate) fn issues() -> anyhow::Result<i32> {
  let (path, read) = crate::config::load();
  let path = path.as_path();
  let not_a_command = || format!("cannot read {}: saga.hooks.issues is not a command", path.display());
  let tools = review::tools_config_of(path, &read)?.unwrap_or_default();
  let rules = rules::load()?;
  let Some(setting) = tools.get(crate::config::ISSUES) else {
    println!("issues off");
    return Ok(0);
  };
  let command = setting.as_str().filter(|command| !command.trim().is_empty()).with_context(not_a_command)?;
  if store::started()?.is_empty() {
    println!("issues off");
    return Ok(0);
  }
  let printed = hook::run(command, None, &[], Stdio::piped(), rules.hook_limit).map_err(|why| anyhow::anyhow!("saga.hooks.issues {}", why))?;
  let issues = printed
    .lines()
    .enumerate()
    .filter(|(_, line)| !line.trim().is_empty())
    .map(|(index, line)| issue(line).with_context(|| format!("saga.hooks.issues line {} is not an issue", index + 1)))
    .collect::<Result<Vec<_>, _>>()?;
  for issue in issues {
    println!("{}", issue);
  }
  Ok(0)
}

fn issue(line: &str) -> anyhow::Result<String> {
  let value: Value = serde_json::from_str(line).map_err(anyhow::Error::from)?;
  let Some(object) = value.as_object() else { return Err(anyhow::Error::msg("it is not a JSON object")) };
  if let Some(unknown) = object.keys().find(|key| !KEYS.contains(&key.as_str())) {
    return Err(anyhow::anyhow!("{} is not an issue key", unknown));
  }
  let mut shaped: Vec<(&str, Value)> = Vec::new();
  for key in ["id", "title"] {
    shaped.push((key, Value::from(text(object, key)?.ok_or_else(|| format!("{} is missing", key)).map_err(anyhow::Error::msg)?)));
  }
  let status = text(object, "status")?.ok_or("status is missing").map_err(anyhow::Error::msg)?;
  let known = matches!(status.as_str(), "open" | "in_progress" | "closed");
  anyhow::ensure!(known, "status {} is not open, in_progress or closed", status);
  shaped.push(("status", Value::from(status)));
  if let Some(priority) = object.get("priority") {
    let priority = priority.as_u64().filter(|priority| *priority <= 4);
    let priority = priority.context("priority is not a whole number from 0 to 4")?;
    shaped.push(("priority", Value::from(priority)));
  }
  for key in ["labels", "deps"] {
    if let Some(list) = object.get(key) {
      let Some(items) = list.as_array() else { return Err(anyhow::anyhow!("{} is not a list", key)) };
      let not_text = || format!("{} holds an item that is not a nonempty one-line string", key);
      let texts = items.iter().map(|item| item.as_str().filter(|item| clean(item)).map(String::from).ok_or_else(not_text));
      shaped.push((key, Value::from(texts.collect::<Result<Vec<_>, _>>().map_err(anyhow::Error::msg)?)));
    }
  }
  if let Some(link) = text(object, "link")? {
    shaped.push(("link", Value::from(link)));
  }
  let fields = shaped.iter().map(|(key, value)| format!("{}:{}", Value::from(*key), value));
  Ok(format!("{{{}}}", fields.collect::<Vec<_>>().join(",")))
}

fn text(object: &Map<String, Value>, key: &str) -> anyhow::Result<Option<String>> {
  let Some(value) = object.get(key) else { return Ok(None) };
  let not_text = || format!("{} is not a nonempty one-line string", key);
  value.as_str().filter(|value| clean(value)).map(|value| Some(String::from(value))).ok_or_else(not_text).map_err(anyhow::Error::msg)
}

fn clean(value: &str) -> bool {
  !value.is_empty() && !value.chars().any(char::is_control)
}

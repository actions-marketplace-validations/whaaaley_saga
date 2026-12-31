use crate::gates::review;
use anyhow::Context;
use std::path::Path;

pub(crate) const BUILDER: &str = "builder";
pub(crate) const SIDEBAR: &str = "sidebar";
pub(crate) const SOUND: &str = "sound";

const KNOWN: [&str; 1] = [BUILDER];

const WINDOW: [&str; 2] = [SIDEBAR, SOUND];

pub(crate) fn enabled(name: &str) -> anyhow::Result<bool> {
  let (path, read) = crate::config::load();
  let Some(tools) = review::tools_config_of(&path, &read)? else { return Ok(true) };
  Ok(tools.get("features").and_then(|features| features.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(true))
}

pub(crate) const APPROVE_FOR_ME: &str = "approve_for_me";

fn approves(tools: Option<&serde_json::Map<String, serde_json::Value>>) -> bool {
  tools.and_then(|tools| tools.get(APPROVE_FOR_ME)).and_then(serde_json::Value::as_bool).unwrap_or(false)
}

pub(crate) fn approves_for_user() -> bool {
  let (path, read) = crate::config::load();
  review::tools_config_of(&path, &read).is_ok_and(|tools| approves(tools.as_ref()))
}

pub(crate) fn refuse_bad_approval(path: &Path, tools: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  let fits = tools.get(APPROVE_FOR_ME).is_none_or(|value| value.is_boolean());
  anyhow::ensure!(fits, "{} in {} takes true or false", APPROVE_FOR_ME, path.display());
  Ok(())
}

pub(crate) fn window_enabled(name: &str) -> anyhow::Result<bool> {
  let (path, read) = crate::config::load();
  review::tools_config_of(&path, &read)?;
  let config: serde_json::Value = read.ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
  Ok(config.get("saga-window").and_then(|window| window.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(true))
}

pub(crate) fn refuse_bad_window(path: &Path, config: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  let Some(window) = config.get("saga-window") else { return Ok(()) };
  let window = window.as_object().with_context(|| format!("cannot read {}: saga-window is not an object", path.display()))?;
  for (setting, value) in window {
    let known = WINDOW.contains(&setting.as_str());
    anyhow::ensure!(known, "cannot read {}: saga-window.{} is not a saga-window setting", path.display(), setting);
    anyhow::ensure!(value.is_boolean(), "cannot read {}: saga-window.{} takes true or false", path.display(), setting);
  }
  Ok(())
}

pub(crate) fn refuse_unknown(path: &Path, tools: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  let Some(features) = tools.get("features") else { return Ok(()) };
  let features = features.as_object().with_context(|| format!("cannot read {}: saga.features is not an object", path.display()))?;
  for (feature, value) in features {
    let known = KNOWN.contains(&feature.as_str());
    anyhow::ensure!(known, "unknown feature {} in {}; known: {}", feature, path.display(), KNOWN.join(", "));
    anyhow::ensure!(value.is_boolean(), "feature {} in {} takes true or false", feature, path.display());
  }
  Ok(())
}

pub(crate) fn list() -> crate::Outcome {
  let (path, read) = crate::config::load();
  let approves = approves(review::tools_config_of(&path, &read)?.as_ref());
  println!("{} {}", APPROVE_FOR_ME, if approves { "on" } else { "off" });
  for name in KNOWN {
    println!("{} {}", name, if enabled(name)? { "on" } else { "off" });
  }
  for name in WINDOW {
    println!("{} {}", name, if window_enabled(name)? { "on" } else { "off" });
  }
  Ok(0)
}

use std::fs;
use std::path::Path;

const STARTER: &str = include_str!("../../../../library/rules.toml");

// Saga starts nothing without its rules, so a test whose own config is about something else gets the first ones.
pub fn rules(root: &Path) {
  let config = root.join("config-home/saga/config.toml");
  let text = if config.exists() { fs::read_to_string(&config).unwrap() } else { String::new() };
  if text.contains("rules") {
    return;
  }
  fs::create_dir_all(config.parent().unwrap()).unwrap();
  let (_, rules) = STARTER.split_once("[saga.rules]").unwrap();
  fs::write(config, format!("{}\n[saga.rules]{}", text, rules)).unwrap();
}

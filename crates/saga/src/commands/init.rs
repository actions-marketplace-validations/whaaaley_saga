use crate::Outcome;
use crate::output::message::{self, Message, Said};
use crate::output::print;
use crate::output::wording;
use crate::rules;
use anyhow::Context;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table, TableLike, TomlError};

const STOP_HOOK: [&str; 4] = [
  "",
  "stop hook: saga go --session <id>",
  "  set the program that runs your agent to run it in the background each time the agent stops, and to wake the agent when it exits 2",
  "  for Claude Code, copy the two hooks from https://github.com/whaaaley/saga/blob/main/docs/harness.md#claude-code-hooks",
];

fn hides_the_global(local: &str) -> bool {
  let document = fs::read_to_string(local).ok().and_then(|text| text.parse::<DocumentMut>().ok());
  document.is_some_and(|document| document.get("saga").and_then(|saga| saga.get("hooks")?.get("read")).is_some())
}

fn reviewer_file() -> PathBuf {
  let local = crate::config::LOCAL_CONFIG;
  crate::config::global_file().filter(|_| !hides_the_global(local)).unwrap_or_else(|| PathBuf::from(local))
}

fn ask_read_hook() -> anyhow::Result<()> {
  let (shown, read) = crate::config::load();
  let set = crate::gates::review::hook_of(&shown, &read, crate::config::READ)?.is_some();
  if set {
    message::print(&Message::Said(Said::KeptConfig));
    return Ok(());
  }
  let path = reviewer_file();
  print!("{}", message::prompt(&Message::Said(Said::ReadPrompt)));
  std::io::stdout().flush().map_err(anyhow::Error::from)?;
  let answer = std::io::stdin().lines().next().transpose().with_context(|| "cannot read the answer")?.unwrap_or_default();
  println!();
  let answer = answer.trim();
  if answer.is_empty() {
    message::print(&Message::Said(Said::ReadUnset(path.display().to_string())));
    return Ok(());
  }
  let mut document = read_config(&path)?;
  if !document.contains_key("saga") {
    document.insert("saga", toml_edit::Item::Table(toml_edit::Table::new()));
  }
  document["saga"]["hooks"]["read"] = toml_edit::value(answer);
  write_out(&path, &document.to_string())
}

/// Puts each rule and setting the config has no value for into it. What is there stays as it is.
fn write_rules() -> anyhow::Result<()> {
  let path = crate::config::global_file().unwrap_or_else(|| PathBuf::from(crate::config::LOCAL_CONFIG));
  let mut document = read_config(&path)?;
  let before = document.to_string();
  let starter: DocumentMut = rules::STARTER.parse()?;
  if before.trim().is_empty() {
    return write_out(&path, rules::STARTER);
  }
  fill(document.as_table_mut(), starter.as_table(), true);
  let after = document.to_string();
  if after == before { Ok(()) } else { write_out(&path, &after) }
}

/// A table on one line has no room for comments, so there the values go in without them.
fn fill(into: &mut dyn TableLike, from: &Table, commented: bool) {
  for (name, item) in from {
    let Some(own) = into.get_mut(name) else {
      let mut added = item.clone();
      if let Some(table) = added.as_table_mut() {
        table.set_position(None);
      }
      into.insert(name, if commented { added } else { plain(added) });
      continue;
    };
    let one_line = own.is_inline_table();
    if let (Some(own), Ok(from)) = (own.as_table_like_mut(), item.clone().into_table()) {
      fill(own, &from, commented && !one_line);
    }
  }
}

fn plain(item: Item) -> Item {
  let Ok(mut value) = item.into_value() else { return Item::None };
  if let Some(table) = value.as_inline_table_mut() {
    table.iter_mut().for_each(|(_, value)| value.decor_mut().clear());
  }
  value.decor_mut().clear();
  Item::Value(value)
}

fn read_config(path: &Path) -> anyhow::Result<DocumentMut> {
  let text = if path.exists() {
    fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?
  } else {
    String::new()
  };
  text.parse().map_err(|error: TomlError| anyhow::anyhow!("cannot read {}: {}", path.display(), error.message()))
}

fn write_out(path: &Path, text: &str) -> anyhow::Result<()> {
  path.parent().map(fs::create_dir_all).transpose().with_context(|| format!("cannot write {}", path.display()))?;
  fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))?;
  message::print(&Message::Said(Said::Wrote(path.display().to_string())));
  Ok(())
}

/// Writes the wording once, for the user to change. A file that is there stays as it is.
fn write_wording() -> anyhow::Result<()> {
  let path = wording::path()?;
  if path.exists() {
    return Ok(());
  }
  write_out(&path, wording::STARTER)
}

pub(crate) fn init() -> Outcome {
  ask_read_hook()?;
  write_rules()?;
  write_wording()?;
  print::print_lines(STOP_HOOK.map(String::from).to_vec());
  print::print_lines(print::hint_lines(wording::Said::SetUp));
  Ok(0)
}

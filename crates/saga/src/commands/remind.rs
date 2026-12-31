use crate::Outcome;
use crate::commands::{hook, status};
use crate::config::{self, REMIND};
use crate::gates::{outcome, review};
use crate::output::message::{self, Message, TOOK_EDIT};
use crate::output::print::Shown;
use crate::output::wording::{self, Sent, Wording};
use crate::progression::machine::{self, Decision, Stop};
use crate::progression::types::State;
use crate::requests::request;
use crate::rules;
use crate::state::{history, owners, store};
use anyhow::Context;
use lib::process;
use std::ffi::OsStr;
use std::fs;
use std::process::Stdio;
use std::time::UNIX_EPOCH;

const DEFAULT_MINUTES: u64 = 60;

const MINUTE: u64 = 60 * 1000;

const NANOS_IN_A_MILLI: u64 = 1_000_000;

pub(crate) fn remind() -> Outcome {
  let (path, read) = config::load();
  let tools = review::tools_config_of(&path, &read)?.unwrap_or_default();
  let after = review::whole_number(&path, &tools, "remind_after")?.unwrap_or(DEFAULT_MINUTES);
  let rules = rules::load()?;
  let Some(command) = tools.get(REMIND).and_then(|command| command.as_str()).filter(|command| !command.trim().is_empty()) else {
    return Ok(0);
  };
  let wording = wording::load()?.reminder()?;
  let mut failures = Vec::new();
  for name in status::listed()? {
    let Some((session, reminder)) = due(&name, after.saturating_mul(MINUTE), &wording)? else { continue };
    let env = [("SAGA_NAME", OsStr::new(&name)), ("SAGA_SESSION", OsStr::new(&session))];
    match hook::run(command, Some(&reminder), &env, Stdio::null(), rules.hook_limit) {
      Ok(_) => println!("reminded: {}", name),
      Err(why) => failures.push(format!("saga.hooks.remind failed for {}: {}", name, why)),
    }
  }
  anyhow::ensure!(failures.is_empty(), "{}", failures.join("; "));
  Ok(0)
}

/// Whose saga it is and its reminder, once it has stood still this long, noted as sent before anything runs.
fn due(name: &str, after: u64, wording: &Wording) -> anyhow::Result<Option<(String, Sent)>> {
  let _guard = store::lock_to_read()?;
  let Ok((saga, state)) = store::load(name) else { return Ok(None) };
  let state = outcome::as_it_stands(name, state);
  let shown = Shown { name, saga: &saga, state: &state };
  let seen = shown.seen();
  let asks_when = seen.decision == Decision::InFlight && machine::pending(&saga, &state).is_some();
  if asks_when || matches!(seen.decision, Decision::Stop(Stop::Until(_))) || !matches!(status::word(&seen.decision), "running" | "agent") {
    return Ok(None);
  }
  let folder = request::project_state_folder().context("no folder to keep saga's state in")?.join("reminded");
  let sent = fs::metadata(folder.join(name)).and_then(|file| file.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
  let (now, moved) = (process::now_millis(), moved(name, &state)?);
  let still_since = moved.max(sent.map_or(0, |at| at.as_millis() as u64));
  if now.saturating_sub(still_since) < after {
    return Ok(None);
  }
  let note = folder.join(name);
  fs::create_dir_all(&folder).and_then(|_| fs::write(&note, "")).with_context(|| format!("cannot write {}", note.display()))?;
  let block = message::render(&Message::Block(Box::new(shown.block(&seen)?)));
  let reminder = wording.filled(&[("saga", &saga.name), ("minutes", &((now - moved) / MINUTE).to_string()), ("status", &block.join("\n"))]);
  Ok(Some((owners::owner(name).unwrap_or_default(), reminder)))
}

/// When the saga last moved: anything its history holds but a taken edit, or the start of what runs now, or else its own.
fn moved(name: &str, state: &State) -> anyhow::Result<u64> {
  let recorded = history::read_history(name).with_context(|| format!("cannot read {}", history::history_path(name)))?;
  let events = history::whole_lines(&recorded).filter_map(history::history_line);
  let last = events.filter(|(run, .., event)| *run == state.run && !event.starts_with(TOOK_EDIT)).map(|(_, _, at, _)| at).max();
  let running = state.running().as_ref().map(|attempt| attempt.started);
  Ok(last.max(running).unwrap_or(state.run / NANOS_IN_A_MILLI))
}

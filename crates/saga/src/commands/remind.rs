use crate::Outcome;
use crate::commands::{hook, status};
use crate::config::{self, REMIND};
use crate::format::saga::Saga;
use crate::gates::{outcome, review};
use crate::output::message::{self, Message, TOOK_EDIT};
use crate::output::print::Shown;
use crate::output::wording::{self, Sent, Wording};
use crate::progression::machine::{self, Decision, Stop};
use crate::progression::types::State;
use crate::requests::{question, request};
use crate::rules;
use crate::state::{history, owners, store};
use anyhow::Context;
use lib::local_time::Moment;
use lib::process;
use saga_format::history::{history_line, whole_lines};
use saga_format::status as form;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_MINUTES: u64 = 60;

const MINUTE: u64 = 60 * 1000;

const HALF_HOUR: u64 = 30 * MINUTE;

const REMINDED: &str = "reminded";

const TOLD_PAUSED: &str = "reminded-paused";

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

/// Tells a session that works on that its saga is paused: once after the pause, then once in each half hour. Whatever runs this after each of the agent's tools wakes nobody.
pub(crate) fn paused(session: &str) -> Outcome {
  let found = owners::places(session)?;
  for project in found.here.iter().chain(&found.elsewhere) {
    owners::enter(project)?;
    for name in store::started()?.into_iter().filter(|name| owners::owner(name).as_deref() == Some(session)) {
      if let Some(line) = pause_untold(&name)? {
        print!("{}", line.ended());
      }
    }
  }
  Ok(0)
}

/// What to tell of the saga's pause, noted as told before its words are read, so missing ones are named as seldom.
fn pause_untold(name: &str) -> anyhow::Result<Option<Sent>> {
  let pauses = |saga: &Saga, state: State| matches!(question::decision(saga, &outcome::as_it_stands(name, state)), Decision::Stop(Stop::Paused));
  if !store::load(name).is_ok_and(|(saga, state)| pauses(&saga, state)) {
    return Ok(None);
  }
  let _guard = store::lock_to_read()?;
  let (saga, state) = store::load(name)?;
  let note = note(TOLD_PAUSED, name)?;
  let since = last_event(name, &state, |event| event.starts_with(machine::PAUSED))?;
  if !pauses(&saga, state.clone()) || !is_untold(since.unwrap_or_default(), noted(&note), process::now_millis()) {
    return Ok(None);
  }
  keep(&note)?;
  let since = Moment::at(since.unwrap_or_else(process::now_millis)).written();
  Ok(Some(wording::load()?.paused()?.filled(&[("saga", &saga.name), ("step", &(state.at(&saga) + 1).to_string()), ("since", &since)])))
}

/// Whether nothing told of a pause since it took hold, or not for half an hour. All of them are times in milliseconds.
fn is_untold(paused: u64, told: Option<u64>, now: u64) -> bool {
  told.is_none_or(|told| told < paused || now.saturating_sub(told) >= HALF_HOUR)
}

fn note(folder: &str, name: &str) -> anyhow::Result<PathBuf> {
  Ok(request::project_state_folder().context("no folder to keep saga's state in")?.join(folder).join(name))
}

/// When the note was last kept.
fn noted(note: &Path) -> Option<u64> {
  let at = fs::metadata(note).and_then(|file| file.modified()).ok()?;
  at.duration_since(UNIX_EPOCH).ok().map(|at| at.as_millis() as u64)
}

/// Dated by the clock the pauses are dated by, since the file system's own runs a little behind it.
fn keep(note: &Path) -> anyhow::Result<()> {
  let folder = note.parent().unwrap_or(note);
  let dated = |_| fs::File::create(note)?.set_modified(SystemTime::now());
  fs::create_dir_all(folder).and_then(dated).with_context(|| format!("cannot write {}", note.display()))
}

/// Whose saga it is and its reminder, once it has stood still this long, noted as sent before anything runs.
fn due(name: &str, after: u64, wording: &Wording) -> anyhow::Result<Option<(String, Sent)>> {
  let _guard = store::lock_to_read()?;
  let Ok((saga, state)) = store::load(name) else { return Ok(None) };
  let state = outcome::as_it_stands(name, state);
  let shown = Shown { name, saga: &saga, state: &state };
  let seen = shown.seen();
  let asks_when = seen.decision == Decision::InFlight && machine::pending(&saga, &state).is_some();
  if asks_when || matches!(seen.decision, Decision::Stop(Stop::Until(_))) || !matches!(status::standing(&seen.decision), form::State::Running | form::State::Agent) {
    return Ok(None);
  }
  let note = note(REMINDED, name)?;
  let (now, moved) = (process::now_millis(), moved(name, &state)?);
  if now.saturating_sub(moved.max(noted(&note).unwrap_or_default())) < after {
    return Ok(None);
  }
  keep(&note)?;
  let block = message::render(&Message::Block(Box::new(shown.block(&seen)?)));
  let reminder = wording.filled(&[("saga", &saga.name), ("minutes", &((now - moved) / MINUTE).to_string()), ("status", &block.join("\n"))]);
  Ok(Some((owners::owner(name).unwrap_or_default(), reminder)))
}

/// When the saga last moved: anything its history holds but a taken edit, or the start of what runs now, or else its own.
fn moved(name: &str, state: &State) -> anyhow::Result<u64> {
  let last = last_event(name, state, |event| !event.starts_with(TOOK_EDIT))?;
  let running = state.running().as_ref().map(|attempt| attempt.started);
  Ok(last.max(running).unwrap_or(state.run / NANOS_IN_A_MILLI))
}

/// When this run's history last recorded such an event.
pub(crate) fn last_event(name: &str, state: &State, is_it: impl Fn(&str) -> bool) -> anyhow::Result<Option<u64>> {
  let recorded = history::read_history(name).with_context(|| format!("cannot read {}", history::history_path(name)))?;
  let events = whole_lines(&recorded).filter_map(history_line);
  Ok(events.filter(|(run, .., event)| *run == state.run && is_it(event)).map(|(_, _, at, _)| at).max())
}

#[cfg(test)]
mod tests {
  use super::{is_untold, keep, noted};
  use lib::process;
  use std::fs;

  #[test]
  fn a_note_kept_after_a_pause_is_never_dated_before_it() {
    let note = std::env::temp_dir().join(format!("saga-kept-note-{}", std::process::id()));

    let early = (0..500).filter(|_| {
      let paused = process::now_millis();
      keep(&note).unwrap();
      noted(&note) < Some(paused)
    });
    let early = early.count();
    fs::remove_file(&note).unwrap();

    assert_eq!(early, 0);
  }

  #[test]
  fn a_pause_is_told_once_and_again_after_a_full_half_hour() {
    let (paused, told, half_hour) = (5_000_000, 5_000_001, 1_800_000);

    assert!(is_untold(paused, None, paused));
    assert!(is_untold(paused, Some(paused - 1), paused));
    assert!(!is_untold(paused, Some(told), told));
    assert!(!is_untold(paused, Some(told), told + half_hour - 1));
    assert!(is_untold(paused, Some(told), told + half_hour));
  }
}

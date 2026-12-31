use crate::gates::changes;
use crate::requests::request;
use crate::rules;
use crate::state::{owners, store};
use saga_format::status::{Saga, State, Worked};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How far the file system's clock may run behind.
const CLOCK_LAG: Duration = Duration::from_millis(10);

/// Notes on each stopped saga when its agent last did something.
pub(crate) fn add_to(sagas: &mut [Saga]) -> anyhow::Result<()> {
  for saga in sagas.iter_mut().filter(|saga| saga.state == State::Paused) {
    let since = store::read_state(&saga.name)?.paused;
    saga.worked = since.map(|at| Worked { at, until: at });
  }
  if !sagas.iter().any(|saga| saga.state == State::Agent) {
    return Ok(());
  }
  let (rules, edited) = (rules::load()?, edited());
  for saga in sagas.iter_mut().filter(|saga| saga.state == State::Agent) {
    let turn = turn_began(&saga.name);
    let seen = [modified(Path::new(&store::state_path(&saga.name))), edited, turn].into_iter().flatten().max();
    let Some(seen) = seen else { continue };
    let until = turn.map(|turn| turn + rules.idle_after_waking.time()).into_iter().fold(seen + rules.idle_after.time(), SystemTime::max);
    saga.worked = Some(Worked { at: millis(seen), until: millis(until) });
  }
  Ok(())
}

fn millis(at: SystemTime) -> u64 {
  at.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn modified(path: &Path) -> Option<SystemTime> {
  fs::metadata(path).ok()?.modified().ok()
}

fn turn_began(name: &str) -> Option<SystemTime> {
  let waits = request::project_state_folder()?.join("waits");
  let session = owners::owner(name)?;
  let woken = modified(&waits.join(format!("{}.reported", session)))?;
  let ended = modified(&waits.join(format!("{}.owner", session)))?;
  (woken >= ended).then_some(woken)
}

fn edited() -> Option<SystemTime> {
  let repositories = changes::folders().unwrap_or_default();
  let mut newest = newest_in(Path::new(".saga"));
  if repositories.is_empty() {
    newest = newest.max(newest_in(Path::new(".")));
  }
  repositories.iter().map(|folder| changes::last_edit(folder).ok().flatten()).fold(newest, Option::max)
}

/// Whether a file of the work changed after this time, in milliseconds since 1970, or that can't be told.
pub(crate) fn changed_since(at: u64) -> bool {
  let repositories = changes::folders().unwrap_or_default();
  repositories.is_empty() || edited().is_none_or(|edited| millis(edited + CLOCK_LAG) >= at)
}

fn newest_in(folder: &Path) -> Option<SystemTime> {
  let files = fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| entry.metadata().ok()).filter(fs::Metadata::is_file);
  files.filter_map(|file| file.modified().ok()).max()
}

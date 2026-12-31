use crate::format::saga::Saga;
use crate::progression::machine;
use crate::progression::types::{Event, STATE_FOLDER, State};
use crate::state::agents;
use anyhow::Context;
use saga_format::history::{history_line, whole_lines};
use std::fs;

pub(crate) fn history_path(name: &str) -> String {
  format!("{}/history/{}.log", STATE_FOLDER, name)
}

pub(crate) static STAGED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

static RECORDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn record(events: &[String]) {
  if events.is_empty() {
    return;
  }
  RECORDED.store(true, std::sync::atomic::Ordering::Relaxed);
  if let Ok(mut staged) = STAGED.lock() {
    staged.extend(events.iter().map(|event| event.replace('\n', " ")));
  }
}

pub(crate) fn with_events(name: &str, state: State) -> State {
  let logged = read_history(name).map_or(0, |history| logged_seq(&history, state.run));
  let mut next = state;
  next.events.retain(|event| event.seq > logged);
  let staged = STAGED.lock().map(|mut staged| std::mem::take(&mut *staged)).unwrap_or_default();
  for text in staged {
    next.seq += 1;
    next.events.push(Event { seq: next.seq, text });
  }
  next
}

pub(crate) fn read_history(name: &str) -> std::io::Result<String> {
  let bytes = match fs::read(history_path(name)) {
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
    read => read?,
  };
  let whole = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
  Ok(String::from_utf8_lossy(&bytes[..whole]).into_owned())
}

fn logged_seq(history: &str, run: u64) -> usize {
  whole_lines(history).filter_map(history_line).filter(|(found, ..)| *found == run).map(|(_, seq, ..)| seq).max().unwrap_or_default()
}

pub(crate) fn append_events(name: &str, state: &State) -> anyhow::Result<()> {
  use std::io::Write;
  if state.events.is_empty() && !RECORDED.load(std::sync::atomic::Ordering::Relaxed) {
    return Ok(());
  }
  let append = || -> std::io::Result<()> {
    fs::create_dir_all(format!("{}/history", STATE_FOLDER))?;
    let history = read_history(name)?;
    let file = fs::OpenOptions::new().create(true).append(true).open(history_path(name))?;
    if (history.len() as u64) < file.metadata()?.len() {
      file.set_len(history.len() as u64)?;
    }
    let logged = logged_seq(&history, state.run);
    let mut lines = String::new();
    for event in state.events.iter().filter(|event| event.seq > logged) {
      let millis = agents::now_millis();
      lines.push_str(&format!("{} {} {} {}\n", state.run, event.seq, millis, event.text));
    }
    let mut file = file;
    file.write_all(lines.as_bytes())
  };
  append().with_context(|| format!("cannot write {}", history_path(name)))
}

pub(crate) const SAGA_COMPLETE: &str = "Saga complete";

pub(crate) fn passed_events(saga: &Saga, index: usize, after: &State) -> Vec<String> {
  let passed = format!("Step {} passed: {}", index + 1, saga.chapter[index].title);
  std::iter::once(passed).chain(ended_events(saga, index, after)).collect()
}

pub(crate) fn skipped_events(saga: &Saga, steps: std::ops::Range<usize>, why: &str, after: &State) -> Vec<String> {
  let ended = ended_events(saga, steps.start, after);
  let skipped = steps.map(|index| format!("Step {} skipped: {}: {}", index + 1, saga.chapter[index].title, why));
  skipped.chain(ended).collect()
}

fn ended_events(saga: &Saga, index: usize, after: &State) -> Vec<String> {
  let mut events = Vec::new();
  let place = saga.entries.iter().position(|entry| index >= entry.first && index < entry.first + entry.count);
  if let Some(place) = place.filter(|place| machine::is_worked_past(after, &saga.entries[*place].id)) {
    events.extend(chapter_ended(saga, place, after));
  }
  if after.complete() {
    events.push(String::from(SAGA_COMPLETE));
  }
  events
}

/// The line of the labeled chapter that holds this entry, once no entry up to the next label is open.
fn chapter_ended(saga: &Saga, place: usize, after: &State) -> Option<String> {
  let first = saga.entries[..=place].iter().rposition(|entry| entry.group.is_some())?;
  let label = saga.entries[first].group.as_ref()?;
  let next = saga.entries[first + 1..].iter().position(|entry| entry.group.is_some());
  let held = &saga.entries[first..next.map_or(saga.entries.len(), |after| first + 1 + after)];
  let number = saga.entries[..=first].iter().filter(|entry| entry.group.is_some()).count();
  let word = if held.iter().all(|entry| machine::is_skipped(after, entry)) { "skipped" } else { "passed" };
  held.iter().all(|entry| machine::is_worked_past(after, &entry.id)).then(|| format!("Chapter {} {}: {}", number, word, label))
}

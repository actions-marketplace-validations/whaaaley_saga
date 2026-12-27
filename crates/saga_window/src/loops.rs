use crate::glance::{Glance, Mood};
use crate::log;
use crate::notices::Heard;
use crate::parse::{self, ChapterLine, Current, Label, Status, View};
use crate::socket;
use crate::tabs::Lifecycle;
use lib::local_time::Moment;
use std::fs;
use std::path::Path;

const SESSION_ID: [usize; 5] = [8, 4, 4, 4, 12];

fn session_id(owner: &str) -> bool {
  let hexadecimal = |byte: u8| byte == b'-' || byte.is_ascii_hexdigit();
  owner.split('-').map(str::len).eq(SESSION_ID) && owner.bytes().all(hexadecimal)
}

pub(crate) fn is_loop(project: &Path, saga: &str) -> bool {
  socket::state_home().is_some_and(|home| is_loop_under(&home, project, saga))
}

pub(crate) fn is_loop_under(home: &Path, project: &Path, saga: &str) -> bool {
  let owners = home.join("saga").join(project.strip_prefix("/").unwrap_or(project)).join("owners");
  let owner = fs::read_to_string(owners.join(saga)).unwrap_or_default();
  !owner.trim().is_empty() && !session_id(owner.trim())
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Outcome {
  Passed,
  Failed,
  Running,
  Halted,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct LoopRun {
  pub(crate) outcome: Outcome,
  pub(crate) at: u64,
  pub(crate) text: String,
  pub(crate) took: Option<u64>,
}

const LAST_RUNS: usize = 50;

fn ended_at(events: &[Heard], steps: &[ChapterLine]) -> Option<u64> {
  let of_these = |event: &&Heard| {
    let step = event.text.strip_prefix("Step ").and_then(|rest| rest.split_once(" passed: ").or_else(|| rest.split_once(" skipped: ")));
    step.and_then(|(number, _)| number.parse().ok()).is_some_and(|number: usize| steps.iter().any(|step| step.number == number))
  };
  events.iter().rev().find(of_these).map(|event| event.at)
}

fn failure(events: &[Heard], step: usize) -> Option<(u64, String)> {
  let of_step = |event: &Heard| {
    if let Some(why) = event.text.strip_prefix(&format!("Check failed on step {step}: ")) {
      return Some((event.at, String::from(why)));
    }
    let rejected = event.text.starts_with(&format!("Review rejected on step {step}: "));
    log::said(&event.text).filter(|_| rejected).map(|said| (event.at, said.text))
  };
  events.iter().rev().find_map(of_step)
}

fn gate(current: Option<&Current>) -> Option<&str> {
  current?.running.as_deref()?.split(' ').next()
}

fn under_way(steps: &[ChapterLine], current: Option<&Current>) -> bool {
  gate(current).is_some_and(|gate| gate != "when" || steps.iter().any(|step| step.label == Label::Passed))
}

pub(crate) struct Loop<'a> {
  pub(crate) status: &'a Status,
  pub(crate) current: Option<&'a Current>,
  pub(crate) state: Lifecycle,
  pub(crate) events: &'a [Heard],
  pub(crate) now: u64,
}

impl Loop<'_> {
  fn failed(&self) -> bool {
    self.state == Lifecycle::Agent && self.current.is_some_and(|current| current.stop.is_some())
  }

  fn run(&self, steps: &[ChapterLine]) -> Option<LoopRun> {
    let first = &steps[0];
    let began = first.began.or_else(|| ended_at(self.events, steps)).unwrap_or(self.now);
    let named = first.group.as_ref().map_or(&first.title, |(_, label, _)| label).clone();
    let run = |outcome, at, text, took| Some(LoopRun { outcome, at, text, took });
    let since = |at: u64| Some(at.saturating_sub(began));
    let passed = steps.iter().any(|step| step.label == Label::Passed);
    let Some(active) = steps.iter().find(|step| matches!(step.label, Label::Active | Label::Waiting)) else {
      let ended = ended_at(self.events, steps);
      return if passed { run(Outcome::Passed, ended.unwrap_or(began), named, ended.and_then(since)) } else { None };
    };
    if self.failed() {
      let (at, why) = failure(self.events, active.number).unwrap_or((began, named));
      return run(Outcome::Failed, at, why, since(at));
    }
    if self.state == Lifecycle::Running && under_way(steps, self.current) {
      return run(Outcome::Running, began, named, since(self.now));
    }
    if passed { run(Outcome::Halted, began, named, None) } else { None }
  }

  pub(crate) fn runs(&self) -> Vec<LoopRun> {
    let chapters: Vec<&[ChapterLine]> = self.status.chapters.chunk_by(|_, next| next.group.is_none()).collect();
    chapters.into_iter().rev().filter_map(|steps| self.run(steps)).take(LAST_RUNS).collect()
  }

  fn stands(&self) -> Glance {
    let said = |mood, text| Glance { mood, text };
    let newest = self.runs().into_iter().next();
    match (self.state, newest) {
      (Lifecycle::Complete, _) => said(Mood::Complete, String::from("Complete")),
      (_, Some(LoopRun { outcome: Outcome::Failed, at, .. })) => said(Mood::Failed, format!("Failed at {}", when(at))),
      (_, Some(LoopRun { outcome: Outcome::Running, took, .. })) => said(Mood::Gate, running_for(took.unwrap_or_default())),
      (Lifecycle::Running, newest) if gate(self.current) == Some("when") => {
        let first = self.status.chapters.first().and_then(|step| step.began);
        let since = newest.map(|run| run.at).or(first).unwrap_or(self.now);
        said(Mood::Rests, format!("Waits since {}", when(since)))
      }
      _ => said(Mood::Halted, String::from("Not running")),
    }
  }
}

fn running_for(took: u64) -> String {
  if took < 60_000 { String::from("Running") } else { format!("Running for {}", parse::span(took / 1000)) }
}

pub(crate) fn of<'a>(view: Option<&'a View>, events: &'a [Heard], now: u64) -> Option<Loop<'a>> {
  let Some(View::Saga { status, current, state }) = view else { return None };
  Some(Loop {
    status,
    current: current.as_deref(),
    state: *state,
    events,
    now,
  })
}

pub(crate) fn glance(view: Option<&View>, glance: Option<Glance>, events: &[Heard], now: u64) -> Glance {
  let Some(shown) = of(view, events, now) else {
    return Glance {
      mood: Mood::Failed,
      text: String::from("Can't be read"),
    };
  };
  let kept = |glance: &Glance| matches!(glance.mood, Mood::Waits | Mood::Paused | Mood::Rests);
  glance.filter(kept).unwrap_or_else(|| shown.stands())
}

pub(crate) fn when(at: u64) -> String {
  shown(Moment::at(at), Moment::now())
}

pub(crate) fn shown(moment: Moment, now: Moment) -> String {
  if moment.day == now.day {
    return moment.to_minute();
  }
  format!("{}, {}", moment.day.short(), moment.to_minute())
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

  #[test]
  fn a_saga_is_a_loop_when_a_chosen_name_owns_it_and_no_session_s_id() {
    let home = fixtures::socket_folder("loop-owners");
    let owners = home.join("saga/work/export/owners");
    std::fs::create_dir_all(&owners).unwrap();
    let owned = |owner: &str| {
      std::fs::write(owners.join("decisions"), owner).unwrap();
      is_loop_under(&home, Path::new("/work/export"), "decisions")
    };

    let chosen = ["decisions-loop\n", "nightly\n", "e19fc070-6771-4b40-a1fd-loop\n", "e19fc070-6771-4b40-a1fd-df7ee448c86z\n"].map(owned);
    let sessions = ["e19fc070-6771-4b40-a1fd-df7ee448c863\n", "E19FC070-6771-4B40-A1FD-DF7EE448C863\n", "\n"].map(owned);
    let unowned = is_loop_under(&home, Path::new("/work/export"), "other");
    let _ = std::fs::remove_dir_all(&home);

    assert_eq!((chosen, sessions, unowned), ([true; 4], [false; 3], false));
  }
}

use crate::components::agent_output::{self, AgentRun};
use crate::glance::{self, Glance, Mood};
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
  Skipped,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct LoopRun {
  pub(crate) first: usize,
  pub(crate) last: usize,
  pub(crate) outcome: Outcome,
  pub(crate) at: u64,
  pub(crate) text: String,
  pub(crate) took: Option<u64>,
  /// What it did, as its last step printed it.
  pub(crate) did: Option<String>,
  pub(crate) sent_back: usize,
}

const LAST_RUNS: usize = 50;

const MOMENT: u64 = 1_000;

const EDITED: &str = "Took the edited saga";

fn settled(event: &Heard) -> bool {
  event.text.strip_prefix("Step ").is_some_and(|rest| rest.contains(" passed: ") || rest.contains(" skipped: "))
}

/// Whether the log tells here that a chapter is over. Its name may have been another one then.
fn ends(event: &Heard) -> bool {
  let told = event.text.strip_prefix("Chapter ").and_then(|rest| rest.split_once(": "));
  told.is_some_and(|(chapter, _)| chapter.ends_with(" passed") || chapter.ends_with(" skipped"))
}

fn ended_at(own: &[&Heard]) -> Option<u64> {
  own.iter().rev().find(|event| settled(event)).map(|event| event.at)
}

/// The step a line of the log speaks of, by the number it had then.
fn numbered(text: &str) -> Option<usize> {
  let rest = ["Step ", "Run ended on step ", "Check failed on step ", "Review rejected on step "].iter().find_map(|start| text.strip_prefix(start))?;
  rest.split([' ', ':']).next()?.parse().ok()
}

/// Where the lines of a chapter begin. The end of the chapter before it is told a moment after this one began, unless an edit began it.
fn opens(events: &[Heard], began: u64) -> usize {
  let first = events.partition_point(|event| event.at < began);
  let ends = |event: &&Heard| event.at == events[first].at && event.at < began + MOMENT && !event.text.starts_with(EDITED);
  first + events[first..].iter().take_while(ends).count()
}

/// Why a loop stands failed: the last failure among the lines of its own round, whatever number its step had then.
fn failure(own: &[&Heard]) -> Option<(u64, String)> {
  let why = |event: &Heard| {
    if let Some((_, why)) = event.text.strip_prefix("Check failed on step ").and_then(|rest| rest.split_once(": ")) {
      return Some((event.at, String::from(why)));
    }
    let rejected = event.text.starts_with("Review rejected on step ");
    log::said(&event.text).filter(|_| rejected).map(|said| (event.at, said.text))
  };
  own.iter().rev().find_map(|event| why(event))
}

/// How long the commands, builders and reviewers of these steps ran together, so a time in which nothing worked counts for none.
fn worked(own: &[&Heard]) -> Option<u64> {
  let ran = |event: &&Heard| {
    let (_, ran) = event.text.strip_prefix("Run ended on step ")?.split_once(": ")?;
    ran.split(' ').find_map(|word| word.parse::<u64>().ok())
  };
  own.iter().filter_map(ran).reduce(|sum, time| sum + time)
}

fn sent_back(own: &[&Heard]) -> usize {
  own.iter().filter(|event| event.text.starts_with("Review rejected on step ")).count()
}

/// The one line a step's command printed. More than one is a command's own talk, and says nothing of the run.
pub(crate) fn printed_line(run: &AgentRun) -> Option<String> {
  let mut printed = run.lines.iter().filter_map(|line| line.strip_prefix("tool+ ")).map(str::trim).filter(|line| !line.is_empty());
  let line = printed.next().filter(|_| run.agent == "check")?;
  printed.next().is_none().then(|| String::from(line))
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

/// The agent or command seen last at the step a saga is on.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Worker {
  pub(crate) step: usize,
  pub(crate) agent: String,
  pub(crate) model: Option<String>,
  pub(crate) since: u64,
}

impl Worker {
  pub(crate) fn of(run: &AgentRun) -> Option<Worker> {
    let latest = agent_output::rounds(&run.lines).pop().filter(|_| run.agent != "check");
    run.running.then(|| Worker {
      step: run.step,
      agent: run.agent.clone(),
      model: latest.as_ref().and_then(|round| round.model.clone()),
      since: latest.map_or(run.started, |round| round.started.max(run.started)),
    })
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct AtWork {
  pub(crate) who: &'static str,
  pub(crate) what: String,
  pub(crate) since: Option<u64>,
}

/// The run, step, round and gate a worker was seen at.
pub(crate) type Place = (u64, Option<usize>, usize, Option<String>);

pub(crate) fn place(run: u64, view: &View) -> Place {
  let current = match view {
    View::Saga { current, .. } => current.as_deref(),
    _ => None,
  };
  let (step, round) = current.map_or((None, 0), |current| (current.number, current.round));
  (run, step, round, gate(current).map(String::from))
}

pub(crate) fn rounds(status: &Status) -> Vec<&[ChapterLine]> {
  status.chapters.chunk_by(|_, next| next.group.is_none()).collect()
}

pub(crate) fn waits(status: &Status, steps: &[ChapterLine]) -> bool {
  let number = steps[0].group.as_ref().map(|(number, _, _)| *number);
  status.kinds.iter().any(|(at, (kind, _))| Some(*at) == number && kind == "wait")
}

impl<'a> Loop<'a> {
  fn failed(&self) -> bool {
    self.state == Lifecycle::Agent && self.current.is_some_and(|current| current.stop.is_some())
  }

  /// A wait is no run, unless it failed.
  fn run(&self, steps: &[ChapterLine]) -> Option<LoopRun> {
    self.ran(steps).filter(|run| run.outcome == Outcome::Failed || !self.waits(steps))
  }

  /// The lines of the log that speak of these steps. An edit may give a step another number, so the lines before the last one are told by when the chapters began. A round under way goes on past an end it had before it got a new step.
  fn own(&self, steps: &[ChapterLine]) -> Vec<&'a Heard> {
    let numbers = steps[0].number..=steps[steps.len() - 1].number;
    let edited = self.events.iter().rposition(|event| event.text.starts_with(EDITED)).unwrap_or(0);
    let Some(began) = steps[0].began.filter(|_| edited > 0) else {
      return self.events.iter().filter(|event| numbered(&event.text).is_some_and(|number| numbers.contains(&number))).collect();
    };
    let others = self.status.chapters.iter().filter(|step| !numbers.contains(&step.number));
    let next = others.filter_map(|step| step.began).filter(|at| *at > began).min();
    let (old, new) = self.events.split_at(edited);
    let end = next.map_or(old.len(), |at| opens(old, at));
    let old = &old[opens(old, began).min(end)..end];
    let open = steps.iter().any(|step| matches!(step.label, Label::Active | Label::Waiting));
    let old = &old[..old.iter().position(|event| !open && ends(event)).unwrap_or(old.len())];
    let new = new.iter().filter(|event| numbered(&event.text).is_some_and(|number| numbers.contains(&number)));
    old.iter().filter(|event| numbered(&event.text).is_some()).chain(new).collect()
  }

  fn ran(&self, steps: &[ChapterLine]) -> Option<LoopRun> {
    let first = &steps[0];
    let own = self.own(steps);
    let began = first.began.or_else(|| ended_at(&own)).unwrap_or(self.now);
    let named = first.group.as_ref().map_or(&first.title, |(_, label, _)| label).clone();
    let run = |outcome, at, text, took| {
      Some(LoopRun {
        first: first.number,
        last: steps[steps.len() - 1].number,
        outcome,
        at,
        text,
        took,
        did: None,
        sent_back: sent_back(&own),
      })
    };
    let since = |at: u64| Some(at.saturating_sub(began));
    let took = |at: u64| worked(&own).or_else(|| since(at));
    let passed = steps.iter().any(|step| step.label == Label::Passed);
    if !steps.iter().any(|step| matches!(step.label, Label::Active | Label::Waiting)) {
      let ended = ended_at(&own);
      return if passed { run(Outcome::Passed, ended.unwrap_or(began), named, ended.and_then(took)) } else { None };
    }
    if self.failed() {
      let (at, why) = failure(&own).unwrap_or((began, named));
      return run(Outcome::Failed, at, why, took(at));
    }
    if self.state == Lifecycle::Running && under_way(steps, self.current) {
      return run(Outcome::Running, began, named, since(self.now));
    }
    if passed { run(Outcome::Halted, began, named, None) } else { None }
  }

  fn rounds(&self) -> Vec<&'a [ChapterLine]> {
    rounds(self.status)
  }

  fn runs(&self) -> impl Iterator<Item = LoopRun> {
    self.rounds().into_iter().rev().filter_map(|steps| self.run(steps))
  }

  fn waits(&self, steps: &[ChapterLine]) -> bool {
    waits(self.status, steps)
  }

  /// Whether the loop asks if its next round is due.
  fn asks(&self) -> bool {
    let active = |steps: &&[ChapterLine]| steps.iter().any(|step| step.label == Label::Active);
    gate(self.current).is_some_and(|gate| gate == "when" || self.rounds().into_iter().find(active).is_some_and(|steps| self.waits(steps)))
  }

  /// The round under way, or the next one while the loop waits for it.
  pub(crate) fn round(&self) -> Option<&'a [ChapterLine]> {
    let rounds = self.rounds();
    let active = rounds.iter().position(|steps| steps.iter().any(|step| matches!(step.label, Label::Active | Label::Waiting)))?;
    rounds[active..].iter().find(|steps| !self.waits(steps)).or(rounds.get(active)).copied()
  }

  /// The runs before the round on top, the newest first.
  pub(crate) fn past(&self) -> Vec<LoopRun> {
    let top = self.round().map(|steps| steps[0].number);
    let mut past: Vec<LoopRun> = Vec::new();
    for steps in self.rounds().into_iter().rev().filter(|steps| Some(steps[0].number) != top) {
      let Some(run) = self.run(steps).or_else(|| self.skipped(steps)) else { continue };
      match past.last_mut() {
        Some(before) if before.outcome == Outcome::Skipped && run.outcome == Outcome::Skipped => before.first = run.first,
        _ => past.push(run),
      }
    }
    past.truncate(LAST_RUNS);
    for run in past.iter_mut().filter(|run| run.outcome == Outcome::Skipped) {
      let rounds = self.rounds().into_iter().filter(|steps| (run.first..=run.last).contains(&steps[0].number) && !self.waits(steps)).count();
      run.text = format!("{} {} skipped, not due", rounds, if rounds == 1 { "round" } else { "rounds" });
    }
    past
  }

  /// A round that was passed over whole. A wait is none.
  fn skipped(&self, steps: &[ChapterLine]) -> Option<LoopRun> {
    let whole = !self.waits(steps) && steps.iter().all(|step| step.label == Label::Skipped);
    whole.then(|| LoopRun {
      first: steps[0].number,
      last: steps[steps.len() - 1].number,
      outcome: Outcome::Skipped,
      at: ended_at(&self.own(steps)).or(steps[0].began).unwrap_or(self.now),
      text: String::new(),
      took: None,
      did: None,
      sent_back: 0,
    })
  }

  pub(crate) fn last_good(&self) -> Option<u64> {
    self.runs().find(|run| run.outcome == Outcome::Passed).map(|run| run.at)
  }

  /// The steps of the round on top. None of them is lit before it begins.
  pub(crate) fn top(&self) -> (Vec<ChapterLine>, bool) {
    let Some(steps) = self.round() else { return (Vec::new(), false) };
    let begun = self.run(steps).is_some() || self.state != Lifecycle::Running;
    let mut steps = steps.to_vec();
    for step in steps.iter_mut().filter(|step| !begun && step.label == Label::Active) {
      step.label = Label::Locked;
      step.running = false;
    }
    if let Some((_, _, state)) = steps[0].group.as_mut().filter(|_| !begun) {
      *state = Label::Locked;
    }
    (steps, begun)
  }

  /// When the next run begins, as far as saga knows it.
  pub(crate) fn next_run(&self) -> Option<String> {
    let steps = self.round()?;
    if self.run(steps).is_some() {
      let later = self.rounds().into_iter().any(|round| round[0].number > steps[0].number && !self.waits(round));
      return Some(String::from(if later { "after this one" } else { "set when this one ends" }));
    }
    match glance::waits_until(self.current) {
      Some(time) => Some(shown(time, Moment::at(self.now))),
      None => self.asks().then(|| String::from("when its wait is over")),
    }
  }

  /// Who works on the round now, or why it failed.
  pub(crate) fn at_work(&self, worker: Option<&Worker>) -> Option<AtWork> {
    let newest = self.runs().next()?;
    if newest.outcome == Outcome::Failed {
      return Some(AtWork {
        who: "Failed",
        what: newest.text,
        since: None,
      });
    }
    let current = self.current.filter(|_| newest.outcome == Outcome::Running)?;
    let (who, agent) = match gate(Some(current))? {
      "check" => ("Command", "check"),
      "review" => ("Reviewer", "reviewer"),
      "build" => ("Builder", "builder"),
      _ => return None,
    };
    let worker = worker.filter(|worker| Some(worker.step) == current.number && worker.agent == agent);
    let what = match agent {
      "check" => String::from(current.check.trim_start_matches("command ").trim_end_matches(" must pass")),
      _ => worker.and_then(|worker| worker.model.clone()).unwrap_or_default(),
    };
    Some(AtWork {
      who,
      what,
      since: worker.map(|worker| worker.since),
    })
  }

  fn stands(&self) -> Glance {
    let said = |mood, text| Glance { mood, text };
    let newest = self.runs().next();
    match (self.state, newest) {
      (Lifecycle::Complete, _) => said(Mood::Complete, String::from("Complete")),
      (_, Some(LoopRun { outcome: Outcome::Failed, at, .. })) => said(Mood::Failed, format!("Failed at {}", when(at))),
      (_, Some(LoopRun { outcome: Outcome::Running, took, .. })) => said(Mood::Gate, running_for(took.unwrap_or_default())),
      (Lifecycle::Running, newest) if self.asks() => {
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

pub(crate) fn epoch_millis() -> u64 {
  std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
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

/// When a run began, short enough for the grid's column for times: today its time, on the six days before its weekday too, and else its date.
pub(crate) fn row_time(at: u64, now: u64) -> String {
  const DAY: u64 = 24 * 3_600_000;
  let (moment, today) = (Moment::at(at), Moment::at(now));
  if moment.day == today.day {
    return moment.to_minute();
  }
  let since_midnight = today.to_minute().split(':').filter_map(|part| part.parse::<u64>().ok()).fold(0, |minutes, part| minutes * 60 + part);
  let noon = (now + DAY / 2).saturating_sub(since_midnight * 60_000);
  if (1..=6).any(|days| Moment::at(noon.saturating_sub(days * DAY)).day == moment.day) {
    return format!("{} {}", moment.day.weekday(), moment.to_minute());
  }
  moment.day.short()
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

  const MINUTE: u64 = 60_000;

  /// Two rounds of two steps, from minute 100 and 200, and a third under way. The last step of a round is told a moment after the next one began.
  const TWO_ROUNDS: [(u64, &str); 9] = [
    (110 * MINUTE, "Run ended on step 1: command passed 540000"),
    (110 * MINUTE, "Step 1 passed: Collect it"),
    (111 * MINUTE, "Review rejected on step 2: not yet"),
    (200 * MINUTE + 3, "Run ended on step 2: command passed 60000"),
    (200 * MINUTE + 3, "Step 2 passed: Commit it"),
    (200 * MINUTE + 3, "Chapter 1 passed: Round 1"),
    (230 * MINUTE, "Step 3 passed: Collect it"),
    (300 * MINUTE + 3, "Run ended on step 4: command passed 120000"),
    (300 * MINUTE + 3, "Step 4 passed: Commit it"),
  ];

  fn heard(lines: &[(u64, &str)]) -> Vec<Heard> {
    let line = |(seq, (at, text)): (usize, &(u64, &str))| Heard {
      seq: seq as u64,
      at: *at,
      text: String::from(*text),
    };
    lines.iter().enumerate().map(line).collect()
  }

  fn past(steps: &str, lines: &[(u64, &str)]) -> Vec<(String, u64, Option<u64>, usize)> {
    let (status, events) = (crate::shorthand::status(steps), heard(lines));
    let shown = Loop {
      status: &status,
      current: None,
      state: Lifecycle::Running,
      events: &events,
      now: 400 * MINUTE,
    };
    shown.past().into_iter().map(|run| (run.text, run.at, run.took, run.sent_back)).collect()
  }

  fn round(chapter: usize, name: usize, began: u64, first: usize, label: &str) -> String {
    let began = began * MINUTE;
    format!("chapter {chapter}: Round {name}\n    began {began}\n  {label}  {first}. Collect it\n  {label}  {}. Commit it\n", first + 1)
  }

  fn rounds_as_they_ran() -> Vec<(String, u64, Option<u64>, usize)> {
    vec![(String::from("Round 2"), 300 * MINUTE + 3, Some(2 * MINUTE), 0), (String::from("Round 1"), 200 * MINUTE + 3, Some(10 * MINUTE), 1)]
  }

  #[test]
  fn a_past_run_keeps_its_time_and_length_once_an_edit_gave_its_steps_other_numbers() {
    let steps = format!("Decisions\n{}{}{}", round(1, 1, 100, 1, "passed"), round(2, 2, 200, 3, "passed"), round(3, 3, 300, 5, "locked"));
    assert_eq!(past(&steps, &TWO_ROUNDS), rounds_as_they_ran());

    let edited = format!(
      "Decisions\nchapter 1: Set up\n    began {}\n  passed  1. Set it up\n  passed  2. Look at it\n{}{}{}",
      310 * MINUTE,
      round(2, 1, 100, 3, "passed"),
      round(3, 2, 200, 5, "passed"),
      round(4, 3, 300, 7, "locked")
    );
    let set_up = [
      (310 * MINUTE, "Took the edited saga"),
      (311 * MINUTE, "Run ended on step 1: command passed 60000"),
      (311 * MINUTE, "Step 1 passed: Set it up"),
      (312 * MINUTE, "Step 2 passed: Look at it"),
    ];
    let lines: Vec<(u64, &str)> = TWO_ROUNDS.into_iter().chain(set_up).collect();

    let shown = past(&edited, &lines);

    assert_eq!(shown[..2], rounds_as_they_ran());
    assert_eq!(shown[2], (String::from("Set up"), 312 * MINUTE, Some(MINUTE), 0));
  }

  /// The two rounds, the first under this name, once an edit took away the wait between them.
  fn past_without_the_wait(first: &str) -> Vec<(String, u64, Option<u64>, usize)> {
    let steps = format!("Decisions\n{}{}{}", round(1, 1, 100, 1, "passed"), round(2, 2, 200, 3, "passed"), round(3, 3, 300, 5, "locked"));
    let steps = steps.replace("Round 1", first);
    let mut lines = TWO_ROUNDS.to_vec();
    lines[3..6].iter_mut().for_each(|(at, _)| *at = 120 * MINUTE);
    let waited = [
      (199 * MINUTE, "Run ended on step 3: check passed 1740000"),
      (200 * MINUTE + 3, "Step 3 passed: Waited"),
      (200 * MINUTE + 3, "Chapter 2 passed: Wait for round 2"),
      (201 * MINUTE, "Took the edited saga"),
    ];
    lines.splice(6..6, waited);
    lines.push((301 * MINUTE, "Took the edited saga"));

    past(&steps, &lines)
  }

  #[test]
  fn a_past_run_ends_where_its_chapter_did_and_not_with_a_later_chapter_an_edit_took_away() {
    let shown = past_without_the_wait("Round 1");

    assert_eq!(shown[0], (String::from("Round 2"), 300 * MINUTE + 3, Some(2 * MINUTE), 0));
    assert_eq!(shown[1], (String::from("Round 1"), 120 * MINUTE, Some(10 * MINUTE), 1));
  }

  #[test]
  fn a_past_run_ends_where_its_chapter_did_also_under_a_new_name() {
    assert_eq!(past_without_the_wait("Round one")[1], (String::from("Round one"), 120 * MINUTE, Some(10 * MINUTE), 1));
  }

  #[test]
  fn a_run_that_ends_after_a_later_one_began_keeps_its_own_lines() {
    let steps = format!("Decisions\n{}{}{}", round(1, 1, 100, 1, "passed"), round(2, 2, 200, 3, "passed"), round(3, 3, 300, 5, "locked"));
    let lines = [
      (110 * MINUTE, "Step 1 passed: Collect it"),
      (210 * MINUTE, "Run ended on step 3: command passed 60000"),
      (210 * MINUTE, "Step 3 passed: Collect it"),
      (220 * MINUTE, "Run ended on step 2: command passed 120000"),
      (220 * MINUTE, "Step 2 passed: Commit it"),
      (300 * MINUTE, "Step 4 passed: Commit it"),
    ];

    let shown: Vec<(u64, Option<u64>)> = past(&steps, &lines).into_iter().map(|(_, at, took, _)| (at, took)).collect();

    assert_eq!(shown, [(300 * MINUTE, Some(MINUTE)), (220 * MINUTE, Some(2 * MINUTE))]);
  }
}

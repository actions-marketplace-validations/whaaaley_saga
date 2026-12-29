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

/// How long the commands, builders and reviewers of these steps ran together, so a time in which nothing worked counts for none.
fn worked(events: &[Heard], steps: &[ChapterLine]) -> Option<u64> {
  let of_these = |event: &Heard| {
    let (step, ran) = event.text.strip_prefix("Run ended on step ")?.split_once(": ")?;
    let number: usize = step.parse().ok()?;
    steps.iter().find(|step| step.number == number)?;
    ran.split(' ').find_map(|word| word.parse::<u64>().ok())
  };
  events.iter().filter_map(of_these).reduce(|sum, time| sum + time)
}

fn sent_back(events: &[Heard], steps: &[ChapterLine]) -> usize {
  let rejected = |event: &&Heard| {
    let step = event.text.strip_prefix("Review rejected on step ").and_then(|rest| rest.split_once(": "));
    step.and_then(|(number, _)| number.parse().ok()).is_some_and(|number: usize| steps.iter().any(|step| step.number == number))
  };
  events.iter().filter(rejected).count()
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

  fn ran(&self, steps: &[ChapterLine]) -> Option<LoopRun> {
    let first = &steps[0];
    let began = first.began.or_else(|| ended_at(self.events, steps)).unwrap_or(self.now);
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
        sent_back: sent_back(self.events, steps),
      })
    };
    let since = |at: u64| Some(at.saturating_sub(began));
    let took = |at: u64| worked(self.events, steps).or_else(|| since(at));
    let passed = steps.iter().any(|step| step.label == Label::Passed);
    let Some(active) = steps.iter().find(|step| matches!(step.label, Label::Active | Label::Waiting)) else {
      let ended = ended_at(self.events, steps);
      return if passed { run(Outcome::Passed, ended.unwrap_or(began), named, ended.and_then(took)) } else { None };
    };
    if self.failed() {
      let (at, why) = failure(self.events, active.number).unwrap_or((began, named));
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
      at: ended_at(self.events, steps).or(steps[0].began).unwrap_or(self.now),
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
}

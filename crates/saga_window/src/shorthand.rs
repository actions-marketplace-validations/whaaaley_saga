use crate::parse::{self, Current, Status, View};
use saga_format::finding::unmarked;
use saga_format::status::{Agent, Chapter, Finding, Fix, FixState, Round, Saga, Skipped, State, Step, StepState};

/// The view of a saga that tests and samples write down in short: its steps, the block an agent gets and the gates by step.
pub(crate) fn view(steps: &str, block: &str, gates: &str) -> View {
  parse::view(&saga(steps, block, gates, ""))
}

pub(crate) fn status(steps: &str) -> Status {
  parse::status(&saga(steps, "", "", ""))
}

pub(crate) fn current(block: &str) -> Option<Current> {
  parse::current(&saga("", block, "", ""))
}

/// The same with the tokens its agents used, a line each: step, round, agent, new, cached and model.
pub(crate) fn saga(steps: &str, block: &str, gates: &str, runs: &str) -> Saga {
  let mut saga = stepped(steps);
  told(&mut saga, block);
  for line in gates.lines() {
    let mut words = line.rsplitn(3, ' ');
    let (Some(gate), Some(step)) = (words.next(), words.next().and_then(|number| step(&mut saga, number))) else {
      continue;
    };
    step.gate = String::from(gate);
  }
  for line in runs.lines() {
    let words: Vec<&str> = line.splitn(6, ' ').collect();
    let [number, round, agent, new, cached, model] = words[..] else { continue };
    let Some(step) = step(&mut saga, number) else { continue };
    step.agents.push(Agent {
      round: count(round),
      agent: String::from(agent),
      new: count(new) as u64,
      cached: count(cached) as u64,
      model: (model != "unknown").then(|| String::from(model)),
    });
  }
  saga
}

fn step<'a>(saga: &'a mut Saga, number: &str) -> Option<&'a mut Step> {
  saga.chapters.iter_mut().flat_map(|chapter| &mut chapter.steps).find(|step| step.number == count(number))
}

fn count(number: &str) -> usize {
  number.parse().unwrap_or_default()
}

fn stepped(steps: &str) -> Saga {
  let mut lines = steps.lines();
  let mut saga = Saga {
    title: String::from(lines.next().unwrap_or_default()),
    ..Saga::default()
  };
  for line in lines {
    if let Some((head, label)) = line.strip_prefix("chapter ").and_then(|rest| rest.split_once(": ")) {
      saga.chapters.push(chapter(head, label));
    } else if let Some(said) = line.strip_prefix("    ") {
      under(&mut saga, said);
    } else if let Some(step) = line.strip_prefix("  ").and_then(step_line) {
      if saga.chapters.is_empty() {
        saga.chapters.push(Chapter::default());
      }
      saga.chapters.last_mut().into_iter().for_each(|chapter| chapter.steps.push(step.clone()));
    }
  }
  if saga.step == 0 {
    let active = saga.chapters.iter().flat_map(|chapter| &chapter.steps).find(|step| step.state == StepState::Active);
    saga.step = active.map_or(0, |step| step.number);
  }
  saga
}

fn chapter(head: &str, label: &str) -> Chapter {
  let (number, kind) = head.split_once(" / ").unwrap_or((head, ""));
  let (kind, color) = kind.split_once(' ').unwrap_or_default();
  Chapter {
    number: number.parse().ok(),
    label: String::from(label),
    kind: String::from(kind),
    color: String::from(color),
    ..Chapter::default()
  }
}

fn step_line(line: &str) -> Option<Step> {
  let (state, rest) = line.split_at_checked(8)?;
  let states = [
    ("passed", StepState::Passed),
    ("active", StepState::Active),
    ("waiting", StepState::Waiting),
    ("skipped", StepState::Skipped),
    ("locked", StepState::Locked),
  ];
  let (_, state) = states.into_iter().find(|(word, _)| *word == state.trim_end())?;
  let (number, title) = rest.split_once(". ")?;
  let (title, round) = rounds(title).unwrap_or((title, 1));
  Some(Step {
    number: number.parse().ok()?,
    title: String::from(title),
    state,
    round,
    ..Step::default()
  })
}

fn rounds(title: &str) -> Option<(&str, usize)> {
  let (title, counted) = title.strip_suffix(')')?.rsplit_once(" (")?;
  let counted = counted.strip_prefix("round ").or_else(|| counted.strip_suffix(" rounds"))?;
  Some((title, counted.parse().ok()?))
}

/// A line under a chapter or a step, which begins with what it tells.
fn under(saga: &mut Saga, said: &str) {
  let (key, value) = said.trim_start().split_once(' ').unwrap_or((said, ""));
  let value = value.trim_start();
  let Some(chapter) = saga.chapters.last_mut() else {
    saga.runs = (key == "runs").then(|| String::from(value));
    return;
  };
  match key {
    "began" => chapter.began = value.parse().ok(),
    "needs" => chapter.needs = value.split(", ").map(String::from).collect(),
    "pauses" => chapter.pauses = true,
    "stop" => saga.stop = Some(String::from(value)),
    _ => {
      let Some(step) = chapter.steps.last_mut() else { return };
      if key == "asks" {
        saga.question = value.split(' ').next_back().map(String::from);
        saga.step = step.number;
      } else {
        under_step(step, key, value);
      }
    }
  }
}

fn under_step(step: &mut Step, key: &str, value: &str) {
  let unnumbered = || String::from(value.split_once(". ").map_or(value, |(_, text)| text));
  let fix = |state| Fix { title: String::from(value), state };
  let fixes = step.rounds.last_mut().map_or(&mut step.fixes, |round| &mut round.fixes);
  match key {
    "reason" => step.reason = Some(String::from(value)),
    "done" => fixes.push(fix(FixState::Done)),
    "active" => fixes.push(fix(FixState::Active)),
    "locked" => fixes.push(fix(FixState::Locked)),
    "stopped" => fixes.push(fix(FixState::Stopped)),
    "round" => step.rounds.push(Round {
      number: count(value.split(' ').next().unwrap_or_default()),
      by_user: value.ends_with(" / user"),
      ..Round::default()
    }),
    "open" | "answered" => step.rounds.iter_mut().next_back().into_iter().for_each(|round| {
      round.findings.push(Finding {
        text: String::from(unmarked(&unnumbered()).1),
        marks: unmarked(&unnumbered()).0,
        answered: key == "answered",
      });
    }),
    _ => {
      let text = unnumbered();
      let (finding, reason) = text.rsplit_once(": ").unwrap_or((&text, ""));
      let ((marks, finding), reason) = (unmarked(finding), String::from(reason));
      let Some(marks) = marks else { return };
      step.rounds.iter_mut().next_back().into_iter().for_each(|round| {
        round.skipped.push(Skipped {
          finding: String::from(finding),
          marks,
          reason: reason.clone(),
        })
      });
    }
  }
}

/// Takes in what `saga status` says of where the saga stands.
fn told(saga: &mut Saga, block: &str) {
  let mut lines = block.lines();
  let Some(heading) = lines.next() else { return };
  let place = heading.rsplit_once(": ").map_or(heading, |(_, place)| place);
  let number = |after: &str| {
    let rest = place.split_once(after)?.1;
    rest.split(|letter: char| !letter.is_ascii_digit()).next()?.parse().ok()
  };
  saga.text = String::from(block);
  saga.state = match place {
    "complete" => State::Complete,
    _ if place.contains(", for the user") => State::User,
    _ if place.contains(", for the agent") => State::Agent,
    _ if place.starts_with("paused at ") => State::Paused,
    _ => State::Running,
  };
  saga.step = number("step ").unwrap_or(saga.step);
  saga.round = number(", round ").unwrap_or(1);
  let mut last = "";
  for line in lines {
    if let Some(more) = line.strip_prefix("  ") {
      if last == "prompt" {
        saga.prompt.iter_mut().for_each(|prompt| *prompt += &format!("\n{}", more));
      } else {
        saga.detail.push(String::from(more));
      }
      continue;
    }
    let Some((field, value)) = line.split_once(": ") else { continue };
    let value = String::from(value);
    last = field;
    match field {
      "running" => saga.running = Some(value),
      "stop" => saga.stop = Some(value),
      "id" => saga.question = Some(value),
      "prompt" => saga.prompt = Some(value),
      "check" => saga.check = Some(value),
      "meanwhile" => saga.meanwhile = Some(value),
      "finding" => {
        let words = value.split_once(". ").map_or(value.as_str(), |(_, words)| words);
        let (marks, text) = unmarked(words);
        saga.findings.push(Finding {
          text: String::from(text),
          marks,
          answered: false,
        });
      }
      "next" => saga.next = Some(value),
      _ => {}
    }
  }
}

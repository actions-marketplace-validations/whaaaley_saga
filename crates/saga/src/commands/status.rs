use crate::Outcome;
use crate::commands::report;
use crate::format::saga::Saga;
use crate::format::version;
use crate::gates::outcome;
use crate::output::message::{self, Guide, Message};
use crate::output::print::{self, Seen, Shown};
use crate::output::texts::NO_SAGA;
use crate::output::wording::Said;
use crate::progression::machine::{self, Decision, Stop};
use crate::progression::types::State;
use crate::requests::question;
use crate::state::{owners, store};
use saga_format::status as form;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum View {
  Blocks,
  Steps,
}

pub(crate) fn standing(decision: &Decision) -> form::State {
  match decision {
    Decision::Ready(_) | Decision::InFlight | Decision::Stop(Stop::Until(_)) => form::State::Running,
    Decision::Stop(Stop::Asks) => form::State::User,
    Decision::Stop(Stop::Paused) => form::State::Paused,
    Decision::Stop(Stop::Complete) => form::State::Complete,
    Decision::Stop(_) => form::State::Agent,
  }
}

fn code(states: &[form::State]) -> i32 {
  if states.iter().any(|state| matches!(state, form::State::Running | form::State::Agent)) {
    return 1;
  }
  if states.iter().any(|state| matches!(state, form::State::User | form::State::Paused)) { 3 } else { 0 }
}

pub(crate) fn status(chosen: Option<String>, view: View) -> Outcome {
  let names = match chosen {
    Some(name) => {
      store::check_started(&name)?;
      vec![name]
    }
    None => store::started()?,
  };
  anyhow::ensure!(!names.is_empty(), NO_SAGA);
  view_all(&names, view)
}

fn view_all(names: &[String], view: View) -> Outcome {
  Ok(code(&view_words(names, view)?))
}

fn view_words(names: &[String], view: View) -> anyhow::Result<Vec<form::State>> {
  let mut words = Vec::new();
  for (index, name) in names.iter().enumerate() {
    let (saga, state) = store::load(name)?;
    let state = outcome::as_it_stands(name, state);
    let shown = Shown { name, saga: &saga, state: &state };
    let seen = shown.seen();
    if index > 0 {
      println!();
    }
    match view {
      View::Blocks => {
        print::print_block(shown.block(&seen)?);
      }
      View::Steps => print_steps(&shown, &seen)?,
    }
    words.push(standing(&seen.decision));
  }
  Ok(words)
}

pub(crate) fn session(session: &str) -> Outcome {
  let found = owners::places(session)?;
  let mut words = Vec::new();
  let mut printed = false;
  if let Some(here) = &found.here {
    owners::enter(here)?;
    let names = store::started()?;
    printed = !names.is_empty();
    words = session_here(session, names)?;
  }
  for project in &found.elsewhere {
    owners::enter(project)?;
    let unfinished = unfinished(session);
    if unfinished.as_ref().is_ok_and(Vec::is_empty) {
      continue;
    }
    if printed {
      println!();
    }
    printed = true;
    message::print(&Message::Project(project.clone()));
    match unfinished.and_then(|names| view_words(&names, View::Blocks)) {
      Ok(more) => words.extend(more),
      Err(error) => println!("cannot be read: {:#}", error),
    }
  }
  anyhow::ensure!(printed, NO_SAGA);
  Ok(code(&words))
}

fn unfinished(session: &str) -> anyhow::Result<Vec<String>> {
  let mut names = Vec::new();
  for name in store::started()?.into_iter().filter(|name| owners::owner(name).as_deref() == Some(session)) {
    let (saga, state) = store::load(&name)?;
    if standing(&question::decision(&saga, &state)) != form::State::Complete {
      names.push(name);
    }
  }
  Ok(names)
}

fn session_here(session: &str, names: Vec<String>) -> anyhow::Result<Vec<form::State>> {
  let (mine, others): (Vec<String>, Vec<String>) = names.into_iter().partition(|name| owners::drives(name, session));
  let words = view_words(&mine, View::Blocks)?;
  let owned: Vec<(String, String)> = others.into_iter().filter_map(|name| owners::owner(&name).map(|owner| (name, owner))).collect();
  if owned.is_empty() {
    return Ok(words);
  }
  if !mine.is_empty() {
    println!();
  }
  for (name, owner) in &owned {
    println!("owned by {}: {}", owner, name);
  }
  let name = if let [(name, _)] = owned.as_slice() { name.as_str() } else { "<name>" };
  print::print_lines(message::render(&Message::Hint(Guide::next_alone(Said::OwnedElsewhere, &[("name", name), ("session", session)]))));
  Ok(words)
}

pub(crate) fn listed() -> anyhow::Result<Vec<String>> {
  let project = std::env::current_dir()?;
  Ok(store::started()?.into_iter().filter(|name| version::is_listed(&project, name)).collect())
}

pub(crate) fn passed_places(saga: &Saga, state: &State) -> Vec<usize> {
  let mut passed = Vec::new();
  for entry in &saga.entries {
    let reached = state.under_way().find(|active| active.entry == entry.id).map_or(0, |active| active.inner);
    let count = if machine::is_worked_past(state, &entry.id) { entry.count } else { reached };
    passed.extend(entry.first..entry.first + count);
  }
  passed
}

fn print_steps(shown: &Shown, seen: &Seen) -> anyhow::Result<()> {
  println!("{}", shown.saga.name);
  let stop = shown.stop_words(seen)?.map(|stop| row("stop", &stop));
  let asks = seen.question.as_ref().map(|question| row("asks", &format!("sign-off {}", question.id)));
  let stands: Vec<String> = stop.into_iter().chain(asks).collect();
  if let Some(runs) = &shown.saga.runs {
    println!("    runs {}", runs);
  }
  for chapter in report::chapters(shown.saga, shown.state)? {
    print::print_lines(heading(&chapter));
    for step in &chapter.steps {
      print::print_lines(step_lines(step, &stands));
    }
  }
  if seen.decision == Decision::Stop(Stop::Complete) {
    println!("complete");
  }
  Ok(())
}

fn row(label: &str, text: &str) -> String {
  format!("    {:<8} {}", label, text)
}

fn heading(chapter: &form::Chapter) -> Vec<String> {
  let Some(number) = chapter.number else { return Vec::new() };
  let mut lines = vec![format!("chapter {} / {} {}: {}", number, chapter.kind, chapter.color, chapter.label)];
  lines.extend(chapter.began.map(|began| format!("    began {}", began)));
  if !chapter.needs.is_empty() {
    lines.push(format!("    needs {}", chapter.needs.join(", ")));
  }
  if chapter.pauses {
    lines.push(String::from("    pauses"));
  }
  lines
}

fn step_lines(step: &form::Step, stands: &[String]) -> Vec<String> {
  let label = match step.state {
    form::StepState::Passed => "passed",
    form::StepState::Active => "active",
    form::StepState::Waiting => "waiting",
    form::StepState::Skipped => "skipped",
    form::StepState::Locked => "locked",
  };
  let mut lines = vec![format!("  {:<7} {}. {}{}", label, step.number, step.title, round_suffix(step))];
  lines.extend(step.reason.iter().map(|why| row("reason", why)));
  lines.extend(step.fixes.iter().map(|fix| row(fix_label(fix.state), &fix.title)));
  if step.state == form::StepState::Active {
    lines.extend_from_slice(stands);
  }
  for round in &step.rounds {
    lines.push(format!("    round {}{}", round.number, if round.by_user { " / user" } else { "" }));
    let findings = round
      .findings
      .iter()
      .enumerate()
      .map(|(number, finding)| (if finding.answered { "answered" } else { "open" }, format!("{}. {}", number + 1, finding.text)));
    let skipped = round.skipped.iter().enumerate().map(|(number, skipped)| ("skipped", format!("{}. {}: {}", number + 1, skipped.finding, skipped.reason)));
    let fixes = round.fixes.iter().map(|fix| (fix_label(fix.state), fix.title.clone()));
    lines.extend(findings.chain(skipped).chain(fixes).map(|(label, text)| format!("  {}", row(label, &text))));
  }
  lines
}

fn fix_label(state: form::FixState) -> &'static str {
  match state {
    form::FixState::Done => "done",
    form::FixState::Active => "active",
    form::FixState::Locked => "locked",
    form::FixState::Stopped => "stopped",
  }
}

fn round_suffix(step: &form::Step) -> String {
  if step.round == 1 && !ends_like_rounds(&step.title) {
    return String::new();
  }
  if step.state == form::StepState::Active {
    format!(" (round {})", step.round)
  } else {
    format!(" ({} rounds)", step.round)
  }
}

fn ends_like_rounds(text: &str) -> bool {
  let Some((_, suffix)) = text.rsplit_once(" (") else { return false };
  let Some(inside) = suffix.strip_suffix(')') else { return false };
  let counted = inside.strip_prefix("round ").or_else(|| inside.strip_suffix(" rounds"));
  counted.is_some_and(|count| count.parse::<usize>().is_ok())
}

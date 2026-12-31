use crate::commands::{status, worked};
use crate::features;
use crate::format::include;
use crate::format::saga::{Chapter, Entry, Saga};
use crate::gates::{outcome, router};
use crate::output::message::{self, Guide, Message};
use crate::output::print::{Seen, Shown};
use crate::progression::machine::Decision;
use crate::progression::types::{Active, Finding, Judged, State};
use crate::progression::{machine, point};
use crate::state::{agents, history, signed, store};
use anyhow::Context;
use saga_format::status as form;
use std::fs;
use std::path::{Path, PathBuf};

/// Everything there is to know of the project's sagas, or of the one named, as one JSON object.
pub(crate) fn print(chosen: Option<String>) -> crate::Outcome {
  let names = match chosen {
    Some(name) => {
      store::check_started(&name)?;
      vec![name]
    }
    None => status::listed()?,
  };
  let here = std::env::current_dir().and_then(fs::canonicalize).with_context(|| "cannot read the working folder")?;
  let mut sagas: Vec<form::Saga> = names.iter().filter_map(|name| read(name, &here)).collect();
  let features = features::all();
  let error = features.as_ref().err().map(|error| format!("{:#}", error));
  let error = error.or(worked::add_to(&mut sagas).err().map(|error| format!("{:#}", error)));
  let report = form::Report { error, features: features.ok(), sagas };
  crate::output::print::write(format_args!("{}\n", serde_json::to_string(&report)?));
  Ok(0)
}

fn read(name: &str, here: &Path) -> Option<form::Saga> {
  let run = store::read_state(name).ok()?.run;
  include::tried_inputs();
  let loaded = store::load(name);
  let tried = include::tried_inputs().into_iter().map(|path| fs::canonicalize(&path).unwrap_or_else(|_| here.join(&path)));
  let inputs: Vec<PathBuf> = tried.chain(crate::config::inputs()).collect();
  let known = form::Saga {
    name: String::from(name),
    run,
    inputs,
    history: here.join(history::history_path(name)),
    ..form::Saga::default()
  };
  Some(loaded.and_then(|(saga, state)| filled(known.clone(), &saga, &outcome::as_it_stands(name, state), here)).unwrap_or_else(|error| form::Saga {
    state: form::State::Agent,
    error: Some(format!("{:#}", error)),
    ..known
  }))
}

fn filled(known: form::Saga, saga: &Saga, state: &State, here: &Path) -> anyhow::Result<form::Saga> {
  let shown = Shown { name: &known.name, saga, state };
  let seen = shown.seen();
  let block = shown.block(&seen)?;
  let next = block.guide.as_ref().and_then(Guide::next);
  let text = message::render(&Message::Block(Box::new(block.clone()))).join("\n") + "\n";
  let active = state.active.is_some();
  Ok(form::Saga {
    title: saga.name.clone(),
    state: status::standing(&seen.decision),
    runs: saga.runs.clone(),
    step: if active { state.at(saga) + 1 } else { saga.chapter.len() },
    total: saga.chapter.len(),
    round: state.rejected() + 1,
    running: block.running,
    stop: block.stop,
    waits_until: if let Decision::Stop(stop) = &seen.decision { stop.until() } else { None },
    question: block.id,
    detail: block.detail,
    meanwhile: block.meanwhile,
    pause_point: block.pause_point,
    prompt: block.prompt,
    check: block.check,
    findings: block.findings.iter().map(|(number, text)| format!("{}. {}", number, text)).collect(),
    next,
    text,
    chapters: with_files(chapters(saga, state)?, &shown, &seen, here),
    log: agents::log(shown.name, here),
    ..known
  })
}

/// The chapters with what only the JSON holds: each step's agents, its log and the pictures the user saw.
fn with_files(chapters: Vec<form::Chapter>, shown: &Shown, seen: &Seen, here: &Path) -> Vec<form::Chapter> {
  let (saga, state) = (shown.saga, shown.state);
  let under_way = state.running().as_ref().map(|_| (state.at(saga) + 1, state.rejected() + 1));
  let runs = agents::runs(shown.name);
  let mut agents: Vec<(usize, form::Agent)> = runs
    .iter()
    .filter_map(|run| {
      let (entry, inner) = run.place();
      let step = machine::index_of(saga, entry, inner)? + 1;
      (under_way != Some((step, run.round())) || !run.said_nothing()).then(|| (step, run.told()))
    })
    .collect();
  agents.sort_by(|(_, one), (_, other)| (one.round, &one.agent).cmp(&(other.round, &other.agent)));
  let asked = seen.question.is_some().then(|| state.at(saga) + 1);
  let mut chapters = chapters;
  for step in chapters.iter_mut().flat_map(|chapter| &mut chapter.steps) {
    let index = step.number - 1;
    step.agents = agents.iter().filter(|(number, _)| *number == step.number).map(|(_, agent)| agent.clone()).collect();
    if let Some((entry, inner)) = machine::place_of(saga, index).filter(|_| step.state != form::StepState::Locked) {
      step.log = agents::kept_log(shown.name, &entry, inner, here);
    }
    let began = !matches!(step.state, form::StepState::Locked | form::StepState::Skipped);
    if saga.chapter[index].by_user && began || asked == Some(step.number) {
      let found = signed::kept(shown.name, saga, state, index).unwrap_or_else(|| signed::listed(saga, state, index));
      step.pictures = found.iter().map(|path| here.join(path)).collect();
    }
  }
  chapters
}

/// The saga's chapters and steps, as `saga status --steps` prints them too.
pub(crate) fn chapters(saga: &Saga, state: &State) -> anyhow::Result<Vec<form::Chapter>> {
  let builder = features::enabled(features::BUILDER)?;
  let passed = status::passed_places(saga, state);
  let pauses = state.point.as_ref().and_then(|point| point::standing(saga, point));
  let pauses = pauses.as_ref().and_then(|point| point.through.last());
  let mut found: Vec<form::Chapter> = Vec::new();
  for entry in &saga.entries {
    if let Some((label, kind)) = entry.group.as_ref().zip(entry.kind.as_ref()) {
      found.push(form::Chapter {
        number: Some(found.iter().filter(|chapter| chapter.number.is_some()).count() + 1),
        label: label.clone(),
        kind: kind.clone(),
        color: String::from(color_of(kind)),
        began: state.began.iter().find(|began| began.id == entry.id).map(|began| began.at),
        needs: if entry.written { needs(saga, entry) } else { Vec::new() },
        pauses: pauses == Some(&entry.id),
        steps: Vec::new(),
      });
    } else if found.is_empty() {
      found.push(form::Chapter::default());
    }
    let steps = (entry.first..entry.first + entry.count).map(|index| step(saga, state, entry, index, (passed.contains(&index), builder)));
    found.last_mut().map(|chapter| &mut chapter.steps).into_iter().for_each(|under| under.extend(steps.clone()));
  }
  Ok(found)
}

/// The chapters an entry needs by their number, and steps in none by their id.
fn needs(saga: &Saga, entry: &Entry) -> Vec<String> {
  let named = |need: &String| {
    let at = saga.entries.iter().position(|found| &found.id == need);
    let number = at.map_or(0, |at| saga.entries[..=at].iter().filter(|found| found.group.is_some()).count());
    if number == 0 { format!("id:{}", need) } else { number.to_string() }
  };
  entry.needs.iter().map(named).collect()
}

/// The color saga gives a kind of chapter, one of the window's own.
fn color_of(kind: &str) -> &'static str {
  match kind {
    "feature" => "green",
    "bugfix" => "red",
    "design" => "blue",
    "performance" | "audit" => "amber",
    _ => "muted",
  }
}

fn step(saga: &Saga, state: &State, entry: &Entry, index: usize, (passed, builder): (bool, bool)) -> form::Step {
  let inner = index - entry.first;
  let chapter = &saga.chapter[index];
  let here = |active: &&Active| active.entry == entry.id && active.inner == inner;
  let active = state.active.as_ref().filter(here).is_some();
  let waits = state.aside.as_ref().is_some_and(|aside| here(&&aside.active) && aside.reply.is_none());
  let why = machine::why_skipped(state, &entry.id, inner);
  let standing = match why {
    Some(_) => form::StepState::Skipped,
    None if passed => form::StepState::Passed,
    None if active => form::StepState::Active,
    None if waits => form::StepState::Waiting,
    None => form::StepState::Locked,
  };
  let is_active = standing == form::StepState::Active;
  let ended = state.rounds.iter().find(|record| machine::index_of(saga, &record.id, record.inner) == Some(index));
  let mut rounds: Vec<form::Round> = state
    .kept
    .iter()
    .filter(|round| machine::index_of(saga, &round.id, round.inner) == Some(index))
    .map(|kept| {
      let fixes = kept.fixes.iter().map(|fix| (fix.done, &fix.title));
      round((kept.round, kept.by_user), &kept.findings, &kept.judged, fixes)
    })
    .collect();
  rounds.extend(state.under_way().filter(here).find(|active| !active.findings.is_empty()).map(|active| {
    let ran = active.fixing.unwrap_or(active.fixes.len());
    let fixes = active.fixes.iter().enumerate().filter(|_| !is_active).map(|(place, title)| (place < ran, title));
    round((active.rejected, active.by_user), &active.findings, &active.judged, fixes)
  }));
  form::Step {
    number: index + 1,
    title: chapter.title.clone(),
    state: standing,
    gate: String::from(router::gate_name(chapter, builder)),
    round: if is_active { state.rejected() + 1 } else { ended.map_or(1, |record| record.rounds) },
    reason: why.map(String::from),
    fixes: if is_active { fixes(chapter, state) } else { Vec::new() },
    rounds,
    ..form::Step::default()
  }
}

fn fixes(chapter: &Chapter, state: &State) -> Vec<form::Fix> {
  let Some(running) = state.fixing() else { return Vec::new() };
  let stands = |index: usize| match index.cmp(&running) {
    std::cmp::Ordering::Less => form::FixState::Done,
    std::cmp::Ordering::Equal => form::FixState::Active,
    std::cmp::Ordering::Greater => form::FixState::Locked,
  };
  let fix = |(index, step): (usize, &Chapter)| form::Fix {
    title: step.title.clone(),
    state: stands(index),
  };
  chapter.steps.iter().enumerate().map(fix).collect()
}

fn round<'a>((number, by_user): (usize, bool), findings: &[Finding], judged: &Judged, fixes: impl Iterator<Item = (bool, &'a String)>) -> form::Round {
  form::Round {
    number,
    by_user,
    findings: findings
      .iter()
      .map(|finding| form::Finding {
        text: finding.text.clone(),
        answered: finding.answered,
      })
      .collect(),
    skipped: judged
      .skipped
      .iter()
      .map(|skipped| form::Skipped {
        finding: skipped.finding.clone(),
        reason: skipped.reason.clone(),
      })
      .collect(),
    fixes: fixes
      .map(|(done, title)| form::Fix {
        title: title.clone(),
        state: if done { form::FixState::Done } else { form::FixState::Stopped },
      })
      .collect(),
  }
}

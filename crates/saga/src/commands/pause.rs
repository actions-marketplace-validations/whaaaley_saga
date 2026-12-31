use crate::Outcome;
use crate::commands::edit;
use crate::gates::outcome;
use crate::output::message::{self, Block, Guide, Message};
use crate::output::print::{self, Shown};
use crate::output::texts::NO_SAGA;
use crate::progression::machine::{self, Decision, Stop};
use crate::progression::point;
use crate::progression::types::Attempt;
use crate::requests::question;
use crate::state::{history, owners, store};

pub(crate) fn named(chosen: Option<String>) -> anyhow::Result<String> {
  if let Some(name) = chosen {
    store::check_started(&name)?;
    return Ok(name);
  }
  match store::started()?.as_slice() {
    [] => Err(anyhow::Error::msg(NO_SAGA)),
    [only] => Ok(only.clone()),
    several => Err(anyhow::anyhow!("several sagas are started: name one with --saga\n{}", several.join("\n"))),
  }
}

pub(crate) fn pause(chosen: Option<String>) -> Outcome {
  let name = named(chosen)?;
  let _lock = store::lock()?;
  edit::keep(&name)?;
  let (saga, state) = store::load(&name)?;
  match question::decision(&saga, &state) {
    Decision::Stop(Stop::Complete) => return Err(anyhow::anyhow!("{} is complete", name)),
    Decision::Stop(Stop::Asks) => return Err(anyhow::anyhow!("{} already waits for the user", name)),
    _ => {}
  }
  let was = state.paused.is_some();
  let state = machine::paused(state);
  history::record(&machine::pause_event(&saga, &state).filter(|_| !was).into_iter().collect::<Vec<_>>());
  store::write_state(&name, &state)?;
  let shown = Shown { name: &name, saga: &saga, state: &state };
  let block = shown.block(&shown.seen())?;
  let pauses = |attempt: &Attempt| format!("{}: pauses once the {} of step {} finishes", saga.name, outcome::gate_word(attempt.gate), state.at(&saga) + 1);
  let first = state.running().as_ref().map_or(block.first, pauses);
  let guide: Option<Guide> = block.guide;
  print::print_block(Block { first, guide, ..Block::default() });
  Ok(0)
}

/// Sets, moves or takes away the chapter after which the saga pauses by itself.
pub(crate) fn after(chosen: Option<String>, chapter: &str) -> Outcome {
  let name = named(chosen)?;
  let _lock = store::lock()?;
  edit::keep(&name)?;
  let (saga, state) = store::load(&name)?;
  anyhow::ensure!(!state.complete(), "{} is complete", name);
  let (state, event, said) = match chapter {
    "none" => {
      let (state, event) = point::taken_away(state);
      (state, event, String::from("no pause point"))
    }
    _ => {
      let (state, point, event) = point::set(&name, &saga, state, chapter)?;
      (state, event, format!("pauses after chapter {}, step {}: {}", point.chapter, point.step, point.label))
    }
  };
  history::record(&event.into_iter().collect::<Vec<_>>());
  store::write_state(&name, &state)?;
  message::print(&Message::Line(format!("{}: {}", saga.name, said)));
  Ok(0)
}

const NOBODY_LISTENS: &str = "no agent is waiting to go on: tell yours to run saga go";

pub(crate) fn resume(chosen: Option<String>) -> Outcome {
  let name = named(chosen)?;
  let _lock = store::lock()?;
  edit::keep(&name)?;
  let (saga, state) = store::load(&name)?;
  anyhow::ensure!(state.paused.is_some(), "{} is not paused", name);
  let step = state.at(&saga) + 1;
  let running = state.running().is_some();
  history::record(&(!running).then(|| format!("Resumed at step {}", step)).into_iter().collect::<Vec<_>>());
  store::write_state(&name, &machine::resumed(state))?;
  message::print(&Message::Line(format!("{}: goes on from step {} of {}", saga.name, step, saga.chapter.len())));
  if !running && !owners::listens(&name) {
    message::print(&Message::Line(String::from(NOBODY_LISTENS)));
  }
  Ok(0)
}

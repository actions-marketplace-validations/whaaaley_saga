use crate::format::{ids, include};
use crate::output::message::{self, Message, Said};
use crate::progression::types::State;
use crate::progression::{machine, point};
use crate::requests::pin;
use crate::state::{history, store};

/// Moves the run of a shared saga onto the project's own copy, once there is one, and gives the copy's path.
fn moved(stored: State) -> anyhow::Result<(State, Option<String>)> {
  let shared = stored.shared.is_some() && stored.running().is_none();
  let Some(path) = shared.then(|| include::own_saga(&include::stem(&stored.saga))).transpose()?.flatten() else {
    return Ok((stored, None));
  };
  let known: Vec<String> = stored.began.iter().map(|began| began.id.clone()).collect();
  let text = ids::stamp(&path, &known)?;
  let copy = text.as_ref().map_or_else(|| include::read_saga(&path), |text| include::saga_from(&path, text))?;
  let state = State { saga: path.clone(), shared: None, ..stored };
  let state = machine::onto_copy(&copy, state)?;
  machine::taken(&copy, state.clone())?;
  if let Some(text) = text {
    store::write_file(&path, &text)?;
  }
  Ok((state, Some(path)))
}

/// Takes an edited saga file, and says whether that brought the saga past its pause point.
pub(crate) fn keep(name: &str) -> anyhow::Result<bool> {
  let (stored, copy) = moved(store::read_state(name)?)?;
  let edited = include::read_saga(&stored.saga)?;
  if stored.running().is_some() || (copy.is_none() && !pin::saga_changed(&edited, &stored)) {
    return Ok(false);
  }
  let path = stored.saga.clone();
  let before = stored.clone();
  let taken = machine::take(&edited, stored)?;
  if let Some(text) = taken.file {
    store::write_file(&path, &text)?;
  }
  let said = Said::TookEdit(copy.map(|path| format!("goes on from {}", path)).into_iter().chain(taken.changes).collect());
  history::record(&std::iter::once(said.event()).chain(taken.events).collect::<Vec<_>>());
  store::write_state(name, &taken.state)?;
  message::print(&Message::Said(said));
  Ok(point::reached(&before, &taken.state))
}

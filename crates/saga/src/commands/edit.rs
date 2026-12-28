use crate::format::include;
use crate::output::message::{self, Message, Said};
use crate::progression::{machine, point};
use crate::requests::pin;
use crate::state::{history, store};

/// Takes an edited saga file, and says whether that brought the saga past its pause point.
pub(crate) fn keep(name: &str) -> anyhow::Result<bool> {
  let stored = store::read_state(name)?;
  let edited = include::read_saga(&stored.saga)?;
  if stored.running().is_some() || !pin::saga_changed(&edited, &stored) {
    return Ok(false);
  }
  let path = stored.saga.clone();
  let before = stored.clone();
  let taken = machine::take(&edited, stored)?;
  if let Some(text) = taken.file {
    store::write_file(&path, &text)?;
  }
  let said = Said::TookEdit(taken.changes);
  history::record(&std::iter::once(said.event()).chain(taken.events).collect::<Vec<_>>());
  store::write_state(name, &taken.state)?;
  message::print(&Message::Said(said));
  Ok(point::reached(&before, &taken.state))
}

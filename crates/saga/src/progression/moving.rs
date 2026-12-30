use crate::format::saga::Saga;
use crate::progression::progress;
use crate::progression::types::{Point, State};

/// The place, from 0, of an entry a shared saga knows by its position alone.
fn place(id: &str) -> Option<usize> {
  id.strip_prefix('@')?.parse::<usize>().ok()?.checked_sub(1)
}

/// The first entry that has begun and that the project's copy lacks, or has elsewhere or under another title.
fn misplaced(copy: &Saga, stored: &State) -> Option<String> {
  stored.began.iter().find_map(|began| {
    let Some(at) = place(&began.id) else {
      let gone = copy.entry(&began.id).is_none();
      return gone.then(|| format!("{} has no entry with the id {}, under which {} has begun: keep that id", stored.saga, began.id, began.title));
    };
    let stands = copy.entries.get(at).map_or_else(|| String::from("nothing"), |entry| progress::title(copy, entry));
    let kept = "keep what has begun in its place, and put new work after it";
    (stands != began.title).then(|| format!("{} has {} as entry {}, where {} has begun: {}", stored.saga, stands, at + 1, began.title, kept))
  })
}

/// The labeled entries up to the point's own, which new work may have moved further down.
fn through(copy: &Saga, point: &Point) -> Option<Vec<String>> {
  let stood = point.through.last().and_then(|id| place(id))?;
  let is_it = |at: &usize| copy.entries[*at].group.as_ref() == Some(&point.label);
  let chosen = (stood..copy.entries.len()).find(is_it).or_else(|| (0..copy.entries.len()).rev().find(is_it))?;
  Some(copy.entries[..=chosen].iter().filter(|entry| entry.group.is_some()).map(|entry| entry.id.clone()).collect())
}

/// A run of a shared saga, with every entry under the id it has in the project's copy, which `stored` names already.
pub(crate) fn onto_copy(copy: &Saga, stored: State) -> anyhow::Result<State> {
  progress::refuse(misplaced(copy, &stored))?;
  let mut state = stored;
  if let Some(point) = &mut state.point
    && let Some(ids) = through(copy, point)
  {
    point.through = ids;
  }
  let rename = |id: &mut String| {
    if let Some(entry) = place(id).and_then(|at| copy.entries.get(at)) {
      *id = entry.id.clone();
    }
  };
  for active in state.active.iter_mut().chain(state.aside.iter_mut().map(|aside| &mut aside.active)) {
    active.asked_as = Some(active.entry.clone());
    rename(&mut active.entry);
  }
  state.ahead.iter_mut().for_each(rename);
  state.passed.iter_mut().for_each(|passed| rename(&mut passed.id));
  state.skipped.iter_mut().for_each(|skip| rename(&mut skip.id));
  state.rounds.iter_mut().for_each(|record| rename(&mut record.id));
  state.kept.iter_mut().for_each(|round| rename(&mut round.id));
  state.signed.iter_mut().for_each(|signed| rename(&mut signed.id));
  state.began.iter_mut().for_each(|began| rename(&mut began.id));
  state.point.iter_mut().flat_map(|point| &mut point.through).for_each(rename);
  Ok(state)
}

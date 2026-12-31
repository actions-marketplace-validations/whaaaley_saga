use crate::format::saga::{Chapter, Entry, Saga, When};
use crate::progression::types::{Active, Aside, Attempt, Began, Finding, Gate, Judged, Kept, KeptFix, Mark, Passed, Rounds, State};
use crate::progression::{editing, point};
use crate::requests::pin;
use lib::process::Identity;
use std::mem::take;

pub(crate) fn split_findings(reason: &str) -> Vec<Finding> {
  let lines: Vec<String> = reason.lines().map(str::trim).filter(|line| !line.is_empty()).map(String::from).collect();
  let mut starts = Vec::new();
  for (index, line) in lines.iter().enumerate() {
    if line.starts_with(&format!("{}. ", starts.len() + 1)) {
      starts.push(index);
    }
  }
  if starts.is_empty() {
    return vec![Finding {
      text: lines.join(" "),
      answered: false,
      named: false,
    }];
  }
  let ends = starts.iter().skip(1).copied().chain(std::iter::once(lines.len()));
  starts
    .iter()
    .zip(ends)
    .enumerate()
    .map(|(number, (start, end))| {
      let joined = lines[*start..end].join(" ");
      let prefix = format!("{}. ", number + 1);
      Finding {
        text: joined.strip_prefix(&prefix).unwrap_or(&joined).to_string(),
        answered: false,
        named: true,
      }
    })
    .collect()
}

pub(crate) fn record_rounds(mut state: State) -> State {
  if let Some(active) = state.active.as_ref().filter(|active| active.rejected > 0) {
    state.rounds.push(Rounds {
      id: active.entry.clone(),
      inner: active.inner,
      rounds: active.rejected + 1,
    });
  }
  state
}

pub(crate) fn keep_findings(mut state: State) -> State {
  if let Some(active) = state.active.as_mut().filter(|active| !active.findings.is_empty()) {
    let ran = active.fixing.unwrap_or(active.fixes.len());
    state.kept.push(Kept {
      id: active.entry.clone(),
      inner: active.inner,
      round: active.rejected.max(1),
      findings: take(&mut active.findings),
      judged: take(&mut active.judged),
      by_user: take(&mut active.by_user),
      fixes: take(&mut active.fixes).into_iter().enumerate().map(|(index, title)| KeptFix { title, done: index < ran }).collect(),
    });
  }
  state
}

pub(crate) fn keep_last_round(mut state: State) -> State {
  if let Some(active) = state.active.as_ref().filter(|active| active.reviewed) {
    state.kept.push(Kept {
      id: active.entry.clone(),
      inner: active.inner,
      round: active.rejected + 1,
      judged: active.running.as_ref().map(|attempt| attempt.judged.clone()).unwrap_or_default(),
      ..Kept::default()
    });
  }
  state
}

pub(crate) fn with_phase(state: State, hash: &str, gate: Gate, runner: Option<Identity>) -> Option<State> {
  with_attempt(state, hash, |attempt| {
    attempt.gate = gate;
    attempt.runner = runner;
  })
}

pub(crate) fn with_attempt(mut state: State, hash: &str, change: impl FnOnce(&mut Attempt)) -> Option<State> {
  change(state.active.as_mut().and_then(|active| active.running.as_mut()).filter(|attempt| attempt.hash == hash)?);
  Some(state)
}

pub(crate) fn without_attempt(mut state: State, hash: &str) -> State {
  if let Some(active) = state.active.as_mut().filter(|active| active.running.as_ref().is_some_and(|attempt| attempt.hash == hash)) {
    active.running = None;
  }
  state
}

pub(crate) fn place_of(saga: &Saga, index: usize) -> Option<(String, usize)> {
  let entry = saga.entries.iter().find(|entry| entry.first <= index && index < entry.first + entry.count)?;
  Some((entry.id.clone(), index - entry.first))
}

pub(crate) fn index_of(saga: &Saga, id: &str, inner: usize) -> Option<usize> {
  saga.entry(id).map(|entry| entry.first + inner)
}

pub(crate) fn chapter_of<'a>(saga: &'a Saga, active: &Active) -> Option<&'a Chapter> {
  saga.chapter.get(index_of(saga, &active.entry, active.inner)?)
}

pub(crate) fn refuse(problem: Option<String>) -> anyhow::Result<()> {
  problem.map_or(Ok(()), |problem| Err(anyhow::Error::msg(problem)))
}

pub(crate) fn settle(saga: &Saga, stored: State) -> anyhow::Result<State> {
  settle_for(saga, editing::kept(saga, stored), None)
}

pub(crate) fn settle_for(saga: &Saga, mut stored: State, deciding: Option<&str>) -> anyhow::Result<State> {
  let mut appended = None;
  for (position, passed) in stored.passed.iter().enumerate().filter(|_| deciding.is_none()) {
    if let Some(entry) = lengthened(saga, passed) {
      refuse(append_break(saga, &stored, entry))?;
      appended = Some((position, entry));
    }
  }
  refuse(order_break(saga, &stored))?;
  if let Some((position, entry)) = appended {
    let passed = stored.passed.remove(position);
    return Ok(place(saga, stored, entry, passed.steps));
  }
  let broken = stored.under_way().filter(|active| deciding.is_none_or(|id| id == active.entry)).find_map(|active| active_break(saga, &stored, active));
  refuse(broken)?;
  Ok(if stored.complete() { open_next(saga, stored) } else { stored })
}

pub(crate) fn breaks(saga: &Saga, stored: &State) -> Vec<String> {
  let kept = editing::kept(saga, stored.clone());
  let stored = &kept;
  let lengthened = stored.passed.iter().filter_map(|passed| lengthened(saga, passed));
  let mut found: Vec<String> = lengthened.filter_map(|entry| append_break(saga, stored, entry)).collect();
  found.extend(order_break(saga, stored));
  found.extend(stored.under_way().filter_map(|active| active_break(saga, stored, active)));
  found.extend(editing::disturbed(saga, stored));
  found
}

fn lengthened(saga: &Saga, passed: &Passed) -> Option<usize> {
  let entry = saga.entries.iter().position(|found| found.id == passed.id)?;
  (saga.entries[entry].count > passed.steps).then_some(entry)
}

fn has_begun(stored: &State, id: &str) -> bool {
  let ahead = stored.ahead.iter().any(|ahead| ahead == id);
  !ahead && (is_worked_past(stored, id) || is_active(stored, id))
}

fn order_break(saga: &Saga, stored: &State) -> Option<String> {
  let unfinished = first_unfinished(saga, stored)?;
  let passed = |entry: &&Entry| !stored.ahead.contains(&entry.id) && is_worked_past(stored, &entry.id);
  let begun = saga.entries[unfinished + 1..].iter().find(passed)?;
  let name = &saga.entries[unfinished].id;
  Some(format!("entry {} has passed, so {} cannot go before it: put {} after it", begun.id, name, name))
}

fn active_break(saga: &Saga, stored: &State, active: &Active) -> Option<String> {
  let entry = saga.entries.iter().position(|found| found.id == active.entry)?;
  let number = saga.entries[entry].first + active.inner + 1;
  if active.inner >= saga.entries[entry].count {
    return Some(format!("{} now ends before step {}", stored.saga, number));
  }
  let fixes = saga.chapter[number - 1].steps.len();
  let gone = active.fixing.filter(|fix| *fix >= fixes)?;
  Some(format!("step {} of {} now ends before fix {}", number, stored.saga, gone + 1))
}

fn append_break(saga: &Saga, stored: &State, entry: usize) -> Option<String> {
  let begun = saga.entries[entry + 1..].iter().any(|later| has_begun(stored, &later.id));
  let last = if stored.active.is_some() { "the active one" } else { "the last one that passed" };
  begun.then(|| format!("entry {} has passed: put the new steps in an entry of their own after {}", saga.entries[entry].id, last))
}

pub(crate) fn place(saga: &Saga, mut state: State, entry: usize, inner: usize) -> State {
  let entry = &saga.entries[entry];
  if inner == 0 && !state.began.iter().any(|began| began.id == entry.id) {
    state.began.push(Began {
      id: entry.id.clone(),
      at: lib::process::now_millis(),
      title: title(saga, entry),
      steps: entry.count,
    });
  }
  let waiting = state.put_off.iter().position(|active| inner == 0 && active.entry == entry.id);
  let active = waiting.map_or_else(|| fresh_active(saga, entry, inner), |at| state.put_off.remove(at));
  State {
    reply: None,
    active: Some(active),
    checkpoint: None,
    ..state
  }
}

pub(crate) fn cleared(mut state: State) -> State {
  for active in state.active.iter_mut() {
    active.failures = 0;
    active.rejected = 0;
    active.fixing = None;
    active.stopped = None;
    active.failed = None;
    active.findings = Vec::new();
    active.judged = Judged::default();
  }
  state
}

pub(crate) fn pending<'a>(saga: &'a Saga, state: &State) -> Option<&'a When> {
  let ask = state.active.as_ref()?.ask?;
  saga.chapter.get(state.at(saga))?.whens.get(ask)
}

pub(crate) fn why_skipped<'a>(state: &'a State, id: &str, inner: usize) -> Option<&'a str> {
  state.skipped.iter().find(|skip| skip.id == id && skip.inner == inner).map(|skip| skip.why.as_str())
}

pub(crate) fn is_skipped(state: &State, entry: &Entry) -> bool {
  (0..entry.count).all(|inner| why_skipped(state, &entry.id, inner).is_some())
}

fn began_at(state: &State, id: &str) -> Option<u64> {
  state.began.iter().find(|began| began.id == id).map(|began| began.at)
}

fn started(state: &State) -> u64 {
  state.run / 1_000_000
}

fn needed_since(saga: &Saga, state: &State, id: &str) -> u64 {
  let since = |need: &String| {
    let skipped = saga.entry(need).is_some_and(|entry| is_skipped(state, entry));
    if skipped { Some(needed_since(saga, state, need)) } else { began_at(state, need) }
  };
  saga.entry(id).into_iter().flat_map(|entry| &entry.needs).filter_map(since).min().unwrap_or(started(state))
}

pub(crate) fn since(saga: &Saga, state: &State) -> u64 {
  let id = state.entry().unwrap_or_default();
  match state.inner() {
    Some(1..) => began_at(state, &id).unwrap_or(started(state)),
    _ => needed_since(saga, state, &id),
  }
}

pub(crate) fn past(saga: &Saga, mut state: State, steps: usize) -> State {
  let at = saga.entries.iter().position(|entry| is_active(&state, &entry.id)).unwrap_or_default();
  let inner = state.inner().unwrap_or_default() + steps;
  let Entry { id, count, .. } = &saga.entries[at];
  if inner < *count {
    return place(saga, state, at, inner);
  }
  state.passed.push(Passed { id: id.clone(), steps: *count });
  open_next(saga, state)
}

pub(crate) fn passed_by(saga: &Saga, before: &State, after: &State) -> Option<usize> {
  let at = before.at(saga);
  let moved = before.entry() != after.entry() || before.inner() != after.inner();
  (before.entry().is_some() && moved).then_some(at)
}

pub(crate) fn is_worked_past(state: &State, id: &str) -> bool {
  state.passed.iter().any(|passed| passed.id == id)
}

pub(crate) fn is_active(state: &State, id: &str) -> bool {
  state.active.as_ref().is_some_and(|active| active.entry == id)
}

pub(crate) fn unmet(saga: &Saga, state: &State) -> Option<String> {
  let entry = saga.entry(&state.active.as_ref()?.entry)?;
  let need = entry.needs.iter().find(|need| !is_worked_past(state, need))?;
  Some(format!("entry {} needs {}, which has not passed", entry.id, need))
}

pub(crate) fn aside(state: &State) -> Option<&Active> {
  state.aside.as_ref().map(|aside| &aside.active)
}

/// The first chapter before the pause point that can go on while the one at `past` waits: work put before it, or a later one that says itself what it needs, all of it passed. One that says nothing waits for the chapter above it.
fn free(saga: &Saga, state: &State, past: &str) -> Option<usize> {
  let at = saga.entries.iter().position(|entry| entry.id == past)?;
  let limit = point::limit(saga, state);
  let needs_nothing = |entry: &Entry| entry.written && entry.needs.iter().all(|need| is_worked_past(state, need));
  let opens = |(place, entry): (usize, &Entry)| place != at && entry.first < limit && !is_worked_past(state, &entry.id) && (place < at || needs_nothing(entry));
  saga.entries.iter().enumerate().position(opens)
}

/// Puts the chapter under way behind the work an edit put before it. A question to the user stays, since the saga goes on past it, and so does a gate that runs.
pub(crate) fn put_off(saga: &Saga, mut state: State) -> State {
  let stays = asks_user(saga, &state) || state.running().is_some();
  let Some(active) = state.active.clone().filter(|_| !stays) else { return state };
  let first = match aside(&state) {
    Some(asking) => free(saga, &state, &asking.entry),
    None => first_unfinished(saga, &state),
  };
  let Some(first) = first.filter(|first| saga.entries[*first].first < state.at(saga) - active.inner) else {
    return state;
  };
  state.put_off.push(active);
  if state.aside.is_some() { open_ahead(saga, state, first) } else { place(saga, state, first, 0) }
}

fn first_unfinished(saga: &Saga, state: &State) -> Option<usize> {
  saga.entries.iter().position(|entry| !is_worked_past(state, &entry.id))
}

fn open_ahead(saga: &Saga, mut state: State, entry: usize) -> State {
  state.ahead.push(saga.entries[entry].id.clone());
  place(saga, state, entry, 0)
}

/// Goes on with a free chapter while the question it stopped at stays open for the user.
pub(crate) fn go_past(saga: &Saga, state: State) -> Option<State> {
  let asking = state.active.clone().filter(|_| state.aside.is_none())?;
  let entry = free(saga, &state, &asking.entry)?;
  let aside = Aside {
    active: asking,
    answers: state.answers,
    reply: None,
  };
  Some(open_ahead(saga, State { aside: Some(aside), ..state }, entry))
}

pub(crate) fn open_next(saga: &Saga, mut state: State) -> State {
  if let Some(aside) = state.aside.take() {
    if let Some(entry) = free(saga, &state, &aside.active.entry).filter(|_| aside.reply.is_none()) {
      return open_ahead(saga, State { aside: Some(aside), ..state }, entry);
    }
    return State {
      active: Some(aside.active),
      reply: aside.reply,
      checkpoint: None,
      ..state
    };
  }
  match first_unfinished(saga, &state) {
    Some(entry) => place(saga, state, entry, 0),
    None => State { active: None, ..state },
  }
}

pub(crate) fn title(saga: &Saga, entry: &Entry) -> String {
  entry.group.clone().unwrap_or_else(|| saga.chapter[entry.first].title.clone())
}

pub(crate) fn steps<'a>(saga: &'a Saga, entry: &Entry) -> &'a [Chapter] {
  &saga.chapter[entry.first..entry.first + entry.count]
}

pub(crate) fn mark(saga: &Saga, id: &str, inner: usize, fixing: Option<usize>) -> Mark {
  saga.entry(id).map(|entry| pin::mark(steps(saga, entry), inner, fixing)).unwrap_or_default()
}

pub(crate) fn on_fix(saga: &Saga, active: &mut Active, fixing: Option<usize>) {
  active.fixing = fixing;
  active.failed = None;
  active.mark = mark(saga, &active.entry, active.inner, fixing);
}

pub(crate) fn asks_user(saga: &Saga, state: &State) -> bool {
  let chapter = saga.chapter.get(state.at(saga)).filter(|_| !state.complete());
  chapter.is_some_and(|chapter| chapter.by_user) && !stands_in(saga, state) && pending(saga, state).is_none()
}

/// The state as it stood at the question the saga went on past, while the user has not answered it.
pub(crate) fn left_waiting(saga: &Saga, state: &State) -> Option<State> {
  let aside = state.aside.as_ref().filter(|aside| aside.reply.is_none())?;
  let standing = State {
    active: Some(aside.active.clone()),
    answers: aside.answers,
    run: state.run,
    ..State::default()
  };
  asks_user(saga, &standing).then_some(standing)
}

pub(crate) fn stands_in(saga: &Saga, state: &State) -> bool {
  let unanswered = state.active.as_ref().is_some_and(|active| active.left.is_none());
  unanswered && pending(saga, state).is_none() && saga.chapter.get(state.at(saga)).is_some_and(|chapter| chapter.stand_in)
}

pub(crate) fn whens_of(chapter: Option<&Chapter>) -> &[When] {
  chapter.map_or(&[], |chapter| &chapter.whens)
}

/// The first of these from this place on that the step hasn't asked, and what it asks.
fn unasked(whens: &[When], active: &Active, from: usize) -> Option<(usize, String)> {
  let mut asked = active.asked.clone();
  let mut left = whens.iter().map(|when| when.asks.key()).enumerate().filter(|(_, key)| match asked.iter().position(|one| one == key) {
    Some(place) => {
      asked.remove(place);
      false
    }
    None => true,
  });
  left.find(|(place, _)| *place >= from)
}

fn ask(active: &mut Active, next: Option<(usize, String)>) {
  active.ask = next.as_ref().map(|(place, _)| *place);
  match next {
    Some((_, key)) => active.asked.push(key),
    None => active.asked.clear(),
  }
}

/// On to what comes after the thing the step asked, or to the step itself.
pub(crate) fn ask_on(whens: &[When], active: &mut Active) {
  let Some(place) = active.ask else { return };
  let next = unasked(whens, active, place + 1);
  ask(active, next);
}

/// After an edit, on to the first thing that hasn't been answered, wherever it stands now.
pub(crate) fn ask_anew(whens: &[When], active: &mut Active) {
  if active.ask.is_none() {
    return;
  }
  let pending = active.asked.pop();
  let next = unasked(whens, active, 0);
  if pending.is_none() || pending != next.as_ref().map(|(_, key)| key.clone()) {
    (active.stopped, active.failures) = (None, 0);
  }
  ask(active, next);
}

fn fresh_active(saga: &Saga, entry: &Entry, inner: usize) -> Active {
  let mut active = Active {
    entry: entry.id.clone(),
    inner,
    mark: mark(saga, &entry.id, inner, None),
    ..Active::default()
  };
  let first = unasked(whens_of(saga.chapter.get(entry.first + inner)), &active, 0);
  ask(&mut active, first);
  active
}

#[cfg(test)]
mod tests {
  use super::{ask_anew, ask_on};
  use crate::format::saga::{Asks, When};
  use crate::progression::types::Active;

  const AHEAD: u64 = 9;

  fn lists() -> Vec<Vec<Asks>> {
    let any = [Asks::Until(AHEAD), Asks::Until(1), Asks::Run(String::from("a")), Asks::Run(String::from("b"))];
    let mut lists: Vec<Vec<Asks>> = vec![Vec::new()];
    for from in 0..=any.len() + any.len() * any.len() {
      lists.extend(any.iter().map(|one| [lists[from].clone(), vec![one.clone()]].concat()).collect::<Vec<_>>());
    }
    lists
  }

  fn whens(list: &[Asks]) -> Vec<When> {
    list.iter().map(|asks| When { asks: asks.clone(), steps: 1 }).collect()
  }

  /// Answers what the step asks, `most` times at the most, and never a time still ahead.
  fn answer(whens: &[When], active: &mut Active, most: usize) -> Vec<String> {
    let mut answered = Vec::new();
    while let Some(when) = active.ask.map(|place| &whens[place]).filter(|when| when.asks.until() != Some(AHEAD) && answered.len() < most) {
      answered.push(when.asks.key());
      ask_on(whens, active);
    }
    answered
  }

  fn count(keys: &[String], key: &str) -> usize {
    keys.iter().filter(|one| *one == key).count()
  }

  #[test]
  fn no_edit_drops_or_repeats_what_comes_before_a_step() {
    let ahead = Asks::Until(AHEAD).key();
    for before in lists() {
      for after in lists() {
        for most in 0..before.len() {
          let (old, new) = (whens(&before), whens(&after));
          let mut active = Active {
            ask: Some(0),
            asked: vec![before[0].key()],
            ..Active::default()
          };
          let first = answer(&old, &mut active, most);
          ask_anew(&new, &mut active);
          let then = answer(&new, &mut active, usize::MAX);

          let wanted: Vec<String> = after.iter().map(Asks::key).collect();
          assert_eq!(active.ask.is_some(), wanted.contains(&ahead), "{:?} to {:?} after {}", first, wanted, most);
          for key in &then {
            assert!(count(&then, key) <= count(&wanted, key).saturating_sub(count(&first, key)), "{:?} to {:?}", first, wanted);
          }
          if active.ask.is_none() {
            assert!(wanted.iter().all(|key| count(&then, key) + count(&first, key) >= count(&wanted, key)), "{:?} to {:?}", first, wanted);
          }
        }
      }
    }
  }
}

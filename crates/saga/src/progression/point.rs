use crate::format::saga::Saga;
use crate::progression::progress;
use crate::progression::types::{Point, State};

/// The labeled chapter of this entry, up to the next label: its number, its last step's and its label.
fn chapter(saga: &Saga, id: &str) -> Option<(usize, usize, String)> {
  let at = saga.entries.iter().position(|entry| entry.id == id)?;
  let label = saga.entries[at].group.clone()?;
  let number = saga.entries[..=at].iter().filter(|entry| entry.group.is_some()).count();
  let after = saga.entries[at + 1..].iter().find(|entry| entry.group.is_some());
  Some((number, after.map_or(saga.chapter.len(), |entry| entry.first), label))
}

/// The point where it stands in the saga file of now, on the last chapter before it once its own is gone.
pub(crate) fn standing(saga: &Saga, point: &Point) -> Option<Point> {
  point.through.iter().enumerate().rev().find_map(|(at, id)| {
    let (chapter, step, label) = chapter(saga, id)?;
    Some(Point {
      through: point.through[..=at].to_vec(),
      chapter,
      step,
      label,
      by_user: point.by_user,
    })
  })
}

/// How many steps may be worked on before the saga pauses.
pub(crate) fn limit(saga: &Saga, state: &State) -> usize {
  state.point.as_ref().map_or(saga.chapter.len(), |point| standing(saga, point).map_or(0, |point| point.step))
}

fn set_event(point: &Point) -> String {
  format!("Pause point after chapter {}, step {}: {}", point.chapter, point.step, point.label)
}

/// Keeps the point on its chapter, and pauses the saga once it is past the chapter's last step.
pub(crate) fn looked_at(saga: &Saga, mut state: State) -> (State, Vec<String>) {
  let Some(set) = state.point.take() else { return (state, Vec::new()) };
  let now = standing(saga, &set);
  let mut events: Vec<String> = now.iter().filter(|now| **now != set).map(set_event).collect();
  let ahead = now.as_ref().is_some_and(|now| !state.complete() && (state.aside.is_some() || state.at(saga) < now.step));
  if ahead {
    state.point = now;
    return (state, events);
  }
  let reached = now.unwrap_or(set);
  events.push(format!("Pause point reached after chapter {}, step {}: {}", reached.chapter, reached.step, reached.label));
  if !state.complete() {
    match reached.by_user {
      true => state.held = state.held.or_else(|| Some(lib::process::now_millis())),
      false => state.paused = true,
    }
  }
  (state, events)
}

/// Whether the saga came past its point between these two states.
pub(crate) fn reached(before: &State, after: &State) -> bool {
  before.point.is_some() && after.point.is_none()
}

const NOT_YOURS: &str = "the user set the pause point; only they change it, in the window";

fn changeable(state: &State, by_user: bool) -> anyhow::Result<()> {
  anyhow::ensure!(by_user || !state.point.as_ref().is_some_and(|point| point.by_user), NOT_YOURS);
  Ok(())
}

pub(crate) fn taken_away(state: State, by_user: bool) -> anyhow::Result<(State, Option<String>)> {
  changeable(&state, by_user)?;
  let event = state.point.is_some().then(|| String::from("Pause point taken away"));
  Ok((State { point: None, ..state }, event))
}

/// Sets or moves the point behind the chapter with this number.
pub(crate) fn set(name: &str, saga: &Saga, state: State, written: &str, by_user: bool) -> anyhow::Result<(State, Point, Option<String>)> {
  changeable(&state, by_user)?;
  let labeled: Vec<&str> = saga.entries.iter().filter(|entry| entry.group.is_some()).map(|entry| entry.id.as_str()).collect();
  let number = written.parse::<usize>().ok().filter(|number| (1..=labeled.len()).contains(number));
  let number = number.ok_or_else(|| anyhow::anyhow!("{} holds no chapter {}", name, written))?;
  let through = labeled[..number].iter().map(|id| String::from(*id)).collect();
  let wanted = Point { through, by_user, ..Point::default() };
  let point = standing(saga, &wanted).ok_or_else(|| anyhow::anyhow!("{} holds no chapter {}", name, written))?;
  let own = saga.entries.iter().skip_while(|entry| Some(&entry.id) != point.through.last()).take_while(|entry| entry.first < point.step);
  anyhow::ensure!(!own.map(|entry| &entry.id).all(|id| progress::is_worked_past(&state, id)), "chapter {} of {} has passed", number, name);
  let known = state.point.as_ref().is_some_and(|before| before.chapter == point.chapter && before.step == point.step && before.label == point.label);
  let event = (!known).then(|| set_event(&point));
  Ok((State { point: Some(point.clone()), ..state }, point, event))
}

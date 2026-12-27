use crate::components::tabs::TabState;
use crate::glance::{self, Glance, Mood};
use crate::log::{Log, first_sentence, short_name};
use crate::notices::RunKey;
use crate::parse::{self, View};
use crate::sign_off::SignOff;

/// A saga at work, or one that waits for the user, as its line under `Now` shows it.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Now {
  pub(crate) key: RunKey,
  pub(crate) step: usize,
  pub(crate) at: Option<u64>,
  /// The log's line for the question it waits with.
  pub(crate) asked: Option<u64>,
  pub(crate) state: TabState,
  pub(crate) name: String,
  pub(crate) title: String,
  pub(crate) doing: String,
}

impl Now {
  pub(crate) fn waits(&self) -> bool {
    self.state == TabState::Waits
  }
}

/// `question` is the one saga has open, which the log's events may not tell of yet.
pub(crate) fn line(key: RunKey, view: Option<&View>, question: Option<&SignOff>, glance: &Glance, log: &Log, now: u64) -> Option<Now> {
  let Some(View::Saga { status, current, state }) = view else { return None };
  let active = parse::active_number(status, state.complete());
  let step = question.map_or(active, |question| question.number);
  let asked = if glance.mood == Mood::Waits { log.asked(&key, step) } else { None };
  let doing = match glance.mood {
    Mood::Waits => glance.text.clone(),
    Mood::Working => format!("Working on step {step}"),
    Mood::Gate => format!("{} step {step}", glance::gate(current.as_deref())?),
    _ => return None,
  };
  let began = status.chapters.iter().take_while(|line| line.number <= step).filter_map(|line| line.began).max();
  let at = match (asked, question) {
    (Some((_, at)), _) => Some(at),
    (None, Some(_)) => None,
    (None, None) => log.last_at(&key).max(began),
  };
  let doing = at.map_or(doing.clone(), |at| match now.saturating_sub(at) / 1000 {
    0..60 => format!("{doing}, just now"),
    seconds => format!("{doing}, {}", parse::span(seconds)),
  });
  let title = status.chapters.iter().find(|line| line.number == step).map(|line| first_sentence(&line.title));
  Some(Now {
    key,
    step,
    at,
    asked: asked.map(|(seq, _)| seq),
    state: glance.tab_state(),
    name: String::from(short_name(&status.name)),
    title: String::from(title.unwrap_or_default()),
    doing,
  })
}

/// What waits for the user first, then what works, each from the one that began first.
pub(crate) fn sorted(mut lines: Vec<Now>) -> Vec<Now> {
  lines.sort_by_key(|line| (!line.waits(), line.at.is_none(), line.at));
  lines
}

pub(crate) fn words(lines: &[Now]) -> String {
  let waiting = lines.iter().filter(|line| line.waits()).count();
  let working = lines.len() - waiting;
  let waits = if waiting == 1 { "waits" } else { "wait" };
  let parts = [(working, format!("{working} at work")), (waiting, format!("{waiting} {waits} for you"))];
  parts.into_iter().filter(|(count, _)| *count > 0).map(|(_, words)| words).collect::<Vec<_>>().join(", ")
}

use crate::Outcome;
use crate::commands::edit;
use crate::output::message::{self, Message};
use crate::output::print;
use crate::output::wording;
use crate::progression::machine::{self, Applied, Decision, Event, Progression, Stop};
use crate::progression::types::Reply;
use crate::requests::question::{self, Question, Rejected};
use crate::state::{history, signed, store};

const REASON_NEEDED: &str = "a reject needs its reason";

const REASON_BROKEN: &str = "a reject reason must be one line with no control characters";

fn asked(id: Option<&str>) -> anyhow::Result<Question> {
  let questions = question::waiting()?;
  if let Some(id) = id {
    let found = questions.into_iter().find(|question| question.id == id);
    return found.map_or_else(|| Err(anyhow::anyhow!("request {} is stale: the window shows the current one", id)), Ok);
  }
  match questions.as_slice() {
    [] => Err(anyhow::Error::msg("nothing waits for the user")),
    [only] => Ok(only.clone()),
    several => {
      let lines = several.iter().map(|question| format!("{} {}: {}", question.id, question.name, question.title));
      let listed: Vec<String> = std::iter::once(String::from("several sagas wait for the user: name one with --id")).chain(lines).collect();
      Err(anyhow::Error::msg(listed.join("\n")))
    }
  }
}

pub(crate) fn accept(id: Option<&str>) -> Outcome {
  let guard = store::lock()?;
  let question = asked(id)?;
  answer(&question, Reply::Accepted)?;
  drop(guard);
  Ok(0)
}

fn answer(question: &Question, reply: Reply) -> anyhow::Result<()> {
  let name = question.name.as_str();
  edit::keep(name)?;
  let (saga, before) = store::load(name)?;
  let mut applied = match question.aside {
    true => machine::replied(&saga, before.clone(), reply),
    false => Progression::new(&saga, before.clone()).apply(Event::from(reply))?,
  };
  if let Some(index) = machine::passed_by(&saga, &before, &applied.state) {
    signed::keep(name, &saga, &applied.state, index);
  }
  if question::decision(&saga, &applied.state) == Decision::Stop(Stop::Asks)
    && let Some(kept) = machine::taken_up(&saga, &applied.state)?
  {
    if let Some(index) = machine::passed_by(&saga, &applied.state, &kept.state) {
      signed::keep(name, &saga, &kept.state, index);
    }
    applied = Applied {
      state: kept.state,
      line: [applied.line, kept.line].join("\n"),
      events: applied.events.into_iter().chain(kept.events).collect(),
    };
  }
  let paused = machine::pause_event(&saga, &applied.state).filter(|_| !before.paused && before.held.is_none());
  history::record(&applied.events.into_iter().chain(paused).collect::<Vec<_>>());
  store::write_state(name, &applied.state)?;
  if !applied.line.is_empty() {
    message::print(&Message::Line(applied.line));
  }
  print::print_answered(name, &saga, &applied.state)
}

fn reason_of(given: &str) -> anyhow::Result<&str> {
  anyhow::ensure!(!given.trim().is_empty(), REASON_NEEDED);
  anyhow::ensure!(!given.chars().any(char::is_control), REASON_BROKEN);
  Ok(given.trim())
}

pub(crate) fn reject(id: Option<&str>, reason: &str) -> Outcome {
  reject_with(id, reason_of(reason)?)
}

/// The window's Reject, which carries no reason: the toml says what the agent does without one.
pub(crate) fn reject_without_reason(id: &str) -> Outcome {
  reject_with(Some(id), &wording::advised("the user gave no reason", "agent.user_rejected.no_reason", &[]))
}

fn reject_with(id: Option<&str>, reason: &str) -> Outcome {
  let _lock = store::lock()?;
  let question = asked(id)?;
  let reply = Reply::Rejected {
    about: question.about.clone(),
    reason: String::from(reason),
    answers: question.answers,
  };
  answer(&question, reply)?;
  Ok(0)
}

/// Gives the rejection of question `id` its reason afterwards. It answers nothing.
pub(crate) fn note(id: &str, reason: &str) -> Outcome {
  let reason = reason_of(reason)?;
  let _lock = store::lock()?;
  let rejected = |name: &String| {
    let (saga, state) = store::load(name).ok()?;
    let found = question::rejected(id, &saga, &state)?;
    Some((name.clone(), saga, state, found))
  };
  let found = store::started()?.iter().find_map(rejected);
  let (name, saga, state, Rejected { step, kept }) = found.ok_or_else(|| anyhow::anyhow!("rejection {} is no longer open: tell the agent in the chat", id))?;
  let state = if kept { machine::noted_aside(state, reason) } else { machine::noted(state, reason) };
  history::record(&[format!("Reason added by the user on step {}: {}", step, reason)]);
  store::write_state(&name, &state)?;
  message::print(&Message::Line(format!("noted on step {}: {}", step, reason)));
  print::print_answered(&name, &saga, &state)?;
  Ok(0)
}

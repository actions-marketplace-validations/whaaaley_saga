use crate::config::{self, Settings};
use anyhow::Context;
use serde_json::{Map, Value};
use std::time::Duration;

/// What `saga init` writes into a config that lacks it. Nothing else reads it, so a missing rule is never filled from here.
pub(crate) const STARTER: &str = include_str!("../../../library/rules.toml");

enum Takes {
  Time,
  Count { least: u64 },
  Fate,
  Empty,
}

const RULES: [(&str, Takes); 13] = [
  ("check_limit", Takes::Time),
  ("agent_limit", Takes::Time),
  ("script_limit", Takes::Time),
  ("wait_limit", Takes::Time),
  ("idle_after", Takes::Time),
  ("shown_lines", Takes::Count { least: 1 }),
  ("asks_for_verdict", Takes::Count { least: 0 }),
  ("asks_for_quotes", Takes::Count { least: 0 }),
  ("asks_for_points", Takes::Count { least: 0 }),
  ("doubtful_findings", Takes::Fate),
  ("unproven_findings", Takes::Fate),
  ("low_harm_findings", Takes::Fate),
  ("empty_rejection", Takes::Empty),
];

/// How long something may take. Only the config gives one, so nothing ends by a time written in the code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limit(Duration);

impl Limit {
  pub(crate) fn time(self) -> Duration {
    self.0
  }
}

/// How often or how many. Only the config gives one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Count(usize);

impl Count {
  pub(crate) fn allows(self, done: usize) -> bool {
    done < self.0
  }

  pub(crate) fn last<T>(self, lines: &[T]) -> &[T] {
    &lines[lines.len().saturating_sub(self.0)..]
  }
}

/// What becomes of a kind of finding: the agent gets it, or the log alone keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fate {
  pub(crate) sent: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Rules {
  pub(crate) check_limit: Limit,
  /// For a reviewer and a builder alike.
  pub(crate) agent_limit: Limit,
  /// For the scripts behind `hooks.issues` and `hooks.remind`.
  pub(crate) script_limit: Limit,
  pub(crate) wait_limit: Limit,
  pub(crate) idle_after: Limit,
  pub(crate) shown_lines: Count,
  pub(crate) asks_for_verdict: Count,
  pub(crate) asks_for_quotes: Count,
  pub(crate) asks_for_points: Count,
  pub(crate) doubtful: Fate,
  pub(crate) unproven: Fate,
  pub(crate) low_harm: Fate,
  /// Whether a rejection none of whose findings stand passes the step.
  pub(crate) empty_passes: bool,
}

/// A whole number and its unit. The number of seconds fits in 32 bits, so no clock runs over.
fn time(value: &Value) -> Option<Duration> {
  let text = value.as_str()?;
  let (number, unit) = [("s", 1), ("m", 60), ("h", 60 * 60)].into_iter().find_map(|(name, unit)| Some((text.strip_suffix(name)?, unit)))?;
  let number = Some(number).filter(|number| number.bytes().all(|digit| digit.is_ascii_digit()))?;
  let seconds = number.parse::<u32>().ok()?.checked_mul(unit)?;
  (seconds > 0).then(|| Duration::from_secs(u64::from(seconds)))
}

fn one_of(value: &Value, no: &str, yes: &str) -> Option<bool> {
  let word = value.as_str()?;
  (word == yes || word == no).then_some(word == yes)
}

fn fits(takes: &Takes, value: &Value) -> bool {
  match takes {
    Takes::Time => time(value).is_some(),
    Takes::Count { least } => value.as_u64().is_some_and(|count| count >= *least && u32::try_from(count).is_ok()),
    Takes::Fate => one_of(value, "drop", "send").is_some(),
    Takes::Empty => one_of(value, "ask", "pass").is_some(),
  }
}

/// Why a table of rules can't be taken, if it can't.
pub(crate) fn refused(rules: &Map<String, Value>) -> Option<String> {
  rules.iter().find_map(|(name, value)| {
    let Some((_, takes)) = RULES.iter().find(|(rule, _)| rule == name) else {
      return Some(format!("saga.rules.{} is not a rule", name));
    };
    let wanted = match takes {
      Takes::Time => String::from("a time such as \"30m\""),
      Takes::Count { least } => format!("a whole number of at least {}", least),
      Takes::Fate => String::from("drop or send"),
      Takes::Empty => String::from("pass or ask"),
    };
    (!fits(takes, value)).then(|| format!("saga.rules.{} is not {}", name, wanted))
  })
}

struct Set(Settings);

impl Set {
  fn read<T>(&self, name: &str, read: impl Fn(&Value) -> Option<T>) -> anyhow::Result<T> {
    let file = config::file()?;
    let missing = || format!("{} has no saga.rules.{}: run saga init, which adds it", file.display(), name);
    self.0.rule(name).and_then(read).with_context(missing)
  }

  fn limit(&self, name: &str) -> anyhow::Result<Limit> {
    self.read(name, |value| time(value).map(Limit))
  }

  fn count(&self, name: &str) -> anyhow::Result<Count> {
    self.read(name, |value| value.as_u64().map(|count| Count(count as usize)))
  }

  fn fate(&self, name: &str) -> anyhow::Result<Fate> {
    self.read(name, |value| one_of(value, "drop", "send").map(|sent| Fate { sent }))
  }
}

pub(crate) fn load() -> anyhow::Result<Rules> {
  of(config::load()?)
}

fn of(settings: Settings) -> anyhow::Result<Rules> {
  let set = Set(settings);
  Ok(Rules {
    check_limit: set.limit("check_limit")?,
    agent_limit: set.limit("agent_limit")?,
    script_limit: set.limit("script_limit")?,
    wait_limit: set.limit("wait_limit")?,
    idle_after: set.limit("idle_after")?,
    shown_lines: set.count("shown_lines")?,
    asks_for_verdict: set.count("asks_for_verdict")?,
    asks_for_quotes: set.count("asks_for_quotes")?,
    asks_for_points: set.count("asks_for_points")?,
    doubtful: set.fate("doubtful_findings")?,
    unproven: set.fate("unproven_findings")?,
    low_harm: set.fate("low_harm_findings")?,
    empty_passes: set.read("empty_rejection", |value| one_of(value, "ask", "pass"))?,
  })
}

/// The rules `saga init` writes, and a limit too short to write in a config, for tests alone.
#[cfg(test)]
pub(crate) mod first {
  use super::*;

  pub(crate) fn rules() -> Rules {
    of(config::merged(STARTER, std::path::Path::new("/")).unwrap()).unwrap()
  }

  pub(crate) fn limit(time: Duration) -> Limit {
    Limit(time)
  }
}

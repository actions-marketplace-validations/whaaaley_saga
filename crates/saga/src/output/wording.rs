use crate::gates::check::RELEASE;
use anyhow::Context;
use serde::Deserialize;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Child;

pub(crate) const FILE: &str = "prompts.toml";

/// What `saga init` writes once. Nothing else reads it, so a missing entry is never filled from here.
pub(crate) const STARTER: &str = include_str!("../../../../library/prompts.toml");

const REVIEW: &[&str] = &["step", "saga", "project", "prompt", "changes", "for_the_user", "points", "decisions", "last_findings", "id"];
const BUILD: &[&str] = &["step", "saga", "prompt", "chapter", "check", "failed", "decisions", "findings"];
const STOP: &[&str] = &["go", "name"];

/// The places each entry may name. Any other entry of `agent` is a stop's `hint` or `next`.
const ENTRIES: [(&str, &[&str]); 15] = [
  ("reviewer.brief", REVIEW),
  ("reviewer.for_the_user", &[]),
  ("reviewer.no_verdict", &["brief"]),
  ("reviewer.quote_not_found", &["findings", "brief"]),
  ("reviewer.points_missing", &["missing", "brief"]),
  ("builder.brief", BUILD),
  ("agent.rule", STOP),
  ("agent.user_rejected.no_reason", &[]),
  ("agent.lint.file_exists", &["path"]),
  ("agent.lint.file_sections", &["path"]),
  ("agent.lint.freshness", &["path"]),
  ("agent.lint.line_count", &[]),
  ("agent.lint.uncommitted", &["question"]),
  ("agent.reminder.text", &["saga", "minutes", "status"]),
  ("agent.reminder.paused", &["saga", "step", "since"]),
];

/// A stop the working agent reads a hint under.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Said {
  Running,
  Ready,
  CheckFailed,
  ReviewRejected,
  Fix,
  FixFailed,
  UserRejected,
  WhenFailed,
  Needs,
  Stuck,
  AsksTheUser,
  WaitsUntil,
  Paused,
  StoppedByTheUser,
  Complete,
  Ended,
  Refused,
  Lint,
  NotStarted,
  SetUp,
  OwnedElsewhere,
}

impl Said {
  const ALL: [Said; 21] = [
    Said::Running,
    Said::Ready,
    Said::CheckFailed,
    Said::ReviewRejected,
    Said::Fix,
    Said::FixFailed,
    Said::UserRejected,
    Said::WhenFailed,
    Said::Needs,
    Said::Stuck,
    Said::AsksTheUser,
    Said::WaitsUntil,
    Said::Paused,
    Said::StoppedByTheUser,
    Said::Complete,
    Said::Ended,
    Said::Refused,
    Said::Lint,
    Said::NotStarted,
    Said::SetUp,
    Said::OwnedElsewhere,
  ];

  fn key(self) -> &'static str {
    match self {
      Said::Running => "running",
      Said::Ready => "ready",
      Said::CheckFailed => "check_failed",
      Said::ReviewRejected => "review_rejected",
      Said::Fix => "fix",
      Said::FixFailed => "fix_failed",
      Said::UserRejected => "user_rejected",
      Said::WhenFailed => "when_failed",
      Said::Needs => "needs",
      Said::Stuck => "stuck",
      Said::AsksTheUser => "asks_the_user",
      Said::WaitsUntil => "waits_until",
      Said::Paused => "paused",
      Said::StoppedByTheUser => "stopped_by_the_user",
      Said::Complete => "complete",
      Said::Ended => "ended",
      Said::Refused => "refused",
      Said::Lint => "lint",
      Said::NotStarted => "not_started",
      Said::SetUp => "set_up",
      Said::OwnedElsewhere => "owned_elsewhere",
    }
  }

  fn places(self) -> &'static [&'static str] {
    if self == Said::OwnedElsewhere { &["name", "session"] } else { STOP }
  }
}

/// A text as a toml holds it. Only reading a toml makes one, so no text written in the code becomes one.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(transparent)]
pub(crate) struct Wording(String);

/// A text for an agent. It is made from a [`Wording`] alone, with facts in its places.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sent(String);

/// A fact and the place it goes to.
pub(crate) type Fact<'a> = (&'static str, &'a str);

enum Piece<'a> {
  Text(&'a str),
  Place(&'a str),
}

/// The text cut at every place, a place being a name of small letters and underscores in braces.
fn pieces(text: &str) -> Vec<Piece<'_>> {
  let mut found = Vec::new();
  let mut rest = text;
  let mut searched = 0;
  while let Some(open) = rest[searched..].find('{').map(|at| at + searched) {
    let inside = &rest[open + 1..];
    let name = &inside[..inside.find(|letter: char| !letter.is_ascii_lowercase() && letter != '_').unwrap_or(inside.len())];
    if name.is_empty() || !inside[name.len()..].starts_with('}') {
      searched = open + 1;
      continue;
    }
    found.push(Piece::Text(&rest[..open]));
    found.push(Piece::Place(name));
    rest = &inside[name.len() + 1..];
    searched = 0;
  }
  found.push(Piece::Text(rest));
  found
}

/// Each paragraph with the blank lines after it, every byte as it was.
fn paragraphs(text: &str) -> Vec<(String, String)> {
  let mut found: Vec<(String, String)> = Vec::new();
  for line in text.split_inclusive('\n') {
    match found.last_mut() {
      Some((_, blank)) if line.trim().is_empty() => blank.push_str(line),
      Some((words, blank)) if blank.is_empty() => words.push_str(line),
      _ => found.push((String::from(line), String::new())),
    }
  }
  found
}

fn fill(paragraph: &str, facts: &[Fact]) -> Option<String> {
  let pieces = pieces(paragraph);
  let stays = pieces.iter().any(|piece| matches!(piece, Piece::Place("id")));
  let whole = pieces.iter().map(|piece| match piece {
    Piece::Text(text) => Some(String::from(*text)),
    Piece::Place(place) => match facts.iter().find(|(name, _)| name == place) {
      Some((_, fact)) => Some(String::from(fact.trim_end_matches('\n'))).filter(|fact| stays || !fact.trim().is_empty()),
      None => Some(format!("{{{}}}", place)),
    },
  });
  whole.collect()
}

pub(crate) fn is_one_line(text: &Wording) -> bool {
  !text.0.contains('\n')
}

impl Wording {
  /// Fills every place once. A paragraph with a place nothing is known for goes, with the blank lines after it, unless it holds the id.
  pub(crate) fn filled(&self, facts: &[Fact]) -> Sent {
    let mut text = String::new();
    let mut blank_at_end = 0;
    let mut last_goes = false;
    for (words, blank) in paragraphs(&self.0) {
      let filled = fill(&words, facts);
      last_goes = filled.is_none();
      if let Some(filled) = filled {
        text = text + &filled + &blank;
        blank_at_end = blank.len();
      }
    }
    if last_goes {
      text.truncate(text.len() - blank_at_end);
    }
    Sent(text)
  }

  fn unknown(&self, places: &[&str]) -> Option<String> {
    pieces(&self.0).into_iter().find_map(|piece| match piece {
      Piece::Place(place) if !places.contains(&place) => Some(String::from(place)),
      _ => None,
    })
  }

  fn holds(&self, place: &str) -> bool {
    pieces(&self.0).iter().any(|piece| matches!(piece, Piece::Place(name) if *name == place))
  }

  /// Refuses a review's brief a reply to which could not be read, or one with a place saga doesn't know.
  pub(crate) fn check_reviewer(&self, called: &str) -> anyhow::Result<()> {
    self.check_places(called, REVIEW)?;
    anyhow::ensure!(self.holds("id"), "{} has no {{id}}, so saga could not read the reviewer's answer", called);
    Ok(())
  }

  pub(crate) fn check_builder(&self, called: &str) -> anyhow::Result<()> {
    self.check_places(called, BUILD)
  }

  fn check_places(&self, called: &str, places: &[&str]) -> anyhow::Result<()> {
    let Some(unknown) = self.unknown(places) else { return Ok(()) };
    let known = if places.is_empty() { String::from("nothing") } else { places.join(", ") };
    Err(anyhow::anyhow!("{} uses {{{}}}, and takes {}", called, unknown, known))
  }
}

impl Sent {
  /// The record a hook after an agent's run reads: facts in fixed keys, and no words.
  pub(crate) fn record(line: &crate::gates::after::Line) -> anyhow::Result<Sent> {
    Ok(Sent(serde_json::to_string(line)?))
  }

  pub(crate) fn as_str(&self) -> &str {
    &self.0
  }

  /// The text as an agent reads it, its last line ended.
  pub(crate) fn ended(&self) -> String {
    let end = if self.0.ends_with('\n') { "" } else { "\n" };
    format!("{}{}", self.0, end)
  }

  /// The one way a text reaches the standard input of a hook. A command that waits to be released gets that first.
  pub(crate) fn hand(&self, child: &mut Child, released: bool) {
    let Some(mut input) = child.stdin.take() else { return };
    let first = if released { RELEASE } else { &[] };
    let text = [first, self.ended().as_bytes()].concat();
    std::thread::spawn(move || input.write_all(&text));
  }
}

pub(crate) struct Prompts {
  path: PathBuf,
  table: toml::Table,
}

/// The wording of a review, all of it read before the reviewer starts, so none is found missing halfway.
#[derive(Clone)]
pub(crate) struct Reviewer {
  pub(crate) brief: Wording,
  pub(crate) for_the_user: Wording,
  pub(crate) no_verdict: Wording,
  pub(crate) quote_not_found: Wording,
  pub(crate) points_missing: Wording,
}

pub(crate) fn path() -> anyhow::Result<PathBuf> {
  crate::config::global_dir().map(|folder| folder.join(FILE)).context("no folder for prompts.toml: set XDG_CONFIG_HOME or HOME")
}

fn places_of(key: &str) -> Option<&'static [&'static str]> {
  if let Some((_, places)) = ENTRIES.iter().find(|(entry, _)| *entry == key) {
    return Some(places);
  }
  let (stop, line) = key.strip_prefix("agent.")?.split_once('.')?;
  let said = Said::ALL.into_iter().find(|said| said.key() == stop)?;
  ["hint", "next"].contains(&line).then(|| said.places())
}

fn check(prefix: &str, table: &toml::Table, path: &std::path::Path) -> anyhow::Result<()> {
  for (name, value) in table {
    let key = if prefix.is_empty() { name.clone() } else { format!("{}.{}", prefix, name) };
    match value {
      toml::Value::Table(inner) if places_of(&key).is_none() => check(&key, inner, path)?,
      toml::Value::String(text) => {
        let places = places_of(&key).with_context(|| format!("cannot read {}: {} is not an entry saga knows", path.display(), key))?;
        Wording(text.clone()).check_places(&format!("cannot read {}: {}", path.display(), key), places)?;
      }
      _ => return Err(anyhow::anyhow!("cannot read {}: {} is not a text", path.display(), key)),
    }
  }
  Ok(())
}

pub(crate) fn load() -> anyhow::Result<Prompts> {
  let path = path()?;
  let text = match fs::read_to_string(&path) {
    Ok(text) => text,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(anyhow::anyhow!("no {}: run saga init, which writes it", path.display())),
    Err(error) => return Err(anyhow::anyhow!("cannot read {}: {}", path.display(), error)),
  };
  let table: toml::Table = toml::from_str(&text).map_err(|error| anyhow::anyhow!("cannot read {}: {}", path.display(), error.message().trim()))?;
  check("", &table, &path)?;
  Ok(Prompts { path, table })
}

/// What saga found, then what the toml says to do about it, on one line. A missing entry is named in its place.
pub(crate) fn advised(found: &str, entry: &str, facts: &[Fact]) -> String {
  let advice = load().and_then(|prompts| prompts.entry(entry));
  let advice = advice.map_or_else(|missing| missing.to_string(), |advice| advice.filled(facts).0);
  let words: Vec<&str> = advice.split(char::is_control).map(str::trim).filter(|words| !words.is_empty()).collect();
  if words.is_empty() { String::from(found) } else { format!("{}; {}", found, words.join(" ")) }
}

impl Prompts {
  fn entry(&self, key: &str) -> anyhow::Result<Wording> {
    let mut names = key.split('.');
    let first = names.next().and_then(|name| self.table.get(name));
    let found = names.try_fold(first, |value, name| value.map(|value| value.get(name))).flatten();
    let text = found.and_then(toml::Value::as_str).with_context(|| format!("{} has no {}", self.path.display(), key))?;
    Ok(Wording(String::from(text)))
  }

  /// The step's own brief replaces the one of this file whole.
  pub(crate) fn reviewer(&self, own: Option<&Wording>) -> anyhow::Result<Reviewer> {
    let brief = own.cloned().map_or_else(|| self.entry("reviewer.brief"), Ok)?;
    brief.check_reviewer(&format!("{}: reviewer.brief", self.path.display()))?;
    Ok(Reviewer {
      brief,
      for_the_user: self.entry("reviewer.for_the_user")?,
      no_verdict: self.entry("reviewer.no_verdict")?,
      quote_not_found: self.entry("reviewer.quote_not_found")?,
      points_missing: self.entry("reviewer.points_missing")?,
    })
  }

  pub(crate) fn builder(&self, own: Option<&Wording>) -> anyhow::Result<Wording> {
    own.cloned().map_or_else(|| self.entry("builder.brief"), Ok)
  }

  pub(crate) fn reminder(&self) -> anyhow::Result<Wording> {
    self.entry("agent.reminder.text")
  }

  pub(crate) fn paused(&self) -> anyhow::Result<Wording> {
    let paused = self.entry("agent.reminder.paused")?;
    anyhow::ensure!(is_one_line(&paused), "{}: agent.reminder.paused holds a newline, which must stay one line", self.path.display());
    Ok(paused)
  }

  pub(crate) fn rule(&self) -> anyhow::Result<Wording> {
    self.entry("agent.rule")
  }

  pub(crate) fn hint(&self, said: Said) -> anyhow::Result<Wording> {
    self.entry(&format!("agent.{}.hint", said.key()))
  }

  pub(crate) fn next(&self, said: Said) -> anyhow::Result<Wording> {
    self.entry(&format!("agent.{}.next", said.key()))
  }
}

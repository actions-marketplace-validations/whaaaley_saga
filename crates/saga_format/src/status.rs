use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What `saga status --json` prints, for the window and for scripts. A field that holds nothing is left out.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Default)]
#[serde(default)]
pub struct Report {
  /// Why the settings can't be read.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub error: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub features: Option<Features>,
  pub sagas: Vec<Saga>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy, Default)]
pub struct Features {
  pub approve_for_me: bool,
  pub builder: bool,
  pub sidebar: bool,
  pub sound: bool,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
pub enum State {
  #[default]
  Running,
  Agent,
  User,
  Paused,
  Complete,
}

impl State {
  pub fn complete(self) -> bool {
    self == State::Complete
  }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Default)]
#[serde(default)]
pub struct Saga {
  pub name: String,
  pub title: String,
  /// Written as text, since it is larger than a number in JavaScript holds.
  #[serde(with = "as_text")]
  pub run: u64,
  pub state: State,
  /// Why the saga can't be read. Nothing below stands then but `inputs`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub error: Option<String>,
  /// What the saga says of a run that comes back.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub runs: Option<String>,
  pub step: usize,
  pub total: usize,
  pub round: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub running: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub stop: Option<String>,
  /// Until when it waits for its time, in milliseconds since 1970.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub waits_until: Option<u64>,
  /// The id of the question the user answers.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub question: Option<String>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub detail: Vec<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub meanwhile: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub pause_point: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub prompt: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub check: Option<String>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub findings: Vec<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub next: Option<String>,
  /// What `saga status` prints for this saga.
  pub text: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub worked: Option<Worked>,
  pub chapters: Vec<Chapter>,
  /// The files the saga and its settings are read from.
  pub inputs: Vec<PathBuf>,
  /// The file of its events, which only grows.
  pub history: PathBuf,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub log: Option<Log>,
}

/// When the agent of a stopped saga last did something, and until when it counts as at work, in milliseconds since 1970.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy)]
pub struct Worked {
  pub at: u64,
  pub until: u64,
}

/// A chapter with its steps. Steps before the first chapter stand in one without a number.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Default)]
#[serde(default)]
pub struct Chapter {
  #[serde(skip_serializing_if = "Option::is_none")]
  pub number: Option<usize>,
  #[serde(skip_serializing_if = "String::is_empty")]
  pub label: String,
  #[serde(skip_serializing_if = "String::is_empty")]
  pub kind: String,
  #[serde(skip_serializing_if = "String::is_empty")]
  pub color: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub began: Option<u64>,
  /// The numbers of the chapters it needs, and `id:<id>` for steps in no chapter.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub needs: Vec<String>,
  /// The saga pauses after it.
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub pauses: bool,
  pub steps: Vec<Step>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy, Default)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
  Passed,
  Active,
  Waiting,
  Skipped,
  #[default]
  Locked,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Default)]
#[serde(default)]
pub struct Step {
  pub number: usize,
  pub title: String,
  pub state: StepState,
  /// The gate as the saga's file names it.
  pub gate: String,
  /// The round it is in, or passed in.
  pub round: usize,
  /// Why it was skipped.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reason: Option<String>,
  /// The fixes of the round under way.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub fixes: Vec<Fix>,
  /// The rounds that ended in a rejection.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub rounds: Vec<Round>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub agents: Vec<Agent>,
  /// What a step of the user showed them.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub pictures: Vec<PathBuf>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub log: Option<Log>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct Fix {
  pub title: String,
  pub state: FixState,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum FixState {
  Done,
  Active,
  Locked,
  Stopped,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Default)]
#[serde(default)]
pub struct Round {
  pub number: usize,
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub by_user: bool,
  pub findings: Vec<Finding>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub skipped: Vec<Skipped>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub fixes: Vec<Fix>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct Finding {
  pub text: String,
  pub answered: bool,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct Skipped {
  pub finding: String,
  pub reason: String,
}

/// What an agent's runs in one round of a step used, in tokens.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct Agent {
  pub round: usize,
  pub agent: String,
  pub new: u64,
  pub cached: u64,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub model: Option<String>,
}

/// An agent's log. The file's first line names the agent, and the rest is what it printed.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Default)]
#[serde(default)]
pub struct Log {
  pub path: PathBuf,
  pub agent: String,
  /// In milliseconds since 1970.
  pub started: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub ended: Option<u64>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub outcome: Option<String>,
}

mod as_text {
  use serde::{Deserialize, Deserializer, Serializer, de::Error};

  pub fn serialize<S: Serializer>(number: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(number)
  }

  pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
  }
}

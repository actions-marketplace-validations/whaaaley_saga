use lib::process::Identity;
use serde::{Deserialize, Serialize};

pub(crate) const STATE_FOLDER: &str = ".saga";

pub(crate) const STATES: &str = ".saga/state";

pub(crate) const LOCK_FILE: &str = ".saga/lock";

pub(crate) const CHECKPOINTS: &str = ".saga/checkpoints";

#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct State {
  pub(crate) saga: String,
  pub(crate) run: u64,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) hash: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) shared: Option<String>,
  #[serde(flatten)]
  pub(crate) active: Option<Active>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) aside: Option<Aside>,
  /// The chapters an edit put behind other work, each as it stood, until its turn comes.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) put_off: Vec<Active>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) reply: Option<Reply>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) ahead: Vec<String>,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) attempts: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) checkpoint: Option<String>,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) seq: usize,
  #[serde(default)]
  pub(crate) passed: Vec<Passed>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) skipped: Vec<Skip>,
  #[serde(default)]
  pub(crate) rounds: Vec<Rounds>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) kept: Vec<Kept>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) receipts: Vec<Receipt>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) began: Vec<Began>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) signed: Vec<Signed>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) paused: bool,
  /// When the user stopped the saga, in milliseconds since 1970. Only the user lifts it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) held: Option<u64>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) point: Option<Point>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) unshown: bool,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) answers: usize,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) refused: Option<Refused>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) events: Vec<Event>,
}

/// Where the saga pauses by itself: after the last step of a chapter, given with the numbers and the label it was last known by.
#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct Point {
  /// The labeled chapters up to and with the chosen one, so that the one before it takes over once it is gone.
  pub(crate) through: Vec<String>,
  pub(crate) chapter: usize,
  pub(crate) step: usize,
  pub(crate) label: String,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) by_user: bool,
}

static NOT_RUNNING: Option<Attempt> = None;

impl State {
  /// Every chapter that has begun and not passed: the active one, the question gone past, and those put off.
  pub(crate) fn under_way(&self) -> impl Iterator<Item = &Active> {
    self.active.iter().chain(self.aside.iter().map(|aside| &aside.active)).chain(&self.put_off)
  }

  pub(crate) fn under_way_mut(&mut self) -> impl Iterator<Item = &mut Active> {
    self.active.iter_mut().chain(self.aside.iter_mut().map(|aside| &mut aside.active)).chain(&mut self.put_off)
  }

  pub(crate) fn complete(&self) -> bool {
    self.active.is_none()
  }

  pub(crate) fn entry(&self) -> Option<String> {
    self.active.as_ref().map(|active| active.entry.clone())
  }

  pub(crate) fn inner(&self) -> Option<usize> {
    self.active.as_ref().map(|active| active.inner)
  }

  pub(crate) fn failures(&self) -> usize {
    self.active.as_ref().map_or(0, |active| active.failures)
  }

  pub(crate) fn stopped(&self) -> Option<&Stopped> {
    self.active.as_ref().and_then(|active| active.stopped.as_ref())
  }

  pub(crate) fn failed(&self) -> Option<&str> {
    self.active.as_ref().and_then(|active| active.failed.as_deref())
  }

  pub(crate) fn left(&self) -> Option<&str> {
    self.active.as_ref().and_then(|active| active.left.as_deref()).filter(|why| !why.is_empty())
  }

  pub(crate) fn rejected(&self) -> usize {
    self.active.as_ref().map_or(0, |active| active.rejected)
  }

  pub(crate) fn fixing(&self) -> Option<usize> {
    self.active.as_ref().and_then(|active| active.fixing)
  }

  pub(crate) fn findings(&self) -> &[Finding] {
    self.active.as_ref().map_or(&[], |active| &active.findings)
  }

  pub(crate) fn running(&self) -> &Option<Attempt> {
    self.active.as_ref().map_or(&NOT_RUNNING, |active| &active.running)
  }

  pub(crate) fn at(&self, saga: &crate::format::saga::Saga) -> usize {
    self.active.as_ref().and_then(|active| crate::progression::machine::index_of(saga, &active.entry, active.inner)).unwrap_or(0)
  }
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct Active {
  pub(crate) entry: String,
  /// The id its question was asked under before the run moved to the project's copy, so the question keeps its own.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) asked_as: Option<String>,
  pub(crate) inner: usize,
  /// The place of what a step asks before it begins, and nothing once it has begun.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) ask: Option<usize>,
  /// What the step has asked, the one at `ask` last, so an edit neither drops nor repeats any of it.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) asked: Vec<String>,
  pub(crate) mark: Mark,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) failures: usize,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) rejected: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) fixing: Option<usize>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) stopped: Option<Stopped>,
  /// Why the step's last build failed, kept once the saga goes on, so the next builder hears it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) failed: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) findings: Vec<Finding>,
  #[serde(default, skip_serializing_if = "Judged::is_empty")]
  pub(crate) judged: Judged,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) reviewed: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) by_user: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) left: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) fixes: Vec<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) running: Option<Attempt>,
}

/// A question to the user the saga went on past. It is taken up again, with its reply, once the chapter that went on has ended.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Aside {
  pub(crate) active: Active,
  pub(crate) answers: usize,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) reply: Option<Reply>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(rename_all = "kebab-case", tag = "reply")]
pub(crate) enum Reply {
  Accepted,
  Rejected {
    about: String,
    reason: String,
    /// The answers given before the question was asked, a part of its id.
    #[serde(default)]
    answers: usize,
  },
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Default, Debug)]
pub(crate) struct Mark {
  pub(crate) before: String,
  #[serde(default)]
  pub(crate) fixes: usize,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) repeating: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Passed {
  pub(crate) id: String,
  pub(crate) steps: usize,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Skip {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) why: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub(crate) enum Stopped {
  Failed { why: String },
  Rejected { by_user: bool },
  SignOff,
  Escalated { reason: String },
  Capped { why: String },
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub(crate) struct Refused {
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) about: String,
  /// The answers given before the question was asked, a part of its id.
  #[serde(default)]
  pub(crate) answers: usize,
  pub(crate) reason: String,
  /// The user has given a reason since, which an agent told of the rejection hears too.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) noted: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Attempt {
  pub(crate) number: usize,
  pub(crate) gate: Gate,
  pub(crate) hash: String,
  pub(crate) entry: String,
  pub(crate) inner: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) fixing: Option<usize>,
  pub(crate) work: String,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) reviewer: String,
  pub(crate) started: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) runner: Option<Identity>,
  /// The saga process that started this attempt and applies its answer.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) driver: Option<Identity>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) answer: Option<Vote>,
  #[serde(default, skip_serializing_if = "Judged::is_empty")]
  pub(crate) judged: Judged,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) counted: bool,
  /// The points its reviewer still has to answer.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) points: Vec<String>,
  /// What a reviewer sent back for its points said before.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) held: Option<Vote>,
  /// A rejection sent back for a quote, which counts only until its reviewer replies.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) unquoted: Option<Vote>,
  /// Its reviewer was asked for quotes once, so a finding whose quote saga still can't find is skipped.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) asked_for_quotes: bool,
  /// Its builder's run began, which holds on once the attempt has become the check of that build.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) wrote: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(rename_all = "lowercase", tag = "verdict")]
pub(crate) enum Vote {
  Approve,
  Reject {
    findings: Vec<Raised>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    skipped: Vec<Skipped>,
  },
  Escalate {
    reason: String,
  },
  Failed {
    why: String,
  },
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct Raised {
  pub(crate) rule: String,
  pub(crate) at: String,
  pub(crate) lines: String,
  pub(crate) problem: String,
  pub(crate) level: Level,
  pub(crate) harm: Harm,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Level {
  Certain,
  Likely,
  Doubtful,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Harm {
  High,
  Medium,
  Low,
}

impl Level {
  pub(crate) fn name(self) -> &'static str {
    match self {
      Level::Certain => "certain",
      Level::Likely => "likely",
      Level::Doubtful => "doubtful",
    }
  }
}

impl Harm {
  pub(crate) fn name(self) -> &'static str {
    match self {
      Harm::High => "high",
      Harm::Medium => "medium",
      Harm::Low => "low",
    }
  }
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub(crate) struct Skipped {
  pub(crate) finding: String,
  pub(crate) reason: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug, Default)]
pub(crate) struct Judged {
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) skipped: Vec<Skipped>,
}

impl Judged {
  pub(crate) fn is_empty(&self) -> bool {
    self.skipped.is_empty()
  }

  pub(crate) fn counted(&self) -> Option<String> {
    match self.skipped.len() {
      0 => None,
      count => Some(lib::counts::counted(count, "finding", "findings")),
    }
  }
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Gate {
  Check,
  Build,
  Review,
  When,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Receipt {
  pub(crate) number: usize,
  pub(crate) hash: String,
  pub(crate) outcome: String,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) answer: String,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) cancelled: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) passed: Option<usize>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) skipped: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Event {
  pub(crate) seq: usize,
  pub(crate) text: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Finding {
  pub(crate) text: String,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) answered: bool,
  /// A reviewer named it, where the reason a review ended without an answer, or the user's own, is not one.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) named: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct Kept {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) round: usize,
  pub(crate) findings: Vec<Finding>,
  #[serde(default, skip_serializing_if = "Judged::is_empty")]
  pub(crate) judged: Judged,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) by_user: bool,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) fixes: Vec<KeptFix>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct KeptFix {
  pub(crate) title: String,
  pub(crate) done: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Rounds {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) rounds: usize,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Began {
  pub(crate) id: String,
  pub(crate) at: u64,
  pub(crate) title: String,
  pub(crate) steps: usize,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Signed {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) at: u64,
}

pub(crate) fn is_zero(count: &usize) -> bool {
  *count == 0
}

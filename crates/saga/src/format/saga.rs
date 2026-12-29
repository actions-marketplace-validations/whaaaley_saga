use crate::output::wording::Wording;
use serde::Deserialize;

pub(crate) const INCLUDE_DEPTH: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SagaFile {
  pub(crate) version: Option<i64>,
  pub(crate) name: String,
  pub(crate) runs: Option<String>,
  #[serde(flatten)]
  pub(crate) texts: Texts,
  #[serde(rename = "step")]
  pub(crate) chapter: Vec<ChapterEntry>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Texts {
  pub(crate) next: Option<Wording>,
  pub(crate) next_dirty: Option<Wording>,
  pub(crate) reviewer_brief: Option<Wording>,
  pub(crate) builder_brief: Option<Wording>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChapterEntry {
  pub(crate) id: Option<String>,
  pub(crate) label: Option<String>,
  pub(crate) kind: Option<String>,
  pub(crate) milestone: Option<toml::Value>,
  pub(crate) prompt: Option<String>,
  pub(crate) check: Option<WrittenCheck>,
  pub(crate) saga: Option<String>,
  pub(crate) on_dirty: Option<String>,
  pub(crate) needs: Option<Vec<String>>,
  pub(crate) when: Option<String>,
  pub(crate) not_before: Option<String>,
  #[serde(flatten)]
  pub(crate) texts: Texts,
}

pub(crate) struct Saga {
  pub(crate) name: String,
  /// How often it runs, in its writer's own words. Saga only passes them on.
  pub(crate) runs: Option<String>,
  pub(crate) chapter: Vec<Chapter>,
  pub(crate) entries: Vec<Entry>,
}

impl Saga {
  pub(crate) fn entry(&self, id: &str) -> Option<&Entry> {
    self.entries.iter().find(|entry| entry.id == id)
  }
}

pub(crate) struct Chapter {
  pub(crate) title: String,
  pub(crate) prompt: String,
  pub(crate) check: Check,
  pub(crate) by_user: bool,
  pub(crate) user_only: bool,
  pub(crate) stand_in: bool,
  pub(crate) steps: Vec<Chapter>,
  pub(crate) texts: Texts,
  pub(crate) whens: Vec<When>,
}

/// One thing that comes before a step begins, on its own entry or on one that includes it.
pub(crate) struct When {
  pub(crate) asks: Asks,
  pub(crate) steps: usize,
}

#[derive(Clone)]
pub(crate) enum Asks {
  /// The epoch milliseconds to wait for.
  Until(u64),
  Run(String),
}

impl Asks {
  /// What it asks, which says after an edit whether it was asked already, wherever it stands by then.
  pub(crate) fn key(&self) -> String {
    match self {
      Asks::Until(at) => format!("not_before {}", at),
      Asks::Run(run) => format!("when {}", run),
    }
  }

  pub(crate) fn until(&self) -> Option<u64> {
    if let Asks::Until(at) = self { Some(*at) } else { None }
  }

  pub(crate) fn run(&self) -> Option<&str> {
    if let Asks::Run(run) = self { Some(run) } else { None }
  }
}

pub(crate) struct Entry {
  pub(crate) id: String,
  pub(crate) first: usize,
  pub(crate) count: usize,
  pub(crate) group: Option<String>,
  pub(crate) kind: Option<(String, String)>,
  pub(crate) milestone: Option<String>,
  pub(crate) needs: Vec<String>,
  pub(crate) written: bool,
}

#[derive(Deserialize)]
#[serde(tag = "gate", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WrittenCheck {
  CommandSucceed { run: String, output: Option<String>, cwd: Option<String> },
  FileExists { path: String, cwd: Option<String> },
  FileUpdated { path: String, cwd: Option<String> },
  FileSections { path: String, sections: Vec<String>, cwd: Option<String> },
  AgentReview { answers: Option<Vec<String>> },
  AgentBuild { run: String, output: Option<String>, cwd: Option<String> },
  UserReview { user_only: Option<bool> },
}

#[derive(PartialEq, Clone)]
pub(crate) enum Check {
  Command { run: String, output: Option<String>, cwd: Option<String> },
  Exists { path: String, cwd: Option<String> },
  Updated { path: String, cwd: Option<String> },
  Sections { path: String, sections: Vec<String>, cwd: Option<String> },
  Build { run: String, output: Option<String>, cwd: Option<String> },
  Verdict { answers: Vec<String> },
}

pub(crate) fn milestone_of(saga: &Saga, place: usize) -> Option<(usize, &str, std::ops::Range<usize>)> {
  let start = saga.entries[..=place].iter().rposition(|entry| entry.milestone.is_some())?;
  let number = saga.entries[..=start].iter().filter(|entry| entry.milestone.is_some()).count();
  let next = saga.entries[start + 1..].iter().position(|entry| entry.milestone.is_some()).map_or(saga.entries.len(), |gap| start + 1 + gap);
  let label = saga.entries[start].milestone.as_deref().unwrap_or_default();
  Some((number, label, start..next))
}

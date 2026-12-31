use serde::Deserialize;

pub(crate) const INCLUDE_DEPTH: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SagaFile {
  pub(crate) version: Option<i64>,
  pub(crate) name: String,
  pub(crate) runs: Option<String>,
  #[serde(rename = "step")]
  pub(crate) chapter: Vec<ChapterEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChapterEntry {
  pub(crate) id: Option<String>,
  pub(crate) label: Option<String>,
  pub(crate) kind: Option<String>,
  pub(crate) prompt: Option<String>,
  pub(crate) check: Option<WrittenCheck>,
  pub(crate) saga: Option<String>,
  pub(crate) on_dirty: Option<String>,
  pub(crate) needs: Option<Vec<String>>,
  pub(crate) when: Option<String>,
  pub(crate) not_before: Option<String>,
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
  pub(crate) kind: Option<String>,
  pub(crate) needs: Vec<String>,
  pub(crate) written: bool,
}

#[derive(Deserialize)]
#[serde(tag = "gate", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WrittenCheck {
  CommandSucceed { run: String },
  AgentReview { answers: Option<Vec<String>> },
  AgentBuild { run: String },
  UserReview { user_only: Option<bool> },
}

#[derive(PartialEq, Clone)]
pub(crate) enum Check {
  Command { run: String },
  Build { run: String },
  Verdict { answers: Vec<String> },
}

impl Check {
  /// The command saga runs for it.
  pub(crate) fn run(&self) -> Option<&str> {
    match self {
      Check::Command { run } | Check::Build { run } => Some(run),
      Check::Verdict { .. } => None,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_a_check_with_a_command_has_one_to_run() {
    let run = String::from("true");

    assert_eq!(Check::Command { run: run.clone() }.run(), Some("true"));
    assert_eq!(Check::Build { run }.run(), Some("true"));
    assert_eq!(Check::Verdict { answers: Vec::new() }.run(), None);
  }
}

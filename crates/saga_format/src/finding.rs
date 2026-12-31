//! What a reviewer says of a finding beside its words, and where the finding stands.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Level {
  Certain,
  Likely,
  Doubtful,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Harm {
  High,
  Medium,
  Low,
}

impl Level {
  const ALL: [Level; 3] = [Level::Certain, Level::Likely, Level::Doubtful];

  pub fn name(self) -> &'static str {
    match self {
      Level::Certain => "certain",
      Level::Likely => "likely",
      Level::Doubtful => "doubtful",
    }
  }
}

impl Harm {
  const ALL: [Harm; 3] = [Harm::High, Harm::Medium, Harm::Low];

  pub fn name(self) -> &'static str {
    match self {
      Harm::High => "high",
      Harm::Medium => "medium",
      Harm::Low => "low",
    }
  }
}

/// How sure the reviewer is and what the problem would do. The user sees them, and an agent never does.
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
pub struct Marks {
  pub harm: Harm,
  pub level: Level,
}

impl Marks {
  /// The finding as the user reads it, saga's own words before the reviewer's.
  pub fn before(self, words: &str) -> String {
    format!("{} harm, {}: {}", self.harm.name(), self.level.name(), words)
  }
}

/// The words of a finding after its marks, if it has any.
pub fn marked(marks: Option<Marks>, words: &str) -> String {
  marks.map_or_else(|| String::from(words), |marks| marks.before(words))
}

/// What [`marked`] put together. Only saga's own words at the start count.
pub fn unmarked(line: &str) -> (Option<Marks>, &str) {
  let all = Harm::ALL.into_iter().flat_map(|harm| Level::ALL.map(|level| Marks { harm, level }));
  let found = |marks: Marks| Some((Some(marks), line.strip_prefix(&marks.before(""))?));
  all.into_iter().find_map(found).unwrap_or((None, line))
}

/// The file a finding names and the first line in it. Findings stand in this order, so a number means the same one everywhere.
pub fn place(at: &str) -> (&str, usize) {
  let at = at.trim();
  let numbers = |place: &str| place.split('-').map(|part| part.parse::<usize>().ok().filter(|_| !part.starts_with('+'))).collect::<Option<Vec<usize>>>();
  match at.rsplit_once(':').map(|(file, place)| (file, numbers(place))) {
    Some((file, Some(lines))) => (file, lines[0]),
    _ => (at, 0),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_place_names_its_file_and_first_line() {
    for (at, found) in [
      ("src/a.rs:3", ("src/a.rs", 3)),
      ("src/a.rs:12-19", ("src/a.rs", 12)),
      (" src/a.rs ", ("src/a.rs", 0)),
      ("/x/a:b.rs", ("/x/a:b.rs", 0)),
      ("a.rs:", ("a.rs:", 0)),
      ("a.rs:3-", ("a.rs:3-", 0)),
    ] {
      assert_eq!(place(at), found);
    }
  }
}

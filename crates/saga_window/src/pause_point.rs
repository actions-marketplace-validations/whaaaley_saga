use crate::parse::{ChapterLine, View, active_place};
use crate::tabs::Lifecycle;

/// The chapter the saga pauses after, and the one it stands in, by the numbers their headings show.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) struct PausePoint {
  pub(crate) set: Option<usize>,
  running: Option<usize>,
}

pub(crate) struct Offer {
  pub(crate) label: String,
  /// The chapter a press sets the point after, and none when it takes the point away.
  pub(crate) after: Option<usize>,
}

fn standing_in(chapters: &[ChapterLine]) -> Option<usize> {
  let active = active_place(chapters)?;
  chapters[..=active].iter().rev().find_map(|line| line.group.as_ref()).map(|(number, ..)| *number)
}

pub(crate) fn of(view: Option<&View>) -> Option<PausePoint> {
  let Some(View::Saga { status, current: Some(_), state }) = view else { return None };
  (*state != Lifecycle::Complete).then(|| PausePoint {
    set: status.pauses,
    running: standing_in(&status.chapters),
  })
}

impl PausePoint {
  /// What the header's button says and does.
  pub(crate) fn offer(&self, narrow: bool) -> Option<Offer> {
    let label = match (self.set, narrow) {
      (Some(chapter), false) => format!("Pauses after chapter {}", chapter),
      (Some(chapter), true) => format!("After chapter {}", chapter),
      (None, false) => String::from("Pause after this chapter"),
      (None, true) => String::from("Pause after chapter"),
    };
    let after = if self.set.is_some() { None } else { Some(self.running?) };
    Some(Offer { label, after })
  }
}

pub(crate) fn command(saga: &str, after: Option<usize>) -> Vec<String> {
  let after = after.map_or_else(|| String::from("none"), |chapter| chapter.to_string());
  ["stop", "--hold", "--saga", saga, "--after", &after].map(String::from).to_vec()
}

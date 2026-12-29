use crate::progression::machine::Stop;
use crate::progression::types::State;
use saga_format::stream::Press;
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Presses {
  kept: Option<Press>,
  acted: bool,
}

impl Presses {
  pub(crate) fn read_if(&mut self, press: Press, drives: impl Fn(&str) -> bool) {
    if press.saga().is_none_or(drives) {
      self.read(press);
    }
  }

  pub(crate) fn forget_unless(&mut self, drives: impl Fn(&str) -> bool) {
    if self.kept.as_ref().and_then(Press::saga).is_some_and(|saga| !drives(saga)) {
      self.kept = None;
      self.acted = false;
    }
  }

  pub(crate) fn read(&mut self, press: Press) {
    if press.acted() || !self.acted {
      self.acted |= press.acted();
      self.kept = Some(press);
    }
  }

  pub(crate) fn acted(&self) -> bool {
    self.acted
  }

  pub(crate) fn told(&self) -> bool {
    self.kept.is_none()
  }

  pub(crate) fn saga(&self) -> Option<&str> {
    self.kept.as_ref().and_then(Press::saga)
  }

  pub(crate) fn take(&mut self) -> Option<Press> {
    self.acted = false;
    self.kept.take()
  }
}

pub(crate) fn mark(state: &State, stop: &Stop) -> String {
  let noted = if state.refused.as_ref().is_some_and(|refused| refused.noted) { " noted" } else { "" };
  format!("{} {} {} {:?}{}", state.run, state.seq, state.answers, stop, noted)
}

fn follows(later: &str, mark: &str) -> bool {
  let place = |mark: &str| {
    let mut words = mark.split(' ').map(str::parse::<u64>);
    Some((words.next()?.ok()?, words.next()?.ok()?))
  };
  place(later).zip(place(mark)).is_some_and(|(later, mark)| later.0 == mark.0 && later.1 > mark.1)
}

#[derive(Default)]
pub(crate) struct Reported(BTreeMap<String, String>);

impl Reported {
  pub(crate) fn parse(text: &str) -> Reported {
    Reported(text.lines().filter_map(|line| line.split_once(' ')).map(|(name, mark)| (String::from(name), String::from(mark))).collect())
  }

  pub(crate) fn last(&self, name: &str) -> Option<&str> {
    self.0.get(name).map(String::as_str)
  }

  /// Notes a mark, unless a later one of the same run is noted already, since two commands may tell at once.
  pub(crate) fn note(&mut self, name: &str, mark: &str) {
    if !self.last(name).is_some_and(|last| follows(last, mark)) {
      self.0.insert(String::from(name), String::from(mark));
    }
  }

  pub(crate) fn keep(&mut self, names: &[String]) {
    self.0.retain(|name, _| names.contains(name));
  }

  pub(crate) fn text(&self) -> String {
    self.0.iter().map(|(name, mark)| format!("{} {}\n", name, mark)).collect()
  }
}

pub(crate) struct Look {
  pub(crate) agent: bool,
  pub(crate) complete: bool,
  pub(crate) reported: bool,
}

pub(crate) fn wakes(look: &Look) -> bool {
  !look.reported && (look.agent || look.complete)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn press(outcome: &str, title: &str) -> Press {
    Press::new(1, ["saga", "q-1", "sign-off", title, "accept", outcome])
  }

  fn read(lines: &[(&str, &str)]) -> Presses {
    let mut presses = Presses::default();
    lines.iter().for_each(|(outcome, title)| presses.read(press(outcome, title)));
    presses
  }

  #[test]
  fn a_press_on_a_saga_the_driver_does_not_drive_is_read_past() {
    let mut presses = Presses::default();
    presses.read_if(press("acted", "plan: step 1. Sign it"), |saga| saga != "plan");
    assert!(!presses.acted());
    presses.read_if(press("acted", "mine: step 1. Sign it"), |saga| saga != "plan");
    assert!(presses.acted());
  }

  #[test]
  fn a_kept_press_on_a_saga_claimed_away_since_wakes_nothing() {
    let mut presses = Presses::default();
    presses.read_if(press("acted", "plan: step 1. Sign it"), |_| true);

    presses.forget_unless(|saga| saga != "plan");

    assert!(!presses.acted());
    assert!(presses.take().is_none());
  }

  #[test]
  fn a_press_naming_no_saga_is_read_by_every_driver() {
    let mut presses = Presses::default();
    presses.read_if(press("acted", "Sign it"), |_| false);
    assert!(presses.acted());
  }

  #[test]
  fn a_mark_changes_with_the_run_each_event_each_answer_and_the_stop() {
    let state = |run, seq, answers| State { run, seq, answers, ..State::default() };
    let first = mark(&state(1, 4, 0), &Stop::Complete);

    for other in [
      mark(&state(2, 4, 0), &Stop::Complete),
      mark(&state(1, 5, 0), &Stop::Complete),
      mark(&state(1, 4, 1), &Stop::Complete),
      mark(&state(1, 4, 0), &Stop::Paused),
    ] {
      assert_ne!(first, other);
    }
    assert!(!mark(&state(1, 4, 0), &Stop::Failed(String::from("one\ntwo"))).contains('\n'));
  }

  #[test]
  fn the_record_keeps_each_sagas_last_stop_apart_and_drops_ended_ones() {
    let mut reported = Reported::parse("work 1 4 0 Paused\nplan 2 1 0 Complete\n");
    reported.note("work", "1 6 0 Paused");
    reported.keep(&[String::from("work")]);

    assert_eq!(reported.text(), "work 1 6 0 Paused\n");
    assert!(reported.last("work") == Some("1 6 0 Paused"));
    assert!(reported.last("work") != Some("1 4 0 Paused"));
    assert!(reported.last("plan") != Some("2 1 0 Complete"));
  }

  #[test]
  fn of_two_marks_of_one_run_the_later_stays_whichever_is_noted_last() {
    let noted = |marks: &[&str]| {
      let mut reported = Reported::default();
      marks.iter().for_each(|mark| reported.note("work", mark));
      reported.last("work").map(String::from)
    };

    assert_eq!(noted(&["2 4 0 Complete", "2 9 0 Complete"]).as_deref(), Some("2 9 0 Complete"));
    assert_eq!(noted(&["2 9 0 Complete", "2 4 0 Complete"]).as_deref(), Some("2 9 0 Complete"));
    assert_eq!(noted(&["2 9 0 Complete", "1 4 0 Complete"]).as_deref(), Some("1 4 0 Complete"), "a restored run is older");
    assert_eq!(noted(&["torn", "2 4 0 Complete"]).as_deref(), Some("2 4 0 Complete"));
  }

  #[test]
  fn the_last_acted_press_is_kept_over_a_later_stale_one() {
    let mut presses = read(&[("acted", "First"), ("acted", "Second"), ("stale", "Third")]);

    assert!(presses.acted());
    assert_eq!(presses.take().map(|press| press.title), Some(String::from("Second")));
  }

  #[test]
  fn without_an_acted_press_the_last_of_any_outcome_is_kept() {
    let mut presses = read(&[("stale", "First"), ("dismissed", "Second")]);

    assert!(!presses.acted());
    assert_eq!(presses.take().map(|press| press.title), Some(String::from("Second")));
  }

  #[test]
  fn taking_the_press_clears_it() {
    let mut presses = read(&[("acted", "First")]);
    presses.take();

    assert!(!presses.acted());
    assert!(presses.take().is_none());
  }

  #[test]
  fn an_agent_stop_or_a_completion_wakes_once() {
    let look = |agent, complete, reported| Look { agent, complete, reported };

    assert!(wakes(&look(true, false, false)));
    assert!(!wakes(&look(true, false, true)));
    assert!(wakes(&look(false, true, false)));
    assert!(!wakes(&look(false, true, true)));
    assert!(!wakes(&look(false, false, false)));
  }
}

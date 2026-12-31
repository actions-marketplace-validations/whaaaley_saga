use crate::gates::findings::{self, Answered};
use crate::progression::types::{Attempt, Raised, Vote};
use crate::rules::Rules;
use std::path::Path;

/// A point's name as it is compared, since a reviewer copies it by hand.
pub(crate) fn name_of(point: &str) -> String {
  point.trim().to_lowercase()
}

fn answer_to<'a>(point: &str, answers: &'a [Answered]) -> Option<&'a Answered> {
  let filled = |answer: &Answered| ![&answer.checked, &answer.found].iter().any(|part| part.trim().is_empty());
  answers.iter().rev().find(|answer| name_of(&answer.point) == name_of(point) && filled(answer))
}

fn missing(points: &[String], answers: &[Answered]) -> Vec<String> {
  points.iter().filter(|point| answer_to(point, answers).is_none()).cloned().collect()
}

fn found_by(vote: &Vote) -> &[Raised] {
  if let Vote::Reject { findings, .. } = vote { findings } else { &[] }
}

/// Stuck for this reason, with what the review had found by then.
fn stuck(reason: String, held: Vote) -> Vote {
  let findings = if let Vote::Reject { findings, .. } = held { findings } else { Vec::new() };
  let named = findings.iter().map(findings::line_of).collect::<Vec<String>>().join("; ");
  Vote::Escalate {
    reason: if named.is_empty() { reason } else { format!("{}; found {}", reason, named) },
    findings,
  }
}

/// Adds a later reply to what was heard before it. No finding is dropped, whatever the later verdict says, and one named again counts as last told.
fn joined(held: Option<Vote>, vote: Vote) -> Vote {
  match (held, vote) {
    (Some(Vote::Reject { mut findings, mut skipped }), Vote::Reject { findings: more, skipped: left }) => {
      for raised in more {
        let same = |held: &Raised| findings::line_of(held) == findings::line_of(&raised);
        match findings.iter().position(same) {
          Some(place) => findings[place] = raised,
          None => findings.push(raised),
        }
      }
      findings::in_order(&mut findings);
      skipped.extend(left);
      Vote::Reject { findings, skipped }
    }
    (Some(held @ Vote::Reject { .. }), Vote::Approve) => held,
    (Some(held), Vote::Escalate { reason, .. }) => stuck(reason, held),
    (_, vote) => vote,
  }
}

/// Why a review goes back to its reviewer.
#[derive(Debug, PartialEq)]
pub(crate) enum Again {
  NoVerdict,
  QuoteNotFound(Vec<String>),
  PointsMissing(Vec<String>),
}

pub(crate) enum Next {
  Ask(&'static str, Again),
  Done(Vote),
  Silent,
}

/// One review as it is heard, over every reply it takes until the quotes are found and each point has its answer.
pub(crate) struct Hearing {
  rules: Rules,
  points: Vec<String>,
  answers: Vec<Answered>,
  held: Option<Vote>,
  unquoted: Option<Vote>,
  last: Vec<Raised>,
  asked: usize,
  asked_for_quotes: bool,
}

impl Hearing {
  pub(crate) fn of(points: Vec<String>, rules: &Rules) -> Hearing {
    Hearing {
      rules: rules.clone(),
      points,
      answers: Vec::new(),
      held: None,
      unquoted: None,
      last: Vec::new(),
      asked: 0,
      asked_for_quotes: false,
    }
  }

  pub(crate) fn missing(&self) -> Vec<String> {
    missing(&self.points, &self.answers)
  }

  /// Saves what was heard so far for whoever takes the review over.
  pub(crate) fn leave(&self, attempt: &mut Attempt) {
    attempt.points = self.missing();
    attempt.held = self.held.clone();
    attempt.unquoted = self.unquoted.clone();
    attempt.asked_for_quotes = self.asked_for_quotes;
  }

  /// Goes back to the reviewer, or nothing once it was asked as often as the rules say.
  fn again(&mut self, outcome: &'static str, why: Again) -> Option<Next> {
    self.rules.asks_again.allows(self.asked).then(|| {
      self.asked += 1;
      Next::Ask(outcome, why)
    })
  }

  pub(crate) fn next(&mut self, reply: Option<(Vote, Vec<Answered>)>, late: bool) -> Next {
    let heard = match reply {
      Some((vote, answers)) => {
        self.answers.extend(answers);
        let (vote, not_found) = findings::unquoted(vote, Path::new("."), self.rules.unproven);
        if !not_found.is_empty()
          && let Some(ask) = self.again("sent back", Again::QuoteNotFound(not_found))
        {
          self.asked_for_quotes = true;
          self.unquoted = Some(vote);
          return ask;
        }
        self.unquoted = None;
        Some(vote)
      }
      None if !late && self.held.is_none() && self.unquoted.is_none() => {
        return self.again("no verdict", Again::NoVerdict).unwrap_or(Next::Silent);
      }
      None => self.unquoted.take(),
    };
    self.last = heard.as_ref().map(|vote| found_by(vote).to_vec()).unwrap_or_default();
    let held = match (self.held.take(), heard) {
      (held, Some(vote)) => joined(held, vote),
      (Some(held), None) => held,
      (None, None) => return Next::Done(findings::timed_out()),
    };
    let missing = self.missing();
    if missing.is_empty() || matches!(held, Vote::Escalate { .. }) {
      return Next::Done(held);
    }
    let named = missing.join(", ");
    if !late && let Some(ask) = self.again("sent back", Again::PointsMissing(missing)) {
      self.held = Some(held);
      return ask;
    }
    Next::Done(stuck(format!("no answer to {}", named), held))
  }

  /// The answers as saga writes them to the log, each point in quotes since its name may hold a colon, then the findings the last reply no longer named.
  pub(crate) fn notes(&self, vote: &Vote) -> Vec<String> {
    let answers = self.points.iter().filter_map(|point| {
      let answer = answer_to(point, &self.answers)?;
      Some(format!("answer: {}: {}; {}", serde_json::json!(point), findings::one_line(&answer.checked), findings::one_line(&answer.found)))
    });
    let kept = found_by(vote)
      .iter()
      .filter(|raised| !self.last.contains(raised))
      .map(|raised| format!("kept: {}", raised.marks().before(&findings::line_of(raised))));
    answers.chain(kept).collect()
  }
}

/// What stands when the reviewer says nothing more. A rejection none of whose quotes saga found says nothing either way.
fn left_behind(attempt: &Attempt) -> Option<Vote> {
  let heard = match attempt.unquoted.clone() {
    Some(vote) => joined(attempt.held.clone(), vote),
    None => attempt.held.clone()?,
  };
  let nothing_found = matches!(&heard, Vote::Reject { findings, .. } if findings.is_empty());
  (!nothing_found).then_some(heard)
}

/// What a review comes to once nobody is left to ask: a rejection stands, and an approval only with every point answered.
pub(crate) fn unwatched(attempt: &Attempt, reply: Option<(Vote, Vec<Answered>)>, rules: &Rules) -> Option<Vote> {
  let (vote, answers) = match reply {
    Some((vote, answers)) => {
      let vote = if attempt.asked_for_quotes { findings::unquoted(vote, Path::new("."), rules.unproven).0 } else { vote };
      (joined(attempt.held.clone(), vote), answers)
    }
    None => (left_behind(attempt)?, Vec::new()),
  };
  let stands = matches!(vote, Vote::Escalate { .. }) || !found_by(&vote).is_empty() || missing(&attempt.points, &answers).is_empty();
  stands.then_some(vote)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn answered(points: &[&str]) -> Vec<Answered> {
    let answer = |point: &&str| Answered {
      point: String::from(*point),
      checked: String::from("a.rs"),
      found: String::from("nothing"),
    };
    points.iter().map(answer).collect()
  }

  fn listed() -> Hearing {
    Hearing::of(vec![String::from("Correctness"), String::from("Security")], &crate::rules::first::rules())
  }

  fn reason(next: Next) -> Option<String> {
    if let Next::Done(Vote::Escalate { reason, .. }) = next { Some(reason) } else { None }
  }

  #[test]
  fn a_review_out_of_time_with_points_missing_is_left_to_the_user() {
    let mut hearing = listed();
    assert!(matches!(hearing.next(Some((Vote::Approve, answered(&["Security"]))), false), Next::Ask("sent back", Again::PointsMissing(_))));

    assert_eq!(reason(hearing.next(None, true)).as_deref(), Some("no answer to Correctness"));
  }

  #[test]
  fn a_review_out_of_time_before_any_reply_timed_out() {
    assert!(matches!(listed().next(None, true), Next::Done(Vote::Failed { .. })));
  }

  #[test]
  fn a_follow_up_that_escalates_ends_the_loop() {
    let mut hearing = listed();
    hearing.next(Some((Vote::Approve, Vec::new())), false);
    let escalated = Vote::Escalate {
      reason: String::from("ask"),
      findings: Vec::new(),
    };

    assert_eq!(reason(hearing.next(Some((escalated, Vec::new())), false)).as_deref(), Some("ask"));
  }
}

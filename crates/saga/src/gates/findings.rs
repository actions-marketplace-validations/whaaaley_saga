use crate::gates::outcome::Answer;
use crate::progression::types::{Finding, Judged, Raised, Skipped, Vote};
use crate::rules::Fate;
use saga_format::finding::place;
use serde::{Deserialize, Deserializer};
use std::path::Path;

const NO_ANSWER: &str = "the reviewer gave no answer";

pub(crate) const TIMED_OUT: &str = "review timed out";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Printed {
  verdict: String,
  id: String,
  #[serde(default, deserialize_with = "present")]
  findings: Option<Vec<Raised>>,
  #[serde(default, deserialize_with = "present")]
  reason: Option<String>,
  #[serde(default)]
  answers: Vec<Answered>,
}

/// A part left out reads as blank, which answers nothing, so the rest of the line still counts.
#[derive(Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct Answered {
  pub(crate) point: String,
  pub(crate) checked: String,
  pub(crate) found: String,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
  T::deserialize(deserializer).map(Some)
}

fn last_line(output: &str) -> Option<&str> {
  output.lines().rev().map(str::trim).find(|line| !line.is_empty())
}

pub(crate) fn answered_id(output: &str) -> Option<String> {
  let parsed = serde_json::from_str::<serde_json::Value>(last_line(output)?).ok()?;
  parsed.get("id")?.as_str().map(String::from)
}

pub(crate) fn reply(output: &str, id: &str) -> Option<(Vote, Vec<Answered>)> {
  let printed = serde_json::from_str::<Printed>(last_line(output)?).ok().filter(|printed| printed.id == id)?;
  let vote = match (printed.verdict.as_str(), printed.findings, printed.reason) {
    ("approve", None, None) => Vote::Approve,
    ("reject", Some(found), None) if found.is_empty() => escalated(String::from("the reviewer rejected without findings")),
    ("reject", Some(mut findings), None) if !findings.iter().any(blank) => {
      in_order(&mut findings);
      Vote::Reject { findings, skipped: Vec::new() }
    }
    ("escalate", None, Some(reason)) => escalated(reason),
    _ => return None,
  };
  Some((vote, printed.answers))
}

fn escalated(reason: String) -> Vote {
  Vote::Escalate { reason, findings: Vec::new() }
}

pub(crate) fn silent() -> Vote {
  escalated(String::from(NO_ANSWER))
}

fn last_said(text: &str) -> Option<&str> {
  text.lines().map(str::trim).rfind(|line| !line.is_empty() && !line.starts_with('{'))
}

pub(crate) fn last_words<'a>(printed: &'a str, errors: &'a str) -> &'a str {
  last_said(printed).or_else(|| last_said(errors)).unwrap_or("it printed nothing")
}

pub(crate) fn broken(printed: &str, errors: &str) -> Vote {
  escalated(format!("the reviewer failed: {}", last_words(printed, errors)))
}

pub(crate) fn timed_out() -> Vote {
  Vote::Failed { why: String::from(TIMED_OUT) }
}

pub(crate) fn told(vote: &Vote) -> (&'static str, &[Skipped]) {
  match vote {
    Vote::Approve => ("approved", &[]),
    Vote::Reject { skipped, .. } => ("rejected", skipped),
    Vote::Failed { .. } => ("rejected", &[]),
    Vote::Escalate { .. } => ("escalated", &[]),
  }
}

fn blank(raised: &Raised) -> bool {
  [&raised.rule, &raised.at, &raised.lines, &raised.problem].iter().any(|part| part.trim().is_empty())
}

/// In the order of the code, which tells no more of a finding than its place does.
pub(crate) fn in_order(findings: &mut [Raised]) {
  findings.sort_by(|one, other| place(&one.at).cmp(&place(&other.at)));
}

fn skip(raised: &Raised, reason: String) -> Skipped {
  Skipped {
    finding: line_of(raised),
    marks: raised.marks(),
    reason,
  }
}

pub(crate) fn one_line(text: &str) -> String {
  text.split(['\r', '\n']).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<&str>>().join(" ")
}

/// The finding for whoever settles it, without how sure its reviewer was: those words sway the call and don't make it better.
pub(crate) fn line_of(raised: &Raised) -> String {
  let (at, problem, rule) = (one_line(&raised.at), one_line(&raised.problem), one_line(&raised.rule));
  format!("{}: {} (rule: {})", at, problem, rule)
}

fn kept_lines(text: &str) -> Vec<&str> {
  text.lines().map(str::trim).filter(|line| !line.is_empty()).collect()
}

fn quoted(raised: &Raised, folder: &Path) -> bool {
  let Ok(held) = std::fs::read(folder.join(place(&raised.at).0)) else { return false };
  let held = String::from_utf8_lossy(&held);
  let lines = kept_lines(&raised.lines);
  kept_lines(&held).windows(lines.len()).any(|window| window == lines)
}

/// The vote as it stands with its quotes looked for, and the findings none was found for.
pub(crate) fn unquoted(vote: Vote, folder: &Path, unproven: Fate) -> (Vote, Vec<String>) {
  let Vote::Reject { findings, mut skipped } = vote else { return (vote, Vec::new()) };
  if unproven.sent {
    let missing = findings.iter().filter(|raised| !quoted(raised, folder)).map(line_of).collect();
    return (Vote::Reject { findings, skipped }, missing);
  }
  let (kept, missing): (Vec<Raised>, Vec<Raised>) = findings.into_iter().partition(|raised| quoted(raised, folder));
  skipped.extend(missing.iter().map(|raised| skip(raised, format!("the quoted lines are not in {}", place(&raised.at).0))));
  (Vote::Reject { findings: kept, skipped }, missing.iter().map(line_of).collect())
}

pub(crate) fn settle(vote: Vote) -> (Answer, Judged) {
  let listed = |findings: &[Raised]| {
    let found = |raised: &Raised| Finding {
      marks: Some(raised.marks()),
      ..Finding::said(line_of(raised))
    };
    findings.iter().map(found).collect::<Vec<Finding>>()
  };
  match vote {
    Vote::Approve => (Answer::Approve, Judged::default()),
    Vote::Failed { why } => (Answer::Reject(why), Judged::default()),
    Vote::Escalate { reason, findings } => {
      let judged = Judged {
        found: listed(&findings),
        ..Judged::default()
      };
      (Answer::Escalate(reason), judged)
    }
    Vote::Reject { findings, skipped } => {
      let answer = if findings.is_empty() { Answer::Approve } else { Answer::Found(listed(&findings)) };
      (answer, Judged { skipped, ..Judged::default() })
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::rules::first::rules;
  use saga_format::finding::{Level, marked};
  use std::fs;

  fn read(output: &str, id: &str) -> Option<Vote> {
    reply(output, id).map(|(vote, _)| vote)
  }

  fn raised(problem: &str, level: Level) -> Raised {
    let finding = serde_json::json!({ "rule": "it works", "at": "src/a.rs:3", "lines": "let a = 1;", "problem": problem, "level": level, "harm": "high" });
    serde_json::from_value(finding).unwrap()
  }

  fn finding(change: impl FnOnce(&mut serde_json::Value)) -> serde_json::Value {
    let mut finding = serde_json::json!({ "rule": "it works", "at": "src/a.rs:3", "lines": "let a = 1;", "problem": "one", "level": "certain", "harm": "high" });
    change(&mut finding);
    finding
  }

  fn rejecting(findings: &[serde_json::Value]) -> String {
    format!("Some prose.\n{}\n", serde_json::json!({ "verdict": "reject", "id": "k1", "findings": findings }))
  }

  fn reject(findings: Vec<Raised>) -> Vote {
    Vote::Reject { findings, skipped: Vec::new() }
  }

  fn kind(answer: &Answer) -> String {
    match answer {
      Answer::Approve | Answer::Nothing => String::from("approve"),
      Answer::Reject(text) => format!("reject {}", text),
      Answer::Found(findings) => findings.iter().map(|finding| marked(finding.marks, &finding.text)).collect::<Vec<String>>().join("\n"),
      Answer::Escalate(text) => format!("escalate {}", text),
    }
  }

  #[test]
  fn an_approve_line_naming_the_id_approves_with_blank_lines_after_it() {
    assert_eq!(read("fine\n{\"verdict\": \"approve\", \"id\": \"k1\"}\n\n  \n", "k1"), Some(Vote::Approve));
  }

  #[test]
  fn an_escalate_line_carries_its_reason() {
    let reason = String::from("only the user can pick");
    assert_eq!(read("{\"verdict\": \"escalate\", \"id\": \"k1\", \"reason\": \"only the user can pick\"}", "k1"), Some(escalated(reason)));
  }

  #[test]
  fn a_reject_with_no_finding_escalates() {
    let reason = String::from("the reviewer rejected without findings");
    assert_eq!(read(&rejecting(&[]), "k1"), Some(escalated(reason)));
  }

  #[test]
  fn every_finding_stands_in_the_order_of_the_code_whatever_its_harm_and_level() {
    let placed = |at: &'static str, harm: &'static str, level: &'static str| {
      finding(|finding| {
        finding["at"] = at.into();
        finding["harm"] = harm.into();
        finding["level"] = level.into();
      })
    };
    let printed = rejecting(&[
      placed("src/b.rs:2", "high", "certain"),
      placed("src/a.rs:20", "high", "likely"),
      placed("src/a.rs:3-9", "low", "certain"),
      placed("src/a.rs", "medium", "doubtful"),
      placed("src/a.rs:20", "low", "doubtful"),
    ]);

    let (answer, judged) = settle(read(&printed, "k1").unwrap());

    let listed = [
      "medium harm, doubtful: src/a.rs: one (rule: it works)",
      "low harm, certain: src/a.rs:3-9: one (rule: it works)",
      "high harm, likely: src/a.rs:20: one (rule: it works)",
      "low harm, doubtful: src/a.rs:20: one (rule: it works)",
      "high harm, certain: src/b.rs:2: one (rule: it works)",
    ];
    assert_eq!(kind(&answer), listed.join("\n"));
    assert_eq!(judged, Judged::default());
  }

  #[test]
  fn a_last_line_that_is_no_answer_is_not_read() {
    let approve = "{\"verdict\": \"approve\", \"id\": \"k1\"}";
    let bare = serde_json::json!({ "verdict": "reject", "id": "k1", "findings": ["src/a.rs:3: one"] }).to_string();
    let parts = ["rule", "at", "lines", "problem"].map(|part| rejecting(&[finding(|_| {}), finding(|finding| finding[part] = " \n".into())]));
    let missing = ["level", "harm"].map(|key| rejecting(&[finding(|finding| drop(finding.as_object_mut().unwrap().remove(key)))]));
    let extra = rejecting(&[finding(|finding| finding["note"] = "x".into())]);
    let unknown = ["level", "harm"].map(|key| rejecting(&[finding(|finding| finding[key] = "sure".into())]));
    let mut lines = vec![String::new(), format!("{}\nmy closing thoughts", approve), bare, extra];
    lines.extend(parts);
    lines.extend(missing);
    lines.extend(unknown);
    lines.extend(
      [
        "verdict k1: approve",
        "{\"verdict\": \"approve\", \"id\": \"k1\"",
        "{\"verdict\": \"approve\", \"id\": \"k2\"}",
        "{\"verdict\": \"approved\", \"id\": \"k1\"}",
        "{\"verdict\": \"reject\", \"id\": \"k1\"}",
        "{\"verdict\": \"escalate\", \"id\": \"k1\"}",
        "{\"verdict\": \"approve\", \"id\": \"k1\", \"findings\": []}",
        "{\"verdict\": \"approve\", \"id\": \"k1\", \"note\": \"x\"}",
        "{\"verdict\": \"approve\", \"id\": \"k1\", \"findings\": null}",
        "{\"verdict\": \"approve\", \"id\": \"k1\", \"verdict\": \"approve\"}",
        "[\"approve\"]",
      ]
      .map(String::from),
    );

    for line in lines {
      assert_eq!(read(&line, "k1"), None, "{}", line);
    }
  }

  #[test]
  fn a_reviewer_out_of_time_counts_as_rejected() {
    let late = timed_out();
    assert_eq!(late, Vote::Failed { why: String::from("review timed out") });
    assert_eq!(told(&late), ("rejected", &[][..]));
  }

  #[test]
  fn a_finding_reads_as_one_line() {
    let broken = Raised {
      rule: String::from("it\n  works"),
      problem: String::from("one\r\nand more"),
      ..raised("", Level::Certain)
    };

    assert_eq!(line_of(&broken), "src/a.rs:3: one and more (rule: it works)");
  }

  #[test]
  fn quoted_lines_are_found_in_order_whatever_their_indent_or_blank_lines() {
    let folder = std::env::temp_dir().join(format!("saga-quotes-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("a.rs"), "fn a() {\n    let one = 1;\n\n    let two = 2;\n}\n").unwrap();
    let quoting = |at: &str, lines: &str| Raised {
      at: String::from(at),
      lines: String::from(lines),
      ..raised("one", Level::Certain)
    };
    let absolute = folder.join("a.rs").display().to_string();
    let found = [quoting("a.rs:99", "let one = 1;\nlet two = 2;"), quoting(&absolute, "\n\tlet two = 2;  \n}")];
    let missing = [
      quoting("a.rs:2", "let two = 2;\nlet one = 1;"),
      quoting("a.rs:2", "fn a() {\nlet two = 2;"),
      quoting("a.rs:2", "let one"),
      quoting("b.rs:2", "let one = 1;"),
    ];

    let (vote, named) = unquoted(reject(found.iter().chain(&missing).cloned().collect()), &folder, rules().unproven);

    fs::remove_dir_all(&folder).unwrap();
    let Vote::Reject { findings, skipped } = vote else { panic!("not a reject") };
    assert_eq!(findings, found);
    let reasons: Vec<&str> = skipped.iter().map(|skipped| skipped.reason.as_str()).collect();
    assert_eq!(
      reasons,
      ["the quoted lines are not in a.rs", "the quoted lines are not in a.rs", "the quoted lines are not in a.rs", "the quoted lines are not in b.rs"]
    );
    assert_eq!(named, missing.iter().map(line_of).collect::<Vec<String>>());
  }

  #[test]
  fn a_round_none_of_whose_findings_stand_approves() {
    let vote = read(&rejecting(&[finding(|finding| finding["at"] = "no/such/file.rs:1".into())]), "k1").unwrap();

    let (answer, judged) = settle(unquoted(vote, Path::new("."), rules().unproven).0);

    assert_eq!(kind(&answer), "approve");
    assert_eq!(judged.counted().as_deref(), Some("1 finding"));
  }

  #[test]
  fn an_escalation_and_a_failure_keep_their_words() {
    let (escalated, _) = settle(escalated(String::from("ask")));
    let (rejected, _) = settle(Vote::Failed { why: String::from("review timed out") });

    assert_eq!(kind(&escalated), "escalate ask");
    assert_eq!(kind(&rejected), "reject review timed out");
  }

  #[test]
  fn the_lines_the_brief_teaches_are_the_ones_read() {
    let taught = crate::output::wording::STARTER.replace("{id}", "k1");
    let approve = "{\"verdict\": \"approve\", \"id\": \"k1\"}";
    let from = taught.find("{\"verdict\": \"reject\"").unwrap();
    let to = taught[from..].find("]}").unwrap() + from + 2;
    let reject = taught[from..to].replace("certain, likely or doubtful", "certain").replace("high, medium or low", "low");

    assert!(taught.contains(approve), "{}", taught);
    assert!(matches!(read(&reject, "k1"), Some(Vote::Reject { .. })), "{}", reject);
  }
}

use crate::output::wording::{self, Fact, Sent, Wording};
use lib::local_time::Moment;
use saga_format::stream::Press;

const SHOWN_PASSES: usize = 10;

const SHOWN_LINES: usize = 40;

/// What the working agent reads under a stop, or why the toml has no words for it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Guide {
  Told {
    hint: Sent,
    rule: Sent,
    next: Sent,
  },
  /// For a line that stands alone, to somebody who works on no step.
  Next(Sent),
  Missing(String),
}

impl Guide {
  /// The words for this stop. A step's own `next` replaces the one of the stop.
  pub(crate) fn of(said: wording::Said, facts: &[Fact], own: Option<&Wording>) -> Guide {
    let told = || -> anyhow::Result<Guide> {
      let prompts = wording::load()?;
      Ok(Guide::Told {
        hint: prompts.hint(said)?.filled(facts),
        rule: prompts.rule()?.filled(facts),
        next: own.cloned().map_or_else(|| prompts.next(said), Ok)?.filled(facts),
      })
    };
    told().unwrap_or_else(|missing| Guide::Missing(missing.to_string()))
  }

  pub(crate) fn next_alone(said: wording::Said, facts: &[Fact]) -> Guide {
    let next = wording::load().and_then(|prompts| prompts.next(said));
    next.map_or_else(|missing| Guide::Missing(missing.to_string()), |next| Guide::Next(next.filled(facts)))
  }
}

pub(crate) const TOOK_EDIT: &str = "Took the edited saga";

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Block {
  pub(crate) first: String,
  pub(crate) started: Vec<String>,
  pub(crate) passes: Vec<String>,
  pub(crate) running: Option<String>,
  pub(crate) stop: Option<String>,
  pub(crate) output: Vec<String>,
  pub(crate) unlogged: bool,
  pub(crate) id: Option<String>,
  pub(crate) detail: Vec<String>,
  pub(crate) meanwhile: Option<String>,
  pub(crate) pause_point: Option<String>,
  pub(crate) prompt: Option<String>,
  pub(crate) check: Option<String>,
  pub(crate) findings: Vec<(usize, String)>,
  pub(crate) skipped: Option<String>,
  pub(crate) guide: Option<Guide>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Message {
  Block(Box<Block>),
  Line(String),
  Hint(Guide),
  Woke(Press),
  Rejected { step: usize, reason: String },
  Sleeping(Option<u64>),
  Project(std::path::PathBuf),
  Said(Said),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Said {
  TookEdit(Vec<String>),
  KeptConfig,
  ReadPrompt,
  ReadUnset(String),
  Wrote(String),
}

impl Said {
  pub(crate) fn event(&self) -> String {
    match self {
      Said::TookEdit(changes) if !changes.is_empty() => format!("{}: {}", TOOK_EDIT, changes.join("; ")),
      _ => String::from(TOOK_EDIT),
    }
  }
}

fn acknowledged(said: &Said) -> String {
  match said {
    Said::TookEdit(changes) => std::iter::once(String::from("took the edited saga")).chain(changes.iter().map(|change| format!("  {}", change))).collect::<Vec<_>>().join("\n"),
    Said::KeptConfig => String::from("kept the saga config"),
    Said::ReadPrompt => String::from("read hook (the command a run hands each review step to, such as via claude --read-only): "),
    Said::ReadUnset(config) => format!("hint: set saga.hooks.read in {} before a run reaches a review", config),
    Said::Wrote(path) => format!("wrote {}", path),
  }
}

pub(crate) fn render(message: &Message) -> Vec<String> {
  match message {
    Message::Block(shown) => block(shown),
    Message::Line(line) => vec![line.clone()],
    Message::Hint(guide) => guided(guide),
    Message::Woke(press) => vec![said(press)],
    Message::Rejected { step: number, reason } => vec![format!("the user rejected step {}: {}", number, reason)],
    Message::Sleeping(None) => vec![String::from("waiting for the user")],
    Message::Sleeping(Some(at)) => vec![format!("waiting until {}", Moment::at(*at).written())],
    Message::Project(folder) => vec![format!("project: {}", folder.display())],
    Message::Said(line) => vec![acknowledged(line)],
  }
}

pub(crate) fn print(message: &Message) -> bool {
  render(message).iter().all(|line| crate::output::print::write(format_args!("{}\n", line)))
}

pub(crate) fn wake(message: &Message) -> bool {
  render(message).iter().all(|line| crate::output::print::write_wake(format_args!("{}\n", line)))
}

pub(crate) fn prompt(message: &Message) -> String {
  render(message).join("\n")
}

fn said(press: &Press) -> String {
  let pressed = format!("the user pressed {} on the {} request of {}: {}", press.answer, press.kind, press.tool, press.title);
  match press.outcome.as_str() {
    "acted" => pressed,
    "stale" => format!("{}, which was stale", pressed),
    "dismissed" => format!("{}, which was dismissed", pressed),
    failed => format!("{}, which {}", pressed, failed),
  }
}

fn guided(guide: &Guide) -> Vec<String> {
  let told = match guide {
    Guide::Next(next) => vec![format!("next: {}", next.as_str())],
    Guide::Missing(reason) => vec![format!("hint: {}", reason)],
    Guide::Told { hint, rule, next } => {
      let lines = [("hint", hint), ("rule", rule), ("next", next)];
      lines
        .into_iter()
        .filter(|(_, sent)| !sent.as_str().is_empty())
        .map(|(label, sent)| format!("{}: {}", label, sent.as_str().trim_end()))
        .collect()
    }
  };
  std::iter::once(String::new()).chain(told).collect()
}

fn block(shown: &Block) -> Vec<String> {
  let mut lines = vec![shown.first.clone()];
  lines.extend(shown.started.iter().cloned());
  if !shown.passes.is_empty() {
    lines.push(String::from("since your last answer:"));
    lines.extend(shown.passes.iter().take(SHOWN_PASSES).map(|pass| format!("  {}", pass)));
    if shown.passes.len() > SHOWN_PASSES {
      lines.push(format!("  and {} more", shown.passes.len() - SHOWN_PASSES));
    }
  }
  lines.extend(shown.running.iter().map(|gate| format!("running: {}", gate)));
  lines.extend(shown.stop.iter().map(|stop| format!("stop: {}", stop)));
  if !shown.output.is_empty() {
    lines.extend(last_shown(&shown.output).iter().map(|line| format!("  {}", line)));
    lines.extend((!shown.unlogged).then(|| String::from("  (full output in the agent log and the window's sidebar)")));
  }
  lines.extend(shown.id.iter().map(|id| format!("id: {}", id)));
  lines.extend(shown.detail.iter().map(|line| format!("  {}", line)));
  lines.extend(shown.meanwhile.iter().map(|question| format!("meanwhile: {}", question)));
  lines.extend(shown.pause_point.iter().map(|point| format!("pause point: {}", point)));
  lines.extend(
    shown
      .prompt
      .iter()
      .flat_map(|prompt| prompt.lines())
      .enumerate()
      .map(|(index, line)| format!("{}{}", if index == 0 { "prompt: " } else { "  " }, line)),
  );
  lines.extend(shown.check.iter().map(|check| format!("check: {}", check)));
  lines.extend(shown.findings.iter().map(|(number, finding)| format!("finding: {}. {}", number, finding)));
  lines.extend(shown.skipped.iter().map(|skipped| format!("skipped: {}, kept in the agent log", skipped)));
  lines.extend(shown.guide.iter().flat_map(guided));
  lines
}

fn last_shown(lines: &[String]) -> &[String] {
  &lines[lines.len().saturating_sub(SHOWN_LINES)..]
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::format::saga::Texts;

  fn told(hint: &str, rule: &str, next: &str) -> Guide {
    let sent = |text: &str| toml::from_str::<Texts>(&format!("next = {text:?}")).unwrap().next.unwrap().filled(&[]);
    Guide::Told {
      hint: sent(hint),
      rule: sent(rule),
      next: sent(next),
    }
  }

  fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|line| String::from(*line)).collect()
  }

  #[test]
  fn a_block_renders_each_part_it_holds_in_order() {
    let shown = Block {
      first: String::from("Search: stopped at step 7 of 12, for the agent"),
      passes: vec![String::from("passed 6. Write it")],
      stop: Some(String::from("check failed: exit 101")),
      output: vec![String::from("test failed")],
      prompt: Some(String::from("Implement search\n\nMatch labels")),
      check: Some(String::from("command `scripts/check test` must pass")),
      findings: vec![(2, String::from("src/a.rs:1: wrong"))],
      guide: Some(told("one", "two", "three")),
      ..Block::default()
    };

    assert_eq!(
      render(&Message::Block(Box::new(shown))),
      lines(&[
        "Search: stopped at step 7 of 12, for the agent",
        "since your last answer:",
        "  passed 6. Write it",
        "stop: check failed: exit 101",
        "  test failed",
        "  (full output in the agent log and the window's sidebar)",
        "prompt: Implement search",
        "  ",
        "  Match labels",
        "check: command `scripts/check test` must pass",
        "finding: 2. src/a.rs:1: wrong",
        "",
        "hint: one",
        "rule: two",
        "next: three",
      ])
    );
  }

  #[test]
  fn a_question_shows_its_id() {
    let shown = Block {
      first: String::from("Search: stopped at step 7 of 12, for the user"),
      stop: Some(String::from("sign-off: Search")),
      id: Some(String::from("4f1c")),
      ..Block::default()
    };

    assert_eq!(render(&Message::Block(Box::new(shown)))[1..], lines(&["stop: sign-off: Search", "id: 4f1c"])[..]);
  }

  #[test]
  fn a_long_run_lists_ten_passes_and_a_long_failure_its_last_forty_lines() {
    let shown = Block {
      passes: (1..=12).map(|step| format!("passed {}. Step", step)).collect(),
      output: (1..=45).map(|line| format!("line {}", line)).collect(),
      ..Block::default()
    };

    let rendered = render(&Message::Block(Box::new(shown)));

    assert_eq!(rendered[11..14], lines(&["  passed 10. Step", "  and 2 more", "  line 6"])[..]);
    assert_eq!(rendered[52], "  line 45");
  }

  #[test]
  fn a_guide_prints_only_the_lines_the_toml_has_words_for() {
    assert_eq!(render(&Message::Hint(told("one", "two", ""))), lines(&["", "hint: one", "rule: two"]));
    assert_eq!(render(&Message::Hint(Guide::Missing(String::from("no prompts.toml")))), lines(&["", "hint: no prompts.toml"]));
  }

  #[test]
  fn a_refusal_that_wakes_the_agent_names_the_step() {
    let rejected = Message::Rejected { step: 9, reason: String::from("split it") };

    assert_eq!(render(&rejected), lines(&["the user rejected step 9: split it"]));
  }

  #[test]
  fn a_session_driver_names_the_press_that_woke_it_and_when_it_sleeps() {
    let press = |outcome: &str| Press {
      millis: 1,
      tool: String::from("saga"),
      id: String::from("r1"),
      kind: String::from("sign-off"),
      title: String::from("search: step 6. Review the tests"),
      answer: String::from("accept"),
      outcome: String::from(outcome),
    };
    let pressed = "the user pressed accept on the sign-off request of saga: search: step 6. Review the tests";

    assert_eq!(render(&Message::Woke(press("acted"))), lines(&[pressed]));
    assert_eq!(render(&Message::Woke(press("stale"))), lines(&[&format!("{}, which was stale", pressed)]));
    assert_eq!(render(&Message::Woke(press("dismissed"))), lines(&[&format!("{}, which was dismissed", pressed)]));
    assert_eq!(render(&Message::Woke(press("failed: exit 2"))), lines(&[&format!("{}, which failed: exit 2", pressed)]));
    assert_eq!(render(&Message::Sleeping(None)), lines(&["waiting for the user"]));
    assert_eq!(render(&Message::Project("/work/search".into())), lines(&["project: /work/search"]));
  }

  #[test]
  fn each_command_acknowledgement_renders_its_line() {
    let cases = [
      (Said::KeptConfig, vec!["kept the saga config"]),
      (Said::ReadUnset(String::from(".saga/config.toml")), vec!["hint: set saga.hooks.read in .saga/config.toml before a run reaches a review"]),
      (Said::Wrote(String::from(".saga/config.toml")), vec!["wrote .saga/config.toml"]),
      (Said::TookEdit(Vec::new()), vec!["took the edited saga"]),
    ];
    for (said, expected) in cases {
      assert_eq!(render(&Message::Said(said)), lines(&expected));
    }
  }

  #[test]
  fn the_review_prompt_ends_without_a_newline_for_the_answer() {
    assert_eq!(prompt(&Message::Said(Said::ReadPrompt)), "read hook (the command a run hands each review step to, such as via claude --read-only): ");
  }
}

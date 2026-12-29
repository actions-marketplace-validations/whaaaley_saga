use crate::output::texts::{self, RULE_LINE};
use lib::local_time::Moment;
use saga_format::stream::Press;

const SHOWN_PASSES: usize = 10;

const SHOWN_LINES: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Guide {
  pub(crate) hint: String,
  pub(crate) next: Option<String>,
  pub(crate) named: Option<String>,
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
pub(crate) struct BuildBrief {
  pub(crate) step: usize,
  pub(crate) saga: String,
  pub(crate) prompt: String,
  pub(crate) chapter: Option<String>,
  pub(crate) check: String,
  pub(crate) failed: Option<String>,
  pub(crate) decisions: Option<Vec<String>>,
  pub(crate) fixes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReviewBrief {
  pub(crate) step: usize,
  pub(crate) saga: String,
  pub(crate) project: String,
  pub(crate) prompt: String,
  pub(crate) changes: Vec<String>,
  pub(crate) settled: Vec<String>,
  pub(crate) points: Vec<String>,
  pub(crate) id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Message {
  Block(Box<Block>),
  Line(String),
  BuildBrief(BuildBrief),
  ReviewBrief(ReviewBrief),
  Unquoted { missing: Vec<String> },
  Unanswered { missing: Vec<String> },
  FollowUp,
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
    Message::BuildBrief(brief) => build_brief(brief),
    Message::ReviewBrief(brief) => review_brief(brief),
    Message::Unquoted { missing } => unquoted(missing),
    Message::Unanswered { missing } => unanswered(missing),
    Message::Hint(guide) => guided(guide),
    Message::Woke(press) => vec![said(press)],
    Message::Rejected { step: number, reason } => vec![format!("the user rejected step {}: {}", number, reason)],
    Message::Sleeping(None) => vec![String::from("waiting for the user")],
    Message::Sleeping(Some(at)) => vec![format!("waiting until {}", Moment::at(*at).written())],
    Message::Project(folder) => vec![format!("project: {}", folder.display())],
    Message::Said(line) => vec![acknowledged(line)],
    Message::FollowUp => vec![String::from(
      "Your reply did not end with a JSON line saga could read, so resend your review. The JSON line comes last, and a code fence after it hides it. The brief again:",
    )],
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

pub(crate) fn text(message: &Message) -> String {
  format!("{}\n", render(message).join("\n"))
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
  let mut lines = vec![String::new(), format!("hint: {}", guide.hint), String::from(RULE_LINE)];
  lines.extend(guide.next.iter().map(|next| format!("next: {}", next)));
  match &guide.named {
    Some(name) => lines.iter().map(|line| texts::with_saga(line, name)).collect(),
    None => lines,
  }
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

fn build_brief(brief: &BuildBrief) -> Vec<String> {
  let mut lines = vec![format!("Build step {} of the saga {}: {}", brief.step, brief.saga, brief.prompt)];
  lines.extend(brief.chapter.iter().map(|label| format!("Its chapter: {}", label)));
  lines.push(format!("It passes once this check holds: {}", brief.check));
  if let Some(why) = &brief.failed {
    let (reason, printed) = why.split_once('\n').unwrap_or((why, ""));
    let printed: Vec<String> = printed.lines().map(String::from).collect();
    lines.push(format!("Its last build failed: {}", reason));
    lines.extend_from_slice(last_shown(&printed));
  }
  if let Some(decisions) = &brief.decisions {
    lines.push(String::from("Settled decisions the work follows:"));
    lines.extend(decisions.iter().cloned());
  }
  if !brief.fixes.is_empty() {
    lines.push(String::from("Findings to fix:"));
    lines.extend(brief.fixes.iter().cloned());
  }
  lines
}

pub(crate) const FOR_THE_USER: &str = "The user signs off this step and is away, so you answer for them: approve only what they would plainly accept, reject what is wrong, and escalate when it is a matter of taste, cannot be undone or you are unsure, which leaves it to them.";

const HOLDS: &str = "Each finding holds six parts: rule, what the lines break, a rule of the project, what the step asks for, or what the code must do; at, the path:line; lines, the lines it rests on, copied from that file as they stand; problem, what is wrong with them; level; and harm.";

const LEVELS: &str = "The level says how sure you are, not how much it matters: certain when the quoted lines alone show it, likely when it follows from them and something else you read or worked out, doubtful when you could not confirm it. A finding about something missing quotes the lines where it belongs and is likely at most.";

const HARMS: &str = "The harm says what happens if you are right, not how sure you are: high when work or data is lost, a result is wrong, it crashes or it is open to attack, medium when some case misbehaves or misleads or a promised test or document is missing, low when nobody using it would notice.";

fn unquoted(missing: &[String]) -> Vec<String> {
  let opening = "Your reply did not quote lines saga could find, so resend your whole review with these copied exactly as they stand in the file, or without a finding that was wrong.";
  let mut lines = vec![String::from(opening)];
  lines.extend(missing.iter().map(|finding| format!("not found: {}", finding)));
  lines.push(String::from("The brief again:"));
  lines
}

fn unanswered(missing: &[String]) -> Vec<String> {
  let opening = "Your reply left points without an answer, or without what you checked and what you found for them. Answer the ones below. Your other answers and every finding so far are kept, so reject only when you find something new.";
  let mut lines = vec![String::from(opening)];
  lines.extend(missing.iter().map(|point| format!("no answer: {}", point)));
  lines.push(String::from("The brief again:"));
  lines
}

const ANSWERS: &str = "Answer each of these points in answers, with what you opened or ran for it and what you found, also when you found nothing:";

fn review_brief(brief: &ReviewBrief) -> Vec<String> {
  let mut lines = vec![
    format!("Review step {} of the saga {} in {}: {}", brief.step, brief.saga, brief.project, brief.prompt),
    where_to_look(&brief.changes),
    String::from(HOLDS),
    String::from(LEVELS),
    String::from(HARMS),
  ];
  if !brief.points.is_empty() {
    lines.push(String::from(ANSWERS));
    lines.extend(brief.points.iter().map(|point| format!("- {}", point)));
  }
  lines.extend(brief.settled.iter().cloned());
  lines.push(verdict_instruction(&brief.id, &brief.points));
  lines.push(format!("unlock id: {}", brief.id));
  lines
}

fn where_to_look(changes: &[String]) -> String {
  match changes {
    [] => String::from("Find what this step changed in the working tree yourself, read it and run what you need, proving each finding against the code."),
    files => format!(
      "Read what changed in {}: edits and new files not committed, then commits not pushed. Judge only this step's, read what else you need, and prove each finding against the code.",
      files.join(", ")
    ),
  }
}

pub(crate) fn verdict_instruction(id: &str, points: &[String]) -> String {
  let answers = points.first().map(|point| {
    let example = serde_json::Value::from(point.as_str());
    format!(", \"answers\": [{{\"point\": {}, \"checked\": \"what you opened or ran\", \"found\": \"what you found, or nothing\"}}]", example)
  });
  let each = if points.is_empty() { "" } else { " Give answers one object for each point." };
  format!(
    "End your reply with one JSON line and nothing after it, without a code fence around it: {{\"verdict\": \"approve\", \"id\": \"{id}\"{answers}}} when nothing is wrong, {{\"verdict\": \"reject\", \"id\": \"{id}\", \"findings\": [{{\"rule\": \"...\", \"at\": \"path:line\", \"lines\": \"...\", \"problem\": \"...\", \"level\": \"certain, likely or doubtful\", \"harm\": \"high, medium or low\"}}]{answers}}} with one object for each finding, or {{\"verdict\": \"escalate\", \"id\": \"{id}\", \"reason\": \"...\"}} with the reason only the user can decide.{each}",
    id = id,
    answers = answers.unwrap_or_default(),
    each = each
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  const RULE: &str = "rule: never loosen a check, and leave saga accept and saga reject to the user";

  fn guide(hint: &str, next: Option<&str>) -> Guide {
    Guide {
      hint: String::from(hint),
      next: next.map(String::from),
      named: None,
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
      guide: Some(guide("saga runs this check again when you go", Some("fix what failed, then run saga go"))),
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
        "hint: saga runs this check again when you go",
        RULE,
        "next: fix what failed, then run saga go",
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
  fn a_guide_names_the_saga_in_its_commands_when_several_are_started() {
    let mut named = guide("saga go runs every gate; saga goes on", Some("fix what failed, then run saga go"));
    named.named = Some(String::from("work"));

    assert_eq!(
      render(&Message::Hint(named)),
      lines(&["", "hint: saga go --saga work runs every gate; saga goes on", RULE, "next: fix what failed, then run saga go --saga work"])
    );
    let mut given = guide("saga go --saga work takes it up again", None);
    given.named = Some(String::from("work"));
    assert_eq!(render(&Message::Hint(given))[1], "hint: saga go --saga work takes it up again");
  }

  #[test]
  fn a_refusal_that_wakes_the_agent_names_the_step() {
    let rejected = Message::Rejected { step: 9, reason: String::from("split it") };

    assert_eq!(render(&rejected), lines(&["the user rejected step 9: split it"]));
  }

  #[test]
  fn a_build_brief_holds_its_chapter_check_decisions_and_findings() {
    let message = Message::BuildBrief(BuildBrief {
      step: 7,
      saga: String::from("Search"),
      prompt: String::from("Implement search"),
      chapter: Some(String::from("search")),
      check: String::from("command `scripts/check test` must pass"),
      failed: Some(String::from("builder timed out")),
      decisions: Some(vec![String::from("- Searches match labels")]),
      fixes: vec![String::from("1. src/search.rs:41: empty query")],
    });

    assert_eq!(
      render(&message),
      lines(&[
        "Build step 7 of the saga Search: Implement search",
        "Its chapter: search",
        "It passes once this check holds: command `scripts/check test` must pass",
        "Its last build failed: builder timed out",
        "Settled decisions the work follows:",
        "- Searches match labels",
        "Findings to fix:",
        "1. src/search.rs:41: empty query",
      ])
    );
  }

  #[test]
  fn a_build_brief_holds_the_last_lines_of_a_long_failure() {
    let printed: Vec<String> = (1..=100).map(|number| format!("line {}", number)).collect();
    let brief = build_brief(&BuildBrief {
      step: 1,
      saga: String::from("Search"),
      prompt: String::from("Implement search"),
      chapter: None,
      check: String::from("command `true` must pass"),
      failed: Some(format!("printed other output\n{}", printed.join("\n"))),
      decisions: None,
      fixes: Vec::new(),
    });

    assert_eq!(brief[2], "Its last build failed: printed other output");
    assert_eq!(brief[3..], printed[60..]);
  }

  #[test]
  fn a_review_brief_opens_with_the_step_and_ends_with_the_verdict_and_id() {
    let message = Message::ReviewBrief(ReviewBrief {
      step: 6,
      saga: String::from("Search"),
      project: String::from("/p"),
      prompt: String::from("Review the tests"),
      changes: Vec::new(),
      settled: vec![String::from("Decisions:"), String::from("- Searches match labels")],
      points: Vec::new(),
      id: String::from("abc"),
    });

    let rendered = render(&message);

    assert_eq!(
      rendered[..4],
      lines(&[
        "Review step 6 of the saga Search in /p: Review the tests",
        "Find what this step changed in the working tree yourself, read it and run what you need, proving each finding against the code.",
        HOLDS,
        LEVELS,
      ])[..]
    );
    assert!(rendered[2].starts_with("Each finding holds six parts: ") && rendered[2].ends_with("; level; and harm."), "{}", rendered[2]);
    assert!(rendered[4].starts_with("The harm says what happens if you are right, not how sure you are: high when "), "{}", rendered[4]);
    assert_eq!(rendered[5..7], lines(&["Decisions:", "- Searches match labels"])[..]);
    assert!(rendered[7].starts_with("End your reply with one JSON line and nothing after it, without a code fence around it: {\"verdict\": \"approve\", \"id\": \"abc\"}"));
    assert_eq!(rendered[8], "unlock id: abc");
  }

  #[test]
  fn a_review_brief_lists_its_points_and_teaches_their_answers() {
    let points = lines(&["Correctness", "Bad \"input\""]);
    let rendered = render(&Message::ReviewBrief(ReviewBrief {
      step: 6,
      saga: String::from("Search"),
      project: String::from("/p"),
      prompt: String::from("Review the tests"),
      changes: Vec::new(),
      settled: Vec::new(),
      points: points.clone(),
      id: String::from("abc"),
    }));

    assert_eq!(rendered[5..8], lines(&[ANSWERS, "- Correctness", "- Bad \"input\""])[..]);
    assert_eq!(rendered[8].matches("\"answers\": [{\"point\": \"Correctness\", \"checked\": ").count(), 2, "{}", rendered[8]);
    assert!(rendered[8].ends_with(" Give answers one object for each point."), "{}", rendered[8]);
    assert!(verdict_instruction("abc", &points[1..]).contains("{\"point\": \"Bad \\\"input\\\"\", "));
  }

  #[test]
  fn a_review_brief_names_each_file_of_changes() {
    let line = where_to_look(&[String::from("a.diff"), String::from("b.diff")]);

    assert!(line.starts_with("Read what changed in a.diff, b.diff: "), "{}", line);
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
  fn a_follow_up_asks_for_the_review_again_and_leads_into_the_brief() {
    let rendered = render(&Message::FollowUp);

    assert_eq!(
      rendered,
      lines(&["Your reply did not end with a JSON line saga could read, so resend your review. The JSON line comes last, and a code fence after it hides it. The brief again:"])
    );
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

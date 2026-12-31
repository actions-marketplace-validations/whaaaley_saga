use crate::format::saga::{Chapter, Check};

pub(crate) fn gate_name(chapter: &Chapter, builder: bool) -> &'static str {
  match &chapter.check {
    Check::Verdict { .. } if chapter.by_user => "user_review",
    Check::Verdict { .. } => "agent_review",
    Check::Build { .. } if builder => "agent_build",
    Check::Command { .. } | Check::Build { .. } => "command_succeed",
  }
}

pub(crate) fn describe(check: &Check, by_user: bool) -> String {
  match check {
    Check::Command { run } | Check::Build { run } => format!("command `{}` must pass", run),
    Check::Verdict { .. } if by_user => String::from("the user signs off"),
    Check::Verdict { answers } if answers.is_empty() => String::from("the reviewer approves"),
    Check::Verdict { answers } => format!("the reviewer approves and answers {}", answers.join(", ")),
  }
}

pub(crate) fn fingerprint_fields(check: &Check) -> Vec<String> {
  let ran = |gate: &str, run: &String| vec![String::from(gate), run.clone(), String::from("pass")];
  match check {
    Check::Command { run } => ran("command", run),
    Check::Build { run } => ran("agent_build", run),
    Check::Verdict { answers } => [vec![String::from("verdict")], answers.clone()].concat(),
  }
}

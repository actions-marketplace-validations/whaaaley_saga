use crate::parse::{self, Run, View};
use crate::sign_off;
use crate::tabs::Lifecycle;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Hold {
  Pause(Option<String>),
  Pausing(String),
  Resume,
  Again(u64),
}

pub(crate) fn offered(view: Option<&View>) -> Option<Hold> {
  let Some(View::Saga { current: Some(current), state, .. }) = view else { return None };
  match state {
    Lifecycle::Complete | Lifecycle::User => None,
    Lifecycle::Paused => Some(Hold::Resume),
    Lifecycle::Agent => Some(Hold::Pause(None)),
    Lifecycle::Running => {
      let running = current.running.as_deref().unwrap_or_default();
      let gate = ["check", "review", "build"].into_iter().find(|gate| running.split(' ').next() == Some(gate)).map(String::from);
      Some(match gate {
        Some(gate) if running.contains("(pauses after it)") => Hold::Pausing(gate),
        gate => Hold::Pause(gate),
      })
    }
  }
}

impl Hold {
  pub(crate) fn label(&self) -> String {
    match self {
      Hold::Pause(None) => String::from("Pause"),
      Hold::Pause(Some(gate)) => format!("Pause after this {}", gate),
      Hold::Pausing(gate) => format!("Pausing after this {}", gate),
      Hold::Resume => String::from("Resume"),
      Hold::Again(_) => String::from("Run again"),
    }
  }

  pub(crate) fn command(&self, saga: &str) -> Vec<String> {
    let word = match self {
      Hold::Pause(_) => "pause",
      Hold::Pausing(_) | Hold::Resume => "resume",
      Hold::Again(_) => "go",
    };
    [word, "--saga", saga].map(String::from).to_vec()
  }

  pub(crate) fn carries_on(&self) -> bool {
    *self == Hold::Resume
  }
}

/// Starts a loop's failed step anew and answers why saga refused, if it did. It returns once what it started has ended, which can take hours.
pub(crate) fn again(sagas: &[PathBuf], project: &Path, saga: &str, run: u64) -> Option<String> {
  let ran = parse::go_on(sagas, project, saga, run);
  let stopped = matches!(&ran, Run::Exited { stderr, .. } if stderr.trim().is_empty());
  sign_off::button_failure(&ran).filter(|_| !stopped)
}

pub(crate) const NOBODY_LISTENS: &str = "No agent is waiting to go on. Tell yours to run saga go.";

pub(crate) fn nobody_listens(result: &Run) -> bool {
  matches!(result, Run::Exited { code: 0, stdout, .. } if stdout.lines().any(|line| line.starts_with("no agent is waiting")))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

  fn shown(heading: &str) -> Option<Hold> {
    offered(Some(&fixtures::polled(fixtures::AT_2, &format!("Saga: {heading}\nprompt: Review it\ncheck: file a.txt\nnext: work\n"))))
  }

  fn says(heading: &str) -> Option<String> {
    shown(heading).map(|hold| hold.label())
  }

  #[test]
  fn a_going_saga_offers_a_pause_that_says_what_finishes_first() {
    let agent = "stopped at step 2 of 3, for the agent\nstop: check failed: exit status: 1, expected 0";
    assert_eq!(says(agent).as_deref(), Some("Pause"));
    assert_eq!(says("running step 2 of 3").as_deref(), Some("Pause"));
    for gate in ["check", "review", "build"] {
      assert_eq!(says(&format!("running step 2 of 3\nrunning: {gate}")), Some(format!("Pause after this {gate}")));
      assert_eq!(says(&format!("running step 2 of 3\nrunning: {gate} (pauses after it)")), Some(format!("Pausing after this {gate}")));
    }
  }

  #[test]
  fn a_paused_saga_offers_resume_and_one_that_waits_for_the_user_nothing() {
    assert_eq!(shown("paused at step 2 of 3"), Some(Hold::Resume));
    assert_eq!(shown("stopped at step 2 of 3, for the user\nstop: sign-off: look at it"), None);
    assert_eq!(offered(None), None);
  }

  #[test]
  fn each_press_runs_its_own_command_and_only_resume_carries_on() {
    let gate = || String::from("check");
    assert_eq!(Hold::Pause(Some(gate())).command("plan"), ["pause", "--saga", "plan"]);
    assert_eq!(Hold::Pausing(gate()).command("plan"), ["resume", "--saga", "plan"]);
    assert_eq!(Hold::Resume.command("plan"), ["resume", "--saga", "plan"]);
    assert_eq!(Hold::Again(7).command("plan"), ["go", "--saga", "plan"]);
    assert_eq!([Hold::Pause(None), Hold::Pausing(gate()), Hold::Resume].map(|hold| hold.carries_on()), [false, false, true]);
  }

  #[test]
  fn a_resume_nobody_waits_for_is_told_apart() {
    let ran = |code, stdout: &str| Run::Exited {
      code,
      stdout: String::from(stdout),
      stderr: String::new(),
    };
    assert!(nobody_listens(&ran(0, "Plan: goes on from step 2 of 3\nno agent is waiting to go on: tell yours to run saga go\n")));
    assert!(!nobody_listens(&ran(0, "Plan: goes on from step 2 of 3\n")));
    assert!(!nobody_listens(&Run::NotFound));
  }
}

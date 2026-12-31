use saga_format::status::{Report, Saga, State};
use std::fs;
use std::path::Path;

const STARTER: &str = include_str!("../../../../library/rules.toml");

// Saga starts nothing without its rules, so a test whose own config is about something else gets the first ones.
pub fn rules(root: &Path) {
  let config = root.join("config-home/saga/config.toml");
  let text = if config.exists() { fs::read_to_string(&config).unwrap() } else { String::new() };
  if text.contains("rules") {
    return;
  }
  fs::create_dir_all(config.parent().unwrap()).unwrap();
  let (_, rules) = STARTER.split_once("[saga.rules]").unwrap();
  fs::write(config, format!("{}\n[saga.rules]{}", text, rules)).unwrap();
}

/// Prints everything saga knows of its sagas, which the readers below take one thing from.
pub const JSON: &[&str] = &["status", "--json"];

// What a reader found, or the exit code of a refusal with its reason.
pub type Found = (i32, String);

pub fn report(printed: &str) -> Report {
  serde_json::from_str(printed.lines().next().unwrap_or_default()).unwrap_or_else(|error| panic!("{}: {}", error, printed))
}

pub fn one(report: &Report) -> &Saga {
  let [saga] = report.sagas.as_slice() else { panic!("{} sagas", report.sagas.len()) };
  saga
}

pub fn found(lines: impl Iterator<Item = String>) -> Found {
  (0, lines.map(|line| line + "\n").collect())
}

// Each saga with its state and its run.
pub fn list(report: &Report) -> Found {
  let word = |state: State| match state {
    State::Running => "running",
    State::Agent => "agent",
    State::User => "user",
    State::Paused => "paused",
    State::Complete => "complete",
  };
  found(report.sagas.iter().map(|saga| format!("{} {} run {}", saga.name, word(saga.state), saga.run)))
}

pub fn features(report: &Report) -> Found {
  let Some(on) = report.features else { return (2, format!("{}\n", report.error.as_deref().unwrap_or_default())) };
  let named = [("approve_for_me", on.approve_for_me), ("builder", on.builder), ("sidebar", on.sidebar), ("sound", on.sound)];
  found(named.into_iter().map(|(name, on)| format!("{} {}", name, if on { "on" } else { "off" })))
}

pub fn worked(report: &Report) -> Found {
  if let Some(error) = &report.error {
    return (2, format!("{}\n", error));
  }
  found(report.sagas.iter().filter_map(|saga| saga.worked.map(|worked| format!("{} worked {} until {}", saga.name, worked.at, worked.until))))
}

// What each agent used in each round of a step: the step, the round, the agent, its new and cached tokens and its model.
pub fn tokens(report: &Report) -> Found {
  let steps = one(report).chapters.iter().flat_map(|chapter| &chapter.steps);
  let used = steps.flat_map(|step| step.agents.iter().map(move |used| (step.number, used)));
  found(used.map(|(step, used)| format!("{} {} {} {} {} {}", step, used.round, used.agent, used.new, used.cached, used.model.as_deref().unwrap_or("unknown"))))
}

// The log of the agent that ran last, or of a step: who it is, how it stands, and all it printed.
pub fn log(step: Option<usize>) -> impl Fn(&Report) -> Found {
  move |report| {
    let saga = one(report);
    let log = match step {
      Some(step) => saga.chapters.iter().flat_map(|chapter| &chapter.steps).find(|found| found.number == step).unwrap().log.as_ref(),
      None => saga.log.as_ref(),
    };
    let Some(log) = log else { return (0, String::new()) };
    let text = fs::read_to_string(&log.path).unwrap();
    let (_, printed) = text.split_once('\n').unwrap();
    let stands = match log.ended {
      Some(ended) => format!("ended {} {} {}", log.started, ended, log.outcome.as_deref().unwrap_or_default()),
      None => format!("running {}", log.started),
    };
    (0, format!("{}\n{}\n{}", log.agent, stands.trim_end(), printed))
  }
}

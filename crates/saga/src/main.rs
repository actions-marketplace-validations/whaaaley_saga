use crate::commands::{accept, costs, go, init, issues, pause, registry, remind, report, scores, start, status, watch, window};
use crate::format::lint;
use crate::gates::{end, restore};
use crate::output::texts::IN_CHECK;
use crate::output::warn::WARNINGS;
use crate::output::wording::Said;
use crate::output::{print, warn};
use crate::requests::question;
use crate::state::store;
use std::process::exit;

macro_rules! println {
  () => {
    { $crate::output::print::write(format_args!("\n")); }
  };
  ($($arg:tt)*) => {
    { $crate::output::print::write(format_args!("{}\n", format_args!($($arg)*))); }
  };
}

macro_rules! print {
  ($($arg:tt)*) => {
    { $crate::output::print::write(format_args!($($arg)*)); }
  };
}

mod commands {
  pub(crate) mod accept;
  pub(crate) mod costs;
  pub(crate) mod edit;
  pub(crate) mod go;
  pub(crate) mod hook;
  pub(crate) mod init;
  pub(crate) mod issues;
  pub(crate) mod pause;
  pub(crate) mod registry;
  pub(crate) mod remind;
  pub(crate) mod report;
  pub(crate) mod scores;
  pub(crate) mod start;
  pub(crate) mod status;
  pub(crate) mod watch;
  pub(crate) mod window;
  pub(crate) mod worked;
}
mod config;
mod features;
mod format {
  pub(crate) mod ids;
  pub(crate) mod include;
  pub(crate) mod lint;
  pub(crate) use saga_format::projects;
  pub(crate) mod saga;
  pub(crate) use saga_format::version;
}
mod rules;
mod requests {
  pub(crate) mod pin;
  pub(crate) mod question;
  pub(crate) mod request;
}
mod gates {
  pub(crate) mod after;
  pub(crate) mod attempt;
  pub(crate) mod build;
  pub(crate) mod changes;
  pub(crate) mod check;
  pub(crate) mod drive;
  pub(crate) mod end;
  pub(crate) mod findings;
  pub(crate) mod keys;
  pub(crate) mod outcome;
  pub(crate) mod placeholders;
  pub(crate) mod points;
  pub(crate) mod restore;
  pub(crate) mod review;
  pub(crate) mod router;
}
#[cfg(test)]
mod machine_cases_test;
mod output {
  pub(crate) mod message;
  pub(crate) mod print;
  pub(crate) mod texts;
  pub(crate) mod warn;
  pub(crate) mod wording;
}
mod progression {
  mod answers;
  mod editing;
  pub(crate) mod machine;
  mod moving;
  mod next;
  mod passing;
  pub(crate) mod point;
  mod progress;
  pub(crate) mod run;
  pub(crate) mod session;
  pub(crate) mod types;
}
mod state {
  pub(crate) mod agents;
  pub(crate) mod history;
  pub(crate) mod owners;
  pub(crate) mod runners;
  pub(crate) mod signed;
  pub(crate) mod store;
}

const FORMS: [&str; 19] = [
  "--version",
  "init",
  "lint <saga>",
  "start [--force] [--session <id>] <saga>",
  "go [--saga <name>] [--session <id>]",
  "pause [--saga <name>] [--after <chapter>|none]",
  "resume [--saga <name>]",
  "accept [--id <id>]",
  "reject [--id <id>] <reason>",
  "status [--saga <name>] [--session <id>]",
  "status [--saga <name>] --steps",
  "status [--saga <name>] --json",
  "status [--saga <name>] --costs",
  "status --scores",
  "end --reason <text> <name>",
  "restore <name>",
  "issues",
  "remind [--session <id>]",
  "window",
];

fn usage() -> String {
  format!("usage: saga {}", FORMS.join(" | "))
}

type Outcome = anyhow::Result<i32>;

fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  let words: Vec<&str> = args.iter().map(|arg| arg.as_str()).collect();
  if matches!(words.as_slice(), ["--version"] | ["-v"]) {
    println!("saga {}", saga_format::version::build_version(option_env!("SAGA_VERSION")));
    return;
  }

  if matches!(words.as_slice(), ["help"] | ["--help"] | [_, "--help"]) {
    println!("usage:\n  saga {}", FORMS.join("\n  saga "));
    return;
  }

  let is_window = matches!(words.as_slice(), ["window" | "watch"]);
  let is_lint = matches!(words.as_slice(), ["lint", ..]);
  let is_read = is_window || (matches!(words.as_slice(), ["status", ..]) && words.iter().any(|word| word.starts_with("--") && !matches!(*word, "--saga" | "--session")));
  let outcome = match words.as_slice() {
    ["window"] => window::window(),
    ["watch"] => watch::watch(),
    ["after-run", name, step, key, command, line] => gates::after::run(name, step, key, command, line),
    ["review-timer", output, deadline, group, start] => gates::review::timer(output, deadline, group, start),
    ["init"] if std::env::var_os("SAGA_CHECK").is_some() => Err(anyhow::Error::msg(IN_CHECK)),
    ["init"] => init::init(),
    ["init", ..] => Err(anyhow::Error::msg(usage())),
    ["lint", saga] => lint::lint(saga),
    ["lint", ..] => Err(anyhow::Error::msg(usage())),
    _ => run(words),
  };

  let code = match outcome {
    Ok(code) => code,
    Err(error) => {
      eprintln!("saga: {:#}", error);
      if !is_read {
        for line in print::hint_lines(Said::Refused) {
          eprintln!("{}", line);
        }
      }
      2
    }
  };
  let found_saga = !is_window && !is_lint && store::started().is_ok_and(|names| !names.is_empty());
  if found_saga && let Err(problem) = registry::enroll() {
    warn::warn(format!("{:#}", problem));
  }
  for problem in WARNINGS.lock().map(|warnings| warnings.clone()).unwrap_or_default() {
    eprintln!("warning: {}", problem.replace('\n', " "));
  }
  exit(code);
}

/// A flag of `saga reject`, which is no reason.
fn is_flag(word: &str) -> bool {
  ["--id", "--note", "--no-reason"].contains(&word)
}

fn run(words: Vec<&str>) -> Outcome {
  let takes_saga = matches!(words.as_slice(), ["status" | "go" | "pause" | "resume", ..]);
  let flag = words.iter().position(|word| *word == "--saga").filter(|at| takes_saga && at + 1 < words.len());
  let (chosen, words) = match flag {
    Some(at) => (Some(String::from(words[at + 1])), [&words[..at], &words[at + 2..]].concat()),
    None => (None, words),
  };
  let is_write = !matches!(words.as_slice(), ["status", ..]);
  if is_write && std::env::var_os("SAGA_CHECK").is_some() {
    return Err(anyhow::Error::msg(IN_CHECK));
  }
  let outcome = route(&words, chosen);
  if is_write {
    question::file_all_locked();
  }
  outcome
}

fn route(words: &[&str], chosen: Option<String>) -> Outcome {
  let bare = chosen.is_none();
  match words {
    ["start", "--force", saga] if bare => start::start(saga, true, None),
    ["start", saga] if bare => start::start(saga, false, None),
    ["start", "--force", "--session", session, saga] if bare => start::start(saga, true, Some(state::owners::checked(session)?)),
    ["start", "--session", session, saga] if bare => start::start(saga, false, Some(state::owners::checked(session)?)),
    ["go"] => go::go(chosen),
    ["go", "--session", session] => match chosen {
      Some(name) => go::take(&name, state::owners::checked(session)?),
      None => go::go_session(state::owners::checked(session)?),
    },
    ["pause"] => pause::pause(chosen),
    ["pause", "--after", chapter] => pause::after(chosen, chapter),
    ["resume"] => pause::resume(chosen),
    ["accept"] if bare => accept::accept(None),
    ["accept", "--id", id] if bare => accept::accept(Some(id)),
    ["reject"] if bare => accept::reject(None, ""),
    ["reject", "--id", id] if bare => accept::reject(Some(id), ""),
    ["reject", "--id", id, "--no-reason"] if bare && !is_flag(id) => accept::reject_without_reason(id),
    ["reject", "--id", id, "--note", reason] if bare => accept::note(id, reason),
    ["reject", "--id", id, reason] if bare && !is_flag(reason) => accept::reject(Some(id), reason),
    ["reject", reason] if bare && !is_flag(reason) => accept::reject(None, reason),
    ["status"] => status::status(chosen, status::View::Blocks),
    ["status", "--session", session] if bare => status::session(state::owners::checked(session)?),
    ["status", "--json"] => report::print(chosen),
    ["status", "--steps"] => status::status(chosen, status::View::Steps),
    ["status", "--costs"] => chosen.map_or_else(costs::everything, |name| costs::saga(&name)),
    ["status", "--scores"] if bare => scores::scores(),
    ["issues"] if bare => issues::issues(),
    ["remind"] if bare => remind::remind(),
    ["remind", "--session", session] if bare => remind::paused(state::owners::checked(session)?),
    ["restore", name] if bare => restore::restore(name, None),
    ["restore", "--run", run, name] if bare => restore::restore(name, Some(run)),
    ["end", flags @ ..] => end::end_flags(chosen, flags).map_or_else(|| Err(anyhow::Error::msg(usage())), end::end_saga),
    _ => Err(anyhow::Error::msg(usage())),
  }
}

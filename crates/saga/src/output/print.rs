use crate::features;
use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::{outcome, router};
use crate::output::message::{self, Block, Guide, Message};
use crate::output::wording::{Said, Wording};
use crate::progression::machine::{self, Decision, Stop};
use crate::progression::point;
use crate::progression::types::{Judged, Refused, Reply, State, Stopped};
use crate::requests::question::{self, Question};
use crate::rules::Rules;
use crate::state::store;
use lib::local_time::Moment;
use std::fmt::Arguments;
use std::io;
use std::io::ErrorKind;

pub(crate) fn write(text: Arguments) -> bool {
  write_to(io::stdout(), "stdout", text)
}

pub(crate) fn write_wake(text: Arguments) -> bool {
  write_to(io::stderr(), "stderr", text)
}

fn write_to(mut stream: impl io::Write, name: &str, text: Arguments) -> bool {
  match stream.write_fmt(text) {
    Ok(()) => true,
    Err(error) if error.kind() == ErrorKind::BrokenPipe => false,
    Err(error) => panic!("failed printing to {}: {}", name, error),
  }
}

pub(crate) struct Shown<'a> {
  pub(crate) name: &'a str,
  pub(crate) saga: &'a Saga,
  pub(crate) state: &'a State,
}

pub(crate) struct Seen {
  pub(crate) decision: Decision,
  pub(crate) question: Option<Question>,
}

impl Shown<'_> {
  pub(crate) fn seen(&self) -> Seen {
    Seen {
      decision: question::decision(self.saga, self.state),
      question: question::of(self.name, self.saga, self.state),
    }
  }

  fn chapter(&self) -> Option<&Chapter> {
    self.state.active.as_ref().and_then(|_| self.saga.chapter.get(self.state.at(self.saga)))
  }

  fn working(&self) -> Option<&Chapter> {
    let chapter = self.chapter()?;
    self.state.fixing().map_or(Some(chapter), |index| chapter.steps.get(index))
  }

  pub(crate) fn place(&self) -> String {
    let total = self.saga.chapter.len();
    let step = self.state.active.as_ref().map_or(total, |_| self.state.at(self.saga) + 1);
    let fixes = self.chapter().map_or(0, |chapter| chapter.steps.len());
    let fix = self.state.fixing().map_or_else(String::new, |index| format!(", fix {} of {}", index + 1, fixes));
    let round = if self.state.rejected() > 0 { format!(", round {}", self.state.rejected() + 1) } else { String::new() };
    format!("step {} of {}{}{}", step, total, fix, round)
  }

  fn first(&self, decision: &Decision) -> String {
    let words = match decision {
      Decision::Stop(Stop::Complete) => String::from("complete"),
      Decision::Stop(Stop::Held) => format!("stopped by the user at {}", self.place()),
      Decision::Stop(Stop::Paused) => format!("paused at {}", self.place()),
      Decision::Stop(Stop::Asks) => format!("stopped at {}, for the user", self.place()),
      Decision::Stop(Stop::Until(_)) => format!("waiting at {}", self.place()),
      Decision::Stop(_) => format!("stopped at {}, for the agent", self.place()),
      Decision::Ready(_) | Decision::InFlight => format!("running {}", self.place()),
    };
    format!("{}: {}", self.saga.name, words)
  }

  fn asks_when(&self) -> bool {
    machine::pending(self.saga, self.state).is_some()
  }

  fn builds(&self) -> anyhow::Result<bool> {
    Ok(matches!(self.working().map(|working| &working.check), Some(Check::Build { .. })) && features::enabled(features::BUILDER)?)
  }

  pub(crate) fn stop_words(&self, seen: &Seen) -> anyhow::Result<Option<String>> {
    let Decision::Stop(stop) = &seen.decision else { return Ok(None) };
    Ok(match stop {
      Stop::Failed(why) => {
        let gate = match self.asks_when() {
          true => "when",
          false if self.builds()? => "build",
          false => "check",
        };
        Some(format!("{} failed: {}", gate, why.lines().next().unwrap_or_default()))
      }
      Stop::Unmet(problem) => Some(problem.clone()),
      Stop::Rejected { by_user: true } => Some(String::from("rejected by the user")),
      Stop::Rejected { by_user: false } => Some(String::from("review rejected")),
      Stop::Stuck(why) => Some(format!("stuck: {}", self.stuck(why))),
      Stop::Asks => seen.question.as_ref().map(|question| format!("sign-off: {}", question.title)),
      Stop::Until(at) => Some(format!("waits until {}", Moment::at(*at).written())),
      Stop::Held | Stop::Paused | Stop::Complete => None,
    })
  }

  fn stuck(&self, why: &str) -> String {
    match self.state.stopped() {
      Some(Stopped::Capped { .. }) => question::failed_times(self.state.failures(), why),
      _ => why.replace('\n', " "),
    }
  }

  pub(crate) fn refused(&self, seen: &Seen) -> Option<&Refused> {
    self.state.refused.as_ref().filter(|_| seen.decision == Decision::Stop(Stop::Rejected { by_user: true }))
  }

  /// The stop as the toml names it.
  fn said(&self, decision: &Decision) -> Said {
    let gate = self.chapter().map(|chapter| (&chapter.check, chapter.by_user));
    let by_review = Decision::Stop(Stop::Rejected { by_user: false });
    match decision {
      Decision::InFlight => Said::Running,
      Decision::Ready(_) => Said::Ready,
      Decision::Stop(Stop::Complete) => Said::Complete,
      Decision::Stop(Stop::Held) => Said::StoppedByTheUser,
      Decision::Stop(Stop::Paused) => Said::Paused,
      Decision::Stop(Stop::Asks) => Said::AsksTheUser,
      Decision::Stop(Stop::Until(_)) => Said::WaitsUntil,
      Decision::Stop(Stop::Stuck(_)) => Said::Stuck,
      Decision::Stop(Stop::Unmet(_)) => Said::Needs,
      Decision::Stop(Stop::Failed(_)) if self.asks_when() => Said::WhenFailed,
      Decision::Stop(Stop::Failed(_)) if self.state.fixing().is_some() => Said::FixFailed,
      Decision::Stop(Stop::Rejected { .. }) if self.state.fixing().is_some() => Said::Fix,
      Decision::Stop(Stop::Failed(_) | Stop::Rejected { .. }) => match gate {
        Some((_, true)) if *decision != by_review => Said::UserRejected,
        Some((Check::Verdict { .. }, _)) => Said::ReviewRejected,
        _ => Said::CheckFailed,
      },
    }
  }

  /// What the step itself says comes next. Only a stop the agent works on has it.
  fn own_next(&self, said: Said) -> Option<Wording> {
    match said {
      Said::CheckFailed | Said::FixFailed => self.written(false),
      Said::ReviewRejected | Said::Fix | Said::UserRejected => self.written(true),
      _ => None,
    }
  }

  fn written(&self, rejected: bool) -> Option<Wording> {
    let chapter = self.chapter()?;
    let own = self.working()?.texts.next.clone();
    let dirty = chapter.texts.next_dirty.clone();
    let reviews = matches!(chapter.check, Check::Verdict { .. }) && !chapter.by_user;
    match (reviews, self.state.fixing()) {
      (true, None) => dirty,
      (true, Some(_)) => own.or(dirty.filter(|_| rejected)),
      _ => own,
    }
  }

  pub(crate) fn block(&self, seen: &Seen) -> anyhow::Result<Block> {
    let running = self.state.running().as_ref().map(|attempt| {
      let after = match (self.state.held.is_some(), self.state.paused) {
        (true, _) => " (stops after it, by the user)",
        (false, true) => " (pauses after it)",
        (false, false) => "",
      };
      format!("{}{}", outcome::gate_word(attempt.gate), after)
    });
    let working = self.working();
    let findings = self.state.findings().iter().enumerate().filter(|(_, finding)| !finding.answered);
    let open = self.state.findings().iter().any(|finding| !finding.answered);
    let judged = self.state.active.as_ref().filter(|_| open).map(|active| &active.judged);
    let complete = seen.decision == Decision::Stop(Stop::Complete);
    let guide = (!complete).then(|| self.guide(&seen.decision)).transpose()?;
    Ok(Block {
      first: self.first(&seen.decision),
      running,
      stop: self.stop_words(seen)?,
      id: seen.question.as_ref().map(|question| question.id.clone()),
      detail: seen.question.iter().flat_map(|question| question.detail.lines()).map(String::from).collect(),
      meanwhile: self.meanwhile(),
      pause_point: self.pause_point(),
      prompt: working.map(|chapter| chapter.prompt.clone()),
      check: working.map(|chapter| router::describe(&chapter.check, chapter.by_user)),
      findings: findings.map(|(index, finding)| (index + 1, finding.text.clone())).collect(),
      skipped: judged.and_then(Judged::counted),
      guide,
      ..Block::default()
    })
  }

  fn pause_point(&self) -> Option<String> {
    let point = point::standing(self.saga, self.state.point.as_ref()?)?;
    Some(format!("after chapter {}, step {}", point.chapter, point.step))
  }

  fn meanwhile(&self) -> Option<String> {
    let aside = self.state.aside.as_ref()?;
    let step = machine::aside_step(self.saga, &aside.active);
    Some(match &aside.reply {
      Some(Reply::Accepted) => format!("step {} was accepted, taken up once this chapter ends", step),
      Some(Reply::Rejected { .. }) => format!("step {} was rejected, taken up once this chapter ends", step),
      None => {
        let question = question::aside(self.name, self.saga, self.state)?;
        format!("step {} waits for the user: {} ({})", step, question.title, question.id)
      }
    })
  }

  fn guide(&self, decision: &Decision) -> anyhow::Result<Guide> {
    let name = shell_quoted(self.name);
    let go = if store::started()?.len() > 1 { format!("saga go --saga {}", name) } else { String::from("saga go") };
    let said = self.said(decision);
    Ok(Guide::of(said, &[("go", &go), ("name", &name)], self.own_next(said).as_ref()))
  }

  pub(crate) fn left(&self, seen: &Seen, (passes, wakes): (Vec<String>, bool), rules: &Rules) -> anyhow::Result<Block> {
    let output = match &seen.decision {
      Decision::Stop(Stop::Failed(why)) => rules.shown_lines.last(&why.lines().skip(1).collect::<Vec<&str>>()).iter().map(|line| String::from(*line)).collect(),
      _ => Vec::new(),
    };
    let block = self.block(seen)?;
    let guide = match block.guide {
      None if wakes || !passes.is_empty() => Some(self.guide(&seen.decision)?),
      guide => guide,
    };
    Ok(Block {
      passes,
      output,
      unlogged: self.asks_when(),
      guide,
      ..block
    })
  }
}

pub(crate) fn print_block(block: Block) -> bool {
  message::print(&Message::Block(Box::new(block)))
}

pub(crate) fn print_answered(name: &str, saga: &Saga, state: &State) -> anyhow::Result<()> {
  let shown = Shown { name, saga, state };
  let seen = shown.seen();
  let block = shown.block(&seen)?;
  let guide = Some(shown.guide(&seen.decision)?);
  print_block(Block { guide, ..block });
  Ok(())
}

pub(crate) fn hint_lines(said: Said) -> Vec<String> {
  message::render(&Message::Hint(Guide::of(said, &[("go", "saga go")], None)))
}

pub(crate) fn print_lines(lines: Vec<String>) {
  for line in lines {
    println!("{}", line);
  }
}

pub(crate) fn shell_quoted(name: &str) -> String {
  let safe = name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-' || letter == '_' || letter == '.');
  if safe {
    return String::from(name);
  }
  format!("'{}'", name.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  #[should_panic(expected = "failed printing to stderr: ")]
  fn a_wake_that_cannot_be_written_is_never_lost_in_silence() {
    write_to(std::fs::File::open("/dev/null").unwrap(), "stderr", format_args!("woken\n"));
  }
}

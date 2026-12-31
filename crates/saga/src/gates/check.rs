use crate::gates::outcome::Answer;
use crate::rules::Rules;
use crate::state::agents::Log;
use crate::state::store;
use anyhow::Context;
use std::ffi::OsStr;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};

pub(crate) const RELEASE: &[u8] = b"go\n";

pub(crate) const OUTPUT_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

pub(crate) fn launch(run: &str, checkpoint: &str) -> anyhow::Result<Child> {
  let checkpoint = std::path::absolute(checkpoint).unwrap_or_else(|_| Path::new(checkpoint).to_path_buf());
  let mut command = lib::spawn::command(run, lib::spawn::Start::ReleasedWithNoInput, &[("SAGA_CHECK", OsStr::new("1")), ("SAGA_STATE", checkpoint.as_os_str())]);
  command.stdout(Stdio::piped()).stderr(Stdio::piped());
  command.spawn().with_context(|| format!("could not start the runner for `{}`", run))
}

pub(crate) fn discard(mut launched: Child) {
  lib::process::stop_group(launched.id());
  let _ = launched.wait();
}

pub(crate) const EXPECTED: &str = ", expected 0";

pub(crate) type Printed = Arc<Mutex<Vec<u8>>>;

pub(crate) fn take(printed: &Printed) -> String {
  let bytes = printed.lock().map(|mut bytes| std::mem::take(&mut *bytes)).unwrap_or_default();
  String::from_utf8_lossy(&bytes).into_owned()
}

fn with_output(why: String, printed: &str, rules: &Rules) -> String {
  let lines: Vec<&str> = printed.lines().map(str::trim_end).collect();
  let last = rules.shown_lines.last(&lines);
  std::iter::once(why.as_str()).chain(last.iter().copied()).collect::<Vec<_>>().join("\n")
}

pub(crate) fn run_runner(launched: Child, run: &str, log: &Log, rules: &Rules) -> Answer {
  let shown = Printed::default();
  match run_held((launched, run), log, &shown, rules) {
    Answer::Reject(why) => Answer::Reject(with_output(why, &take(&shown), rules)),
    answer => answer,
  }
}

fn run_held((mut launched, run): (Child, &str), log: &Log, shown: &Printed, rules: &Rules) -> Answer {
  let mut lines = run.lines();
  log.note(&format!("tool: {}", lines.next().unwrap_or_default()));
  for line in lines {
    log.note(&format!("tool+ {}", line));
  }
  let ended = ran(&mut launched, log, (shown, shown), rules);
  if let Ok(Some(status)) = &ended
    && !status.success()
  {
    log.note(&format!("tool exit {}", status.code().map_or_else(|| String::from("signal"), |code| code.to_string())));
  }
  judged(run, ended)
}

type Ended = std::io::Result<Option<std::process::ExitStatus>>;

fn judged(run: &str, ended: Ended) -> Answer {
  match ended {
    Ok(Some(status)) if status.success() => Answer::Approve,
    Ok(Some(status)) => Answer::Reject(exited(status)),
    Ok(None) => Answer::Reject(String::from("check timed out")),
    Err(error) => Answer::Reject(unwaited(run, &error)),
  }
}

fn unwaited(run: &str, error: &std::io::Error) -> String {
  format!("could not wait for `{}`: {}", run, error)
}

fn ran(child: &mut Child, log: &Log, (out, err): (&Printed, &Printed), rules: &Rules) -> Ended {
  use std::io::Write;
  let output = child.stdout.take().map(|stream| log.follow_tool(stream, Some(Arc::clone(out))));
  let error_output = child.stderr.take().map(|stream| log.follow_tool(stream, Some(Arc::clone(err))));
  let _ = child.stdin.take().map(|mut released| released.write_all(RELEASE));
  let waited = lib::spawn::wait(child, rules.check_limit.time(), std::time::Duration::from_millis(20))?;
  log.used(waited.used);
  lib::spawn::drain(output.into_iter().chain(error_output).collect(), OUTPUT_GRACE);
  Ok(waited.exit)
}

fn exited(status: std::process::ExitStatus) -> String {
  format!("{}{}", status, EXPECTED)
}

pub(crate) fn ask(mut launched: Child, run: &str, rules: &Rules) -> Answer {
  let (printed, errors) = (Printed::default(), Printed::default());
  let ended = ran(&mut launched, &Log::none(), (&printed, &errors), rules);
  asked(run, ended, (&take(&printed), &take(&errors)), rules)
}

fn asked(run: &str, ended: Ended, (printed, errors): (&str, &str), rules: &Rules) -> Answer {
  let why = match ended {
    Ok(Some(status)) if status.success() => return if printed.trim().is_empty() { Answer::Nothing } else { Answer::Approve },
    Ok(Some(status)) => format!("`{}` exited with {}", run, exited(status)),
    Ok(None) => String::from("timed out"),
    Err(error) => unwaited(run, &error),
  };
  let shown: Vec<&str> = printed.lines().chain(errors.lines()).collect();
  Answer::Reject(with_output(why, &shown.join("\n"), rules))
}

pub(crate) fn check_run(name: &str, run: Option<&str>) -> anyhow::Result<()> {
  let Some(run) = run else { return Ok(()) };
  if store::read_state(name)?.run.to_string() == run {
    return Ok(());
  }
  Err(anyhow::anyhow!("{} was restarted since run {}; it acts on no other run", name, run))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::rules::first::rules;

  #[test]
  fn a_discarded_check_is_stopped_before_its_command_runs() {
    let marker = std::env::temp_dir().join(format!("check-discarded-{}", std::process::id()));
    let launched = launch(&format!("touch '{}'", marker.display()), "checkpoint").unwrap();
    let started = lib::process::identity(launched.id()).unwrap();

    discard(launched);

    assert!(!lib::process::alive(&started));
    assert!(!marker.exists());
  }

  #[test]
  fn a_failure_keeps_its_reason_first_and_the_last_lines_printed() {
    let printed: Vec<String> = (1..=45).map(|line| format!("line {}", line)).collect();

    let kept = with_output(String::from("exit 101"), &printed.join("\n"), &rules());
    let lines: Vec<&str> = kept.lines().collect();

    assert_eq!((lines.len(), lines[0], lines[1], lines[40]), (41, "exit 101", "line 6", "line 45"));
    assert_eq!(with_output(String::from("exit 1"), "", &rules()), "exit 1");
  }

  #[test]
  fn a_run_past_its_time_or_that_cannot_be_waited_for_fails_a_check_and_a_when() {
    let lost = || Err(std::io::Error::other("no such process"));
    let why = |answer: Answer| {
      let Answer::Reject(why) = answer else { return String::new() };
      why
    };

    assert_eq!([Ok(None), lost()].map(|ended| why(judged("make", ended))), ["check timed out", "could not wait for `make`: no such process"]);
    assert_eq!(
      [Ok(None), lost()].map(|ended| why(asked("make", ended, ("a", "b\n"), &rules()))),
      ["timed out\na\nb", "could not wait for `make`: no such process\na\nb"]
    );
  }
}

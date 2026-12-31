use crate::system;
use crate::tabs::Lifecycle;
pub(crate) use lib::counts::compact;
use saga_format::finding::marked;
use saga_format::status as form;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Label {
  Passed,
  Active,
  Locked,
  Waiting,
  Skipped,
}

impl Label {
  pub(crate) fn past(&self) -> bool {
    matches!(self, Label::Passed | Label::Skipped)
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct ChapterLine {
  pub(crate) label: Label,
  pub(crate) number: usize,
  pub(crate) title: String,
  pub(crate) group: Option<(usize, String, Label)>,
  pub(crate) needs: Vec<String>,
  pub(crate) began: Option<u64>,
  pub(crate) rounds: usize,
  pub(crate) steps: Vec<Step>,
  pub(crate) mark: Option<Mark>,
  pub(crate) running: bool,
  pub(crate) runs: Vec<Ran>,
  pub(crate) log: Option<form::Log>,
  pub(crate) pictures: Vec<PathBuf>,
}

/// What one agent did in one round of a step, as `saga status --json` gives it.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Ran {
  pub(crate) round: usize,
  pub(crate) agent: String,
  pub(crate) tokens: (u64, u64),
  pub(crate) model: Option<String>,
}

impl Ran {
  pub(crate) fn who(&self) -> Option<&str> {
    self.model.as_deref().or((self.agent == "reviewer").then_some("unknown reviewer"))
  }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Mark {
  Check,
  Review,
  Build,
  User,
}

pub(crate) fn mark_word(mark: Mark) -> &'static str {
  match mark {
    Mark::Check => "command gate",
    Mark::Review => "agent review gate",
    Mark::Build => "agent builder gate",
    Mark::User => "user gate",
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum StepLabel {
  Done,
  Active,
  Locked,
  Open,
  Answered,
  Round,
  Stopped,
  Skipped,
  Reason,
  Stuck,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Step {
  pub(crate) label: StepLabel,
  pub(crate) title: String,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Status {
  pub(crate) name: String,
  pub(crate) runs: Option<String>,
  pub(crate) chapters: Vec<ChapterLine>,
  pub(crate) kinds: Vec<(usize, (String, String))>,
  pub(crate) pauses: Option<usize>,
  pub(crate) log: Option<form::Log>,
}

#[derive(Debug, PartialEq, Default, Clone)]
pub(crate) struct Current {
  pub(crate) printed: String,
  pub(crate) state: Lifecycle,
  pub(crate) number: Option<usize>,
  pub(crate) round: usize,
  pub(crate) running: Option<String>,
  pub(crate) stop: Option<String>,
  pub(crate) question: Option<String>,
  pub(crate) meanwhile: Option<String>,
  pub(crate) detail: Vec<String>,
  pub(crate) prompt: String,
  pub(crate) check: String,
  pub(crate) open: Vec<String>,
  pub(crate) next: String,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Run {
  Exited { code: i32, stdout: String, stderr: String },
  Failed(String),
  NotFound,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum View {
  NotFound,
  NoSaga,
  Refused(String),
  Saga { status: Arc<Status>, current: Option<Box<Current>>, state: Lifecycle },
}

#[cfg(unix)]
pub(crate) fn candidates(executable: &Path) -> Vec<PathBuf> {
  let mut found = Vec::new();
  if let Some(folder) = executable.parent() {
    found.push(folder.join("saga"));
  }
  found.push(PathBuf::from("saga"));
  found
}

pub(crate) fn run(sagas: &[PathBuf], project: &Path, args: &[String]) -> Run {
  run_with_input(sagas, project, args, None)
}

pub(crate) fn run_with_input(sagas: &[PathBuf], project: &Path, args: &[String], input: Option<String>) -> Run {
  run_into(sagas, project, args, (input, None), Stdio::piped)
}

/// Lets the run of a saga that the window shows go on, without its printed lines, so it outlives a window that closes meanwhile.
pub(crate) fn go_on(sagas: &[PathBuf], project: &Path, saga: &str, run: u64) -> Run {
  run_into(sagas, project, &go(saga), (None, Some(run)), Stdio::null)
}

fn go(saga: &str) -> Vec<String> {
  ["go", "--saga", saga].map(String::from).to_vec()
}

/// Names the run a press was about, so that saga acts on no other. WSLENV hands it on from Windows to WSL.
fn about(program: &mut Command, run: u64) {
  program.env("SAGA_RUN", run.to_string()).env("WSLENV", "SAGA_RUN");
}

fn run_into(sagas: &[PathBuf], project: &Path, args: &[String], (input, run): (Option<String>, Option<u64>), printed: fn() -> Stdio) -> Run {
  let command = args.join(" ");
  for saga in sagas {
    let Some(mut program) = system::command(saga, project) else { continue };
    run.iter().for_each(|run| about(&mut program, *run));
    let started = program.args(args).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(printed()).stderr(Stdio::piped()).spawn();
    let output = match started.and_then(|mut child| {
      if let (Some(text), Some(mut stdin)) = (&input, child.stdin.take()) {
        use std::io::Write;
        let _ = stdin.write_all(text.as_bytes());
      }
      child.wait_with_output()
    }) {
      Ok(output) if system::missing(&output) => continue,
      Ok(output) => output,
      Err(error) if error.kind() == ErrorKind::NotFound => continue,
      Err(error) => return Run::Failed(format!("cannot run {}: {}", saga.display(), error)),
    };
    let Some(code) = output.status.code() else {
      return Run::Failed(format!("{} {} ended on a signal", saga.display(), command));
    };
    return Run::Exited {
      code,
      stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
      stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    };
  }
  Run::NotFound
}

pub(crate) fn start_go(sagas: &[PathBuf], project: &Path, saga: &str, run: u64) {
  let programs = sagas.iter().filter_map(|saga| system::command(saga, project));
  let mut quiet = programs.map(|mut program| {
    about(&mut program, run);
    program.args(go(saga)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
  });
  let started = quiet.find_map(Result::ok);
  started.map(|mut child| std::thread::spawn(move || child.wait()));
}

pub(crate) fn output(run: Run) -> Result<(i32, String), View> {
  match run {
    Run::NotFound => Err(View::NotFound),
    Run::Failed(reason) => Err(View::Refused(reason)),
    Run::Exited { code: 2, stderr, .. } => Err(View::Refused(stderr.trim().to_string())),
    Run::Exited { code, stdout, .. } => Ok((code, stdout)),
  }
}

/// What `saga status --json` printed.
pub(crate) fn report(run: Run) -> Result<form::Report, View> {
  let (_, printed) = output(run)?;
  serde_json::from_str(&printed).map_err(|error| View::Refused(format!("cannot read saga status --json: {}", error)))
}

pub(crate) fn view(saga: &form::Saga) -> View {
  if let Some(error) = &saga.error {
    return View::Refused(error.clone());
  }
  View::Saga {
    status: Arc::new(status(saga)),
    current: current(saga).map(Box::new),
    state: saga.state,
  }
}

pub(crate) fn status(saga: &form::Saga) -> Status {
  let mut chapters: Vec<ChapterLine> = Vec::new();
  for chapter in &saga.chapters {
    let first = chapters.len();
    chapters.extend(chapter.steps.iter().map(|step| chapter_line(saga, step)));
    let state = chapter_state(chapters[first..].iter().map(|line| line.label.clone()));
    let Some(line) = chapters.get_mut(first) else { continue };
    line.group = chapter.number.map(|number| (number, chapter.label.clone(), state));
    line.needs = chapter.needs.clone();
    line.began = chapter.began;
  }
  let numbered = || saga.chapters.iter().filter_map(|chapter| Some((chapter.number?, chapter)));
  let kinds = numbered().filter(|(_, chapter)| !chapter.kind.is_empty());
  Status {
    name: saga.title.clone(),
    runs: saga.runs.clone(),
    chapters,
    kinds: kinds.map(|(number, chapter)| (number, (chapter.kind.clone(), chapter.color.clone()))).collect(),
    pauses: numbered().find(|(_, chapter)| chapter.pauses).map(|(number, _)| number),
    log: saga.log.clone(),
  }
}

fn chapter_line(saga: &form::Saga, step: &form::Step) -> ChapterLine {
  let stands = saga.step == step.number;
  ChapterLine {
    label: match step.state {
      form::StepState::Passed => Label::Passed,
      form::StepState::Active if stands && saga.question.is_some() => Label::Waiting,
      form::StepState::Active => Label::Active,
      form::StepState::Waiting => Label::Waiting,
      form::StepState::Skipped => Label::Skipped,
      form::StepState::Locked => Label::Locked,
    },
    number: step.number,
    title: step.title.clone(),
    group: None,
    needs: Vec::new(),
    began: None,
    rounds: step.round.max(1),
    steps: details(step, saga.stop.as_deref().filter(|_| stands)),
    mark: mark(&step.gate),
    running: stands && saga.running.as_deref().is_some_and(|running| !running.starts_with("when")),
    runs: ran(&step.agents),
    log: step.log.clone(),
    pictures: step.pictures.clone(),
  }
}

/// The lines under a step: why it was skipped, its fixes, why it is stuck, and what each earlier round found.
fn details(step: &form::Step, stop: Option<&str>) -> Vec<Step> {
  let line = |label, title: &str| Step { label, title: String::from(title) };
  let mut found: Vec<Step> = step.reason.iter().map(|reason| line(StepLabel::Reason, reason)).collect();
  found.extend(fixes(&step.fixes));
  found.extend(stop.and_then(|stop| stop.strip_prefix("stuck: ")).map(|why| line(StepLabel::Stuck, why)));
  for round in &step.rounds {
    found.push(line(StepLabel::Round, &format!("round {}{}", round.number, if round.by_user { " / user" } else { "" })));
    for (index, finding) in round.findings.iter().enumerate() {
      let label = if finding.answered { StepLabel::Answered } else { StepLabel::Open };
      found.push(line(label, &numbered(index, finding)));
    }
    for (index, skipped) in round.skipped.iter().enumerate() {
      found.push(line(StepLabel::Skipped, &format!("{}. {}: {}", index + 1, skipped.marks.before(&skipped.finding), skipped.reason)));
    }
    found.extend(fixes(&round.fixes));
  }
  found
}

fn numbered(index: usize, finding: &form::Finding) -> String {
  format!("{}. {}", index + 1, marked(finding.marks, &finding.text))
}

fn fixes(fixes: &[form::Fix]) -> impl Iterator<Item = Step> {
  fixes.iter().map(|fix| Step {
    label: match fix.state {
      form::FixState::Done => StepLabel::Done,
      form::FixState::Active => StepLabel::Active,
      form::FixState::Locked => StepLabel::Locked,
      form::FixState::Stopped => StepLabel::Stopped,
    },
    title: fix.title.clone(),
  })
}

fn ran(agents: &[form::Agent]) -> Vec<Ran> {
  let mut runs: Vec<Ran> = agents
    .iter()
    .map(|agent| Ran {
      round: agent.round,
      agent: agent.agent.clone(),
      tokens: (agent.new, agent.cached),
      model: agent.model.clone(),
    })
    .collect();
  runs.sort_by_key(|ran| ran.round);
  runs
}

fn mark(gate: &str) -> Option<Mark> {
  match gate {
    "command_succeed" => Some(Mark::Check),
    "agent_review" => Some(Mark::Review),
    "agent_build" => Some(Mark::Build),
    "user_review" => Some(Mark::User),
    _ => None,
  }
}

/// Where the saga stands, and nothing once it is complete. The question counts only while it asks for a sign-off.
pub(crate) fn current(saga: &form::Saga) -> Option<Current> {
  let signs_off = saga.stop.as_deref().is_some_and(|stop| stop.starts_with("sign-off: "));
  (saga.state != Lifecycle::Complete).then(|| Current {
    printed: saga.text.clone(),
    state: saga.state,
    number: Some(saga.step).filter(|step| *step > 0),
    round: saga.round.max(1),
    running: saga.running.clone(),
    stop: saga.stop.clone(),
    question: saga.question.clone().filter(|_| signs_off),
    meanwhile: saga.meanwhile.clone(),
    detail: saga.detail.clone(),
    prompt: saga.prompt.clone().unwrap_or_default(),
    check: saga.check.clone().unwrap_or_default(),
    open: saga.findings.iter().enumerate().map(|(index, finding)| numbered(index, finding)).collect(),
    next: saga.next.clone().unwrap_or_default(),
  })
}

pub(crate) fn chapter_state(labels: impl Iterator<Item = Label> + Clone) -> Label {
  if labels.clone().any(|label| label == Label::Waiting) {
    return Label::Waiting;
  }
  if labels.clone().all(|label| label == Label::Skipped) {
    return Label::Skipped;
  }
  if labels.clone().all(|label| label.past()) {
    return Label::Passed;
  }
  if labels.clone().any(|label| label == Label::Active) {
    return Label::Active;
  }
  Label::Locked
}

pub(crate) fn need_state(chapters: &[ChapterLine], need: &str) -> Label {
  let first = chapters.iter().position(|chapter| chapter.group.is_some()).unwrap_or(chapters.len());
  let steps = match need.strip_prefix("id:") {
    Some(_) => &chapters[..first],
    None => {
      let start = chapters.iter().position(|chapter| chapter.group.as_ref().is_some_and(|(number, _, _)| need.parse() == Ok(*number))).unwrap_or(chapters.len());
      let end = chapters[start..].iter().skip(1).position(|chapter| chapter.group.is_some()).map_or(chapters.len(), |after| start + 1 + after);
      &chapters[start..end]
    }
  };
  if steps.iter().any(|step| step.label == Label::Waiting) {
    return Label::Waiting;
  }
  if steps.iter().all(|step| step.label.past()) {
    return Label::Passed;
  }
  Label::Locked
}

/// The step the saga stands at. One that waits for the user while the saga goes on past it is not that step.
pub(crate) fn active_place(chapters: &[ChapterLine]) -> Option<usize> {
  let first = |label: Label| chapters.iter().position(|chapter| chapter.label == label);
  first(Label::Active).or_else(|| first(Label::Waiting))
}

pub(crate) fn active_number(status: &Status, complete: bool) -> usize {
  let active = active_place(&status.chapters).map(|place| &status.chapters[place]);
  match active {
    Some(chapter) if !complete => chapter.number,
    _ => status.chapters.len() + 1,
  }
}

pub(crate) fn restarted(before: &View, after: &View) -> bool {
  let (View::Saga { status: was, .. }, View::Saga { status, .. }) = (before, after) else {
    return false;
  };
  let past = |status: &Status| status.chapters.iter().filter(|chapter| chapter.label.past()).count();
  status.name != was.name || past(status) < past(was)
}

pub(crate) fn ago(seconds: u64) -> String {
  if seconds < 60 { "just now".into() } else { format!("{} ago", span(seconds)) }
}

pub(crate) fn span(seconds: u64) -> String {
  match seconds {
    0..3600 => format!("{}m", seconds / 60),
    3600..86400 => format!("{}h", seconds / 3600),
    _ => format!("{}d", seconds / 86400),
  }
}

pub(crate) fn last_done(status: &Status) -> String {
  let last = done(status).filter_map(|steps| steps[0].group.as_ref()).last();
  last.map(|(number, label, _)| format!("{} {}", number, label)).unwrap_or_default()
}

fn done(status: &Status) -> impl Iterator<Item = &[ChapterLine]> {
  let chapters = status.chapters.chunk_by(|_, next| next.group.is_none());
  chapters.filter(|steps| chapter_state(steps.iter().map(|step| step.label.clone())) == Label::Passed)
}

pub(crate) fn chapters_done(status: &Status) -> usize {
  done(status).count()
}

pub(crate) fn passed_count(status: &Status) -> usize {
  labeled(&status.chapters, &Label::Passed)
}

pub(crate) fn labeled(chapters: &[ChapterLine], label: &Label) -> usize {
  chapters.iter().filter(|chapter| chapter.label == *label).count()
}

pub(crate) fn eyebrow(status: &Status) -> String {
  let counted = status.chapters.len() - labeled(&status.chapters, &Label::Skipped);
  format!("{} OF {} PASSED", passed_count(status), counted)
}

pub(crate) fn active_mark(status: &Status, complete: bool) -> Option<Mark> {
  let active = active_number(status, complete);
  status.chapters.iter().find(|chapter| chapter.number == active).and_then(|chapter| chapter.mark)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures::ran;
  use crate::fixtures::{AT_2, AT_3, ON_2, ON_3};
  use crate::go_to::{Move, placement, work};
  use crate::{fixtures, layout, shorthand, sign_off, tabs};
  use std::env;

  const READ: &str = r#"{"sagas": [{
    "name": "plan", "title": "CSV export", "run": "9007199254740993", "state": "agent", "runs": "each night", "step": 3, "total": 5, "round": 3,
    "stop": "stuck: which key wins", "detail": ["a line"], "prompt": "Review it\nand mend it", "check": "agent review",
    "findings": [{"text": "too vague", "harm": "high", "level": "likely", "answered": false}, {"text": "too: wide", "answered": false}], "next": "fix each finding", "text": "CSV export: stopped at step 3",
    "worked": {"at": 5, "until": 9},
    "chapters": [
      {"steps": [{"number": 1, "title": "Set up", "state": "passed", "gate": "command_succeed", "round": 1}]},
      {"number": 1, "label": "Build", "kind": "feature", "color": "green", "began": 100, "needs": ["id:setup"], "steps": [
        {"number": 2, "title": "Write it", "state": "skipped", "gate": "agent_build", "round": 1, "reason": "nothing from: true"},
        {"number": 3, "title": "Review it", "state": "active", "gate": "agent_review", "round": 3,
         "fixes": [{"title": "Prove it", "state": "done"}, {"title": "Fix it", "state": "active"}, {"title": "Ship it", "state": "locked"}],
         "rounds": [{"number": 1, "findings": [{"text": "one", "harm": "medium", "level": "certain", "answered": true}], "skipped": [{"finding": "odd", "harm": "low", "level": "doubtful", "reason": "not in a.rs"}], "fixes": [{"title": "Fix it", "state": "stopped"}]},
                    {"number": 2, "by_user": true, "findings": [{"text": "two", "answered": false}]}],
         "agents": [{"round": 2, "agent": "reviewer", "new": 20, "cached": 200}, {"round": 1, "agent": "reviewer", "new": 10, "cached": 100, "model": "one"}],
         "log": {"path": "/p/kept.log", "agent": "reviewer step 3: Review it", "started": 5, "ended": 9, "outcome": "rejected"}}]},
      {"number": 2, "label": "Ship", "pauses": true, "steps": [
        {"number": 4, "title": "Show it", "state": "waiting", "gate": "user_review", "round": 1, "pictures": ["/p/a.png"]},
        {"number": 5, "title": "Ship it", "state": "locked", "gate": "file", "round": 1}]}
    ],
    "inputs": ["/p/plan.toml"], "history": "/p/.saga/history/plan.log", "log": {"path": "/p/plan.log", "agent": "reviewer step 3: Review it", "started": 7}
  }]}"#;

  fn read(change: impl FnOnce(&mut form::Saga)) -> View {
    let mut report = report(fixtures::exited(0, READ)).expect("a report");
    change(&mut report.sagas[0]);
    view(&report.sagas[0])
  }

  fn status_of(view: View) -> Arc<Status> {
    let View::Saga { status, .. } = view else { panic!("{:?}", view) };
    status
  }

  #[test]
  fn a_read_saga_gives_each_step_with_its_chapter_its_gate_and_its_files() {
    let status = status_of(read(|_| {}));

    let line = |line: &ChapterLine| (line.number, line.label.clone(), line.mark, line.rounds, line.group.clone());
    let chapter = |number, label: &str, state| Some((number, String::from(label), state));
    let expected = [
      (1, Label::Passed, Some(Mark::Check), 1, None),
      (2, Label::Skipped, Some(Mark::Build), 1, chapter(1, "Build", Label::Active)),
      (3, Label::Active, Some(Mark::Review), 3, None),
      (4, Label::Waiting, Some(Mark::User), 1, chapter(2, "Ship", Label::Waiting)),
      (5, Label::Locked, None, 1, None),
    ];
    assert_eq!(status.chapters.iter().map(line).collect::<Vec<_>>(), expected);
    assert_eq!((status.name.as_str(), status.runs.as_deref(), status.pauses), ("CSV export", Some("each night"), Some(2)));
    assert_eq!(status.kinds, [(1, (String::from("feature"), String::from("green")))]);
    assert_eq!((status.chapters[1].began, status.chapters[1].needs.clone()), (Some(100), vec![String::from("id:setup")]));
    assert_eq!(status.chapters[3].pictures, [PathBuf::from("/p/a.png")]);
    let logs = [&status.log, &status.chapters[2].log].map(|log| log.as_ref().map(|log| log.path.clone()));
    assert_eq!(logs, [Some(PathBuf::from("/p/plan.log")), Some(PathBuf::from("/p/kept.log"))]);
  }

  #[test]
  fn a_read_step_lists_its_fixes_why_it_is_stuck_and_each_earlier_round() {
    let status = status_of(read(|_| {}));

    let said = |line: &ChapterLine| line.steps.iter().map(|step| (step.label.clone(), step.title.clone())).collect::<Vec<_>>();
    let expected = [
      (StepLabel::Done, "Prove it"),
      (StepLabel::Active, "Fix it"),
      (StepLabel::Locked, "Ship it"),
      (StepLabel::Stuck, "which key wins"),
      (StepLabel::Round, "round 1"),
      (StepLabel::Answered, "1. medium harm, certain: one"),
      (StepLabel::Skipped, "1. low harm, doubtful: odd: not in a.rs"),
      (StepLabel::Stopped, "Fix it"),
      (StepLabel::Round, "round 2 / user"),
      (StepLabel::Open, "1. two"),
    ];
    assert_eq!(said(&status.chapters[2]), expected.map(|(label, title)| (label, String::from(title))));
    assert_eq!(said(&status.chapters[1]), [(StepLabel::Reason, String::from("nothing from: true"))]);
    assert_eq!(status.chapters[2].runs, [ran(1, "reviewer", (10, 100), Some("one")), ran(2, "reviewer", (20, 200), None)]);
  }

  #[test]
  fn a_read_saga_tells_where_it_stands_and_its_question_only_while_it_asks_for_a_sign_off() {
    let shown = |change: fn(&mut form::Saga)| {
      let View::Saga { current, state, .. } = read(change) else { panic!("a saga") };
      (state, current)
    };
    let asks = |stop: &str| match stop {
      "sign-off" => shown(|saga| (saga.stop, saga.question) = (Some(String::from("sign-off: Show it")), Some(String::from("91b7")))),
      _ => shown(|saga| (saga.stop, saga.question) = (Some(String::from("capped")), Some(String::from("91b7")))),
    };

    let expected = Current {
      printed: String::from("CSV export: stopped at step 3"),
      state: Lifecycle::Agent,
      number: Some(3),
      round: 3,
      stop: Some(String::from("stuck: which key wins")),
      detail: vec![String::from("a line")],
      prompt: String::from("Review it\nand mend it"),
      check: String::from("agent review"),
      open: fixtures::args(&["1. high harm, likely: too vague", "2. too: wide"]),
      next: String::from("fix each finding"),
      ..Current::default()
    };
    assert_eq!(shown(|_| {}), (Lifecycle::Agent, Some(Box::new(expected))));
    assert_eq!(asks("sign-off").1.and_then(|current| current.question), Some(String::from("91b7")));
    assert_eq!(asks("capped").1.and_then(|current| current.question), None);
    assert_eq!(shown(|saga| saga.state = Lifecycle::Complete), (Lifecycle::Complete, None));
  }

  #[test]
  fn the_step_that_asks_waits_and_only_the_step_whose_gate_runs_is_running() {
    let asked = status_of(read(|saga| saga.question = Some(String::from("91b7"))));
    let running = |gate: &'static str| {
      status_of(read(move |saga| saga.running = Some(String::from(gate))))
        .chapters
        .iter()
        .filter(|line| line.running)
        .map(|line| line.number)
        .collect::<Vec<_>>()
    };

    assert_eq!(asked.chapters[2].label, Label::Waiting);
    assert_eq!([running("review"), running("when (pauses after it)")], [vec![3], vec![]]);
  }

  #[test]
  fn a_saga_that_can_not_be_read_shows_why_and_so_does_a_report_saga_refused_or_garbled() {
    let garbled = report(fixtures::exited(0, "running step 3\n"));
    let refused = report(Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: String::from("usage: saga status\n"),
    });

    assert_eq!(read(|saga| saga.error = Some(String::from("no chapter tdd"))), View::Refused(String::from("no chapter tdd")));
    assert_eq!(refused, Err(View::Refused(String::from("usage: saga status"))));
    assert!(matches!(garbled, Err(View::Refused(reason)) if reason.starts_with("cannot read saga status --json: ")));
    assert_eq!(report(Run::NotFound), Err(View::NotFound));
  }

  #[test]
  fn token_counts_read_as_thousands_and_millions() {
    let written = [999_u64, 84_000, 1_200_000, 3_100_000_000].map(compact);
    assert_eq!(written, [String::from("999"), String::from("84k"), String::from("1.2M"), String::from("3.1B")]);
  }

  #[test]
  fn only_a_reviewer_that_names_no_model_is_an_unknown_one() {
    let who = |agent: &str, model: Option<&str>| ran(1, agent, (0, 0), model).who().map(String::from);

    assert_eq!([who("reviewer", Some("m")), who("builder", Some("m"))], [(); 2].map(|()| Some(String::from("m"))));
    assert_eq!(who("reviewer", None), Some(String::from("unknown reviewer")));
    assert_eq!(who("builder", None), None);
  }

  #[test]
  fn a_chapter_with_a_step_waiting_on_the_user_waits() {
    assert_eq!(chapter_state([Label::Passed, Label::Waiting, Label::Locked].into_iter()), Label::Waiting);
  }

  #[test]
  fn a_chapter_whose_steps_all_passed_is_passed() {
    assert_eq!(chapter_state([Label::Passed, Label::Passed].into_iter()), Label::Passed);
  }

  #[test]
  fn a_chapter_with_an_active_step_is_active() {
    assert_eq!(chapter_state([Label::Passed, Label::Active, Label::Locked].into_iter()), Label::Active);
  }

  #[test]
  fn a_chapter_not_yet_started_is_locked() {
    assert_eq!(chapter_state([Label::Locked, Label::Locked].into_iter()), Label::Locked);
  }

  #[test]
  fn candidates_try_the_saga_beside_the_window_then_the_path() {
    let found = candidates(Path::new("/opt/bin/saga-window"));

    assert_eq!(found, vec![PathBuf::from("/opt/bin/saga"), PathBuf::from("saga")]);
  }

  #[test]
  fn run_reports_a_saga_that_exists_but_will_not_run() {
    let folder = env::temp_dir().join(format!("saga-window-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let saga = folder.join("saga");
    std::fs::write(&saga, "not a program").unwrap();

    let ran = run(&[saga.clone(), PathBuf::from("saga")], &folder, &[String::from("status")]);

    std::fs::remove_dir_all(&folder).unwrap();
    assert!(matches!(ran, Run::Failed(reason) if reason.starts_with("cannot run")));
  }

  #[test]
  fn a_rising_active_chapter_is_no_restart() {
    assert!(!restarted(&fixtures::polled(AT_2, ON_2), &fixtures::polled(AT_3, ON_3)));
  }

  #[test]
  fn an_unchanged_poll_is_no_restart() {
    assert!(!restarted(&fixtures::polled(AT_2, ON_2), &fixtures::polled(AT_2, ON_2)));
  }

  #[test]
  fn a_falling_active_chapter_is_a_restart() {
    assert!(restarted(&fixtures::polled(AT_3, ON_3), &fixtures::polled(AT_2, ON_2)));
  }

  #[test]
  fn a_new_saga_name_is_a_restart() {
    let other = AT_2.replacen("Saga", "Other", 1);

    assert!(restarted(&fixtures::polled(AT_2, ON_2), &fixtures::polled(&other, ON_2)));
  }

  #[test]
  fn a_refused_poll_on_either_side_is_no_restart() {
    let refused = View::Refused("no saga is started".into());

    assert!(!restarted(&fixtures::polled(AT_2, ON_2), &refused));
    assert!(!restarted(&refused, &fixtures::polled(AT_2, ON_2)));
  }

  #[test]
  fn a_complete_saga_reopened_by_a_new_chapter_is_no_restart() {
    let done = "Saga\n  passed  1. Write it\n  passed  2. Review it\ncomplete\n";

    assert!(!restarted(&fixtures::polled(done, "complete\n"), &fixtures::polled(AT_3, ON_3)));
  }

  #[test]
  fn under_a_minute_is_just_now() {
    assert_eq!(ago(59), "just now");
  }

  #[test]
  fn a_minute_reads_in_minutes() {
    assert_eq!(ago(60), "1m ago");
  }

  #[test]
  fn under_an_hour_reads_in_minutes() {
    assert_eq!(ago(3599), "59m ago");
  }

  #[test]
  fn an_hour_reads_in_hours() {
    assert_eq!(ago(3600), "1h ago");
  }

  #[test]
  fn under_a_day_reads_in_hours() {
    assert_eq!(ago(86399), "23h ago");
  }

  #[test]
  fn a_day_reads_in_days() {
    assert_eq!(ago(86400), "1d ago");
  }

  #[test]
  fn a_closed_tab_stays_closed_only_while_its_run_is_listed_or_its_project_unpolled() {
    let closed = vec![
      (fixtures::tab("/a", "same"), 5),
      (fixtures::tab("/a", "restarted"), 5),
      (fixtures::tab("/a", "dropped"), 5),
      (fixtures::tab("/b", "unpolled"), 5),
    ];
    let mut same = fixtures::listed_saga("same", false);
    same.run = 5;
    let mut restarted = fixtures::listed_saga("restarted", false);
    restarted.run = 6;
    let found = vec![(PathBuf::from("/a"), vec![same, restarted])];

    assert_eq!(layout::still_closed(&closed, &found), vec![(fixtures::tab("/a", "same"), 5), (fixtures::tab("/b", "unpolled"), 5)]);
  }

  #[test]
  fn the_eyebrow_counts_passed_of_total() {
    assert_eq!(eyebrow(&shorthand::status(AT_3)), "2 OF 3 PASSED");
  }

  #[test]
  fn the_band_keys_a_review_gate_by_its_kind_and_waits_before_any_review() {
    let current = shorthand::current(ON_2);

    let expected = vec![(String::from("agent review gate"), "waiting, the run hands it to the reviewer".to_string()), (String::from("next"), "ask".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), &[], Some(Mark::Review)), expected);
  }

  #[test]
  fn the_band_keys_a_command_gate_by_its_kind_and_names_only_its_check() {
    let current = shorthand::current(&ON_3.replace("check: file a.txt", "check: command `scripts/check lint` must pass"));

    let expected = vec![(String::from("command gate"), "`scripts/check lint` must pass".to_string()), (String::from("next"), "work".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), &[], Some(Mark::Check)), expected);
  }

  #[test]
  fn the_band_names_a_running_check_as_checking() {
    let current = shorthand::current(&ON_3.replace("prompt: ", "running: check\nprompt: "));

    let expected = vec![(String::from("command gate"), "checking: file a.txt".to_string()), (String::from("next"), "work".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), &[], Some(Mark::Check)), expected);
  }

  #[test]
  fn a_failed_listing_shows_its_failure_on_only_that_projects_tabs() {
    let mut shown = fixtures::tabs(&["one", "two"], 0);
    shown.tabs[1].project = PathBuf::from("elsewhere");

    let views = tabs::failed_views(shown.tabs.iter(), Path::new("."), &View::NotFound);

    assert_eq!(views, vec![(shown.tabs[0].clone(), View::NotFound)]);
  }

  fn worked_row(chapters: &[ChapterLine]) -> Option<usize> {
    work(chapters, &crate::list_rows::list_rows(chapters, None)).map(|work| work.row)
  }

  #[test]
  fn the_list_centers_the_last_row_of_the_active_step() {
    let chapters = [fixtures::chapter(Label::Passed, 2), fixtures::chapter(Label::Active, 3), fixtures::chapter(Label::Locked, 0)];

    assert_eq!(worked_row(&chapters), Some(6));
  }

  #[test]
  fn a_list_moves_on_a_new_active_step_jumps_on_a_restart_and_stays_otherwise() {
    let view = |status: &str| shorthand::view(status, "Plan: running step 1 of 2\n", "");
    let first = view("Plan\n  active  1. Build it\n  locked  2. Ship it\n");
    let second = view("Plan\n  passed  1. Build it\n  active  2. Ship it\n");

    let moves = [(None, &first), (Some(&first), &first), (Some(&first), &second), (Some(&second), &first)].map(|(before, after)| placement(before, after));

    assert_eq!(moves, [Some(Move::Jump), None, Some(Move::Glide), Some(Move::Jump)]);
  }

  #[test]
  fn a_saga_waiting_to_begin_centers_its_first_row() {
    let chapters = [fixtures::chapter(Label::Locked, 0), fixtures::chapter(Label::Locked, 0), fixtures::chapter(Label::Locked, 0)];

    assert_eq!(worked_row(&chapters), Some(0));
  }

  #[test]
  fn a_complete_saga_centers_its_last_row() {
    let chapters = [fixtures::chapter(Label::Passed, 3), fixtures::chapter(Label::Passed, 0)];

    assert_eq!(worked_row(&chapters), Some(4));
  }

  #[test]
  fn a_failed_button_shows_its_first_line_of_stderr() {
    let failed = Run::Exited {
      code: 1,
      stdout: String::from("ignored\n"),
      stderr: String::from("not yet: tests fail\nmore\n"),
    };

    assert_eq!(sign_off::button_failure(&failed), Some(String::from("not yet: tests fail")));
  }

  const NEEDING: &str = "Plan\n  passed  1. Set up\n  passed  2. Set up more\nchapter 1: Build\n  passed  3. Build it\n  passed  4. Test it\nchapter 2: Ship\n    needs id:setup, 1\n  passed  5. Ship it\n  active  6. Announce it\nchapter 3: Check\n  passed  7. Check it\n  active  8. Ask about it\n    stop     sign-off: Ask about it\n    asks     sign-off 1\n  locked  9. Note it\nchapter 4: Land\n    needs 3, 2\n  locked  10. Land it\n";

  #[test]
  fn a_need_on_a_chapter_whose_steps_all_passed_is_met() {
    let status = shorthand::status(NEEDING);

    assert_eq!(need_state(&status.chapters, "1"), Label::Passed);
  }

  #[test]
  fn a_need_on_a_chapter_with_a_step_waiting_on_the_user_waits() {
    let status = shorthand::status(NEEDING);

    assert_eq!(need_state(&status.chapters, "3"), Label::Waiting);
  }

  #[test]
  fn a_need_on_a_chapter_with_a_step_still_to_pass_is_locked() {
    let status = shorthand::status(NEEDING);

    assert_eq!(need_state(&status.chapters, "2"), Label::Locked);
  }

  #[test]
  fn an_id_need_is_met_once_every_step_before_the_first_chapter_passed() {
    let status = shorthand::status(NEEDING);

    assert_eq!(need_state(&status.chapters, "id:setup"), Label::Passed);
  }

  #[test]
  fn an_id_need_on_a_step_waiting_on_the_user_before_the_first_chapter_waits() {
    let status = shorthand::status("Plan\n  passed  1. Set up\n  active  2. Ask\n    stop     sign-off: Ask\n    asks     sign-off 1\nchapter 1: Build\n    needs id:setup\n  locked  3. Build it\n");

    assert_eq!(need_state(&status.chapters, "id:setup"), Label::Waiting);
  }

  #[test]
  fn a_step_starting_to_wait_on_the_user_is_no_restart() {
    assert!(!restarted(&fixtures::polled(AT_2, ON_2), &fixtures::asking("sign-off: Show it")));
  }

  const ASIDE: &str = "Plan\n  passed  1. Build it\n  waiting 2. Show it\n  locked  3. Ship it\n  active  4. Write the docs\n";

  #[test]
  fn the_active_step_is_the_one_worked_on_while_an_earlier_one_waits_for_the_user() {
    let status = shorthand::status(ASIDE);

    assert_eq!((active_number(&status, false), status.chapters[1].label.clone()), (4, Label::Waiting));
  }

  #[test]
  fn a_question_taken_up_again_is_no_restart_and_a_saga_begun_again_is_one() {
    let current = |step: usize| format!("Plan: stopped at step {step} of 4, for the agent\nprompt: Go on\ncheck: file a.txt\nnext: work\n");
    let ahead = fixtures::polled(ASIDE, &current(4));
    let taken_up = fixtures::polled("Plan\n  passed  1. Build it\n  active  2. Show it\n  locked  3. Ship it\n  passed  4. Write the docs\n", &current(2));
    let again = fixtures::polled("Plan\n  active  1. Build it\n  locked  2. Show it\n  locked  3. Ship it\n  locked  4. Write the docs\n", &current(1));

    assert_eq!((restarted(&ahead, &taken_up), restarted(&taken_up, &again)), (false, true));
  }

  #[test]
  fn a_question_the_saga_went_on_past_is_still_asked_and_the_band_names_it() {
    let current = |said: &str| format!("Plan: stopped at step 4 of 4, for the agent\nmeanwhile: {said}\nprompt: Write the docs\ncheck: file a.txt\nnext: work\n");
    let open = current("step 2 waits for the user: Show it (to them) (91b7)");
    let answered = current("step 2 was accepted, taken up once this chapter ends");

    let asked = sign_off::sign_off("plan", &fixtures::polled(ASIDE, &open), &[]).map(|asked| (asked.number, asked.title, asked.id));
    assert_eq!(asked, Some((2, String::from("Show it (to them)"), String::from("91b7"))));
    assert_eq!(sign_off::sign_off("plan", &fixtures::polled(ASIDE, &answered), &[]), None);
    let rows = |text: &str| sign_off::band(shorthand::current(text).as_ref(), &[], Some(Mark::Check));
    assert_eq!(rows(&answered)[2], (String::from("meanwhile"), String::from("step 2 was accepted, taken up once this chapter ends")));
    assert_eq!(rows(&open)[2], (String::from("meanwhile"), String::from("step 2 waits for the user: Show it (to them)")));
  }

  #[test]
  fn the_band_names_a_rejected_round_and_lists_its_findings() {
    let current = shorthand::current("Saga: stopped at step 2 of 3, for the agent, round 2\nprompt: Review it\nfinding: 1. Exit code only\nfinding: 2. Index order\nnext: fix\n");

    let expected = [("agent review gate", "round 1 rejected, 2 findings open"), ("finding", "1. Exit code only"), ("finding", "2. Index order"), ("next", "fix")];
    assert_eq!(sign_off::band(current.as_ref(), &[], Some(Mark::Review)), expected.map(|(key, value)| (String::from(key), String::from(value))));
  }

  #[test]
  fn the_band_names_a_running_review_and_build() {
    let first = |running: &str, mark| sign_off::band(shorthand::current(&ON_2.replace("prompt: ", &format!("running: {}\nprompt: ", running))).as_ref(), &[], Some(mark))[0].1.clone();

    let said = [first("review", Mark::Review), first("review", Mark::User), first("build", Mark::Build)];
    assert_eq!(said, ["reviewing", "reviewing for you", "building, the builder writes the change"]);
  }

  #[test]
  fn the_list_centers_the_row_waiting_on_the_user() {
    let chapters = [fixtures::chapter(Label::Passed, 0), fixtures::chapter(Label::Waiting, 0), fixtures::chapter(Label::Locked, 0)];

    assert_eq!(worked_row(&chapters), Some(1));
  }

  #[test]
  fn a_step_the_user_accepts_glides_to_the_next_one() {
    let view = |first: Label, second: Label| {
      let mut chapters = vec![fixtures::chapter(first, 0), fixtures::chapter(second, 0)];
      chapters[1].number = 2;
      fixtures::asked_view(chapters)
    };

    assert_eq!(placement(Some(&view(Label::Waiting, Label::Locked)), &view(Label::Passed, Label::Waiting)), Some(Move::Glide));
  }

  #[test]
  fn a_skipped_step_is_in_neither_number_of_the_count() {
    let status = shorthand::status("Saga\n  passed  1. One\n  skipped 2. Two\n    reason   nothing from: true\n  locked  3. Three\n");

    assert_eq!((status.chapters.len(), eyebrow(&status)), (3, String::from("1 OF 2 PASSED")));
  }

  #[test]
  fn a_chapter_with_a_skipped_step_is_done_and_one_skipped_whole_is_not() {
    let status = shorthand::status("Saga\nchapter 1: Build\n  passed  1. One\n  skipped 2. Two\nchapter 2: Benchmarks\n  skipped 3. Three\nchapter 3: Next\n  active  4. Four\n");

    assert_eq!((chapters_done(&status), last_done(&status)), (1, String::from("1 Build")));
  }

  #[test]
  fn a_need_on_a_chapter_skipped_whole_is_met() {
    let status = shorthand::status("Saga\nchapter 1: Benchmarks\n  skipped 1. Run them\nchapter 2: Next\n    needs 1\n  active  2. Write it\n");

    assert_eq!(need_state(&status.chapters, "1"), Label::Passed);
  }
}

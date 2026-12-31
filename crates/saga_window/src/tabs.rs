use crate::components::agent_sidebar;
use crate::components::agent_sidebar::Prepared;
use crate::components::tabs::TabState;
use crate::notices;
use crate::notices::{HeardPoll, Polled, RunKey};
use crate::parse::{Status, View};
use crate::sign_off::{SignOff, SignOffs};
use crate::system;
use crate::{loops, parse, sign_off, socket, version};
use saga_format::status as form;
pub(crate) use saga_format::status::State as Lifecycle;
use saga_format::status::Worked;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) const USAGE: &str = "usage: saga-window | saga-window [--tab <saga> [--show <step|chapter:k>]] <project>... | saga-window --version";

pub(crate) fn projects(args: &[String]) -> Result<Vec<PathBuf>, String> {
  let mut found = Vec::new();
  for arg in args {
    let project = PathBuf::from(arg);
    if !system::is_project(&project) {
      return Err(format!("{} is not a directory\n{}", arg, USAGE));
    }
    found.push(project);
  }
  Ok(found)
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Row {
  Step(usize),
  Chapter(usize),
}

impl Row {
  pub(crate) fn written(self) -> String {
    match self {
      Row::Step(number) => number.to_string(),
      Row::Chapter(number) => format!("chapter:{}", number),
    }
  }
}

/// What the window opens on: every started saga, or these projects alone.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Launch {
  pub(crate) projects: Vec<PathBuf>,
  pub(crate) tab: Option<String>,
  pub(crate) show: Option<Row>,
}

fn row(written: &str) -> Option<Row> {
  let number = |text: &str| text.parse::<usize>().ok().filter(|&number| number > 0);
  match written.split_once(':') {
    Some(("chapter", text)) => number(text).map(Row::Chapter),
    Some(_) => None,
    None => number(written).map(Row::Step),
  }
}

pub(crate) fn launch(args: &[String]) -> Result<Launch, String> {
  let usage = || String::from(USAGE);
  if args.iter().any(|word| word == "--version" || word == "-v") {
    return Err(usage());
  }
  let (mut tab, mut show, mut rest) = (None, None, Vec::new());
  let mut words = args.iter();
  while let Some(word) = words.next() {
    match word.as_str() {
      "--tab" => tab = Some(words.next().ok_or_else(usage)?.clone()),
      "--show" => show = Some(row(words.next().ok_or_else(usage)?).ok_or_else(usage)?),
      flag if flag.starts_with('-') => return Err(usage()),
      _ => rest.push(word.clone()),
    }
  }
  if (show.is_some() && tab.is_none()) || (tab.is_some() && rest.is_empty()) {
    return Err(usage());
  }
  let projects = projects(&rest)?;

  Ok(Launch { projects, tab, show })
}

pub(crate) fn launched_tab<'a>(projects: &'a [(PathBuf, Vec<form::Saga>)], saga: &str) -> Result<(SagaTab, &'a form::Saga), String> {
  let named = |(project, sagas): &'a (PathBuf, Vec<form::Saga>)| Some((project, sagas.iter().find(|found| found.name == saga)?));
  let (project, found) = projects.iter().find_map(named).ok_or_else(|| format!("no started saga {}", saga))?;
  let (project, saga) = (project.clone(), String::from(saga));

  Ok((SagaTab { project, saga }, found))
}

pub(crate) fn listed_row(status: &Status, row: Row) -> Result<(), String> {
  crate::list_rows::shown_item(&crate::list_rows::list_rows(&status.chapters, None), row).map(|_| ())
}

pub(crate) struct Launching {
  pub(crate) saga: String,
  pub(crate) show: Option<Row>,
  pub(crate) placed: bool,
  drawn: bool,
  announced: bool,
}

impl Launching {
  pub(crate) fn new(saga: String, show: Option<Row>) -> Launching {
    let (placed, drawn, announced) = (false, false, false);

    Launching { saga, show, placed, drawn, announced }
  }

  pub(crate) fn place(&mut self) {
    self.placed = true;
  }

  pub(crate) fn frame(&mut self) -> Option<String> {
    let row = self.show.filter(|_| self.placed && !self.announced)?;
    if !self.drawn {
      self.drawn = true;
      return None;
    }
    self.announced = true;
    Some(format!("shown {}", row.written()))
  }

  pub(crate) fn waiting(&self) -> bool {
    self.placed && !self.announced && self.show.is_some()
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Listed {
  pub(crate) name: String,
  pub(crate) lifecycle: Lifecycle,
  pub(crate) run: u64,
}

pub(crate) fn saga_tab(tab: &SagaTab, view: Option<&View>) -> String {
  match view {
    Some(View::Saga { status, .. }) if !status.name.is_empty() => status.name.clone(),
    _ => tab.saga.clone(),
  }
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) struct SagaTab {
  pub(crate) project: PathBuf,
  pub(crate) saga: String,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct SagaTabs {
  pub(crate) tabs: Vec<SagaTab>,
  pub(crate) closed: Vec<SagaTab>,
  pub(crate) shown: usize,
}

pub(crate) fn known(tabs: &SagaTabs) -> Vec<SagaTab> {
  tabs.tabs.iter().chain(&tabs.closed).cloned().collect()
}

pub(crate) fn reconciled(tabs: &SagaTabs, found: Vec<(PathBuf, Vec<Listed>)>) -> SagaTabs {
  let mut listed_tabs = Vec::new();
  let mut polled = Vec::new();
  for (project, sagas) in found {
    for saga in sagas {
      listed_tabs.push(SagaTab { project: project.clone(), saga: saga.name });
    }
    polled.push(project);
  }

  let mut kept: Vec<SagaTab> = tabs.tabs.iter().filter(|tab| !polled.contains(&tab.project) || listed_tabs.contains(tab)).cloned().collect();
  for tab in listed_tabs {
    if !kept.contains(&tab) && !tabs.closed.contains(&tab) {
      kept.push(tab);
    }
  }

  let shown = match tabs.tabs.get(tabs.shown) {
    Some(was) => match kept.iter().position(|tab| tab == was) {
      Some(index) => index,
      None => tabs.shown.min(kept.len().saturating_sub(1)),
    },
    None => 0,
  };
  let closed = tabs.closed.clone();
  SagaTabs { tabs: kept, closed, shown }
}

pub(crate) fn unwatched(tabs: &SagaTabs, open: &[PathBuf]) -> Vec<(PathBuf, Vec<Listed>)> {
  let mut gone: Vec<PathBuf> = Vec::new();
  for tab in &tabs.tabs {
    if !open.contains(&tab.project) && !gone.contains(&tab.project) {
      gone.push(tab.project.clone());
    }
  }
  gone.into_iter().map(|project| (project, Vec::new())).collect()
}

pub(crate) fn read_each<T: Send>(projects: &[PathBuf], read: impl Fn(&Path) -> T + Sync, mut deliver: impl FnMut(&Path, T)) {
  let (sent, received) = std::sync::mpsc::channel();
  std::thread::scope(|scope| {
    for project in projects {
      let sent = sent.clone();
      let read = &read;
      scope.spawn(move || sent.send((project, read(project))));
    }
    drop(sent);
    for (project, result) in received {
      deliver(project, result);
    }
  });
}

pub(crate) fn read_apart<T: Send + 'static>(projects: Vec<PathBuf>, read: impl Fn(&Path) -> T + Send + 'static) -> std::sync::mpsc::Receiver<(PathBuf, T)> {
  let (sent, received) = std::sync::mpsc::channel();
  std::thread::spawn(move || {
    for project in projects {
      let result = read(&project);
      let _ = sent.send((project, result));
    }
  });
  received
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FirstRead {
  pub(crate) read: usize,
  pub(crate) total: usize,
  pub(crate) settled: bool,
}

impl FirstRead {
  pub(crate) fn reading(self) -> bool {
    !self.settled && self.read < self.total
  }

  pub(crate) fn loading(self) -> Option<String> {
    (!self.settled).then(|| format!("reading {} of {}", self.read, self.total))
  }

  pub(crate) fn holds_sign_offs(self) -> bool {
    !self.settled
  }

  pub(crate) fn settle(self) -> FirstRead {
    FirstRead { settled: true, ..self }
  }

  /// One more project was read.
  pub(crate) fn progressed(self) -> FirstRead {
    if self.settled {
      return self;
    }
    FirstRead {
      read: (self.read + 1).min(self.total),
      ..self
    }
  }
}

pub(crate) fn bar_share(read: usize, total: usize) -> f32 {
  match total {
    0 => 0.,
    _ => read.min(total) as f32 / total as f32,
  }
}

pub(crate) fn failed_views<'a>(sagas: impl Iterator<Item = &'a SagaTab>, project: &Path, problem: &View) -> Vec<(SagaTab, View)> {
  sagas.filter(|tab| tab.project == project).map(|tab| (tab.clone(), problem.clone())).collect()
}

pub(crate) fn tab_name(project: &Path) -> String {
  let real = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
  real.file_name().map_or_else(|| real.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub(crate) fn named(project: &Path, name: &str, separator: &str) -> String {
  let folder = tab_name(project);
  if folder == name { folder } else { format!("{}{}{}", folder, separator, name) }
}

pub(crate) fn stepped(tabs: &SagaTabs, step: isize) -> SagaTabs {
  let mut next = tabs.clone();
  let count = tabs.tabs.len() as isize;
  if count == 0 {
    return next;
  }
  next.shown = (tabs.shown as isize + step).rem_euclid(count) as usize;
  next
}

pub(crate) fn moved(tabs: &SagaTabs, step: isize) -> SagaTabs {
  let mut next = stepped(tabs, step);
  if next.shown != tabs.shown {
    next.tabs.swap(tabs.shown, next.shown);
  }
  next
}

pub(crate) fn ended(tabs: &SagaTabs, last: bool) -> SagaTabs {
  let mut next = tabs.clone();
  next.shown = if last { tabs.tabs.len().saturating_sub(1) } else { 0 };
  next
}

pub(crate) fn switcher_rows(listing: &[(SagaTab, Lifecycle)]) -> Vec<SagaTab> {
  let mut rows: Vec<SagaTab> = listing.iter().filter(|(_, lifecycle)| !lifecycle.complete()).map(|(tab, _)| tab.clone()).collect();
  rows.sort_by_cached_key(|row| (tab_name(&row.project), row.saga.clone(), row.project.clone()));
  rows
}

pub(crate) fn reselected(before: &[SagaTab], after: &[SagaTab], index: usize) -> usize {
  let kept = before.get(index).and_then(|tab| after.iter().position(|row| row == tab));
  kept.unwrap_or_else(|| index.min(after.len().saturating_sub(1)))
}

pub(crate) fn first_selected(rows: &[SagaTab], shown: Option<&SagaTab>) -> usize {
  shown.and_then(|shown| rows.iter().position(|row| row == shown)).unwrap_or(0)
}

pub(crate) fn selection_moved(index: usize, count: usize, step: isize) -> usize {
  let target = index as isize + step;
  if target < 0 || target >= count as isize { index } else { target as usize }
}

pub(crate) fn switched(tabs: &SagaTabs, tab: &SagaTab) -> SagaTabs {
  let mut next = tabs.clone();
  next.closed.retain(|closed| closed != tab);
  if !next.tabs.contains(tab) {
    next.tabs.push(tab.clone());
  }
  next.shown = next.tabs.iter().position(|each| each == tab).unwrap_or(next.shown);
  next
}

pub(crate) fn closed(tabs: &SagaTabs, index: usize) -> SagaTabs {
  let mut left = tabs.clone();
  if left.tabs.len() == 1 {
    return left;
  }
  let gone = left.tabs.remove(index);
  left.closed.push(gone);
  if index <= left.shown {
    left.shown = left.shown.saturating_sub(1);
  }
  left
}

pub(crate) fn waits_on_user(project: &Project) -> bool {
  project.sign_off.is_some()
}

pub(crate) fn tab_state(view: Option<&View>) -> TabState {
  match view {
    Some(View::Saga { state: Lifecycle::Complete, .. }) => TabState::Complete,
    Some(View::Refused(_)) | Some(View::NotFound) => TabState::Problem,
    _ => TabState::Running,
  }
}

#[derive(Clone)]
pub(crate) struct Project {
  pub(crate) view: Option<View>,
  pub(crate) event: Option<(u64, String)>,
  pub(crate) sign_off: Option<SignOff>,
  pub(crate) screens: Vec<(usize, Vec<crate::screens::Screen>)>,
  pub(crate) failure: Option<String>,
  pub(crate) agent: Option<Prepared>,
  pub(crate) agent_failure: Option<String>,
  pub(crate) sidebar_off: bool,
  pub(crate) worked: Option<Worked>,
}

/// The log of the agent at work, or of the step chosen.
pub(crate) fn log_of(view: &View, step: Option<usize>) -> Option<&form::Log> {
  let View::Saga { status, .. } = view else { return None };
  match step {
    None => status.log.as_ref(),
    Some(step) => status.chapters.iter().find(|line| line.number == step)?.log.as_ref(),
  }
}

/// Reads what an agent printed. The first line of its file only repeats who it is, which `saga status --json` tells with how it stands.
pub(crate) fn agent_read(log: Option<&form::Log>, past: bool, project: &Path) -> Result<Option<Prepared>, String> {
  let Some(log) = log else { return Ok(None) };
  let read = match std::fs::read(&log.path) {
    Ok(read) => read,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
    Err(error) => return Err(format!("cannot read {}: {}", log.path.display(), error)),
  };
  let read = String::from_utf8_lossy(&read);
  let said = read.split_once('\n').map_or("", |(_, said)| said);
  let stands = match log.ended {
    Some(ended) => format!("ended {} {} {}", log.started, ended, log.outcome.as_deref().unwrap_or_default()),
    None => format!("running {}", log.started),
  };
  Ok(agent_sidebar::prepare(&format!("{}\n{}\n{}", log.agent, stands.trim_end(), said), past, project))
}

pub(crate) fn report_command() -> [String; 2] {
  ["status", "--json"].map(String::from)
}

/// The files each saga of a project is read from, by its name.
pub(crate) type Inputs = HashMap<String, Vec<PathBuf>>;

/// All that one reading of a project tells the window.
pub(crate) struct ProjectRead {
  pub(crate) polled: Polled,
  pub(crate) heard: HeardPoll,
  pub(crate) inputs: Inputs,
  /// Whether it wants sounds, once its settings could be read.
  pub(crate) sound: Option<bool>,
}

pub(crate) fn read_project(sagas: &[PathBuf], project: &Path, known: Inputs, selected: &HashMap<SagaTab, usize>) -> ProjectRead {
  let holds = socket::holds_current_saga(project);
  let read = if holds { parse::report(parse::run(sagas, project, &report_command())) } else { Ok(form::Report::default()) };
  let report = match read {
    Ok(report) => report,
    Err(problem) => {
      return ProjectRead {
        polled: (project.to_path_buf(), Err(problem)),
        heard: (project.to_path_buf(), None),
        inputs: known,
        sound: None,
      };
    }
  };
  let sidebar_off = report.features.is_some_and(|features| !features.sidebar);
  let requests = socket::project_requests(project);
  let sagas: Vec<form::Saga> = report.sagas.into_iter().filter(|saga| version::is_listed(project, &saga.name)).collect();
  let mut views = Vec::new();
  let mut heard = Vec::new();
  for saga in &sagas {
    let view = parse::view(saga);
    let tab = SagaTab {
      project: project.to_path_buf(),
      saga: saga.name.clone(),
    };
    let events = if saga.error.is_none() { notices::events_read(std::fs::read(&saga.history), saga.run) } else { None };
    let chosen = selected.get(&tab).copied();
    let waiting = SignOffs {
      sign_off: sign_off::sign_offs(&saga.name, &view, &requests).into_iter().next(),
      agent: saga.error.is_none().then(|| agent_read(log_of(&view, chosen), false, project)),
      agent_step: chosen,
      screens: crate::screens::shown(&view),
      looped: loops::is_loop(project, &saga.name),
      worked: saga.worked,
      sidebar_off,
    };
    heard.push((RunKey { tab, run: saga.run }, events));
    let listed = Listed {
      name: saga.name.clone(),
      lifecycle: saga.state,
      run: saga.run,
    };
    views.push((listed, view, waiting));
  }
  ProjectRead {
    polled: (project.to_path_buf(), Ok(views)),
    heard: (project.to_path_buf(), Some(heard)),
    inputs: updated_inputs(known, &sagas),
    sound: report.features.map(|features| features.sound),
  }
}

/// A saga that can't be read keeps the files it was read from before, so that a change in any of them reads it again.
pub(crate) fn updated_inputs(mut known: Inputs, sagas: &[form::Saga]) -> Inputs {
  let files = |saga: &form::Saga| {
    let before = known.remove(&saga.name).filter(|_| saga.error.is_some()).unwrap_or_default();
    let fresh: Vec<PathBuf> = saga.inputs.iter().filter(|path| !before.contains(path)).cloned().collect();
    (saga.name.clone(), [before, fresh].concat())
  };
  sagas.iter().map(files).collect()
}

pub(crate) fn bar_shown(tabs: usize) -> bool {
  tabs > 0
}

pub(crate) const ISSUES_INTERVAL: u64 = 60_000;

pub(crate) fn issues_due(last: Option<u64>, now: u64) -> bool {
  last.is_none_or(|last| now >= last + ISSUES_INTERVAL)
}

pub(crate) fn issue_reads(reading: &[PathBuf], last: &mut HashMap<PathBuf, u64>, now: u64) -> Vec<PathBuf> {
  let due: Vec<PathBuf> = reading.iter().filter(|project| issues_due(last.get(*project).copied(), now)).cloned().collect();
  for project in &due {
    last.insert(project.clone(), now);
  }
  due
}

pub(crate) fn replayed(cache: &mut HashMap<PathBuf, (Polled, HeardPoll)>, open: &[PathBuf]) -> (Vec<Polled>, Vec<HeardPoll>) {
  let results = open.iter().filter_map(|project| cache.get(project).cloned()).unzip();
  for ((_, read), _) in cache.values_mut() {
    forget_agent_reads(read);
  }
  results
}

pub(crate) fn forget_agent_reads(read: &mut Result<Vec<(Listed, View, SignOffs)>, View>) {
  for (_, _, sign_offs) in read.iter_mut().flatten() {
    sign_offs.agent = None;
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_slow_read_apart_holds_up_nothing_that_comes_after_it() {
    let (release, held) = std::sync::mpsc::channel();
    let read = move |_: &Path| held.recv_timeout(std::time::Duration::from_secs(2)).is_ok();

    let landing = read_apart(vec![PathBuf::from("/a"), PathBuf::from("/b")], read);
    release.send(()).unwrap();
    release.send(()).unwrap();

    let landed: Vec<(PathBuf, bool)> = landing.iter().collect();
    assert_eq!(landed, [(PathBuf::from("/a"), true), (PathBuf::from("/b"), true)]);
  }

  #[test]
  fn the_bar_fills_to_the_share_of_reads_done() {
    assert_eq!((bar_share(9, 20), bar_share(0, 0), bar_share(20, 20)), (0.45, 0., 1.));
  }

  #[test]
  fn a_first_read_with_projects_left_names_how_many_are_read() {
    assert_eq!(FirstRead { read: 3, total: 14, settled: false }.loading(), Some(String::from("reading 3 of 14")));
  }

  #[test]
  fn a_first_read_with_projects_left_is_reading() {
    assert!(FirstRead { read: 1, total: 3, settled: false }.reading());
  }

  #[test]
  fn a_first_read_with_every_project_read_is_not_reading() {
    assert!(!FirstRead { read: 3, total: 3, settled: false }.reading());
  }

  #[test]
  fn a_project_landing_counts_one_more_read() {
    assert_eq!(FirstRead { read: 2, total: 5, settled: false }.progressed(), FirstRead { read: 3, total: 5, settled: false });
  }

  #[test]
  fn a_landing_after_every_project_was_read_counts_no_further() {
    assert_eq!(FirstRead { read: 5, total: 5, settled: false }.progressed(), FirstRead { read: 5, total: 5, settled: false });
  }

  #[test]
  fn a_read_after_the_first_one_ended_shows_no_reading_text() {
    let done = FirstRead { read: 1, total: 2, settled: false }.progressed().progressed();

    assert_eq!(done.settle().loading(), None);
  }

  #[test]
  fn a_fast_project_is_delivered_before_a_slow_one_listed_first() {
    let projects = [PathBuf::from("slow"), PathBuf::from("fast")];
    let (told, fast_delivered) = std::sync::mpsc::channel();
    let fast_delivered = std::sync::Mutex::new(fast_delivered);
    let read = |project: &Path| project == Path::new("slow") && fast_delivered.lock().unwrap().recv_timeout(std::time::Duration::from_secs(20)).is_ok();
    let mut delivered = Vec::new();

    read_each(&projects, read, |project, waited_for_fast| {
      delivered.push((project.to_path_buf(), waited_for_fast));
      told.send(()).unwrap();
    });

    assert_eq!(delivered, [(PathBuf::from("fast"), false), (PathBuf::from("slow"), true)]);
  }

  #[test]
  fn a_cached_poll_replays_no_agent_read() {
    let sign_offs = SignOffs {
      agent: Some(Ok(None)),
      ..SignOffs::default()
    };
    let listed = Listed {
      name: String::from("plan"),
      lifecycle: Lifecycle::Running,
      run: 1,
    };
    let mut read: Result<Vec<(Listed, View, SignOffs)>, View> = Ok(vec![(listed, View::NoSaga, sign_offs)]);

    forget_agent_reads(&mut read);

    assert!(read.unwrap().iter().all(|(_, _, sign_offs)| sign_offs.agent.is_none()));
  }

  #[test]
  fn a_replayed_cache_gives_its_agent_read_once() {
    let sign_offs = SignOffs {
      agent: Some(Ok(None)),
      ..SignOffs::default()
    };
    let listed = Listed {
      name: String::from("plan"),
      lifecycle: Lifecycle::Running,
      run: 1,
    };
    let project = PathBuf::from("/p");
    let polled = (project.clone(), Ok(vec![(listed, View::NoSaga, sign_offs)]));
    let mut cache = HashMap::from([(project.clone(), (polled, (project.clone(), None)))]);
    let open = [project];

    replayed(&mut cache, &open);
    let (again, _) = replayed(&mut cache, &open);

    assert!(again.into_iter().flat_map(|(_, read)| read.unwrap()).all(|(_, _, sign_offs)| sign_offs.agent.is_none()));
  }

  #[test]
  fn a_first_read_with_every_project_landed_holds_sign_offs_until_it_settles() {
    assert!(FirstRead { read: 3, total: 3, settled: false }.holds_sign_offs());
  }

  #[test]
  fn a_settled_first_read_holds_no_sign_off() {
    assert!(!FirstRead { read: 3, total: 3, settled: false }.settle().holds_sign_offs());
  }

  #[test]
  fn a_second_read_within_the_interval_runs_no_second_issues_command() {
    let mut last = HashMap::new();
    let project = [PathBuf::from("/p")];

    let first = issue_reads(&project, &mut last, 1_000);
    let second = issue_reads(&project, &mut last, 1_000 + ISSUES_INTERVAL - 1);

    assert_eq!((first, second), (project.to_vec(), Vec::new()));
  }

  #[test]
  fn a_backlog_read_within_the_interval_is_not_read_again() {
    assert!(!issues_due(Some(100_000), 100_000 + ISSUES_INTERVAL - 1));
  }

  #[test]
  fn a_backlog_read_the_interval_ago_or_never_is_read() {
    assert!(issues_due(Some(100_000), 100_000 + ISSUES_INTERVAL) && issues_due(None, 0));
  }
  use crate::notices::{Notices, Seen};
  use crate::{fixtures, projects};
  use std::env;

  #[test]
  fn the_loading_view_stays_after_the_last_read_until_the_first_read_settles() {
    let counted = FirstRead { read: 4, total: 4, settled: false };

    assert_eq!((counted.loading(), counted.settle().loading()), (Some(String::from("reading 4 of 4")), None));
  }

  #[test]
  fn a_settled_first_read_shows_no_progress_whatever_events_land_after_it() {
    let settled = FirstRead { read: 2, total: 5, settled: false }.settle().progressed();

    assert_eq!((settled.loading(), settled.reading()), (None, false));
  }

  #[test]
  fn the_switcher_lists_every_saga_not_complete_by_folder_then_name() {
    let listing = vec![
      (fixtures::tab("/a/zeta", "a"), super::Lifecycle::Running),
      (fixtures::tab("/b/alpha", "y"), super::Lifecycle::Running),
      (fixtures::tab("/b/alpha", "x"), super::Lifecycle::Running),
      (fixtures::tab("/b/alpha", "asks"), super::Lifecycle::User),
      (fixtures::tab("/b/alpha", "done"), super::Lifecycle::Complete),
    ];

    let rows = super::switcher_rows(&listing);

    assert_eq!(rows, vec![fixtures::tab("/b/alpha", "asks"), fixtures::tab("/b/alpha", "x"), fixtures::tab("/b/alpha", "y"), fixtures::tab("/a/zeta", "a")]);
  }

  #[test]
  fn a_run_seen_in_progress_then_complete_rings() {
    let found = fixtures::two_polls(fixtures::seen(Lifecycle::Running, 0, 0), fixtures::seen(Lifecycle::Complete, 0, 0));

    assert!(notices::rings(&found, &fixtures::pressed_tab()));
  }

  #[test]
  fn the_switcher_opens_on_the_shown_tab_s_saga_when_it_is_listed() {
    let rows = vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")];

    assert_eq!(super::first_selected(&rows, Some(&fixtures::tab("/a", "y"))), 1);
  }

  #[test]
  fn the_switcher_opens_on_the_first_row_when_the_shown_saga_is_not_listed() {
    let rows = vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")];

    assert_eq!(super::first_selected(&rows, Some(&fixtures::tab("/a", "done"))), 0);
  }

  #[test]
  fn moving_the_shown_tab_with_no_tabs_leaves_none() {
    let empty = super::SagaTabs {
      tabs: Vec::new(),
      closed: Vec::new(),
      shown: 0,
    };

    let moves = [super::moved(&empty, 1), super::moved(&empty, -1)];

    assert!(moves.iter().all(|moved| moved.tabs.is_empty() && moved.shown == 0));
  }

  #[test]
  fn the_selection_moves_one_row_and_stays_put_at_either_end() {
    assert_eq!(super::selection_moved(0, 3, 1), 1);
    assert_eq!(super::selection_moved(2, 3, 1), 2);
    assert_eq!(super::selection_moved(2, 3, -1), 1);
    assert_eq!(super::selection_moved(0, 3, -1), 0);
  }

  #[test]
  fn the_switcher_sorts_by_folder_name_then_saga_name_across_parents() {
    let listing = vec![(fixtures::tab("/parent-a/shared", "z"), super::Lifecycle::Running), (fixtures::tab("/parent-b/shared", "a"), super::Lifecycle::Running)];

    assert_eq!(super::switcher_rows(&listing), vec![fixtures::tab("/parent-b/shared", "a"), fixtures::tab("/parent-a/shared", "z")]);
  }

  #[test]
  fn a_poll_keeps_the_selected_saga_selected_where_it_moved() {
    let before = vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y"), fixtures::tab("/a", "z")];
    let after = vec![fixtures::tab("/a", "z")];

    assert_eq!(super::reselected(&before, &after, 2), 0);
  }

  #[test]
  fn a_poll_that_drops_the_selected_saga_selects_the_nearest_row() {
    let before = vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y"), fixtures::tab("/a", "z")];
    let after = vec![fixtures::tab("/a", "x")];

    assert_eq!(super::reselected(&before, &after, 2), 0);
  }

  #[test]
  fn a_poll_into_an_empty_list_and_back_selects_the_first_row() {
    assert_eq!(super::reselected(&[], &[fixtures::tab("/a", "x")], 0), 0);
  }

  #[test]
  fn switching_to_an_open_tab_shows_it() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")], Vec::new(), 0);

    assert_eq!(super::switched(&tabs, &fixtures::tab("/a", "y")), fixtures::tab_set(vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")], Vec::new(), 1));
  }

  #[test]
  fn switching_to_a_closed_tab_opens_it_again_last_and_shows_it() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "x")], vec![fixtures::tab("/a", "y")], 0);

    assert_eq!(super::switched(&tabs, &fixtures::tab("/a", "y")), fixtures::tab_set(vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")], Vec::new(), 1));
  }

  #[test]
  fn a_newly_listed_saga_gains_a_tab_after_the_others() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "plan")], Vec::new(), 0);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[("build", false), ("plan", false)])]);

    assert_eq!(next.tabs, vec![fixtures::tab("/a", "plan"), fixtures::tab("/a", "build")]);
    assert_eq!(next.shown, 0);
  }

  #[test]
  fn a_complete_saga_gains_a_tab_and_keeps_it() {
    let tabs = fixtures::tab_set(Vec::new(), Vec::new(), 0);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[("done", true)])]);

    assert_eq!(next.tabs, vec![fixtures::tab("/a", "done")]);
  }

  #[test]
  fn a_closed_tab_stays_closed_while_its_saga_is_listed() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "plan")], vec![fixtures::tab("/a", "build")], 0);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[("build", false), ("plan", false)])]);

    assert_eq!(next.tabs, vec![fixtures::tab("/a", "plan")]);
  }

  #[test]
  fn a_dropped_saga_loses_its_tab_and_the_shown_tab_stays_in_range() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "plan"), fixtures::tab("/a", "build")], Vec::new(), 1);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[("plan", false)])]);

    assert_eq!(next.tabs, vec![fixtures::tab("/a", "plan")]);
    assert_eq!(next.shown, 0);
  }

  #[test]
  fn an_empty_list_leaves_no_tabs() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "plan")], Vec::new(), 0);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[])]);

    assert_eq!(next.tabs, Vec::new());
  }

  #[test]
  fn a_tab_waits_on_the_user_only_while_it_holds_a_question() {
    let project = |sign_off| super::Project {
      view: None,
      event: None,
      sign_off,
      screens: Vec::new(),
      failure: None,
      agent: None,
      agent_failure: None,
      sidebar_off: false,
      worked: None,
    };

    assert!(super::waits_on_user(&project(Some(fixtures::review_sign_off()))));
    assert!(!super::waits_on_user(&project(None)));
  }

  #[test]
  fn a_tab_s_dot_reads_complete_only_once_its_saga_is() {
    let complete = fixtures::polled("Saga\n  passed  1. Ship it\n", "Saga: complete\n");

    let states = [Some(&complete), Some(&super::View::NotFound), None].map(super::tab_state);

    assert!(matches!(states, [super::TabState::Complete, super::TabState::Problem, super::TabState::Running]));
  }

  fn plan_tab() -> super::SagaTab {
    super::SagaTab {
      project: PathBuf::from("/work/saga"),
      saga: String::from("plan"),
    }
  }

  #[test]
  fn a_tab_shows_its_saga_s_own_name() {
    let view = fixtures::polled("Ship the window\n  active  1. Ship it\n", "Ship the window: running step 1 of 1\n");

    assert_eq!(super::saga_tab(&plan_tab(), Some(&view)), "Ship the window");
  }

  #[test]
  fn a_tab_shows_the_file_name_until_its_saga_has_one() {
    let unnamed = fixtures::polled("\n  active  1. Ship it\n", ": running step 1 of 1\n");

    let names = [None, Some(&super::View::NotFound), Some(&unnamed)].map(|view| super::saga_tab(&plan_tab(), view));

    assert_eq!(names, ["plan", "plan", "plan"]);
  }

  #[test]
  fn the_registry_lives_under_the_state_folder() {
    let state = std::ffi::OsString::from("/state");
    let home = std::ffi::OsString::from("/home/user");

    assert_eq!(projects::registry_under(Some(&state), Some(&home)), Some(PathBuf::from("/state/saga/projects")));
  }

  #[test]
  fn with_no_state_folder_the_registry_lives_under_home() {
    let home = std::ffi::OsString::from("/home/user");

    assert_eq!(projects::registry_under(None, Some(&home)), Some(PathBuf::from("/home/user/.local/state/saga/projects")));
  }

  #[test]
  fn with_neither_folder_there_is_no_registry() {
    assert_eq!(projects::registry_under(None, None), None);
  }

  #[test]
  fn a_project_no_longer_watched_loses_its_tabs_while_a_watched_one_keeps_them() {
    let tabs = super::SagaTabs {
      tabs: vec![fixtures::tab("/given", "plan"), fixtures::tab("/registered", "build")],
      closed: Vec::new(),
      shown: 0,
    };

    let next = super::reconciled(&tabs, unwatched(&tabs, &[PathBuf::from("/given")]));

    assert_eq!(next.tabs, vec![fixtures::tab("/given", "plan")]);
  }

  #[test]
  fn no_projects_means_every_started_saga() {
    assert_eq!(projects(&[]), Ok(Vec::new()));
  }

  #[test]
  fn every_directory_given_is_a_project() {
    let args = vec!["src".to_string(), "tests".to_string()];

    assert_eq!(projects(&args), Ok(vec![PathBuf::from("src"), PathBuf::from("tests")]));
  }

  #[test]
  fn a_project_that_is_not_a_directory_is_refused_with_the_usage() {
    let args = vec!["src".to_string(), "Cargo.toml".to_string()];

    let refused = projects(&args).unwrap_err();

    assert!(refused.contains("Cargo.toml is not a directory"));
    assert!(refused.contains(USAGE));
  }

  fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
  }

  #[test]
  fn no_flag_opens_on_no_tab_and_no_row() {
    let launch = launch(&words("src")).unwrap();

    assert_eq!((launch.projects, launch.tab, launch.show), (vec![PathBuf::from("src")], None, None));
  }

  #[test]
  fn with_no_word_it_opens_on_every_saga() {
    assert_eq!(launch(&[]).unwrap().projects, Vec::<PathBuf>::new());
  }

  #[test]
  fn a_flag_it_does_not_know_and_a_tab_with_no_project_are_refused_with_the_usage() {
    for line in ["--all", "-a src", "-C src", "--preview plan", "--socket /run/w.sock", "--tab w"] {
      assert_eq!(launch(&words(line)).err(), Some(String::from(USAGE)), "{}", line);
    }
  }

  #[test]
  fn tab_and_show_name_the_saga_and_the_row_in_any_order_with_the_projects() {
    let launch = launch(&words("--show chapter:11 src --tab window-backbone")).unwrap();

    let tab = Some(String::from("window-backbone"));

    assert_eq!((launch.projects, launch.tab, launch.show), (vec![PathBuf::from("src")], tab, Some(Row::Chapter(11))));
  }

  #[test]
  fn show_takes_a_step_number_or_a_chapter() {
    assert_eq!(launch(&words("--tab w --show 698 src")).unwrap().show, Some(Row::Step(698)));
    assert_eq!(launch(&words("--tab w --show chapter:103 src")).unwrap().show, Some(Row::Chapter(103)));
  }

  #[test]
  fn a_show_row_of_any_other_form_is_refused_with_the_usage() {
    for row in ["0", "chapter:", "chapter:x", "milestone:1", "row:3", "-1"] {
      let refused = launch(&words(&format!("src --tab w --show {}", row))).unwrap_err();

      assert!(refused.contains(USAGE), "{}", row);
    }
  }

  #[test]
  fn a_shown_row_is_written_back_as_show_takes_it() {
    for written in ["698", "chapter:103"] {
      let show = launch(&words(&format!("src --tab w --show {}", written))).unwrap().show.unwrap();

      assert_eq!(show.written(), written);
    }
  }

  #[test]
  fn show_without_tab_is_refused_with_the_usage() {
    assert!(launch(&words("--show 3")).unwrap_err().contains(USAGE));
  }

  #[test]
  fn a_flag_without_its_value_is_refused_with_the_usage() {
    assert!(launch(&words("--tab")).unwrap_err().contains(USAGE));
    assert!(launch(&words("--tab w --show")).unwrap_err().contains(USAGE));
  }

  fn named(name: &str) -> form::Saga {
    form::Saga {
      name: String::from(name),
      ..form::Saga::default()
    }
  }

  #[test]
  fn a_launched_tab_is_in_the_first_project_with_its_saga_and_an_unknown_one_is_refused() {
    let projects = ["/first other", "/second plan", "/third plan"]
      .map(|line| line.split_once(' ').unwrap_or_default())
      .map(|(project, saga)| (PathBuf::from(project), vec![named(saga)]));

    assert_eq!(launched_tab(&projects, "plan"), Ok((fixtures::tab("/second", "plan"), &named("plan"))));
    assert_eq!(launched_tab(&projects, "gone"), Err(String::from("no started saga gone")));
  }

  /// A project with the saga `run`, whose `saga` prints this.
  fn project(name: &str, printed: &str, code: i32) -> (PathBuf, PathBuf) {
    let project = fixtures::socket_folder(name);
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/run.toml"), "saga = \"run.toml\"\n").unwrap();
    std::fs::write(project.join("run.toml"), "version = 1\nname = \"Run\"\n").unwrap();
    std::fs::write(project.join("printed"), printed).unwrap();
    let script = format!("#!/bin/sh\n[ \"$*\" = 'status --json' ] && cat '{}' && exit {}\nexit 9\n", project.join("printed").display(), code);
    let saga = fixtures::program(&project, &script);
    (project, saga)
  }

  fn read_of(name: &str, sagas: Vec<form::Saga>, chosen: Option<usize>) -> ProjectRead {
    let features = form::Features { sound: true, ..form::Features::default() };
    let report = form::Report {
      features: Some(features),
      sagas,
      ..form::Report::default()
    };
    let (project, saga) = project(name, &serde_json::to_string(&report).unwrap(), 0);
    let selected = chosen.map(|step| (fixtures::tab(&project.to_string_lossy(), "run"), step)).into_iter().collect();
    let read = read_project(&[saga], &project, Inputs::new(), &selected);
    let _ = std::fs::remove_dir_all(&project);
    read
  }

  fn only(read: ProjectRead) -> (Listed, View, SignOffs) {
    let (_, Ok(mut views)) = read.polled else { panic!("nothing was read") };
    assert_eq!(views.len(), 1);
    views.remove(0)
  }

  #[test]
  fn one_reading_of_a_project_gives_its_saga_with_its_pictures_its_events_and_who_worked() {
    let folder = fixtures::socket_folder("read-history");
    std::fs::write(folder.join("run.log"), "6 1 10 Saga started\n7 1 20 Saga started\n7 2 30 Step 1 passed: Show it\n7 3 40 Step 2 pas").unwrap();
    let step = form::Step {
      number: 1,
      state: form::StepState::Passed,
      pictures: vec![PathBuf::from("/p/shown.png")],
      ..form::Step::default()
    };
    let worked = Some(form::Worked { at: 5, until: 9 });
    let saga = form::Saga {
      run: 7,
      state: Lifecycle::Agent,
      history: folder.join("run.log"),
      inputs: vec![PathBuf::from("/p/run.toml")],
      chapters: vec![form::Chapter {
        steps: vec![step],
        ..form::Chapter::default()
      }],
      worked,
      ..named("run")
    };

    let read = read_of("read-whole", vec![saga, named("elsewhere")], None);
    let _ = std::fs::remove_dir_all(&folder);

    let events: Vec<(u64, u64)> = read.heard.1.iter().flatten().flat_map(|(_, events)| events.iter().flatten()).map(|event| (event.seq, event.at)).collect();
    assert_eq!(events, [(1, 20), (2, 30)]);
    assert_eq!((read.sound, read.inputs.get("run").cloned()), (Some(true), Some(vec![PathBuf::from("/p/run.toml")])));
    let (listed, _, waiting) = only(read);
    assert_eq!((listed.name.as_str(), listed.run, listed.lifecycle), ("run", 7, Lifecycle::Agent));
    assert_eq!((waiting.worked, waiting.sidebar_off, waiting.agent), (worked, true, Some(Ok(None))));
    assert_eq!(waiting.screens.iter().map(|(number, screens)| (*number, screens.len())).collect::<Vec<_>>(), [(1, 1)]);
  }

  #[test]
  fn a_saga_that_can_not_be_read_keeps_its_tab_with_the_reason() {
    let error = Some(String::from("no chapter tdd"));

    let (_, view, waiting) = only(read_of("read-refused", vec![form::Saga { error, ..named("run") }], None));

    assert_eq!((view, waiting.agent), (View::Refused(String::from("no chapter tdd")), None));
  }

  #[test]
  fn a_project_whose_sagas_can_not_be_asked_for_keeps_its_tabs_and_its_files() {
    let (project, saga) = project("read-failed", "", 2);
    let known = Inputs::from([(String::from("run"), vec![PathBuf::from("/p/run.toml")])]);

    let read = read_project(&[saga], &project, known.clone(), &HashMap::new());
    let _ = std::fs::remove_dir_all(&project);

    assert!(matches!(read.polled.1, Err(View::Refused(_))) && read.heard.1.is_none());
    assert_eq!((read.inputs, read.sound), (known, None));
  }

  #[test]
  fn a_project_with_no_saga_the_window_reads_asks_nothing_and_shows_none() {
    let (project, _) = project("read-old", "", 0);
    std::fs::write(project.join("run.toml"), "name = \"Run\"\nversion = 9\n").unwrap();

    let read = read_project(&[], &project, Inputs::new(), &HashMap::new());
    let _ = std::fs::remove_dir_all(&project);

    assert_eq!(read.polled.1, Ok(Vec::new()));
  }

  #[test]
  fn a_saga_that_can_not_be_read_keeps_its_earlier_files_and_one_that_is_gone_drops_its() {
    let files = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
    let known = ["plan", "whole", "gone"].map(|name| (String::from(name), files(&["/p/a.toml", "/p/b.toml"])));
    let read = |name: &str, error: Option<&str>| form::Saga {
      error: error.map(String::from),
      inputs: files(&["/p/a.toml", "/far/c.toml"]),
      ..named(name)
    };

    let found = updated_inputs(Inputs::from(known), &[read("plan", Some("cannot read c.toml")), read("whole", None)]);

    let expected = [("plan", files(&["/p/a.toml", "/p/b.toml", "/far/c.toml"])), ("whole", files(&["/p/a.toml", "/far/c.toml"]))];
    assert_eq!(found, Inputs::from(expected.map(|(name, paths)| (String::from(name), paths))));
  }

  #[test]
  fn an_agent_s_log_reads_under_the_header_saga_gives_it_and_a_missing_one_shows_none() {
    let folder = fixtures::socket_folder("agent-log");
    std::fs::write(folder.join("run.log"), "reviewer step 2: Review it\nrun: started 5 reviewer round 1\nReading it\n").unwrap();
    let log = |name: &str, ended: Option<u64>| form::Log {
      path: folder.join(name),
      agent: String::from("reviewer step 2: Review it, whole"),
      started: 5,
      ended,
      outcome: ended.map(|_| String::from("approved")),
    };

    let read = |log: &form::Log| {
      agent_read(Some(log), false, Path::new("/p"))
        .unwrap()
        .map(|read| (read.run.title.clone(), read.run.running, read.run.ended, read.run.outcome.clone(), read.run.printed.lines().count()))
    };
    let found = [read(&log("run.log", None)), read(&log("run.log", Some(9))), read(&log("gone.log", None))];
    let unreadable = agent_read(Some(&log("", None)), false, Path::new("/p"));
    let _ = std::fs::remove_dir_all(&folder);

    let title = || String::from("Review it, whole");
    assert_eq!(found, [Some((title(), true, None, None, 4)), Some((title(), false, Some(9), Some(String::from("approved")), 4)), None]);
    assert!(unreadable.is_err_and(|problem| problem.starts_with("cannot read ")));
    assert_eq!(agent_read(None, false, Path::new("/p")), Ok(None));
  }

  #[test]
  fn a_chosen_step_shows_its_own_log_and_none_chosen_the_one_under_way() {
    let log = |path: &str| {
      Some(form::Log {
        path: PathBuf::from(path),
        ..form::Log::default()
      })
    };
    let mut saga = crate::shorthand::saga(fixtures::AT_2, fixtures::ON_2, "", "");
    saga.log = log("/p/now.log");
    saga.chapters[0].steps[0].log = log("/p/one.log");
    let view = parse::view(&saga);

    let path = |step| log_of(&view, step).map(|log| log.path.clone());
    assert_eq!([path(None), path(Some(1)), path(Some(2))], [Some(PathBuf::from("/p/now.log")), Some(PathBuf::from("/p/one.log")), None]);
    assert_eq!(log_of(&View::NoSaga, None), None);
  }

  const SHOWN_STATUS: &str = "Window\nchapter 3: Export\n  passed  1. Write it\n  active  2. Ship it\n";

  #[test]
  fn a_row_the_saga_holds_is_accepted_before_the_window_opens() {
    for row in [Row::Step(2), Row::Chapter(3)] {
      assert_eq!(listed_row(&crate::shorthand::status(SHOWN_STATUS), row), Ok(()), "{:?}", row);
    }
  }

  #[test]
  fn a_row_the_saga_does_not_hold_is_refused_before_the_window_opens() {
    assert_eq!(listed_row(&crate::shorthand::status(SHOWN_STATUS), Row::Step(9)), Err(String::from("holds no step 9")));
  }

  #[test]
  fn shown_prints_once_on_the_frame_after_the_row_is_placed() {
    let mut launching = Launching::new(String::from("w"), Some(Row::Step(20)));

    let before = launching.frame();
    launching.place();
    let placing_frame = launching.frame();
    let drawn = launching.frame();
    let later = launching.frame();

    assert_eq!((before, placing_frame, drawn, later), (None, None, Some(String::from("shown 20")), None));
  }

  #[test]
  fn a_frame_must_follow_only_from_placing_the_row_until_shown_prints() {
    let mut launching = Launching::new(String::from("w"), Some(Row::Step(20)));

    let unplaced = launching.waiting();
    launching.place();
    let placed = launching.waiting();
    launching.frame();
    let drawn = launching.waiting();
    launching.frame();
    let announced = launching.waiting();

    assert_eq!((unplaced, placed, drawn, announced), (false, true, true, false));
  }

  #[test]
  fn a_version_flag_beside_any_other_word_is_refused_even_where_a_value_goes() {
    for args in ["--tab --version", "--tab -v", "--tab work --show --version", ". --version", "-v -v"] {
      assert_eq!(launch(&words(args)).err(), Some(String::from(USAGE)), "{}", args);
    }
  }

  #[test]
  fn a_launch_with_no_row_to_show_waits_for_no_frame() {
    let mut launching = Launching::new(String::from("w"), None);

    launching.place();

    assert!(!launching.waiting());
  }

  #[test]
  fn a_tab_is_named_for_its_folder() {
    assert_eq!(tab_name(Path::new("/home/me/work/ledger")), "ledger");
  }

  #[test]
  fn the_current_directory_tab_is_named_for_the_real_folder() {
    let folder = env::current_dir().unwrap();

    assert_eq!(tab_name(Path::new(".")), folder.file_name().unwrap().to_string_lossy());
  }

  #[test]
  fn stepping_right_shows_the_next_tab() {
    assert_eq!(stepped(&fixtures::tabs(&["a", "b", "c"], 1), 1), fixtures::tabs(&["a", "b", "c"], 2));
  }

  #[test]
  fn stepping_left_shows_the_tab_before() {
    assert_eq!(stepped(&fixtures::tabs(&["a", "b", "c"], 1), -1), fixtures::tabs(&["a", "b", "c"], 0));
  }

  #[test]
  fn stepping_past_the_last_tab_shows_the_first() {
    assert_eq!(stepped(&fixtures::tabs(&["a", "b", "c"], 2), 1), fixtures::tabs(&["a", "b", "c"], 0));
  }

  #[test]
  fn stepping_before_the_first_tab_shows_the_last() {
    assert_eq!(stepped(&fixtures::tabs(&["a", "b", "c"], 0), -1), fixtures::tabs(&["a", "b", "c"], 2));
  }

  #[test]
  fn moving_the_shown_tab_right_keeps_it_shown() {
    assert_eq!(moved(&fixtures::tabs(&["a", "b", "c"], 0), 1), fixtures::tabs(&["b", "a", "c"], 1));
  }

  #[test]
  fn moving_the_shown_tab_left_keeps_it_shown() {
    assert_eq!(moved(&fixtures::tabs(&["a", "b", "c"], 2), -1), fixtures::tabs(&["a", "c", "b"], 1));
  }

  #[test]
  fn moving_the_last_tab_right_swaps_it_with_the_first() {
    assert_eq!(moved(&fixtures::tabs(&["a", "b", "c"], 2), 1), fixtures::tabs(&["c", "b", "a"], 0));
  }

  #[test]
  fn moving_the_first_tab_left_swaps_it_with_the_last() {
    assert_eq!(moved(&fixtures::tabs(&["a", "b", "c"], 0), -1), fixtures::tabs(&["c", "b", "a"], 2));
  }
  #[test]
  fn the_first_and_last_tab_keys_show_either_end() {
    assert_eq!(ended(&fixtures::tabs(&["a", "b", "c"], 1), false), fixtures::tabs(&["a", "b", "c"], 0));
    assert_eq!(ended(&fixtures::tabs(&["a", "b", "c"], 1), true), fixtures::tabs(&["a", "b", "c"], 2));
  }

  #[test]
  fn the_end_keys_leave_an_empty_bar_as_it_is() {
    let empty = fixtures::tabs(&[], 0);

    assert_eq!(ended(&empty, true), empty);
  }

  #[test]
  fn closing_the_last_tab_keeps_it() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a"], 0), 0)), fixtures::names(&["a"], 0));
  }

  #[test]
  fn closing_a_tab_before_the_shown_one_keeps_showing_it() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a", "b", "c"], 2), 0)), fixtures::names(&["b", "c"], 1));
  }

  #[test]
  fn closing_a_tab_after_the_shown_one_keeps_showing_it() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a", "b", "c"], 0), 2)), fixtures::names(&["a", "b"], 0));
  }

  #[test]
  fn closing_the_shown_tab_shows_the_one_before_it() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a", "b", "c"], 2), 2)), fixtures::names(&["a", "b"], 1));
  }

  #[test]
  fn a_closed_tab_is_remembered_as_closed() {
    let after = closed(&fixtures::tabs(&["a", "b"], 0), 1);

    let mut closed_names = Vec::new();
    for tab in after.closed {
      closed_names.push(tab.saga);
    }
    assert_eq!(closed_names, vec![String::from("b")]);
  }

  #[test]
  fn closing_the_shown_first_tab_shows_the_next() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a", "b"], 0), 0)), fixtures::names(&["b"], 0));
  }

  #[test]
  fn showing_a_ringing_tab_clears_its_bell() {
    let ringing = fixtures::two_polls(fixtures::seen(Lifecycle::Running, 0, 0), fixtures::seen(Lifecycle::Complete, 0, 0));

    assert!(!notices::rings(&notices::acknowledged(&ringing, &fixtures::pressed_tab()), &fixtures::pressed_tab()));
  }

  #[test]
  fn a_run_gone_from_the_list_is_forgotten_with_its_bell() {
    let ringing = fixtures::two_polls(fixtures::seen(Lifecycle::Running, 0, 0), fixtures::seen(Lifecycle::Complete, 0, 0));

    let found = notices::noticed(&ringing, &fixtures::listing_of(Vec::new()), None);

    assert_eq!(found, Notices::default());
  }

  #[test]
  fn a_bell_stays_through_later_polls_until_its_tab_is_shown() {
    let ringing = fixtures::two_polls(fixtures::seen(Lifecycle::Running, 0, 0), fixtures::seen(Lifecycle::Complete, 0, 0));

    let found = notices::noticed(&ringing, &fixtures::listing_of(vec![(fixtures::plan_run(7), fixtures::seen(Lifecycle::Complete, 0, 0))]), None);

    assert!(notices::rings(&found, &fixtures::pressed_tab()));
  }

  #[test]
  fn a_saga_listed_complete_but_read_waiting_is_seen_waiting() {
    let listed = Listed {
      name: String::from("plan"),
      lifecycle: Lifecycle::Complete,
      run: 7,
    };
    let reopened = View::Saga {
      status: crate::shorthand::status(fixtures::AT_2).into(),
      current: None,
      state: Lifecycle::User,
    };

    let found = notices::notice_polls(&[(PathBuf::from("/a"), Ok(vec![(listed, reopened, SignOffs::default())]))]);

    let expected = Seen {
      ..fixtures::seen(Lifecycle::User, 1, 0).unwrap_or_else(|| unreachable!())
    };
    assert_eq!(found, fixtures::listing_of(vec![(fixtures::plan_run(7), Some(expected))]));
  }

  #[test]
  fn one_tab_shows_the_tab_bar_holding_the_sidebar_toggle() {
    assert!(bar_shown(1));
  }
}

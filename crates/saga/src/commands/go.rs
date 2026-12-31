use crate::Outcome;
use crate::commands::edit;
use crate::format::saga::{Check, Saga};
use crate::gates::drive::{Gates, Live, Manner};
use crate::gates::outcome::Answer;
use crate::gates::{after, attempt, build, check, outcome, review};
use crate::output::message::{self, Block, Message};
use crate::output::print::{self, Shown};
use crate::output::{texts, warn};
use crate::progression::machine::{self, Decision, Stop};
use crate::progression::run::{self, Mode};
use crate::progression::session::{self, Look, Reported};
use crate::progression::types::{Gate, State};
use crate::requests::request::NO_STATE_FOLDER;
use crate::requests::{question, request};
use crate::rules::{self, Limit, Rules};
use crate::state::agents::Log;
use crate::state::{history, owners, runners, store};
use anyhow::Context;
use lib::folders::{self, Folders};
use lib::process;
use saga_format::stream::{EventLog, Press};
use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long the driver sleeps at most while a time is ahead, since a sleeping computer stops its timers.
const CLOCK_CHECK: Duration = Duration::from_secs(60);

const PRESS_GRACE: Duration = Duration::from_secs(1);

const WAIT_SETTLE: Duration = Duration::from_millis(50);

const RUNNING_POLL: Duration = Duration::from_millis(200);

const IN_FLIGHT_LIMIT: Duration = Duration::from_secs(if folders::TELLS_CLOSED { 5 } else { 1 });

struct Ran {
  name: String,
  stop: Stop,
  refused: bool,
  run: u64,
  mark: String,
  /// The mark last told to the session that owns the saga, read under the lock this stop was decided under.
  known: Option<String>,
  answers: usize,
  heading: Option<Message>,
  block: Block,
}

pub(crate) fn go(chosen: Option<String>) -> Outcome {
  if let Some(name) = chosen {
    store::check_started(&name)?;
    return tell(&drive(&Real::default(), &name, Mode::Named, true)?);
  }
  let names = store::started()?;
  anyhow::ensure!(!names.is_empty(), texts::NO_SAGA);
  let mode = if names.len() == 1 { Mode::Alone } else { Mode::Driving };
  let mut code = 0;
  for (index, name) in names.iter().enumerate() {
    if index > 0 {
      println!();
    }
    code = code.max(tell(&drive(&Real::default(), name, mode, true)?)?);
  }
  Ok(code)
}

pub(crate) fn carry_on(name: &str) -> Outcome {
  store::check_started(name)?;
  report(&drive(&Real::default(), name, Mode::Driving, false)?)
}

/// Answers the stop of the run a button showed, and leaves it to the saga's own driver to tell its agent.
pub(crate) fn again(name: &str, run: &str) -> Outcome {
  store::check_started(name)?;
  let gates = Real {
    run: Some(String::from(run)),
    ..Real::default()
  };
  report(&drive(&gates, name, Mode::Named, false)?)
}

/// Prints a run to the agent, whose driver then never tells it of the same completion.
fn tell(ran: &Ran) -> Outcome {
  let (code, read) = print_ran(ran)?;
  if let Some(path) = reported_path(&ran.name).filter(|_| read && ran.stop == Stop::Complete) {
    let folder = path.parent().unwrap_or(&path);
    fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
    note_told(&path, &[ran])?;
  }
  Ok(code)
}

fn report(ran: &Ran) -> Outcome {
  print_ran(ran).map(|(code, _)| code)
}

fn print_ran(ran: &Ran) -> anyhow::Result<(i32, bool)> {
  anyhow::ensure!(!ran.refused, "{} waits for the user: sign-off", ran.name);
  let read = print::print_block(ran.block.clone());
  Ok((if ran.stop.agent() { 2 } else { 0 }, read))
}

fn reported(path: &Path) -> Reported {
  Reported::parse(&fs::read_to_string(path).unwrap_or_default())
}

/// Where the session that owns the saga keeps what it was told.
fn reported_path(name: &str) -> Option<PathBuf> {
  Some(request::project_state_folder()?.join("waits").join(format!("{}.reported", owners::owner(name)?)))
}

fn note_told(path: &Path, told: &[&Ran]) -> anyhow::Result<()> {
  let _lock = store::lock()?;
  let mut reported = reported(path);
  reported.keep(&store::started()?);
  for ran in told {
    if store::read_state(&ran.name).is_ok_and(|state| state.run == ran.run) {
      reported.note(&ran.name, &ran.mark);
    }
  }
  save_reported(path, &reported.text());
  Ok(())
}

fn claim_unowned(session: &str) -> anyhow::Result<Vec<String>> {
  if store::started()?.is_empty() {
    return Ok(Vec::new());
  }
  let _lock = store::lock()?;
  let mut mine = Vec::new();
  for name in store::started()? {
    if owners::owner(&name).is_none() {
      let complete = store::load(&name).is_ok_and(|(saga, state)| question::decision(&saga, &state) == Decision::Stop(Stop::Complete));
      if complete {
        continue;
      }
      owners::set(&name, session)?;
    }
    if owners::drives(&name, session) {
      mine.push(name);
    }
  }
  Ok(mine)
}

fn drive(gates: &Real, name: &str, mode: Mode, watched: bool) -> anyhow::Result<Ran> {
  let rules = rules::load()?;
  let mut live = Live::new(gates, name);
  let mut passes = Vec::new();
  let mut stopped = None;
  for step in run::Run::new(&mut live, mode) {
    match step? {
      run::Step::Told(line) => {
        message::print(&Message::Line(line));
      }
      run::Step::Passed(pass) => passes.push(pass),
      run::Step::Stopped(stop) => stopped = Some((stop, false)),
      run::Step::Refused(stop) => stopped = Some((stop, true)),
    }
  }
  let (stop, refused) = stopped.ok_or_else(|| anyhow::Error::msg("the run ended without a stop"))?;
  let met = live.reviewed && matches!(stop, Stop::Rejected { by_user: false } | Stop::Stuck(_));
  let (_lock, saga, state) = live.settled().ok_or_else(|| anyhow::Error::msg("the run stopped without deciding"))?;
  let unshown = !watched && (state.unshown || met);
  if state.unshown != unshown {
    store::write_state(name, &State { unshown, ..state.clone() })?;
  }
  let shown = Shown { name, saga: &saga, state: &state };
  let seen = shown.seen();
  let heading = shown.refused(&seen).map(|refused| Message::Rejected {
    step: state.at(&saga) + 1,
    reason: refused.reason.clone(),
  });
  Ok(Ran {
    name: String::from(name),
    run: state.run,
    mark: session::mark(&state, &stop),
    known: reported_path(name).and_then(|path| reported(&path).last(name).map(String::from)),
    answers: state.answers,
    block: shown.left(&seen, (passes, gates.session.is_some() && mode == Mode::Driving), &rules)?,
    stop,
    refused,
    heading,
  })
}

#[derive(Default)]
struct Real {
  session: Option<String>,
  run: Option<String>,
  paused_by_edit: Cell<bool>,
}

impl Real {
  fn of(session: &str) -> Real {
    Real {
      session: Some(String::from(session)),
      ..Real::default()
    }
  }
}

impl Gates for Real {
  type Guard = fs::File;

  fn lock(&self) -> anyhow::Result<fs::File> {
    store::lock()
  }

  fn load(&self, name: &str) -> anyhow::Result<(Saga, State)> {
    check::check_run(name, self.run.as_deref())?;
    owners::guard(self.session.as_ref().and_then(|_| owners::owner(name)).as_deref(), self.session.as_deref())?;
    self.paused_by_edit.set(edit::keep(name)?);
    store::load(name)
  }

  fn just_paused(&self) -> bool {
    self.paused_by_edit.get()
  }

  fn wait(&self, guard: fs::File, name: &str) {
    let watch = Watch::gate(name);
    drop(guard);
    wait_in_flight(watch, std::thread::sleep);
  }

  fn check(&self, guard: fs::File, name: &str, saga: &Saga, state: State, manner: Manner) -> anyhow::Result<(String, Option<usize>)> {
    run_check(guard, name, saga, state, manner)
  }

  fn review(&self, guard: fs::File, name: &str, saga: &Saga, state: State) -> anyhow::Result<review::Reviewed> {
    review::review(guard, name, saga, state)
  }

  fn write(&self, _guard: fs::File, name: &str, state: State, events: Vec<String>) -> anyhow::Result<()> {
    history::record(&events);
    store::write_state(name, &state).map(drop)
  }

  fn note(&self, events: Vec<String>) {
    history::record(&events);
  }

  fn hooked(&self) -> bool {
    after::runs()
  }

  fn wait_for_hook(&self) {
    after::wait();
  }

  fn shows(&self, name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(self.run.is_none(), "{} holds findings its agent has yet to read; saga go shows them first", name);
    Ok(())
  }
}

fn run_check(guard: fs::File, name: &str, saga: &Saga, state: State, manner: Manner) -> anyhow::Result<(String, Option<usize>)> {
  let rules = rules::load()?;
  if let Some(when) = machine::pending(saga, &state) {
    let run = when.asks.run().context("the step waits for a time and asks nothing")?;
    return run_when(guard, name, saga, state, (run, manner.answering), &rules);
  }
  let chapter = &saga.chapter[state.at(saga)];
  let prepared = build::prepare(saga, &state)?;
  let working = state.fixing().map_or(chapter, |index| &chapter.steps[index]);
  let number = state.at(saga) + 1;
  let place = machine::place_of(saga, state.at(saga));
  let round = state.rejected() + 1;
  let gate = prepared.as_ref().map_or(Gate::Check, |_| Gate::Build);
  let counted = manner.answering || prepared.is_some();
  let _lease = review::take_driver_lease(name)?;
  let (id, launched) = outcome::issue(name, saga, state, gate, &working.check, counted)?;
  let commanded = matches!(working.check, Check::Command { .. } | Check::Build { .. });
  let log = match prepared {
    None if commanded => Log::begin(name, "check", number, &working.title, None, place.map(|(entry, inner)| (entry, inner, round)), manner.chained),
    _ => Log::none(),
  };
  drop(guard);
  let pid = launched.pid();
  let answer = match prepared {
    Some(prepared) => build::build_then_check(prepared, name, &id, launched, (&working.check, &rules))?,
    None => {
      let answer = check::run_runner(launched, &working.check, &log, &rules);
      if commanded {
        log.end(check_outcome(&answer));
      }
      answer
    }
  };
  settled(name, &id, pid, answer)
}

fn run_when(guard: fs::File, name: &str, saga: &Saga, state: State, (run, answering): (&str, bool), rules: &Rules) -> anyhow::Result<(String, Option<usize>)> {
  let asked = Check::Command {
    run: String::from(run),
    output: None,
    cwd: None,
  };
  let _lease = review::take_driver_lease(name)?;
  let (id, launched) = outcome::issue(name, saga, state, Gate::When, &asked, answering)?;
  drop(guard);
  let pid = launched.pid();
  settled(name, &id, pid, check::ask(launched, run, rules))
}

fn settled(name: &str, id: &str, pid: Option<u32>, answer: Answer) -> anyhow::Result<(String, Option<usize>)> {
  let guard = store::lock()?;
  if let Some(pid) = pid {
    runners::forget_runner(&guard, name, pid);
  }
  let receipt = attempt::settle(&guard, name, id, answer)?;
  Ok((receipt.outcome, receipt.passed))
}

pub(crate) fn check_outcome(answer: &Answer) -> &'static str {
  match answer {
    Answer::Approve => "check passed",
    Answer::Reject(why) if why.lines().next() == Some("check timed out") => "check timed out",
    _ => "check failed",
  }
}

pub(crate) fn take(name: &str, session: &str) -> Outcome {
  let guard = store::lock()?;
  store::check_started(name)?;
  owners::set(name, session)?;
  drop(guard);
  let real = Real::of(session);
  let ran = owners::unclaimed(drive(&real, name, Mode::Named, true))?;
  ran.map_or(Ok(0), |ran| tell(&ran))
}

struct Waiting<'a> {
  session: &'a str,
  stream: EventLog<Press>,
  cursor_path: PathBuf,
  cursor: u64,
  presses: session::Presses,
  answered: HashMap<String, usize>,
  asked: Vec<String>,
}

impl Waiting<'_> {
  fn read_presses(&mut self) {
    for record in self.stream.read_from(&mut self.cursor) {
      match record {
        Ok(press) => self.presses.read_if(press, |saga| owners::drives(saga, self.session)),
        Err(line) => warn::warn(format!("skipped a press stream line without seven fields: {}", line)),
      }
    }
  }

  fn save_told(&self) {
    if self.presses.told() {
      save_cursor(&self.cursor_path, self.cursor);
    }
  }

  fn expect_press(&mut self, names: &[String], ran: &[Ran]) {
    let moved = ran.iter().any(|ran| self.answered.get(&ran.name).is_some_and(|before| *before != ran.answers));
    let gone = self.asked.iter().any(|name| !names.contains(name));
    let deadline = Instant::now() + PRESS_GRACE;
    while (moved || gone) && !self.presses.acted() && Instant::now() < deadline {
      std::thread::sleep(WAIT_SETTLE);
      self.read_presses();
    }
  }

  fn wakes(ran: &Ran) -> bool {
    session::wakes(&Look {
      agent: ran.stop.agent() || ran.heading.is_some(),
      complete: ran.stop == Stop::Complete,
      reported: ran.known.as_ref() == Some(&ran.mark),
    })
  }

  fn drive(&self, names: &[String]) -> anyhow::Result<Vec<Ran>> {
    let real = Real::of(self.session);
    let mut all = Vec::new();
    for name in names {
      let Some(ran) = owners::unclaimed(drive(&real, name, Mode::Driving, true))? else { continue };
      let wakes = Waiting::wakes(&ran);
      all.push(ran);
      if wakes {
        break;
      }
    }
    Ok(all)
  }

  fn remember(&mut self, all: &[Ran]) {
    if !self.presses.acted() {
      self.answered = all.iter().map(|ran| (ran.name.clone(), ran.answers)).collect();
    }
    self.asked = all.iter().filter(|ran| ran.stop.asks()).map(|ran| ran.name.clone()).collect();
  }

  fn woken<'r>(&self, all: &'r [Ran]) -> Option<Vec<&'r Ran>> {
    if let Some(ran) = all.iter().find(|ran| Waiting::wakes(ran)) {
      return Some(vec![ran]);
    }
    if !self.presses.acted() {
      return None;
    }
    let pressed = self.presses.saga();
    let about: Vec<&Ran> = all.iter().filter(|ran| pressed.is_none_or(|saga| saga == ran.name)).collect();
    let still = |ran: &Ran| self.answered.get(&ran.name) == Some(&ran.answers);
    about.iter().all(|ran| pressed.is_none() || !ran.stop.asks() || still(ran)).then_some(about)
  }

  fn tell(&mut self, woken: &[&Ran]) -> bool {
    let press = self.presses.take();
    let heading = woken.iter().find_map(|ran| ran.heading.clone());
    let headed = heading.or(press.map(Message::Woke)).is_none_or(|line| message::wake(&line));
    headed
      && woken.iter().enumerate().all(|(index, ran)| {
        let parted = index == 0 || print::write_wake(format_args!("\n"));
        parted && message::wake(&Message::Block(Box::new(ran.block.clone())))
      })
  }
}

enum Turn {
  Woke,
  /// What they wait for, and how long this project lets a session wait for the user.
  Waits(Waits, Limit),
  Done,
}

/// What the sagas a driver sleeps over wait for: the user, the earliest time, or both.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
struct Waits {
  user: bool,
  until: Option<u64>,
}

impl Waits {
  fn on(stop: &Stop) -> Waits {
    Waits { user: stop.waits(), until: stop.until() }
  }

  fn with(self, other: Waits) -> Waits {
    Waits {
      user: self.user || other.user,
      until: self.until.into_iter().chain(other.until).min(),
    }
  }

  /// The longest sleep before the next look, and none once nothing is left to wait for.
  fn nap(self, left: Option<Duration>, now: u64) -> Option<Duration> {
    let clock = self.until.map(|at| Duration::from_millis(at.saturating_sub(now)).min(CLOCK_CHECK));
    clock.into_iter().chain(left.filter(|_| self.user)).min()
  }
}

struct Place<'a> {
  project: PathBuf,
  here: bool,
  owned: Owned,
  reported_path: PathBuf,
  waiting: Waiting<'a>,
}

impl<'a> Place<'a> {
  fn take(project: PathBuf, here: bool, session: &'a str, watch: &mut Watch) -> anyhow::Result<Option<Place<'a>>> {
    owners::enter(&project)?;
    let folder = request::project_state_folder().ok_or(NO_STATE_FOLDER).map_err(anyhow::Error::msg)?;
    fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
    let Some(owned) = take_session(&folder, session)? else { return Ok(None) };
    watch.join(&folder)?;
    let stream = EventLog::in_folder(&folder);
    let cursor_path = folder.join("waits").join(format!("{}.cursor", session));
    let cursor = first_cursor(&cursor_path, &stream)?;
    let waiting = Waiting {
      session,
      stream,
      cursor_path,
      cursor,
      presses: session::Presses::default(),
      answered: HashMap::new(),
      asked: Vec::new(),
    };
    let reported_path = folder.join("waits").join(format!("{}.reported", session));
    Ok(Some(Place {
      project,
      here,
      owned,
      reported_path,
      waiting,
    }))
  }

  fn names(&self) -> anyhow::Result<Vec<String>> {
    if self.here {
      return claim_unowned(self.waiting.session);
    }
    Ok(store::started()?.into_iter().filter(|name| owners::owner(name).as_deref() == Some(self.waiting.session)).collect())
  }

  fn turn(&mut self) -> anyhow::Result<Turn> {
    owners::enter(&self.project)?;
    let session = self.waiting.session;
    self.waiting.read_presses();
    let names = self.names()?;
    let mut all = self.waiting.drive(&names)?;
    self.waiting.expect_press(&names, &all);
    self.waiting.presses.forget_unless(|saga| owners::drives(saga, session));
    all.retain(|ran| owners::drives(&ran.name, session));
    if let Some(woken) = self.waiting.woken(&all) {
      let named = self.here || message::wake(&Message::Project(self.project.clone()));
      if named && self.waiting.tell(&woken) {
        note_told(&self.reported_path, &woken)?;
        self.waiting.save_told();
      }
      return Ok(Turn::Woke);
    }
    self.waiting.save_told();
    let waits = all.iter().map(|ran| Waits::on(&ran.stop)).fold(Waits::default(), Waits::with);
    if waits == Waits::default() {
      return Ok(Turn::Done);
    }
    self.waiting.remember(&all);
    question::file_all_locked();
    Ok(Turn::Waits(waits, rules::load()?.wait_limit))
  }
}

pub(crate) fn go_session(session: &str) -> Outcome {
  let begun = Instant::now();
  let found = owners::places(session)?;
  let mut projects: Vec<(PathBuf, bool)> = found.elsewhere.into_iter().map(|project| (project, false)).collect();
  projects.extend(found.here.map(|project| (project, true)));
  projects.sort();
  let mut watch = Watch::empty()?;
  let taken: Option<anyhow::Result<Vec<Place>>> = projects.into_iter().map(|(project, here)| Place::take(project, here, session, &mut watch).transpose()).collect();
  let Some(mut places) = taken.transpose()? else { return Ok(0) };
  let mut told = None;
  loop {
    let mut waits = Waits::default();
    let mut left = None;
    for mut place in std::mem::take(&mut places) {
      if !place.owned.still_ours() {
        return Ok(0);
      }
      match place.turn() {
        Ok(Turn::Woke) => return Ok(2),
        Ok(Turn::Waits(found, limit)) => {
          let rest = limit.time().checked_sub(begun.elapsed()).filter(|_| found.user);
          let found = Waits { user: rest.is_some(), ..found };
          if found == Waits::default() {
            continue;
          }
          waits = waits.with(found);
          left = left.into_iter().chain(rest).min();
        }
        Ok(Turn::Done) => {}
        Err(error) if place.here => return Err(error),
        Err(error) => warn::warn(format!("skipped {}: {:#}", place.project.display(), error)),
      }
      places.push(place);
    }
    let Some(left) = waits.nap(left, process::now_millis()) else { return Ok(0) };
    let time = waits.until.filter(|_| !waits.user);
    if time.is_none() || time != told {
      message::print(&Message::Sleeping(time));
      use std::io::Write;
      let _ = std::io::stdout().flush();
    }
    told = time;
    watch.next_change(left);
  }
}

fn first_cursor(path: &Path, stream: &EventLog<Press>) -> anyhow::Result<u64> {
  match fs::read_to_string(path) {
    Ok(text) => text.trim().parse::<u64>().map_err(|_| anyhow::anyhow!("{} holds no byte offset", path.display())),
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
      let end = stream.end();
      save_cursor(path, end);
      Ok(end)
    }
    Err(error) => Err(anyhow::anyhow!("cannot read {}: {}", path.display(), error)),
  }
}

fn save_reported(path: &Path, fingerprint: &str) {
  let partial = path.with_extension("reported.partial");
  let saved = fs::write(&partial, fingerprint).and_then(|()| fs::rename(&partial, path));
  if let Err(error) = saved {
    warn::warn(format!("cannot write {}: {}", path.display(), error));
  }
}

fn save_cursor(path: &Path, cursor: u64) {
  if fs::read_to_string(path).is_ok_and(|saved| saved == cursor.to_string()) {
    return;
  }
  let partial = path.with_extension("cursor.partial");
  let saved = fs::write(&partial, cursor.to_string()).and_then(|()| fs::rename(&partial, path));
  if let Err(error) = saved {
    warn::warn(format!("cannot write {}: {}", path.display(), error));
  }
}

struct Owned {
  lock: fs::File,
  owner: PathBuf,
  mine: String,
}

impl Owned {
  fn locks(&self) -> std::io::Result<bool> {
    let taken = self.lock.try_lock().map_err(std::io::Error::from);
    taken.map(|()| true).or_else(|error| if error.kind() == std::io::ErrorKind::WouldBlock { Ok(false) } else { Err(error) })
  }

  fn still_ours(&self) -> bool {
    fs::read_to_string(&self.owner).map_or(true, |owner| owner == self.mine)
  }
}

fn take_session(state: &Path, session: &str) -> anyhow::Result<Option<Owned>> {
  let folder = state.join("waits");
  fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  let own = process::identity(std::process::id()).context("cannot read when this process started")?;
  let mine = format!("{} {} {}", own.pid, own.start, own.boot);
  let owner = folder.join(format!("{}.owner", session));
  let partial = folder.join(format!("{}.owner.{}.partial", session, own.pid));
  let written = fs::write(&partial, &mine).and_then(|()| fs::rename(&partial, &owner));
  written.with_context(|| format!("cannot write {}", owner.display()))?;
  let path = folder.join(format!("{}.lock", session));
  let lock = fs::File::create(&path).with_context(|| format!("cannot open {}", path.display()))?;
  let owned = Owned { lock, owner, mine };
  let mut watch = Watch::empty()?;
  watch.add(&folder);
  while !owned.locks().with_context(|| format!("cannot lock {}", path.display()))? {
    if !owned.still_ours() {
      return Ok(None);
    }
    watch.next_change(IN_FLIGHT_LIMIT);
  }
  Ok(Some(owned))
}

struct Watch {
  folders: Folders,
  project: bool,
}

pub(crate) trait Waiter {
  fn next_change(&mut self, left: Duration);
}

fn wait_in_flight(watch: Option<impl Waiter>, sleep: impl FnOnce(Duration)) {
  match watch {
    Some(mut watch) => watch.next_change(IN_FLIGHT_LIMIT),
    None => sleep(RUNNING_POLL),
  }
}

impl Waiter for Watch {
  fn next_change(&mut self, left: Duration) {
    Watch::next_change(self, left)
  }
}

impl Watch {
  fn empty() -> anyhow::Result<Watch> {
    Ok(Watch {
      folders: Folders::try_new().map_err(|_| anyhow::Error::msg("cannot watch any folder"))?,
      project: false,
    })
  }

  fn join(&mut self, state: &Path) -> anyhow::Result<()> {
    self.add(state).then_some(()).ok_or_else(|| anyhow::anyhow!("cannot watch {}", state.display()))?;
    self.add(&state.join("waits"));
    self.project = false;
    self.place_project();
    Ok(())
  }

  fn gate(name: &str) -> Option<Watch> {
    let mut watch = Watch::empty().ok()?;
    watch.place_project();
    let _ = review::reviewing_folder(name).is_ok_and(|leases| watch.add_for(&leases, folders::CLOSED));
    Some(watch)
  }

  fn add(&mut self, folder: &Path) -> bool {
    self.add_for(folder, folders::WRITTEN)
  }

  fn add_for(&mut self, folder: &Path, events: u32) -> bool {
    self.folders.add(folder, events).is_ok()
  }

  fn place_project(&mut self) {
    if self.project {
      return;
    }
    for folder in [".saga/state", ".saga", "."] {
      if Path::new(folder).is_dir() && self.add(Path::new(folder)) {
        self.project = folder == ".saga/state";
        return;
      }
    }
  }

  fn next_change(&mut self, left: Duration) {
    self.folders.ready(left);
    std::thread::sleep(WAIT_SETTLE);
    self.folders.drain();
    self.place_project();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  struct Silent(Vec<Duration>);

  impl Waiter for &mut Silent {
    fn next_change(&mut self, left: Duration) {
      self.0.push(left);
    }
  }

  #[test]
  fn saving_an_unmoved_cursor_leaves_its_file_alone_so_a_driver_never_wakes_itself() {
    use std::os::unix::fs::MetadataExt;
    let path = std::env::temp_dir().join(format!("saga-cursor-{}.cursor", std::process::id()));
    let inode = || fs::metadata(&path).unwrap().ino();
    save_cursor(&path, 7);
    let _held = fs::File::open(&path).unwrap();
    let first = inode();

    save_cursor(&path, 7);
    let unmoved = inode();
    save_cursor(&path, 8);
    let moved = inode();
    let text = fs::read_to_string(&path).unwrap();
    fs::remove_file(&path).unwrap();

    assert_eq!((unmoved == first, moved == first, text.as_str()), (true, false, "8"));
  }

  const DAY: u64 = 24 * 60 * 60 * 1000;
  const LONG: Duration = Duration::from_secs(12 * 60 * 60);

  #[test]
  fn no_limit_ends_the_sleep_of_a_driver_while_a_time_is_ahead() {
    let timed = Waits { user: false, until: Some(30 * DAY) };
    let user = Waits { user: true, until: None };

    assert!(timed.nap(None, 0).is_some(), "the wait has ended");
    assert!(Waits { user: true, ..timed }.nap(None, 0).is_some(), "the wait has ended");
    assert_eq!((user.nap(None, 0), user.nap(Some(LONG), 0)), (None, Some(LONG)));
    assert_eq!(Waits::default().nap(Some(LONG), 0), None);
    let short = Some(Duration::from_millis(5));
    assert_eq!(Waits { user: true, ..timed }.nap(short, 0), short);
  }

  #[test]
  fn a_driver_looks_at_the_clock_once_a_minute_so_a_computer_that_slept_past_the_time_goes_on() {
    let timed = Waits { user: false, until: Some(30 * DAY) };
    let naps = [0, 29 * DAY, 30 * DAY - 5, 30 * DAY, 31 * DAY].map(|now| timed.nap(Some(LONG), now));

    let minute = Duration::from_secs(60);
    assert_eq!(naps, [minute, minute, Duration::from_millis(5), Duration::ZERO, Duration::ZERO].map(Some));
  }

  #[test]
  fn of_several_times_the_earliest_counts() {
    let on = |stops: &[Stop]| stops.iter().map(Waits::on).fold(Waits::default(), Waits::with);

    assert_eq!(on(&[Stop::Until(9), Stop::Asks, Stop::Until(4), Stop::Paused]), Waits { user: true, until: Some(4) });
    assert_eq!(on(&[Stop::Paused, Stop::Complete]), Waits::default());
  }

  #[test]
  fn a_watch_that_never_fires_is_bounded_by_the_in_flight_limit() {
    let mut silent = Silent(Vec::new());
    let mut slept = Vec::new();

    wait_in_flight(Some(&mut silent), |left| slept.push(left));

    assert_eq!(silent.0, vec![IN_FLIGHT_LIMIT]);
    assert!(slept.is_empty());
  }

  #[test]
  fn without_a_watch_the_wait_sleeps_the_running_poll() {
    let mut slept = Vec::new();

    wait_in_flight(None::<&mut Silent>, |left| slept.push(left));

    assert_eq!(slept, vec![RUNNING_POLL]);
  }
}

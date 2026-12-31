use crate::output::warn;
use crate::state::history;
use lib::process::{self, Identity, Used};
use saga_format::status::{self as form, Agent};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const FOLDER: &str = ".saga/agents";

fn log_path(name: &str) -> PathBuf {
  PathBuf::from(FOLDER).join(format!("{}.log", name))
}

fn run_path(name: &str) -> PathBuf {
  PathBuf::from(FOLDER).join(format!("{}.run", name))
}

fn record_lock(record: &Path) -> Option<fs::File> {
  let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(record.with_extension("lock")).ok()?;
  file.lock().ok()?;
  Some(file)
}

fn kept_path(name: &str, entry: &str, inner: usize, kind: &str) -> PathBuf {
  PathBuf::from(FOLDER).join(name).join(format!("{}-{}.{}", entry, inner, kind))
}

fn tokens_path(name: &str) -> PathBuf {
  PathBuf::from(FOLDER).join(format!("{}.tokens", name))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenLine {
  tokens: Counts,
}

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Counts {
  new: u64,
  cached: u64,
  #[serde(default)]
  output: u64,
  #[serde(default)]
  calls: u64,
}

fn token_line(text: &str) -> Option<Counts> {
  serde_json::from_str::<TokenLine>(text).ok().map(|line| line.tokens)
}

#[derive(Clone)]
struct Session {
  id: String,
  begun: bool,
}

/// How an agent that nobody named is shown.
pub(crate) const UNNAMED: &str = "unknown";

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct ModelLine {
  model: String,
}

const WARNED: &str = "stderr+ ";

fn counts(text: &str) -> bool {
  model_line(text).is_some() || session_line(text).is_some() || token_line(text).is_some() || total_line(text).is_some()
}

fn model_line(text: &str) -> Option<String> {
  let named = serde_json::from_str::<ModelLine>(text).ok()?.model;
  let words: Vec<&str> = named.split_whitespace().collect();
  (!words.is_empty()).then(|| words.join(" "))
}

fn session_line(text: &str) -> Option<Session> {
  let words: Vec<&str> = text.trim_end().strip_prefix("session: ")?.split(' ').collect();
  let (id, turn) = match words[..] {
    [id] => (id, None),
    [id, "turn", turn] => (id, Some(turn.parse::<u64>().ok()?)),
    _ => return None,
  };
  let named = !id.is_empty() && !id.contains(char::is_whitespace);
  named.then(|| Session {
    id: String::from(id),
    begun: turn == Some(1),
  })
}

fn total_line(text: &str) -> Option<Counts> {
  let mut parts = text.trim_end().strip_prefix("tokens so far in this session: ")?.split(", ").peekable();
  let mut take = |unit: &str| {
    let number = parts.peek()?.strip_suffix(unit)?.strip_suffix(' ')?.parse::<u64>().ok()?;
    parts.next();
    Some(number)
  };
  let total = Counts {
    new: take("new")?,
    cached: take("cached")?,
    output: take("output").unwrap_or_default(),
    calls: take("calls").unwrap_or_default(),
  };
  parts.next().is_none().then_some(total)
}

fn totals_path() -> PathBuf {
  PathBuf::from(FOLDER).join("totals.sessions")
}

fn spent_since(session: &Session, total: Counts) -> std::io::Result<Option<Counts>> {
  let _held = locked(&totals_path().with_extension("sessions.lock"))?;
  let text = fs::read_to_string(totals_path()).unwrap_or_default();
  let (own, others): (Vec<&str>, Vec<&str>) = text.lines().partition(|line| line.split(' ').next() == Some(session.id.as_str()));
  let last = own.first().and_then(|line| {
    let mut numbers = line.split(' ').skip(1).map(str::parse::<u64>);
    let mut next = || numbers.next()?.ok();
    Some(Counts {
      new: next()?,
      cached: next()?,
      output: next()?,
      calls: next()?,
    })
  });
  let last = if session.begun { Some(Counts::default()) } else { last };
  let mut lines: Vec<String> = others.iter().map(|line| format!("{}\n", line)).collect();
  lines.push(format!("{} {} {} {} {}\n", session.id, total.new, total.cached, total.output, total.calls));
  fs::write(totals_path(), lines.concat())?;
  let since = |last: Counts| {
    Some(Counts {
      new: total.new.checked_sub(last.new)?,
      cached: total.cached.checked_sub(last.cached)?,
      output: total.output.saturating_sub(last.output),
      calls: total.calls.saturating_sub(last.calls),
    })
  };
  Ok(last.and_then(since))
}

pub(crate) const REVIEWER: &str = "reviewer";

#[derive(Clone, PartialEq)]
struct Run {
  entry: String,
  inner: usize,
  round: usize,
  agent: String,
}

/// What an agent's runs in one round of a step spent, and the model it said it is.
pub(crate) struct Spent {
  run: Run,
  pub(crate) new: u64,
  pub(crate) cached: u64,
  pub(crate) model: Option<String>,
}

impl Spent {
  pub(crate) fn place(&self) -> (&str, usize) {
    (&self.run.entry, self.run.inner)
  }

  pub(crate) fn round(&self) -> usize {
    self.run.round
  }

  pub(crate) fn said_nothing(&self) -> bool {
    self.model.is_none() && self.new + self.cached == 0
  }

  pub(crate) fn told(&self) -> Agent {
    Agent {
      round: self.run.round,
      agent: self.run.agent.clone(),
      new: self.new,
      cached: self.cached,
      model: self.model.clone(),
    }
  }

  fn line(&self) -> String {
    let Run { entry, inner, round, agent } = &self.run;
    let model = self.model.as_ref().map_or_else(String::new, |model| format!(" {}", model));
    format!("{} {} {} {} {} {}{}\n", entry, inner, round, agent, self.new, self.cached, model)
  }
}

fn spent(line: &str) -> Option<Spent> {
  let words: Vec<&str> = line.splitn(7, ' ').collect();
  let (place, agent, counts, model) = match words[..] {
    [entry, inner, round, new, cached] => ((entry, inner, round), REVIEWER, [new, cached], None),
    [entry, inner, round, agent, new, cached] => ((entry, inner, round), agent, [new, cached], None),
    [entry, inner, round, agent, new, cached, model] => ((entry, inner, round), agent, [new, cached], Some(String::from(model))),
    _ => return None,
  };
  let run = Run {
    entry: String::from(place.0),
    inner: place.1.parse().ok()?,
    round: place.2.parse().ok()?,
    agent: String::from(agent),
  };
  Some(Spent {
    run,
    new: counts[0].parse().ok()?,
    cached: counts[1].parse().ok()?,
    model,
  })
}

pub(crate) fn runs(name: &str) -> Vec<Spent> {
  fs::read_to_string(tokens_path(name)).unwrap_or_default().lines().filter_map(spent).collect()
}

fn locked(path: &Path) -> std::io::Result<fs::File> {
  let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
  file.lock()?;
  Ok(file)
}

fn add_run(name: &str, run: &Run, tokens: Counts, model: Option<String>) -> std::io::Result<()> {
  let _held = locked(&tokens_path(name).with_extension("tokens.lock"))?;
  let mut runs = runs(name);
  match runs.iter_mut().find(|had| had.run == *run) {
    Some(had) => {
      had.new += tokens.new;
      had.cached += tokens.cached;
      had.model = model.or(had.model.take());
    }
    None => runs.push(Spent {
      run: run.clone(),
      new: tokens.new,
      cached: tokens.cached,
      model,
    }),
  }
  fs::write(tokens_path(name), runs.iter().map(Spent::line).collect::<String>())
}

pub(crate) fn now_millis() -> u64 {
  std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
}

fn uncounted(kept: std::io::Result<()>) {
  if let Err(error) = kept {
    warn::warn(format!("cannot write the token counts in {}: {}", FOLDER, error));
  }
}

#[derive(Default)]
struct Told {
  session: Option<Session>,
  spent: Counts,
  used: Used,
}

/// A log being written, and the record of its run beside it.
struct Open {
  path: PathBuf,
  record: Option<PathBuf>,
  file: fs::File,
}

impl Open {
  /// Opens a log for one more run, after a blank line and what it holds, or emptied when it begins anew.
  fn begin(path: PathBuf, record: PathBuf, anew: bool, run: &str) -> std::io::Result<Open> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(FOLDER)))?;
    let mut file = fs::OpenOptions::new().append(true).create(true).open(&path)?;
    if anew {
      file.set_len(0)?;
    }
    if file.metadata()?.len() > 0 {
      writeln!(file)?;
    }
    fs::write(&record, run)?;
    Ok(Open { path, record: Some(record), file })
  }
}

#[derive(Clone)]
pub(crate) struct Log {
  files: Arc<Mutex<Vec<Open>>>,
  mask: Option<String>,
  warned: Arc<AtomicBool>,
  counted: Option<(String, Run)>,
  named: bool,
  told: Arc<Mutex<Told>>,
  started: Option<u64>,
  scored: Arc<Mutex<Option<(String, usize)>>>,
  printed: Arc<std::sync::atomic::AtomicUsize>,
}

impl Log {
  pub(crate) fn begin(name: &str, agent: &str, step: usize, title: &str, mask: Option<&str>, counted: Option<(String, usize, usize)>, chained: bool) -> Log {
    let place = counted.as_ref().map(|(entry, inner, _)| (entry.clone(), *inner));
    let round = counted.map_or(1, |(_, _, round)| round);
    let written = place.as_ref().map(|(entry, inner)| format!("place {} {}", entry, inner));
    let _ = fs::create_dir_all(FOLDER);
    let _held = record_lock(&run_path(name));
    let record = fs::read_to_string(run_path(name)).unwrap_or_default();
    let last = field(&record, "place").map(|place| format!("place {}", place));
    let placed_same = written.is_some() && last == written;
    let same_step = placed_same || chained;
    let started = now_millis();
    let placed = written.map_or_else(String::new, |written| format!("{}\n", written));
    let driver = process::identity(std::process::id()).map_or_else(String::new, |own| format!("pid {} {} {}\n", own.pid, own.start, own.boot));
    let run = format!("{}started {}\n{}head {} step {}: {}\n", driver, started, placed, agent, step, title);
    let own = place.as_ref().map(|(entry, inner)| (kept_path(name, entry, *inner, "log"), kept_path(name, entry, *inner, "run"), false));
    let mut files = Vec::new();
    for (path, record, anew) in [(log_path(name), run_path(name), !same_step)].into_iter().chain(own) {
      match Open::begin(path.clone(), record, anew, &run) {
        Ok(open) => files.push(open),
        Err(error) => warn::warn(format!("cannot write {}: {}", path.display(), error)),
      }
    }
    let mut log = Log::over(files, mask);
    for line in [format!("{} step {}: {}", agent, step, title), format!("run: started {} {} round {}", started, agent, round)] {
      log.note(&line);
    }
    log.counted = place.map(|(entry, inner)| {
      let agent = String::from(agent);
      (String::from(name), Run { entry, inner, round, agent })
    });
    if let Some((name, run)) = log.counted.as_ref().filter(|_| agent == REVIEWER) {
      uncounted(add_run(name, run, Counts::default(), None));
    }
    log.started = Some(started);
    log.scored = Arc::new(Mutex::new(Some((String::from(agent), step))));
    log
  }

  /// Shows the agent under the name its hook was given, whatever model it says it is.
  pub(crate) fn named(mut self, name: Option<String>) -> Log {
    if let Some(model) = name {
      if self.files.lock().is_ok_and(|files| !files.is_empty()) {
        let line = serde_json::to_string(&ModelLine { model }).expect("a line of one string");
        if let Some(problem) = self.append(line.as_bytes()) {
          warn::warn(problem);
        }
      } else if let Some((name, run)) = &self.counted {
        uncounted(add_run(name, run, Counts::default(), Some(model)));
      }
      self.named = true;
    }
    self
  }

  pub(crate) fn none() -> Log {
    Log::over(Vec::new(), None)
  }

  #[cfg(test)]
  pub(crate) fn into_file(path: PathBuf) -> Log {
    let file = fs::File::create(&path).unwrap();
    Log::over(vec![Open { path, record: None, file }], None)
  }

  fn over(files: Vec<Open>, mask: Option<&str>) -> Log {
    Log {
      files: Arc::new(Mutex::new(files)),
      mask: mask.map(String::from),
      warned: Arc::new(AtomicBool::new(false)),
      counted: None,
      named: false,
      told: Arc::new(Mutex::new(Told::default())),
      started: None,
      scored: Arc::new(Mutex::new(None)),
      printed: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    }
  }

  fn append(&self, line: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(line);
    let text = match &self.mask {
      Some(id) if !id.is_empty() => text.replace(id.as_str(), "<id>"),
      _ => text.into_owned(),
    };
    if self.named && model_line(&text).is_some() {
      return None;
    }
    let mut files = self.files.lock().ok().filter(|files| !files.is_empty())?;
    if let Some(counted) = &self.counted {
      uncounted(self.count(counted, &text));
    }
    let mut failed = None;
    for open in files.iter_mut() {
      if let Err(error) = writeln!(open.file, "{}", text.trim_end_matches('\r')) {
        failed.get_or_insert_with(|| format!("cannot write {}: {}", open.path.display(), error));
      }
    }
    failed.filter(|_| !self.warned.swap(true, Ordering::SeqCst))
  }

  fn count(&self, (name, run): &(String, Run), text: &str) -> std::io::Result<()> {
    if let Some(model) = model_line(text) {
      return add_run(name, run, Counts::default(), Some(model));
    }
    let Ok(mut told) = self.told.lock() else { return Ok(()) };
    if let Some(session) = session_line(text) {
      told.session = Some(session);
    }
    let spent = match (token_line(text), total_line(text), told.session.as_ref()) {
      (Some(spent), _, _) => Some(spent),
      (None, Some(total), Some(session)) => spent_since(session, total)?,
      _ => None,
    };
    let Some(spent) = spent else { return Ok(()) };
    let sum = told.spent;
    told.spent = Counts {
      new: sum.new + spent.new,
      cached: sum.cached + spent.cached,
      output: sum.output + spent.output,
      calls: sum.calls + spent.calls,
    };
    add_run(name, run, spent, None)
  }

  /// Follows the agent's own words. One that quotes a marked warning is set in by a space, so it never counts as one.
  pub(crate) fn follow<R: std::io::Read + Send + 'static>(&self, stream: R, into: Option<Arc<Mutex<Vec<u8>>>>) -> std::thread::JoinHandle<()> {
    self.follow_marked(stream, into, |line| if line.starts_with(WARNED.as_bytes()) { " " } else { "" })
  }

  /// Follows what an agent's own program prints beside the agent's words, but for the lines saga counts from.
  pub(crate) fn follow_errors<R: std::io::Read + Send + 'static>(&self, stream: R, into: Option<Arc<Mutex<Vec<u8>>>>) -> std::thread::JoinHandle<()> {
    self.follow_marked(stream, into, |line| if counts(&String::from_utf8_lossy(line)) { "" } else { WARNED })
  }

  pub(crate) fn follow_tool<R: std::io::Read + Send + 'static>(&self, stream: R, into: Option<Arc<Mutex<Vec<u8>>>>) -> std::thread::JoinHandle<()> {
    self.follow_marked(stream, into, |_| "tool+ ")
  }

  fn follow_marked<R: std::io::Read + Send + 'static>(&self, mut stream: R, into: Option<Arc<Mutex<Vec<u8>>>>, mark: fn(&[u8]) -> &'static str) -> std::thread::JoinHandle<()> {
    let log = self.clone();
    std::thread::spawn(move || {
      let write = |line: &[u8]| {
        log.printed.fetch_add(1, Ordering::SeqCst);
        if let Some(problem) = log.append(&[mark(line).as_bytes(), line].concat()) {
          warn::warn(problem);
        }
      };
      let mut pending = Vec::new();
      let mut chunk = [0u8; 4096];
      while let Ok(count) = stream.read(&mut chunk) {
        if count == 0 {
          break;
        }
        if let Some(into) = &into
          && let Ok(mut held) = into.lock()
        {
          held.extend_from_slice(&chunk[..count]);
        }
        pending.extend_from_slice(&chunk[..count]);
        while let Some(at) = pending.iter().position(|byte| *byte == b'\n') {
          let line: Vec<u8> = pending.drain(..=at).collect();
          write(&line[..line.len() - 1]);
        }
      }
      if !pending.is_empty() {
        write(&pending);
      }
    })
  }

  pub(crate) fn used(&self, used: Used) {
    let _ = self.told.lock().map(|mut told| told.used = used);
  }

  pub(crate) fn note(&self, line: &str) {
    if let Some(problem) = self.append(line.as_bytes()) {
      warn::warn(problem);
    }
  }

  pub(crate) fn end(&self, outcome: &str) {
    let at = now_millis();
    let scored = self.scored.lock().ok().and_then(|mut scored| scored.take());
    if let (Some((agent, step)), Some(started)) = (scored, self.started) {
      let printed = self.printed.load(Ordering::SeqCst);
      let outcome = outcome.lines().next().unwrap_or_default();
      let (spent, used) = self.told.lock().map(|told| (told.spent, told.used)).unwrap_or_default();
      let took = at.saturating_sub(started);
      let numbers = [took, printed as u64, spent.new, spent.cached, spent.output, spent.calls, used.cpu, used.memory].map(|number| number.to_string());
      history::record(&[format!("Run ended on step {}: {} {} {}", step, agent, outcome, numbers.join(" "))]);
    }
    let Ok(mut files) = self.files.lock() else { return };
    let outcome = outcome.lines().next().unwrap_or_default();
    for mut open in files.drain(..) {
      if let Err(error) = writeln!(open.file, "run: ended {} {}", at, outcome) {
        warn::warn(format!("cannot write {}: {}", open.path.display(), error));
      }
      let Some(record) = open.record else { continue };
      let ended = format!("ended {}\noutcome {}\n", at, outcome);
      let appended = fs::OpenOptions::new().append(true).open(&record).and_then(|mut file| file.write_all(ended.as_bytes()));
      if let Err(error) = appended {
        warn::warn(format!("cannot write {}: {}", record.display(), error));
      }
    }
  }
}

pub(crate) fn remove(name: &str) {
  let _ = fs::remove_file(log_path(name));
  let _ = fs::remove_file(run_path(name));
  let _ = fs::remove_file(tokens_path(name));
  let _ = fs::remove_file(PathBuf::from(FOLDER).join(format!("{}.tokens.lock", name)));
  let _ = fs::remove_dir_all(PathBuf::from(FOLDER).join(name));
}

fn field<'a>(record: &'a str, key: &str) -> Option<&'a str> {
  record.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
}

fn driver(record: &str) -> Option<Identity> {
  let mut parts = field(record, "pid")?.split(' ');
  Some(Identity {
    pid: parts.next()?.parse().ok()?,
    start: parts.next()?.parse().ok()?,
    boot: parts.next()?.to_string(),
  })
}

pub(crate) fn log(name: &str, here: &Path) -> Option<form::Log> {
  told(&log_path(name), &run_path(name), here)
}

pub(crate) fn kept_log(name: &str, entry: &str, inner: usize, here: &Path) -> Option<form::Log> {
  told(&kept_path(name, entry, inner, "log"), &kept_path(name, entry, inner, "run"), here)
}

/// A log and the run it is of. One whose saga is gone ended when it last wrote.
fn told(log: &Path, record: &Path, here: &Path) -> Option<form::Log> {
  let first = first_line(log)?;
  let record = fs::read_to_string(record).unwrap_or_default();
  let started = field(&record, "started").and_then(|at| at.parse().ok()).unwrap_or_default();
  let ended = field(&record, "ended").and_then(|at| at.parse().ok());
  let runs = ended.is_none() && driver(&record).is_some_and(|driver| process::alive(&driver));
  let written = || fs::metadata(log).and_then(|found| found.modified()).ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|since| since.as_millis() as u64);
  Some(form::Log {
    path: here.join(log),
    agent: field(&record, "head").map_or(first, String::from),
    started,
    ended: if runs { None } else { ended.or_else(written).or(Some(started)) },
    outcome: ended.and_then(|_| field(&record, "outcome")).filter(|outcome| !outcome.is_empty()).map(String::from),
  })
}

fn first_line(log: &Path) -> Option<String> {
  use std::io::BufRead;
  let mut line = String::new();
  std::io::BufReader::new(fs::File::open(log).ok()?).read_line(&mut line).ok()?;
  line.strip_suffix('\n').map(String::from)
}

#[cfg(test)]
mod tests {
  use super::*;
  use lib::spawn::{Start, command, drain, wait};
  use std::process::Stdio;

  fn unwritable() -> Log {
    let file = fs::File::open("/dev/null").unwrap();
    let path = PathBuf::from("/dev/null");
    Log::over(vec![Open { path, record: None, file }], None)
  }

  #[test]
  fn the_first_failed_append_gives_its_warning() {
    let log = unwritable();

    let warned = log.append(b"a line");

    assert!(warned.is_some_and(|warning| warning.starts_with("cannot write /dev/null: ")));
  }

  #[test]
  fn a_failed_append_after_the_first_warns_no_more() {
    let log = unwritable();
    log.append(b"a line");

    assert_eq!(log.append(b"another line"), None);
  }

  #[test]
  fn an_ended_log_takes_no_more_lines() {
    let log = unwritable();
    log.end("approved");

    assert_eq!(log.append(b"a late line"), None);
  }

  #[test]
  fn a_run_whose_pid_went_to_another_process_has_ended() {
    let path = std::env::temp_dir().join(format!("agents-run-{}", std::process::id()));
    let log = path.with_extension("log");
    fs::write(&log, "reviewer step 1: Review it\n").unwrap();
    let own = process::identity(std::process::id()).unwrap();
    let line = |start: u64| {
      fs::write(&path, format!("pid {} {} {}\nstarted 5\n", own.pid, start, own.boot)).unwrap();
      let told = told(&log, &path, Path::new("/here")).unwrap();
      (told.started, told.ended.is_some())
    };
    let stands = (line(own.start), line(own.start + 1));
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&log);

    assert_eq!(stands, ((5, false), (5, true)));
  }

  #[test]
  fn each_line_reaches_the_log_as_the_command_prints_it() {
    let path = std::env::temp_dir().join(format!("spawn-log-{}", std::process::id()));
    let log = Log::into_file(path.clone());
    let mut child = command("echo one; sleep 1; echo two", Start::Now, &[]).stdout(Stdio::piped()).spawn().unwrap();
    let readers = vec![log.follow(child.stdout.take().unwrap(), None)];
    std::thread::sleep(std::time::Duration::from_millis(500));
    let early = std::fs::read_to_string(&path).unwrap();

    wait(&mut child, std::time::Duration::from_secs(5), std::time::Duration::from_millis(10)).unwrap();
    assert!(drain(readers, std::time::Duration::from_secs(1)));
    let whole = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    assert!(early.contains("one") && !early.contains("two"), "{}", early);
    assert!(whole.contains("one") && whole.contains("two"), "{}", whole);
  }
}

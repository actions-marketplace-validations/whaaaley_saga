mod left;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const PATIENCE: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(300);

struct Place(PathBuf);

impl Drop for Place {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
    left::nothing_in(&self.0);
  }
}

impl Place {
  /// Its folder is in /tmp, since a socket's path may hold only 104 bytes on macOS, whose temporary folder already takes half of them.
  fn new() -> Place {
    let made = Path::new("/tmp").join(format!("saga-watch-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
    for folder in ["home", "run", "project", "other", "bin"] {
      fs::create_dir_all(made.join(folder)).unwrap();
    }
    let place = Place(fs::canonicalize(made).unwrap());
    if fs::hard_link(env!("CARGO_BIN_EXE_saga"), place.at("bin/saga")).is_err() {
      fs::copy(env!("CARGO_BIN_EXE_saga"), place.at("bin/saga")).unwrap();
    }
    place
  }

  fn at(&self, name: &str) -> PathBuf {
    self.0.join(name)
  }

  fn socket(&self) -> PathBuf {
    self.at("run/saga-window-windows.sock")
  }

  fn command(&self, args: &[&str]) -> Command {
    let mut command = Command::new(self.at("bin/saga"));
    command.args(args).current_dir(self.at("project")).env_clear();
    command.env("HOME", self.at("home")).env("XDG_RUNTIME_DIR", self.at("run")).env("PATH", self.at("bin"));
    command.envs(std::env::var_os("LLVM_PROFILE_FILE").map(|file| ("LLVM_PROFILE_FILE", file)));
    command
  }

  fn run(&self, args: &[&str]) -> Output {
    self.command(args).stdin(Stdio::null()).output().unwrap()
  }

  fn watch(&self) -> Watch {
    Watch::spawn(self.command(&["watch"]))
  }

  fn ready(&self) -> Watch {
    let watch = self.watch();
    assert_eq!(watch.next(), "ready");
    watch
  }
}

struct Watch {
  child: Child,
  asks: Option<ChildStdin>,
  lines: Receiver<String>,
}

impl Drop for Watch {
  fn drop(&mut self) {
    self.asks = None;
    let ends = Instant::now() + PATIENCE;
    while Instant::now() < ends && self.child.try_wait().is_ok_and(|status| status.is_none()) {
      std::thread::sleep(Duration::from_millis(5));
    }
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

impl Watch {
  fn spawn(mut command: Command) -> Watch {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (tell, lines) = channel();
    let printed = BufReader::new(child.stdout.take().unwrap());
    std::thread::spawn(move || printed.lines().map_while(Result::ok).try_for_each(|line| tell.send(line)));
    Watch { asks: child.stdin.take(), child, lines }
  }

  fn ask(&mut self, line: &str) {
    writeln!(self.asks.as_mut().unwrap(), "{}", line).unwrap();
  }

  fn next(&self) -> String {
    self.lines.recv_timeout(PATIENCE).expect("a line")
  }

  fn until(&self, wanted: &str) {
    let ends = Instant::now() + PATIENCE;
    while self.lines.recv_timeout(ends.saturating_duration_since(Instant::now())).unwrap_or_else(|_| panic!("no {:?}", wanted)) != wanted {}
  }

  fn quiet(&self) {
    assert_eq!(self.lines.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
  }

  fn drain(&self) {
    while self.lines.recv_timeout(QUIET).is_ok() {}
  }

  fn settle(&mut self, probe: &Path) {
    fs::create_dir_all(probe).unwrap();
    self.ask(&format!("watch {}", probe.display()));
    let seen = format!("changed {}\tseen", probe.display());
    let ends = Instant::now() + PATIENCE;
    loop {
      fs::write(probe.join("seen"), "").unwrap();
      match self.lines.recv_timeout(Duration::from_millis(50)) {
        Ok(line) if line == seen => break,
        _ => assert!(Instant::now() < ends, "never watched {}", probe.display()),
      }
    }
    self.drain();
  }

  fn ended(&mut self) -> (i32, String) {
    self.asks = None;
    let ends = Instant::now() + PATIENCE;
    let status = loop {
      match self.child.try_wait().unwrap() {
        Some(status) => break status,
        None => assert!(Instant::now() < ends, "still running"),
      }
      std::thread::sleep(Duration::from_millis(10));
    };
    let mut said = String::new();
    self.child.stderr.take().unwrap().read_to_string(&mut said).unwrap();
    (status.code().unwrap(), said)
  }
}

fn words(output: &Output) -> String {
  String::from_utf8_lossy(&[output.stdout.as_slice(), output.stderr.as_slice()].concat()).into_owned()
}

#[test]
fn a_changed_file_is_told_by_its_folder_and_name() {
  let place = Place::new();
  let mut watch = place.ready();
  let folder = place.at("project");
  watch.ask(&format!("watch {}", folder.display()));
  watch.settle(&place.at("probe"));

  fs::write(folder.join("a.txt"), "a").unwrap();
  watch.until(&format!("changed {}\ta.txt", folder.display()));
  watch.drain();
  fs::rename(folder.join("a.txt"), folder.join("b.txt")).unwrap();
  watch.until(&format!("changed {}\tb.txt", folder.display()));
  watch.drain();
  fs::remove_file(folder.join("b.txt")).unwrap();
  watch.until(&format!("changed {}\tb.txt", folder.display()));
}

#[test]
fn nothing_is_told_while_nothing_changes() {
  let place = Place::new();
  let mut watch = place.ready();
  watch.ask(&format!("watch {}", place.at("project").display()));
  watch.settle(&place.at("probe"));

  watch.quiet();
}

#[test]
fn a_folder_that_comes_later_is_told_and_then_watched() {
  let place = Place::new();
  let mut watch = place.ready();
  let folder = place.at("project/one/two");
  watch.ask(&format!("watch {}", folder.display()));
  watch.settle(&place.at("probe"));

  fs::create_dir_all(&folder).unwrap();
  watch.until(&format!("changed {}\t", folder.display()));
  watch.drain();
  fs::write(folder.join("a.txt"), "a").unwrap();
  watch.until(&format!("changed {}\ta.txt", folder.display()));
}

#[test]
fn a_folder_no_longer_asked_for_is_told_no_more() {
  let place = Place::new();
  let mut watch = place.ready();
  let folder = place.at("project");
  watch.ask(&format!("watch {}", folder.display()));
  watch.ask(&format!("done {}", folder.display()));
  watch.settle(&place.at("probe"));

  fs::write(folder.join("a.txt"), "a").unwrap();

  watch.quiet();
}

#[test]
fn a_tab_a_newline_and_a_backslash_in_a_path_stay_on_one_line() {
  let place = Place::new();
  let mut watch = place.ready();
  let folder = place.at("project/a\tb\\c\nd");
  fs::create_dir(&folder).unwrap();
  let asked = format!("{}/a\\tb\\\\c\\nd", place.at("project").display());
  watch.ask(&format!("watch {}", asked));
  watch.settle(&place.at("probe"));

  fs::write(folder.join("e\tf"), "").unwrap();

  watch.until(&format!("changed {}\te\\tf", asked));
}

#[test]
fn a_line_it_cannot_read_ends_it() {
  let place = Place::new();
  let mut watch = place.ready();

  watch.ask("look here");

  let ends = Instant::now() + PATIENCE;
  while watch.child.try_wait().unwrap().is_none() {
    assert!(Instant::now() < ends, "still running");
    std::thread::sleep(Duration::from_millis(10));
  }
  assert_eq!(watch.ended(), (2, String::from("saga watch: cannot read look here\n")));
}

#[test]
fn closing_its_input_ends_it_and_frees_the_socket() {
  let place = Place::new();
  let mut watch = place.ready();
  assert!(place.socket().exists());
  assert_eq!(fs::metadata(place.socket()).unwrap().permissions().mode() & 0o077, 0);

  assert_eq!(watch.ended(), (0, String::new()));
  assert!(!place.socket().exists());
}

#[test]
fn a_second_start_ends_and_leaves_the_first() {
  let place = Place::new();
  let first = place.ready();

  let mut second = place.watch();

  assert_eq!(second.next(), "joined");
  assert_eq!(second.ended().0, 0);
  first.quiet();
  assert!(place.socket().exists());
}

#[test]
fn saga_window_leaves_the_window_open_on_windows_the_only_one() {
  let place = Place::new();
  let watch = place.ready();

  let ran = place.run(&["window"]);

  assert_eq!((ran.status.code(), words(&ran).as_str()), (Some(0), ""));
  watch.quiet();
}

#[test]
fn saga_window_and_watch_take_no_word() {
  let place = Place::new();

  for args in [["window", "--all"], ["window", "-a"], ["window", "."], ["window", "--tab"], ["watch", "--all"], ["watch", "."]] {
    let ran = place.run(&args);

    assert_eq!(ran.status.code(), Some(2), "{args:?}");
    assert!(words(&ran).contains("usage: saga"), "{}", words(&ran));
  }
}

#[test]
fn with_no_window_on_windows_saga_window_looks_for_the_linux_one() {
  let place = Place::new();

  let ran = place.run(&["window"]);

  assert_eq!(ran.status.code(), Some(2), "{}", words(&ran));
  assert!(words(&ran).contains("saga-window not found"), "{}", words(&ran));
}

#[test]
fn a_socket_left_by_a_killed_one_is_replaced() {
  let place = Place::new();
  let mut killed = place.ready();
  killed.child.kill().unwrap();
  killed.child.wait().unwrap();
  assert!(place.socket().exists());

  let _watch = place.ready();

  assert_eq!(place.run(&["window"]).status.code(), Some(0));
}

#[test]
fn without_a_runtime_folder_it_holds_no_socket() {
  let place = Place::new();
  let mut first = place.command(&["watch"]);
  let mut second = place.command(&["watch"]);
  first.env_remove("XDG_RUNTIME_DIR");
  second.env_remove("XDG_RUNTIME_DIR");

  let watches = [Watch::spawn(first), Watch::spawn(second)];

  assert_eq!([watches[0].next(), watches[1].next()], ["ready", "ready"]);
  assert!(!place.socket().exists());
}

// A Mac's disk refuses such a name.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_name_that_is_not_utf_8_is_told_as_the_folder_alone() {
  let place = Place::new();
  let mut watch = place.ready();
  let folder = place.at("project");
  watch.ask(&format!("watch {}", folder.display()));
  watch.settle(&place.at("probe"));

  fs::write(folder.join(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"a\xff")), "").unwrap();

  watch.until(&format!("changed {}\t", folder.display()));
}

#[test]
fn another_file_in_the_socket_s_place_is_left_and_refused() {
  let place = Place::new();
  fs::write(place.socket(), "mine").unwrap();

  let ran = place.run(&["watch"]);

  assert_eq!(ran.status.code(), Some(2));
  assert!(words(&ran).contains("cannot share a window through"), "{}", words(&ran));
  assert_eq!(fs::read_to_string(place.socket()).unwrap(), "mine");
}

#[test]
fn the_usage_line_leaves_watch_out() {
  let place = Place::new();

  let said = words(&place.run(&["nonsense"]));

  let usage = said.lines().next().unwrap();
  assert!(usage.contains("usage: saga") && !usage.contains("watch"), "{}", said);
}

// The folder is reached through a link, as a temporary folder may be, while the process's own folder is the real one.
#[cfg(target_os = "linux")]
#[test]
fn a_process_left_in_a_deleted_folder_fails_its_test_and_is_stopped() {
  let place = Place::new();
  std::os::unix::fs::symlink(place.at("project"), place.at("link")).unwrap();
  let folder = place.at("link/gone");
  fs::create_dir(&folder).unwrap();
  let mut process = Command::new("sleep").arg("600").current_dir(&folder).spawn().unwrap();
  fs::remove_dir(&folder).unwrap();
  let failed = std::panic::catch_unwind(|| left::nothing_in_within(&folder, Duration::ZERO));
  let ends = Instant::now() + PATIENCE;
  let stopped = loop {
    match process.try_wait().unwrap() {
      Some(_) => break true,
      None if Instant::now() > ends => break process.kill().is_err(),
      None => std::thread::sleep(Duration::from_millis(5)),
    }
  };
  let said = *failed.unwrap_err().downcast::<String>().unwrap();
  assert!(said.contains("sleep 600"), "{said}");
  assert!(stopped, "the process still ran");
}

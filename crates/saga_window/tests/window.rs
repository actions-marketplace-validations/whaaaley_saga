#[path = "../../saga/tests/left/mod.rs"]
mod left;

use std::path::Path;
use std::process::Command;

#[test]
fn a_later_project_that_is_not_a_directory_exits_2_with_usage_and_no_display() {
  let runtime = Runtime::new("later");

  let ended = runtime.window(&[".", "Cargo.toml"]);

  assert_eq!(ended.code, Some(2));
  assert!(ended.stderr.contains("usage"));
}

#[test]
fn a_project_that_is_not_a_directory_exits_2() {
  let runtime = Runtime::new("not-directory");

  let ended = runtime.window(&["Cargo.toml"]);

  assert_eq!(ended.code, Some(2));
}

fn built_version() -> String {
  saga_format::version::build_version(option_env!("SAGA_VERSION"))
}

#[test]
fn version_prints_the_window_s_one_line_and_exits_0_reading_no_config() {
  let runtime = Runtime::new("version");
  std::fs::create_dir_all(runtime.folder.join("saga")).unwrap();
  std::fs::write(runtime.folder.join("saga/config.toml"), "[saga-window\nsound = maybe\n").unwrap();
  std::fs::write(runtime.folder.join("saga/tabs.toml"), "not toml [").unwrap();

  for flag in ["--version", "-v"] {
    let ended = runtime.window(&[flag]);

    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(ended.stdout, format!("saga-window {}\n", built_version()));
    assert_eq!(ended.stderr, "");
  }
}

#[test]
fn version_beside_another_word_exits_2_with_usage() {
  let runtime = Runtime::new("version-beside");

  for args in [["--version", "."], ["-v", "-v"]] {
    let ended = runtime.window(&args);

    assert_eq!(ended.code, Some(2));
    assert!(ended.stderr.contains("usage"), "{}", ended.stderr);
    assert_eq!(ended.stdout, "");
  }
}

// A Mac always has a display.
#[cfg(not(target_os = "macos"))]
#[test]
fn saga_window_runs_the_window_beside_it_and_exits_as_it_does() {
  let runtime = Runtime::new("beside");

  let ended = runtime.saga(&["window"]);

  assert_eq!(ended.code, Some(2));
  assert!(ended.stderr.contains("no display to open a window on"), "{}", ended.stderr);
}

#[test]
fn a_milestone_to_show_is_refused_with_the_usage() {
  let runtime = Runtime::new("milestone");

  let ended = runtime.window(&["--tab", "bogus", "--show", "milestone:1"]);

  assert_eq!(ended.code, Some(2));
  assert!(ended.stderr.contains("usage: saga-window"), "{}", ended.stderr);
  assert!(!ended.stderr.contains("no started saga"), "{}", ended.stderr);
}

#[test]
fn a_tab_no_project_lists_is_refused_before_the_window_opens() {
  let runtime = Runtime::new("unlisted-tab");
  let project = runtime.folder.join("project");
  std::fs::create_dir_all(&project).unwrap();

  let ended = runtime.window(&["--tab", "bogus", project.to_str().unwrap()]);

  assert_eq!(ended.code, Some(2));
  assert!(ended.stderr.contains("no started saga bogus"));
}

// How a run ended, its exit code, or none when it outlived its deadline and was killed, and its standard error.
struct Ended {
  code: Option<i32>,
  stdout: String,
  stderr: String,
}

const DEADLINE: std::time::Duration = std::time::Duration::from_secs(20);

// A runtime folder of its own for each test, so no run can reach the socket of the user's own window.
struct Runtime {
  folder: std::path::PathBuf,
}

impl Runtime {
  /// Its folder is in /tmp, since a socket's path may hold only 104 bytes on macOS, whose temporary folder already takes half of them.
  fn new(name: &str) -> Runtime {
    let folder = Path::new("/tmp").join(format!("saga-window-test-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    Runtime { folder }
  }

  fn window(&self, args: &[&str]) -> Ended {
    self.run(Command::new(env!("CARGO_BIN_EXE_saga-window")).args(args))
  }

  fn saga(&self, args: &[&str]) -> Ended {
    self.run(Command::new(Path::new(env!("CARGO_BIN_EXE_saga-window")).with_file_name("saga")).args(args))
  }

  // Runs with no display in its own process group under the deadline, with standard error written to a file, so
  // neither a window that would open nor a descendant holding a pipe can hang the test.
  fn run(&self, command: &mut Command) -> Ended {
    self.run_until(command, None, || false)
  }

  // The lock file of the window that listens in this folder.
  fn lock(&self) -> Option<std::path::PathBuf> {
    let found = std::fs::read_dir(&self.folder).unwrap().flatten().map(|entry| entry.path());
    found.into_iter().find(|path| path.extension().is_some_and(|extension| extension == "sock")).map(|path| path.with_extension("lock"))
  }

  // Runs as `run` does, on the display named if any, and ends the program as soon as `done` holds.
  fn run_until(&self, command: &mut Command, display: Option<&str>, done: impl Fn() -> bool) -> Ended {
    use std::os::unix::process::CommandExt;
    let stderr_path = self.folder.join("stderr");
    let stderr_file = std::fs::File::create(&stderr_path).unwrap();
    let stdout_path = self.folder.join("stdout");
    let stdout_file = std::fs::File::create(&stdout_path).unwrap();
    let mut child = command
      .process_group(0)
      .env("XDG_RUNTIME_DIR", &self.folder)
      .env("XDG_STATE_HOME", &self.folder)
      .env("XDG_CONFIG_HOME", &self.folder)
      .env("HOME", &self.folder)
      .env_remove("DISPLAY")
      .env("WAYLAND_DISPLAY", display.unwrap_or_default())
      .stdin(std::process::Stdio::null())
      .stdout(stdout_file)
      .stderr(stderr_file)
      .spawn()
      .unwrap();
    let deadline = std::time::Instant::now() + DEADLINE;
    let code = loop {
      if let Some(status) = child.try_wait().unwrap() {
        break status.code();
      }
      if done() || std::time::Instant::now() > deadline {
        break None;
      }
      std::thread::sleep(std::time::Duration::from_millis(50));
    };
    // Every descendant goes too, whether the run ended or timed out, since a window started under it would outlive it.
    Command::new("kill").args(["-KILL", "--", &format!("-{}", child.id())]).stderr(std::process::Stdio::null()).status().unwrap();
    let _ = child.wait();
    let stderr = std::fs::read_to_string(&stderr_path).unwrap();
    let stdout = std::fs::read_to_string(&stdout_path).unwrap();
    Ended { code, stdout, stderr }
  }
}

impl Drop for Runtime {
  fn drop(&mut self) {
    let _ = std::fs::remove_dir_all(&self.folder);
    left::nothing_in(&self.folder);
  }
}

// Stands in for an open window on the runtime folder's socket, and hangs up unanswered on the first `silent` callers, as a restarting window does.
fn window_open(runtime: &Runtime, silent: usize) {
  use std::io::Write;
  let listener = std::os::unix::net::UnixListener::bind(runtime.folder.join("saga-window.sock")).unwrap();
  std::thread::spawn(move || {
    let answered = listener.incoming().flatten().skip(silent);
    answered.for_each(|mut stream| drop(stream.write_all(b"\n")));
  });
}

#[test]
fn a_second_start_opens_nothing_while_a_window_is_open() {
  for (name, silent) in [("second", 0), ("second-restarting", 1)] {
    let runtime = Runtime::new(name);
    window_open(&runtime, silent);

    for ended in [runtime.window(&[]), runtime.saga(&["window"])] {
      assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""), "{name}");
    }
  }
}

#[test]
fn the_one_window_listens_and_a_window_on_named_projects_does_not() {
  let runtime = Runtime::new("listens");
  let opened = |args: &[&str]| {
    let mut command = Command::new(env!("CARGO_BIN_EXE_saga-window"));
    command.args(args);
    command
  };

  runtime.run_until(&mut opened(&["."]), Some("none"), || runtime.lock().is_some());
  assert_eq!(runtime.lock(), None);
  let ended = runtime.run_until(&mut opened(&[]), Some("none"), || runtime.lock().is_some());

  assert!(runtime.lock().is_some(), "{:?} {}", ended.code, ended.stderr);
}

// A Mac always has a display.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_window_with_no_display_is_refused_before_it_takes_the_socket() {
  let runtime = Runtime::new("no-display");
  for args in [&["."][..], &[]] {
    let ended = runtime.window(args);

    assert_eq!((ended.code, ended.stderr.as_str()), (Some(2), "no display to open a window on: WAYLAND_DISPLAY and DISPLAY are not set\n"), "{:?}", args);
    assert_eq!(runtime.lock(), None);
  }
}

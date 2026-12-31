use crate::animation;
use crate::parse;
use crate::title_bar;
use crate::watch::{self, Batches, Sets};
use saga_format::sockets;
use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output, exit};
use std::{env, fs};

#[cfg(target_os = "linux")]
#[path = "desktop/linux.rs"]
mod desktop;
#[cfg(target_os = "macos")]
#[path = "desktop/mac.rs"]
mod desktop;

pub(crate) use desktop::PLAYER;

/// Nothing, as the watcher here needs no program inside WSL.
pub(crate) struct Link;

pub(crate) const PLAYER_NAME: &str = PLAYER;

pub(crate) fn before_window() {
  desktop::before_window();
}

#[cfg(target_os = "linux")]
pub(crate) fn frame(window: &gpui::Window, cx: &gpui::App) -> Option<title_bar::Frame> {
  let layout = cx.button_layout().unwrap_or_else(gpui::WindowButtonLayout::linux_default);
  title_bar::left_to_us(window.window_decorations(), layout, window.window_controls(), window.is_maximized(), window.is_window_active())
}

#[cfg(target_os = "macos")]
pub(crate) fn frame(_: &gpui::Window, _: &gpui::App) -> Option<title_bar::Frame> {
  None
}

/// The command that reads the desktop's setting, and its answer when less motion is asked for.
#[cfg(target_os = "linux")]
const LESS_MOTION: (&[&str], &str) = (&["gsettings", "get", "org.gnome.desktop.interface", "enable-animations"], "false");
#[cfg(target_os = "macos")]
const LESS_MOTION: (&[&str], &str) = (&["defaults", "read", "com.apple.universalaccess", "reduceMotion"], "1");

pub(crate) fn less_motion() -> bool {
  let (command, asked) = LESS_MOTION;
  animation::asks_less_motion(command, asked)
}

pub(crate) fn entered(args: Vec<String>) -> Vec<String> {
  args
}

pub(crate) fn shown(path: &Path) -> String {
  path.display().to_string()
}

pub(crate) fn resolved(project: &Path) -> PathBuf {
  fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf())
}

pub(crate) fn is_project(project: &Path) -> bool {
  project.is_dir()
}

pub(crate) fn sagas() -> Vec<PathBuf> {
  env::current_exe().map_or_else(|_| vec![PathBuf::from("saga")], |executable| parse::candidates(&executable))
}

pub(crate) fn command(program: &Path, project: &Path) -> Option<Command> {
  let mut command = Command::new(program);
  command.current_dir(project);
  Some(command)
}

pub(crate) fn missing(_: &Output) -> bool {
  false
}

pub(crate) fn opens(_: &str) -> bool {
  true
}

pub(crate) fn open(target: &OsStr) {
  let _ = Command::new(desktop::OPENER).arg(target).spawn();
}

pub(crate) fn opened_itself(path: &Path) -> io::Result<File> {
  OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
}

pub(crate) fn created_private(path: &Path) -> io::Result<File> {
  OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

pub(crate) fn replaced_by(mut command: Command) -> io::Error {
  let error = command.exec();
  unsafe {
    libc::signal(libc::SIGPIPE, libc::SIG_IGN);
  }
  error
}

pub(crate) fn build_of(metadata: &Metadata) -> Option<u64> {
  Some(metadata.ino())
}

pub(crate) fn play(player: &[String], sound: &[u8]) -> io::Result<ExitStatus> {
  desktop::play(player, sound)
}

pub(crate) fn trouble() -> Option<String> {
  None
}

/// Holds the socket of the one window on every saga, or ends when a window holds it already. A window on named projects alone holds none.
pub(crate) fn shared(alone: bool) -> Link {
  let socket = desktop::runtime().map(|runtime| Path::new(&runtime).join("saga-window.sock")).filter(|_| !alone);
  if socket.as_deref().is_some_and(sockets::answers) {
    exit(0);
  }
  if let Some(missing) = desktop::no_display() {
    eprintln!("no display to open a window on: {}", missing);
    exit(2);
  }
  let Some(path) = socket else { return Link };
  match sockets::listen(&path) {
    Ok(listener) => drop(std::thread::spawn(move || sockets::answer_each(&listener))),
    Err(error) if error.kind() == ErrorKind::AddrInUse && sockets::answers(&path) => exit(0),
    Err(error) => {
      eprintln!("cannot share a window through {}: {}", path.display(), error);
      exit(2);
    }
  }
  Link
}

pub(crate) fn start_watcher(_: Link, sets: Sets) -> Batches {
  watch::start_watcher(sets)
}

use crate::Outcome;
use saga_format::heard::{Heard, Wanted};
use saga_format::sockets::{answer, answers, listen};
use saga_format::watcher::Watcher;
use saga_format::watching::{Ask, Event, WINDOWS_SOCKET, ask_of, event_line};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct Held {
  listener: UnixListener,
  path: PathBuf,
}

impl Drop for Held {
  fn drop(&mut self) {
    let _ = std::fs::remove_file(&self.path);
  }
}

pub(crate) fn windows_socket() -> Option<PathBuf> {
  std::env::var_os("XDG_RUNTIME_DIR").filter(|folder| !folder.is_empty()).map(|folder| Path::new(&folder).join(WINDOWS_SOCKET))
}

pub(crate) fn watch() -> Outcome {
  let held = match windows_socket() {
    None => None,
    Some(path) if answers(&path) => return joined(),
    Some(path) => match listen(&path) {
      Ok(listener) => Some(Held { listener, path }),
      Err(error) => {
        let taken = error.kind() == ErrorKind::AddrInUse && answers(&path);
        let refused = anyhow::anyhow!("cannot share a window through {}: {}", path.display(), error);
        return taken.then(joined).unwrap_or(Err(refused));
      }
    },
  };
  if let Some(held) = &held {
    std::fs::set_permissions(&held.path, std::fs::Permissions::from_mode(0o600))?;
  }
  tell(&[Event::Ready])?;
  serve(Watcher::new()?, held.as_ref())
}

fn joined() -> Outcome {
  tell(&[Event::Joined])?;
  Ok(0)
}

fn tell(events: &[Event]) -> std::io::Result<()> {
  let text: String = events.iter().filter_map(event_line).flat_map(|line| [line, String::from("\n")]).collect();
  let mut out = std::io::stdout().lock();
  out.write_all(text.as_bytes()).and_then(|_| out.flush())
}

fn serve(mut watcher: Watcher, held: Option<&Held>) -> Outcome {
  let mut asks = File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
  let mut unread: Vec<u8> = Vec::new();
  let mut folders: Vec<PathBuf> = Vec::new();
  loop {
    let [asked, called, _] = woken([asks.as_raw_fd(), held.map_or(-1, |held| held.listener.as_raw_fd()), watcher.as_raw_fd()], watcher.reread_in());
    if asked {
      let mut read = [0u8; 16 * 1024];
      let count = asks.read(&mut read)?;
      if count == 0 {
        return Ok(0);
      }
      unread.extend_from_slice(&read[..count]);
      let lines = unread.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
      let taken: Vec<u8> = unread.drain(..lines).collect();
      let mut sets = Vec::new();
      for line in String::from_utf8_lossy(&taken).lines() {
        match ask_of(line) {
          Some(Ask::Watch(folder)) => sets.push((folder.clone(), vec![Wanted { folder, name: None }])),
          Some(Ask::Done(folder)) => sets.push((folder, Vec::new())),
          None => {
            eprintln!("saga watch: cannot read {}", line);
            return Ok(2);
          }
        }
      }
      for (folder, wanted) in &sets {
        folders.retain(|found| found != folder);
        if !wanted.is_empty() {
          folders.push(folder.clone());
        }
      }
      watcher.set(sets);
    }
    if let Some((stream, _)) = held.filter(|_| called).and_then(|held| held.listener.accept().ok()) {
      answer(stream);
    }
    let changed = watcher.wait(Duration::ZERO);
    tell(&changes(&watcher.heard, &folders, &changed))?;
  }
}

fn woken(descriptors: [i32; 3], within: Option<Duration>) -> [bool; 3] {
  let mut polls = descriptors.map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
  let millis = within.map_or(-1, |within| i32::try_from(within.as_millis()).unwrap_or(i32::MAX).saturating_add(1));
  unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as libc::nfds_t, millis) };
  polls.map(|poll| poll.revents != 0)
}

fn changes(heard: &[Heard], folders: &[PathBuf], changed: &[PathBuf]) -> Vec<Event> {
  let mut events: Vec<Event> = Vec::new();
  for report in heard {
    let event = match report {
      Heard::Overflow => Event::Lost,
      Heard::Changed { folder, .. } | Heard::Lost(folder) if !folders.contains(folder) => continue,
      Heard::Changed { folder, name } => Event::Changed { folder: folder.clone(), name: name.clone() },
      Heard::Lost(folder) => Event::Changed { folder: folder.clone(), name: String::new() },
    };
    if !events.contains(&event) {
      events.push(event);
    }
  }
  for folder in changed {
    let told = events.iter().any(|event| matches!(event, Event::Lost) || matches!(event, Event::Changed { folder: found, .. } if found == folder));
    if !told && folder.is_dir() {
      events.push(Event::Changed { folder: folder.clone(), name: String::new() });
    }
  }
  events
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn too_many_changes_are_told_as_lost_and_a_folder_gone_as_itself() {
    let gone = PathBuf::from("/nowhere/at/all");
    let folders = vec![gone.clone()];

    let told = changes(&[Heard::Overflow, Heard::Lost(gone.clone()), Heard::Lost(PathBuf::from("/other"))], &folders, &folders);

    assert_eq!(told, vec![Event::Lost, Event::Changed { folder: gone.clone(), name: String::new() }]);
    assert_eq!(changes(&[], &folders, &folders), Vec::new());
  }
}

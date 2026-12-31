use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

pub fn listen(path: &Path) -> std::io::Result<UnixListener> {
  let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path.with_extension("lock"))?;
  lock.lock()?;
  match UnixListener::bind(path) {
    Err(error) if error.kind() == ErrorKind::AddrInUse => {
      let refused = match UnixStream::connect(path) {
        Ok(_) => return Err(error),
        Err(connecting) => connecting.kind() == ErrorKind::ConnectionRefused,
      };
      let is_socket = fs::symlink_metadata(path)?.file_type().is_socket();
      if !refused || !is_socket {
        return Err(std::io::Error::new(ErrorKind::AlreadyExists, format!("{} is not a window's socket", path.display())));
      }
      fs::remove_file(path)?;
      UnixListener::bind(path)
    }
    bound => bound,
  }
}

pub const RESEND_FOR: Duration = Duration::from_secs(30);

/// Whether a window listens there.
pub fn answers(path: &Path) -> bool {
  answers_within(path, RESEND_FOR)
}

fn answers_within(path: &Path, patience: Duration) -> bool {
  let Ok(first) = UnixStream::connect(path) else { return false };
  let started = std::time::Instant::now();
  let mut connected = Ok(first);
  loop {
    if let Ok(stream) = connected
      && answered(stream)
    {
      return true;
    }
    if started.elapsed() >= patience {
      return false;
    }
    std::thread::sleep(Duration::from_millis(100));
    connected = UnixStream::connect(path);
  }
}

fn answered(mut stream: UnixStream) -> bool {
  let asked = stream.shutdown(std::net::Shutdown::Write);
  let timed = stream.set_read_timeout(Some(RESEND_FOR));
  let mut answer = [0u8; 1];
  asked.is_ok() && timed.is_ok() && stream.read(&mut answer).is_ok_and(|count| count == 1)
}

/// Answers every program that asks whether a window is here.
pub fn answer_each(listener: &UnixListener) {
  listener.incoming().flatten().for_each(answer);
}

pub fn answer(mut stream: UnixStream) {
  let _ = stream.write_all(b"\n");
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_open_window_answers_each_program_that_asks() {
    let folder = std::env::temp_dir().join(format!("saga-sockets-open-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("window.sock");
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || answer_each(&listener));

    let heard = [answers(&path), answers(&path)];
    let _ = fs::remove_dir_all(&folder);

    assert_eq!(heard, [true, true]);
  }

  #[test]
  fn a_window_that_hangs_up_without_an_answer_is_given_up_on() {
    let folder = std::env::temp_dir().join(format!("saga-sockets-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("window.sock");
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || listener.incoming().for_each(drop));

    let sent = answers_within(&path, Duration::from_millis(200));
    let _ = fs::remove_dir_all(&folder);

    assert!(!sent);
  }
}

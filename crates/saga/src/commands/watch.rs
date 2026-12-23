use crate::Outcome;
use saga_format::heard::{Heard, Wanted};
use saga_format::launch::{all_bytes, asked, launch_bytes};
use saga_format::sockets::{listen, request, send_bytes};
use saga_format::watcher::Watcher;
use saga_format::watching::{Ask, Event, WINDOWS_SOCKET, ask_of, event_line};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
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

pub(crate) fn resolved(projects: &[String]) -> anyhow::Result<Vec<PathBuf>> {
  let folder = |project: &String| std::fs::canonicalize(project).ok().filter(|path| path.is_dir());
  projects.iter().map(|project| folder(project).ok_or_else(|| anyhow::anyhow!("{} is not a folder", project))).collect()
}

pub(crate) fn watch(args: &[String]) -> Outcome {
  let bytes = match args {
    [all] if all == "--all" => all_bytes(),
    [] => launch_bytes(&resolved(&[String::from(".")])?, None),
    projects => launch_bytes(&resolved(projects)?, None),
  };
  let held = match windows_socket() {
    None => None,
    Some(path) if send_bytes(&path, &bytes) => return joined(),
    Some(path) => match listen(&path) {
      Ok(listener) => Some(Held { listener, path }),
      Err(error) => {
        let taken = error.kind() == ErrorKind::AddrInUse && send_bytes(&path, &bytes);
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
  let mut senders: VecDeque<(UnixStream, usize)> = VecDeque::new();
  loop {
    let [asked, sent, _] = woken([asks.as_raw_fd(), held.map_or(-1, |held| held.listener.as_raw_fd()), watcher.as_raw_fd()], watcher.reread_in());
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
          Some(Ask::Taken) => senders.front_mut().into_iter().for_each(|(_, left)| *left = left.saturating_sub(1)),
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
    if let Some((stream, events)) = held.filter(|_| sent).and_then(received) {
      tell(&events)?;
      senders.push_back((stream, events.len()));
    }
    while let Some((mut stream, _)) = senders.pop_front_if(|(_, left)| *left == 0) {
      let _ = stream.write_all(b"\n");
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

fn received(held: &Held) -> Option<(UnixStream, Vec<Event>)> {
  let (mut stream, _) = held.listener.accept().ok()?;
  let asked = asked(&request(&mut stream).ok()?);
  let mut events: Vec<Event> = asked.all.then_some(Event::All).into_iter().collect();
  match asked.preview {
    Some((project, saga)) => events.push(Event::Preview { project, saga }),
    None => events.extend(asked.projects.into_iter().map(Event::Sent)),
  }
  Some((stream, events))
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

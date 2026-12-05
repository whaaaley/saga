use crate::*;

// The socket the one window listens on, in the user's runtime folder, or none without one.
pub(crate) fn socket_path(runtime: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
  runtime.map(|folder| Path::new(folder).join("saga-window.sock"))
}

// Listens on the socket, replacing one a crashed window left, and refusing while another window answers on it.
// Starters hold a lock beside the socket while they look, so two never both take a stale socket for their own.
pub(crate) fn listen(path: &Path) -> std::io::Result<UnixListener> {
  let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path.with_extension("lock"))?;
  lock.lock()?;
  match UnixListener::bind(path) {
    Err(error) if error.kind() == ErrorKind::AddrInUse => {
      let refused = match UnixStream::connect(path) {
        Ok(_) => return Err(error),
        Err(connecting) => connecting.kind() == ErrorKind::ConnectionRefused,
      };
      // Only a socket nothing answers on is a crashed window's, so any other file there is left as it is.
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

// How long a sender keeps trying a window that closed its request unanswered, as one restarting onto a new build does.
pub(crate) const RESEND_FOR: Duration = Duration::from_secs(30);

// Sends the projects to the window answering on the socket, false when none answers. A window answers with one byte once
// the projects joined its list, and one that closes the request unanswered is sent it again until RESEND_FOR passes.
pub(crate) fn send(path: &Path, projects: &[PathBuf]) -> bool {
  let mut bytes = Vec::new();
  for project in projects {
    bytes.extend_from_slice(project.as_os_str().as_bytes());
    bytes.push(0);
  }
  let Ok(first) = UnixStream::connect(path) else { return false };
  let started = std::time::Instant::now();
  let mut connected = Ok(first);
  loop {
    if let Ok(stream) = connected
      && answered(stream, &bytes)
    {
      return true;
    }
    if started.elapsed() >= RESEND_FOR {
      return false;
    }
    std::thread::sleep(Duration::from_millis(100));
    connected = UnixStream::connect(path);
  }
}

// Whether the window took one request, answering it before closing.
pub(crate) fn answered(mut stream: UnixStream, bytes: &[u8]) -> bool {
  let written = stream.write_all(bytes).and_then(|_| stream.shutdown(std::net::Shutdown::Write));
  let timed = stream.set_read_timeout(Some(RESEND_FOR));
  let mut answer = [0u8; 1];
  written.is_ok() && timed.is_ok() && stream.read(&mut answer).is_ok_and(|count| count == 1)
}

// The projects one request names, each ended by a NUL byte.
pub(crate) fn requested(bytes: &[u8]) -> Vec<PathBuf> {
  bytes.split(|byte| *byte == 0).filter(|path| !path.is_empty()).map(|path| PathBuf::from(std::ffi::OsStr::from_bytes(path))).collect()
}

// The watched projects after a request: every watched one in its place, then each requested one not yet watched, once.
pub(crate) fn with_requested(watched: &[PathBuf], requested: Vec<PathBuf>) -> Vec<PathBuf> {
  let mut projects = watched.to_vec();
  for project in requested {
    if !projects.contains(&project) {
      projects.push(project);
    }
  }
  projects
}

// A held chapter's key, read fresh from the file the CLI publishes it to in the user's unlock folder beside the registry,
// named `<entry>-<number>` for the chapter's number in the saga.
pub(crate) fn read_key(project: &Path, name: &str, number: usize) -> Option<String> {
  let registry = registry_path(std::env::var_os("XDG_STATE_HOME").as_deref(), std::env::var_os("HOME").as_deref())?;
  let relative = project.strip_prefix("/").unwrap_or(project);
  let folder = registry.with_file_name("unlock").join(relative).join(name);
  let suffix = format!("-{}", number);
  let found = fs::read_dir(folder).ok()?.flatten().find(|entry| entry.file_name().to_string_lossy().ends_with(&suffix))?;
  let id = fs::read_to_string(found.path()).ok()?;
  Some(id.trim().to_string())
}

// The accept key `saga accept` writes beside a saga's held keys whenever its work, tools config or state changed.
pub(crate) fn read_accept_key(project: &Path, name: &str, preview: &Run) -> Option<String> {
  let registry = registry_path(std::env::var_os("XDG_STATE_HOME").as_deref(), std::env::var_os("HOME").as_deref())?;
  let relative = project.strip_prefix("/").unwrap_or(project);
  let dropping = matches!(preview, Run::Exited { stdout, .. } if stdout.lines().any(|line| line.starts_with("drop requested: ") || line.starts_with("chapter drop requested: ")));
  let file = if dropping { "drop" } else { "accept" };
  let id = fs::read_to_string(registry.with_file_name("unlock").join(relative).join(name).join(file)).ok()?;
  Some(id.trim().to_string())
}

// The begin key a waiting saga's run published, which its Begin takes.
pub(crate) fn read_begin_key(project: &Path, name: &str) -> Option<String> {
  let registry = registry_path(std::env::var_os("XDG_STATE_HOME").as_deref(), std::env::var_os("HOME").as_deref())?;
  let relative = project.strip_prefix("/").unwrap_or(project);
  let id = fs::read_to_string(registry.with_file_name("unlock").join(relative).join(name).join("begin")).ok()?;
  Some(id.trim().to_string())
}

// The projects to watch: every one given or sent, then each registered one holding a started saga, once.
pub(crate) fn watched(given: &[PathBuf], registered: Vec<PathBuf>) -> Vec<PathBuf> {
  let mut projects = given.to_vec();
  for project in registered {
    if !projects.contains(&project) && holds_started_saga(&project) {
      projects.push(project);
    }
  }
  projects
}

// Whether any saga started in a project declares the current version, so a project holding only sagas written for
// another format is left out whole, even where its listing refuses before any one saga is read.
pub(crate) fn holds_current_saga(project: &Path) -> bool {
  let Ok(entries) = fs::read_dir(project.join(".saga/state")) else { return false };
  entries.flatten().any(|entry| {
    let path = entry.path();
    let started = path.extension().is_some_and(|extension| extension == "toml");
    started && path.file_stem().and_then(|stem| stem.to_str()).is_some_and(|name| declares_current_version(project, name))
  })
}

pub(crate) fn holds_started_saga(project: &Path) -> bool {
  let Ok(entries) = fs::read_dir(project.join(".saga/state")) else { return false };
  entries.flatten().any(|entry| entry.path().extension().is_some_and(|extension| extension == "toml"))
}

// Hands each request the socket receives to the window, reading each under a bound so a stuck sender never stops the rest.
pub(crate) fn receive(listener: UnixListener, requests: mpsc::Sender<(Vec<PathBuf>, UnixStream)>) {
  for connection in listener.incoming() {
    let Ok(mut stream) = connection else { continue };
    if stream.set_read_timeout(Some(Duration::from_secs(5))).is_err() {
      continue;
    }
    let mut bytes = Vec::new();
    if stream.read_to_end(&mut bytes).is_err() {
      continue;
    }
    if requests.send((requested(&bytes), stream)).is_err() {
      return;
    }
  }
}

// Tells each sender its projects joined the window's list.
pub(crate) fn answer(senders: Vec<UnixStream>) {
  for mut sender in senders {
    let _ = sender.write_all(b"\n");
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures::*;

  #[test]
  fn only_a_saga_file_declaring_the_current_version_is_shown() {
    let project = socket_folder("versions");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/run.toml"), "# seal = x\nsaga = \"run.toml\"\n").unwrap();
    let declared = |text: &str| {
      std::fs::write(project.join("run.toml"), text).unwrap();
      declares_current_version(&project, "run")
    };

    let current = declared(&format!("version = {}\nname = \"Run\"\n", SAGA_VERSION));
    let missing = declared("name = \"Run\"\n");
    let outdated = declared(&format!("version = {}\nname = \"Run\"\n", SAGA_VERSION - 1));
    let _ = std::fs::remove_dir_all(&project);

    assert!(current);
    assert!(!missing);
    assert!(!outdated);
  }

  #[test]
  fn a_project_holding_only_sagas_of_another_version_is_left_out() {
    let project = socket_folder("old-project");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/run.toml"), "saga = \"run.toml\"\n").unwrap();
    std::fs::write(project.join("run.toml"), "name = \"Run\"\n").unwrap();

    let held = holds_current_saga(&project);
    let _ = std::fs::remove_dir_all(&project);

    assert!(!held);
  }

  #[test]
  fn with_no_runtime_folder_no_window_is_shared() {
    assert_eq!(socket_path(None), None);
  }

  #[test]
  fn a_stale_socket_is_replaced_by_a_listening_one() {
    let folder = socket_folder("stale");
    let path = folder.join("saga-window.sock");
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    // A process another test forks can hold the dropped listener until it execs, so the socket is stale only once it refuses.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::os::unix::net::UnixStream::connect(&path).is_ok() && std::time::Instant::now() < deadline {
      std::thread::sleep(Duration::from_millis(10));
    }

    let listened = listen(&path);
    let connected = std::os::unix::net::UnixStream::connect(&path);
    let _ = std::fs::remove_dir_all(&folder);

    assert!(listened.is_ok(), "{:?}", listened.err());
    assert!(connected.is_ok(), "{:?}", connected.err());
  }

  #[test]
  fn a_socket_another_window_answers_on_is_left_to_it() {
    let folder = socket_folder("live");
    let path = folder.join("saga-window.sock");
    let live = std::os::unix::net::UnixListener::bind(&path).unwrap();
    live.set_nonblocking(true).unwrap();

    let listened = listen(&path);
    let connected = std::os::unix::net::UnixStream::connect(&path);
    let reached = live.accept().is_ok();
    let _ = std::fs::remove_dir_all(&folder);

    assert_eq!(listened.map(|_| ()).map_err(|error| error.kind()), Err(std::io::ErrorKind::AddrInUse));
    assert!(connected.is_ok());
    assert!(reached, "the running window no longer receives on its socket");
  }

  #[test]
  fn starters_racing_for_a_stale_socket_leave_exactly_one_listening() {
    let folder = socket_folder("race");
    let path = folder.join("saga-window.sock");

    // One race rarely interleaves badly, so many rounds make a lost lock show.
    let winners: Vec<usize> = (0..20)
      .map(|_| {
        let _ = std::fs::remove_file(&path);
        drop(UnixListener::bind(&path).unwrap());
        let gate = std::sync::Arc::new(std::sync::Barrier::new(12));
        let starters: Vec<_> = (0..12)
          .map(|_| {
            let path = path.clone();
            let gate = gate.clone();
            std::thread::spawn(move || {
              gate.wait();
              listen(&path)
            })
          })
          .collect();
        let listened: Vec<_> = starters.into_iter().map(|starter| starter.join().unwrap()).collect();
        listened.iter().filter(|listener| listener.is_ok()).count()
      })
      .collect();
    let _ = std::fs::remove_dir_all(&folder);

    assert!(winners.iter().all(|count| *count == 1), "{:?}", winners);
  }

  #[test]
  fn a_file_at_the_socket_path_that_is_no_socket_is_left_as_it_is() {
    let folder = socket_folder("regular");
    let path = folder.join("saga-window.sock");
    std::fs::write(&path, "user data").unwrap();

    let listened = listen(&path);
    let kept = std::fs::read_to_string(&path);
    let _ = std::fs::remove_dir_all(&folder);

    assert!(listened.is_err());
    assert_eq!(kept.unwrap(), "user data");
  }

  #[test]
  fn a_registered_project_holding_a_started_saga_is_watched_once_after_the_given_ones() {
    let folder = socket_folder("registered");
    let started = |name: &str| {
      let project = folder.join(name);
      std::fs::create_dir_all(project.join(".saga/state")).unwrap();
      std::fs::write(project.join(".saga/state/one.toml"), "").unwrap();
      project
    };
    let (given, both, registered) = (started("given"), started("both"), started("registered"));

    let found = watched(&[given.clone(), both.clone()], vec![registered.clone(), both.clone(), registered.clone()]);
    let _ = std::fs::remove_dir_all(&folder);

    assert_eq!(found, vec![given, both, registered]);
  }

  #[test]
  fn a_request_names_each_project_ended_by_nul() {
    assert_eq!(requested(b"/a\0/b\nc\0"), vec![PathBuf::from("/a"), PathBuf::from("/b\nc")]);
  }

  #[test]
  fn a_requested_project_not_yet_watched_is_added_after_the_watched_ones() {
    let watched = vec![PathBuf::from("/a"), PathBuf::from("/b")];

    assert_eq!(with_requested(&watched, vec![PathBuf::from("/c")]), vec![PathBuf::from("/a"), PathBuf::from("/b"), PathBuf::from("/c")]);
  }

  #[test]
  fn a_requested_project_already_watched_is_skipped_and_a_repeat_added_once() {
    let watched = vec![PathBuf::from("/a")];
    let request = vec![PathBuf::from("/a"), PathBuf::from("/c"), PathBuf::from("/c")];

    assert_eq!(with_requested(&watched, request), vec![PathBuf::from("/a"), PathBuf::from("/c")]);
  }
}

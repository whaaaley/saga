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
fn saga_window_version_prints_the_window_s_line() {
  let runtime = Runtime::new("saga-window-version");

  for flag in ["--version", "-v"] {
    let ended = runtime.saga(&["window", flag]);

    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(ended.stdout, format!("saga-window {}\n", built_version()));
  }
}

#[test]
fn version_beside_another_word_exits_2_with_usage() {
  let runtime = Runtime::new("version-beside");

  for args in [["--version", "--all"], ["-v", "."]] {
    let ended = runtime.window(&args);

    assert_eq!(ended.code, Some(2));
    assert!(ended.stderr.contains("usage"), "{}", ended.stderr);
    assert_eq!(ended.stdout, "");
  }
}

#[test]
fn saga_window_runs_the_window_beside_it_and_exits_as_it_does() {
  let runtime = Runtime::new("beside");

  let ended = runtime.saga(&["window", "Cargo.toml"]);

  assert_eq!(ended.code, Some(2));
  assert!(ended.stderr.contains("usage: saga-window [--all | -a] [-C <dir>]... [--tab <saga> [--show <step|chapter:k|milestone:k>]] [<project>...]"));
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
  fn new(name: &str) -> Runtime {
    let folder = std::env::temp_dir().join(format!("saga-window-test-{}-{}", std::process::id(), name));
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

// A listener on a runtime folder's socket in place of a running window, which records what each connection sends and
// answers it as a window does once the projects joined its list, except the first `silent` connections, which it
// closes unanswered as a restarting window does.
struct Listening {
  runtime: Runtime,
  sent: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
}

impl Listening {
  fn new(name: &str) -> Listening {
    Listening::answering_after(name, 0)
  }

  // A window opened on some projects of its own, which had the focus `ago` seconds before now.
  fn beside(&self, socket: &str, ago: u64) -> std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>> {
    let sent = Listening::at(self.runtime.folder.join(socket), 0);
    self.used(socket, ago);
    sent
  }

  fn used(&self, socket: &str, ago: u64) {
    let lock = std::fs::File::create(self.runtime.folder.join(socket).with_extension("lock")).unwrap();
    lock.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(ago)).unwrap();
  }

  fn answering_after(name: &str, silent: usize) -> Listening {
    let runtime = Runtime::new(name);
    let sent = Listening::at(runtime.folder.join("saga-window.sock"), silent);
    Listening { runtime, sent }
  }

  fn at(socket: std::path::PathBuf, silent: usize) -> std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>> {
    use std::io::{Read, Write};
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recording = sent.clone();
    std::thread::spawn(move || {
      for (index, connection) in listener.incoming().enumerate() {
        let Ok(mut stream) = connection else { continue };
        stream.set_read_timeout(Some(DEADLINE)).unwrap();
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes);
        recording.lock().unwrap().push(bytes);
        if index >= silent {
          let _ = stream.write_all(b"\n");
        }
      }
    });
    sent
  }

  // Everything each connection sent, in order.
  fn connections(&self) -> Vec<Vec<u8>> {
    self.sent.lock().unwrap().clone()
  }

  // Everything the first connection sent, or nothing when none came.
  fn received(&self) -> Vec<u8> {
    self.connections().into_iter().next().unwrap_or_default()
  }
}

fn absolute(path: &str) -> String {
  std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned()
}

#[test]
fn a_running_window_receives_each_project_as_an_absolute_path_ended_by_nul_and_nothing_opens() {
  let listening = Listening::new("send");

  let ended = listening.runtime.window(&["--all", ".", "src"]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0{}\0", absolute("."), absolute("src")).into_bytes());
}

#[test]
fn a_window_closing_a_request_unanswered_is_sent_it_again() {
  let listening = Listening::answering_after("again", 1);

  let ended = listening.runtime.window(&["--all", "."]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  let sent = format!("{}\0", absolute(".")).into_bytes();
  assert_eq!(listening.connections(), vec![sent.clone(), sent]);
}

#[test]
fn no_project_given_sends_the_current_directory() {
  let listening = Listening::new("bare");

  let ended = listening.runtime.window(&["--all"]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0", absolute(".")).into_bytes());
}

#[test]
fn a_bad_later_argument_exits_2_sending_nothing() {
  let listening = Listening::new("bad");

  let ended = listening.runtime.window(&[".", "Cargo.toml"]);

  assert_eq!(ended.code, Some(2));
  assert!(listening.received().is_empty());
}

#[test]
fn a_folder_name_holding_a_newline_is_sent_as_one_project() {
  let listening = Listening::new("newline");
  let folder = listening.runtime.folder.join("two\nlines");
  std::fs::create_dir_all(&folder).unwrap();

  let ended = listening.runtime.window(&["--all", folder.to_str().unwrap()]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0", folder.canonicalize().unwrap().to_string_lossy()).into_bytes());
}

#[test]
fn saga_window_forwards_through_the_running_window_and_exits_0() {
  let listening = Listening::new("through-saga");

  let ended = listening.runtime.saga(&["window", "--all", "."]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0", absolute(".")).into_bytes());
}

#[test]
fn a_project_is_added_to_the_window_that_had_the_focus_last() {
  let listening = Listening::new("add-focus");
  listening.used("saga-window.sock", 60);
  let last = listening.beside("saga-window-00000000000000aa.sock", 5);
  let earlier = listening.beside("saga-window-00000000000000bb.sock", 600);
  // A window that is gone leaves its socket, here with the newest date.
  drop(std::os::unix::net::UnixListener::bind(listening.runtime.folder.join("saga-window-00000000000000cc.sock")).unwrap());
  listening.used("saga-window-00000000000000cc.sock", 0);

  let ended = listening.runtime.saga(&["window", "-a", "src", "-C", "."]);

  assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
  let wanted = format!("\u{3}{}\0{}\0", absolute("src"), absolute(".")).into_bytes();
  assert_eq!(last.lock().unwrap().clone(), vec![wanted]);
  assert!(listening.connections().is_empty() && earlier.lock().unwrap().is_empty());
}

// A window that restarts onto a new build listens where it did, however many projects were added to it.
#[test]
fn a_restarted_window_keeps_the_socket_it_was_opened_on() {
  let listening = Listening::new("add-restart");
  let socket = listening.runtime.folder.join("saga-window-00000000000000aa.sock");
  let kept = listening.beside("saga-window-00000000000000aa.sock", 5);

  let ended = listening.runtime.window(&["--socket", socket.to_str().unwrap(), ".", "src"]);

  assert_eq!((ended.code, ended.stderr.as_str()), (Some(0), ""));
  assert_eq!(kept.lock().unwrap().len(), 1);
}

#[test]
fn adding_with_no_window_open_opens_one() {
  let runtime = Runtime::new("add-none");
  let window = || {
    let mut command = Command::new(env!("CARGO_BIN_EXE_saga-window"));
    command.args(["-a", "."]);
    command
  };

  let ended = runtime.run_until(&mut window(), Some("none"), || runtime.lock().is_some());
  assert!(runtime.lock().is_some(), "{:?} {}", ended.code, ended.stderr);

  // It is the window used last from the moment it listens, whatever date an earlier one left.
  let lock = runtime.lock().unwrap();
  let used = || std::fs::metadata(&lock).unwrap().modified().unwrap().elapsed().unwrap_or_default();
  let hour = std::time::Duration::from_secs(3600);
  std::fs::File::options().write(true).open(&lock).unwrap().set_modified(std::time::SystemTime::now() - hour).unwrap();
  let ended = runtime.run_until(&mut window(), Some("none"), || used() < hour / 2);
  assert!(used() < hour / 2, "{:?} {}", ended.code, ended.stderr);
}

// A Mac always has a display.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_window_with_no_display_is_refused_before_it_takes_the_socket() {
  let runtime = Runtime::new("no-display");
  for args in [&["."][..], &["--all"], &["-a", "."], &["--preview", "plan"]] {
    let ended = runtime.window(args);

    assert_eq!((ended.code, ended.stderr.as_str()), (Some(2), "no display to open a window on: WAYLAND_DISPLAY and DISPLAY are not set\n"), "{:?}", args);
    assert_eq!(runtime.lock(), None);
  }
}

#[test]
fn adding_beside_another_way_to_open_is_refused() {
  let runtime = Runtime::new("add-usage");
  for args in [&["-a", "--all"][..], &["-a", "--tab", "plan"], &["-a", "--preview", "plan"], &["-a", "--tab", "plan", "--show", "1"]] {
    let ended = runtime.window(args);
    assert_eq!(ended.code, Some(2), "{:?}", args);
    assert!(ended.stderr.starts_with("usage: "), "{}", ended.stderr);
  }
}

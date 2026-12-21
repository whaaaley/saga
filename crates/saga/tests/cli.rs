use std::fs;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_PROJECT: AtomicUsize = AtomicUsize::new(0);

// The round cap each test project's saga config sets: the failing advance that brings a step's count to it holds the step.
const HOLD_AFTER: usize = 5;

const TWO_FILE_CHAPTERS: &str = r#"
version = 1
name = "Two"

[[step]]
goal = "Write the first file"
check = { gate = "file_exists", path = "first.txt" }

[[step]]
goal = "Write the second file"
check = { gate = "file_exists", path = "second.txt" }
"#;

const REVIEW_TWICE: &str = r#"
version = 1
name = "Reviews"

[[step]]
goal = "Review the first draft"
check = { gate = "agent_review" }

[[step]]
goal = "Review the second draft"
check = { gate = "agent_review" }
"#;

fn one_step(check: &str) -> String {
  format!("version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Pass the check\"\ncheck = {}\n", check)
}

// Polls for up to ten seconds, so a handshake between processes never hangs a run.
// Sends a process the named signal, as `STOP` or `CONT`, to hold it still while a test acts.
fn signal(pid: u32, name: &str) {
  assert!(Command::new("kill").args([&format!("-{}", name), &pid.to_string()]).status().unwrap().success());
}

fn wait_until(mut ready: impl FnMut() -> bool) -> bool {
  for _ in 0..400 {
    if ready() {
      return true;
    }
    std::thread::sleep(std::time::Duration::from_millis(25));
  }
  false
}

// A `saga list` printout with each line's ` run <id>` taken off, failing on a line without one.
fn without_runs(text: &str) -> String {
  let mut kept = String::new();
  for line in text.lines() {
    let (before, id) = line.rsplit_once(" run ").unwrap_or_else(|| panic!("no run id on {:?}", line));
    assert!(!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()), "{:?}", line);
    kept.push_str(before);
    kept.push('\n');
  }
  kept
}

// Every file under `folder`, at any depth.
fn files_under(folder: &Path) -> Vec<PathBuf> {
  let mut found = Vec::new();
  let mut folders = vec![folder.to_path_buf()];
  while let Some(folder) = folders.pop() {
    let Ok(entries) = fs::read_dir(&folder) else { continue };
    for entry in entries {
      let path = entry.unwrap().path();
      if path.is_dir() {
        folders.push(path);
      } else {
        found.push(path);
      }
    }
  }
  found
}

// Every request under an unlock folder: each `<id>.toml` with its `<id>.key`, as the window reads them.
fn requests_under(folder: &Path) -> Vec<Request> {
  let mut found = Vec::new();
  for path in files_under(folder) {
    if path.extension().is_some_and(|extension| extension == "toml") {
      let id = path.file_stem().unwrap().to_string_lossy().into_owned();
      let key = fs::read_to_string(path.with_extension("key")).unwrap_or_default().trim().to_string();
      let toml = fs::read_to_string(&path).unwrap();
      found.push(Request { id, toml, key });
    }
  }
  found
}

fn line_with<'a>(text: &'a str, needle: &str) -> &'a str {
  text.lines().find(|line| line.contains(needle)).unwrap_or("")
}

struct Project {
  root: PathBuf,
}

fn strict(mut value: serde_json::Value) -> serde_json::Value {
  let Some(tables) = value.as_object_mut() else { return value };
  let saga = tables.entry("saga").or_insert_with(|| serde_json::json!({}));
  if let Some(saga) = saga.as_object_mut() {
    let features = saga.entry("features").or_insert_with(|| serde_json::json!({}));
    if let Some(features) = features.as_object_mut() {
      features.entry("config_approval").or_insert(serde_json::Value::Bool(true));
    }
  }
  value
}

impl Project {
  fn new() -> Project {
    let number = NEXT_PROJECT.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!("saga-test-{}-{}", std::process::id(), number));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("sagas")).unwrap();
    let project = Project { root };
    project.write_reviewer();
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" }, \"round_cap\": 5 } }");
    project
  }

  // The project's default reviewer, standing in for an agent: it answers with `.answer`, approve when absent, first running
  // `.during` and after its unlock `.after` when present, and keeps the id it was handed in `.last-id`.
  fn write_reviewer(&self) {
    let saga = env!("CARGO_BIN_EXE_saga");
    let script = [
      String::from("#!/bin/sh"),
      String::from("brief=$(cat)"),
      String::from("id=$(printf '%s\\n' \"$brief\" | sed -n 's/^unlock id: //p')"),
      String::from("step=$(printf '%s\\n' \"$brief\" | sed -n 's/^Review step \\([0-9]*\\) .*/\\1/p' | head -n 1)"),
      String::from("printf '%s' \"$id\" > .last-id"),
      String::from("if [ -f .during ]; then sh .during; fi"),
      String::from("answer=.answer; if [ -f \".answer-$step\" ]; then answer=\".answer-$step\"; fi"),
      String::from("if [ -f \"$answer\" ]; then kind=$(head -n 1 \"$answer\"); rest=$(tail -n +2 \"$answer\"); else kind=approve; rest=; fi"),
      String::from("if [ \"$kind\" = approve ]; then set -- approve; else set -- \"$kind\" \"$rest\"; fi"),
      format!("'{}' unlock \"$id\" \"$@\" > .unlocked 2>&1", saga),
      String::from("code=$?"),
      String::from("if [ -f .before-code ]; then sh .before-code; fi"),
      String::from("echo $code > .unlock-code"),
      String::from("if [ -f .after ]; then sh .after; fi"),
      String::from("cat .unlocked"),
      String::from("exit $code"),
    ]
    .join("\n");
    self.write("scripts/review", &script);
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(self.root.join("scripts/review"), fs::Permissions::from_mode(0o755)).unwrap();
  }

  // Runs `saga go --saga <saga>` with the reviewer answering `answer`, as `review` does.
  fn review_saga(&self, saga: &str, answer: &str) -> Run {
    self.write(".answer", answer);
    self.advance(&["--saga", saga])
  }

  // Runs `saga go` with the reviewer answering `answer`: `approve`, or `reject` or `escalate` then its text on the next line.
  fn review(&self, answer: &str) -> Run {
    self.write(".answer", answer);
    self.advance(&[])
  }

  // Every unlock key file saga published for this project, by its path under the unlock folder.
  fn key_files(&self) -> Vec<PathBuf> {
    files_under(&self.state_home().join("saga/unlock"))
  }

  // Every request saga wrote for this project, read as the window reads them: each `<id>.toml` beside its `<id>.key`.
  fn requests(&self) -> Vec<Request> {
    requests_under(&self.state_home().join("saga/unlock"))
  }

  // The one request of `kind` whose title starts with `title`, as the window shows it.
  fn request(&self, kind: &str, title: &str) -> Request {
    let kind_line = format!("kind = \"{}\"", kind);
    let title_line = format!("title = \"{}", title);
    let wanted = |request: &Request| request.toml.contains(&kind_line) && request.toml.contains(&title_line);
    let mut found: Vec<Request> = self.requests().into_iter().filter(wanted).collect();
    assert_eq!(found.len(), 1, "{} {} in {:?}", kind, title, self.requests());
    found.remove(0)
  }

  fn accept_request(&self) -> Request {
    self.request("accept", "")
  }

  fn drop_request(&self) -> Request {
    let drops: Vec<Request> = self.requests().into_iter().filter(|request| request.toml.contains("kind = \"drop")).collect();
    assert_eq!(drops.len(), 1, "{:?}", self.requests());
    drops.into_iter().next().unwrap()
  }

  fn held_request(&self) -> Request {
    self.request("sign-off", "")
  }

  // The sign-off request of the held step of saga `saga` whose goal is `goal`, its title `<saga>: step <n>. <goal>`.
  fn held_request_of(&self, saga: &str, goal: &str) -> Request {
    let title = format!("{}: step ", saga);
    let goal_end = format!(". {}\"", goal);
    let wanted = |request: &Request| request.toml.contains("kind = \"sign-off\"") && request.toml.contains(&title) && request.toml.contains(&goal_end);
    let mut found: Vec<Request> = self.requests().into_iter().filter(wanted).collect();
    assert_eq!(found.len(), 1, "{} {} in {:?}", saga, goal, self.requests());
    found.remove(0)
  }

  // The key file of a request, as the window reads it.
  fn key_path(&self, request: &Request) -> PathBuf {
    self.request_folder().join(format!("{}.key", request.id))
  }

  fn begin_request(&self) -> Request {
    self.request("begin", "")
  }

  fn begin_request_of(&self, name: &str) -> Request {
    self.request("begin", &format!("{}:", name))
  }

  // Presses a request's button, as the window does.
  fn decide(&self, request: &Request, answer: &str) -> Run {
    self.saga(&["decide", &request.id, answer, "--key", &request.key])
  }

  // Decides as the window's press does, writing `input` to decide's standard input.
  fn decide_with_input(&self, request: &Request, answer: &str, input: &[u8]) -> Run {
    use std::io::Write;
    let mut child = self
      .command(&["decide", &request.id, answer, "--key", &request.key])
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    Run::from(child.wait_with_output().unwrap())
  }

  // Drops as the window's Drop does: the drop writes its request, then Drop decides it.
  fn drop_yes(&self, name: &str) -> Run {
    let request = self.saga(&["drop", "--reason", "done with it", name]);
    if request.code != 3 {
      return request;
    }
    self.decide(&self.drop_request(), "accept")
  }

  // Accepts the changes as the window's Accept does: the preview writes the request, then Accept decides it.
  fn accept_yes(&self, args: &[&str]) -> Run {
    let preview = self.saga(&[&["accept"][..], args].concat());
    if preview.code != 1 {
      return preview;
    }
    self.decide(&self.accept_request(), "accept")
  }

  // Writes a config given as JSON, the shape most tests read best, as the project's .saga/config.toml, or the text as
  // it is when it is no JSON, so a test can write a file saga refuses.
  fn write_config(&self, json: &str) {
    let text = serde_json::from_str::<serde_json::Value>(json)
      .ok()
      .map(strict)
      .and_then(|value| toml::to_string(&value).ok())
      .unwrap_or_else(|| String::from(json));
    self.write(".saga/config.toml", &text);
  }

  fn write_config_as_written(&self, json: &str) {
    let value: serde_json::Value = serde_json::from_str(json).unwrap();
    self.write(".saga/config.toml", &toml::to_string(&value).unwrap());
  }

  fn write(&self, path: &str, contents: &str) {
    let full = self.root.join(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, contents).unwrap();
  }

  fn remove(&self, path: &str) {
    fs::remove_file(self.root.join(path)).unwrap();
  }

  fn read(&self, path: &str) -> String {
    fs::read_to_string(self.root.join(path)).unwrap()
  }

  // A state folder of the test's own, so no run adds its project to the user's real registry.
  fn state_home(&self) -> PathBuf {
    self.root.join("state-home")
  }

  fn command(&self, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_saga"));
    // A run under saga's own check inherits its markers, which would refuse every write the test makes.
    command.env_remove("SAGA_CHECK").env_remove("SAGA_STATE");
    command.args(args).current_dir(&self.root).env("XDG_STATE_HOME", self.state_home()).env("XDG_CONFIG_HOME", self.root.join("config-home"));
    command
  }

  // Starts a command without waiting, for a test that acts while it runs.
  fn spawn(&self, args: &[&str]) -> Child {
    self.command(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
  }

  // Runs saga, a plain `start` followed by the user's Begin, so a test of the work after the start reads as before.
  fn advance(&self, rest: &[&str]) -> Run {
    let retry = self.saga(&[&["retry"], rest].concat());
    if retry.code == 2 && !retry.text.contains("stop: ") {
      return self.saga(&[&["go"], rest].concat());
    }
    retry
  }

  fn saga(&self, args: &[&str]) -> Run {
    let run = Run::from(self.command(args).output().unwrap());
    let plain_start = args.first() == Some(&"start");
    if !plain_start || run.code != 0 || !run.text.contains(": waits for the user to begin it") {
      return run;
    }
    let given = args.last().copied().unwrap_or_default();
    let name = Path::new(given).file_stem().and_then(|stem| stem.to_str()).unwrap_or(given);
    self.begin_saga(name)
  }

  // Presses Begin, as the window does, on the one saga waiting to begin.
  fn begin_waiting(&self) -> Run {
    let request = self.begin_request();
    let name = String::from(request.toml.split("saga = \"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or_default());
    self.begin_saga(&name)
  }

  // Presses Begin, as the window does, on the named saga's begin request, leaving out its `begun` line so a test of the
  // work after the start reads what the start itself printed before.
  fn begin_saga(&self, name: &str) -> Run {
    let mut run = self.decide(&self.begin_request_of(name), "accept");
    if let Some(rest) = run.text.strip_prefix(&format!("begun {}\n", name)) {
      run.text = rest.to_string();
    }
    run
  }

  // The folder saga writes this project's requests to.
  fn request_folder(&self) -> PathBuf {
    let root = fs::canonicalize(&self.root).unwrap();
    self.state_home().join("saga/unlock").join(root.strip_prefix("/").unwrap()).join("saga")
  }

  // Sets the request folder aside and puts a file in its place while signing still works, so a hold has nowhere to put
  // its request, since saga owns the folder and could make it writable again.
  fn block_requests(&self) {
    let folder = self.request_folder();
    fs::create_dir_all(&folder).unwrap();
    fs::rename(&folder, folder.with_extension("blocked")).unwrap();
    fs::write(&folder, "").unwrap();
  }

  // Makes the request folder read-only, so standing requests still read but none can be removed or filed.
  fn freeze_requests(&self) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(self.request_folder(), fs::Permissions::from_mode(0o500)).unwrap();
  }

  fn thaw_requests(&self) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(self.request_folder(), fs::Permissions::from_mode(0o700)).unwrap();
  }

  fn unblock_requests(&self) {
    let folder = self.request_folder();
    fs::remove_file(&folder).unwrap();
    fs::rename(folder.with_extension("blocked"), &folder).unwrap();
  }
}

impl Drop for Project {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.root);
  }
}

#[derive(Debug, Clone, PartialEq)]
struct Request {
  id: String,
  toml: String,
  key: String,
}

struct Run {
  code: i32,
  text: String,
}

impl Run {
  fn says_complete(&self) -> bool {
    self.text.lines().any(|line| line.trim() == "complete" || line.ends_with(": complete"))
  }

  fn from(output: Output) -> Run {
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Run { code: output.status.code().unwrap(), text }
  }
}

mod usage {
  use super::*;

  fn built_version() -> String {
    saga_format::version::build_version(option_env!("SAGA_VERSION"))
  }

  #[test]
  fn version_prints_one_line_naming_the_build_and_exits_0() {
    let project = Project::new();

    for flag in ["--version", "-v"] {
      let output = project.command(&[flag]).output().unwrap();

      assert_eq!(output.status.code(), Some(0));
      assert_eq!(String::from_utf8_lossy(&output.stdout), format!("saga {}\n", built_version()));
      assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    }
  }

  #[test]
  fn version_runs_inside_a_check_and_writes_nothing() {
    let project = Project::new();

    let before = Command::new("find").arg(&project.root).output().unwrap().stdout;

    let output = project.command(&["--version"]).env("SAGA_CHECK", "1").output().unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), format!("saga {}\n", built_version()));
    assert_eq!(Command::new("find").arg(&project.root).output().unwrap().stdout, before);
    assert!(!project.state_home().exists());
  }

  #[test]
  fn version_beside_another_word_exits_2_with_the_usage() {
    let project = Project::new();

    for args in [&["--version", "status"][..], &["status", "-v"][..], &["-v", "-v"][..]] {
      let run = project.saga(args);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("saga --version"), "{}", run.text);
    }
  }

  #[test]
  fn the_usage_lists_version() {
    let project = Project::new();

    let run = project.saga(&[]);

    assert!(run.text.contains("saga --version"), "{}", run.text);
  }

  #[test]
  fn an_unknown_command_exits_2() {
    let project = Project::new();

    let run = project.saga(&["begin"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn no_command_exits_2() {
    let project = Project::new();

    let run = project.saga(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn output_to_a_closed_reader_ends_without_a_panic() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"file_exists\", path = \"x\" }\n");
    project.saga(&["start", "one"]);
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);

    let output = project.command(&["current"]).stdout(writer).stderr(Stdio::piped()).output().unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(101), "{}", stderr);
    assert!(!stderr.contains("panicked"), "{}", stderr);
  }

  #[test]
  fn start_without_a_saga_exits_2() {
    let project = Project::new();

    let run = project.saga(&["start"]);

    assert_eq!(run.code, 2);
  }
}

mod start {
  use super::*;

  #[test]
  fn a_start_names_the_state_file_and_the_window_command() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    let root = fs::canonicalize(&project.root).unwrap();

    let run = Run::from(project.command(&["start", "two"]).output().unwrap());

    let state = format!("state: {}\n", root.join(".saga/state/two.toml").display());
    let window = format!("window: saga window {}\n", root.display());
    assert!(run.text.contains(&state) && run.text.contains(&window), "{}", run.text);
  }

  #[test]
  fn a_bare_name_starts_the_saga_in_sagas_and_prints_its_first_step() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);

    let run = project.saga(&["start", "two"]);

    assert_eq!(run.code, 0);
    assert!(run.text.contains("Write the first file"));
  }

  #[test]
  fn an_argument_with_a_slash_is_read_as_a_path() {
    let project = Project::new();
    project.write("elsewhere/two.toml", TWO_FILE_CHAPTERS);

    let run = project.saga(&["start", "elsewhere/two.toml"]);

    assert_eq!(run.code, 0);
    assert!(run.text.contains("Write the first file"));
  }

  #[test]
  fn an_argument_ending_in_toml_is_read_as_a_path() {
    let project = Project::new();
    project.write("two.toml", TWO_FILE_CHAPTERS);

    let run = project.saga(&["start", "two.toml"]);

    assert_eq!(run.code, 0);
    assert!(run.text.contains("Write the first file"));
  }

  #[test]
  fn a_missing_saga_file_exits_2() {
    let project = Project::new();

    let run = project.saga(&["start", "nowhere"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_saga_with_no_steps_exits_2() {
    let project = Project::new();
    project.write("sagas/empty.toml", "version = 1\nname = \"Empty\"\n");

    let run = project.saga(&["start", "empty"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_unknown_key_exits_2() {
    let project = Project::new();
    let saga = TWO_FILE_CHAPTERS.replace("goal = \"Write the first file\"", "goal = \"Write the first file\"\nowner = \"me\"");
    project.write("sagas/odd.toml", &saga);

    let run = project.saga(&["start", "odd"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_unknown_gate_exits_2() {
    let project = Project::new();
    let saga = TWO_FILE_CHAPTERS.replacen("gate = \"file_exists\"", "gate = \"vibes\"", 1);
    project.write("sagas/odd.toml", &saga);

    let run = project.saga(&["start", "odd"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_unfinished_saga_refuses_a_second_start() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "two"]);

    let run = project.saga(&["start", "two"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn force_replaces_an_unfinished_saga_of_the_same_name() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);

    let run = project.saga(&["start", "--force", "two"]);

    assert_eq!(run.code, 0);
    assert!(project.saga(&["current"]).text.contains("step 1 of 2"));
  }

  #[test]
  fn a_complete_saga_is_replaced_without_force() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);
    project.advance(&[]);

    let run = project.saga(&["start", "two"]);

    assert_eq!(run.code, 0);
    assert!(project.saga(&["current"]).text.contains("step 1 of 2"));
  }

  #[test]
  fn force_replaces_an_unreadable_state() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write(".saga/state/two.toml", "step = ");
    assert_eq!(project.saga(&["start", "--force", "two"]).code, 2);
    assert_eq!(project.decide(&project.drop_request(), "accept").code, 0);

    let run = project.saga(&["start", "--force", "two"]);

    assert_eq!(run.code, 0);
    assert!(project.saga(&["current"]).text.contains("step 1 of 2"));
  }

  #[test]
  fn a_saga_reopened_by_an_appended_step_refuses_a_start_without_force() {
    let project = Project::new();
    let pass = r#"{ gate = "command_succeed", run = "exit 0" }"#;
    project.write("sagas/one.toml", &one_step(pass));
    project.saga(&["start", "one"]);
    project.advance(&[]);
    let grown = format!("{}\n[[step]]\ngoal = \"Pass again\"\ncheck = {}\n", one_step(pass), pass);
    project.write("sagas/one.toml", &grown);

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_complete_saga_whose_file_is_gone_is_replaced_without_force() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "one"]);
    project.advance(&[]);
    project.remove("sagas/one.toml");

    let run = project.saga(&["start", "two"]);

    assert_eq!(run.code, 0);
  }

  #[test]
  fn a_saga_of_another_name_starts_beside_a_running_one() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "two"]);

    let run = project.saga(&["start", "reviews"]);

    assert_eq!(run.code, 0);
    assert_eq!(without_runs(&project.saga(&["list"]).text), "reviews in progress\ntwo in progress\n");
  }

  #[test]
  fn start_keeps_its_state_folder_out_of_git() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);

    project.saga(&["start", "two"]);

    assert_eq!(project.read(".saga/.gitignore").trim(), "*");
  }
}

mod current {
  use super::*;

  #[test]
  fn prints_the_name_place_goal_and_check_of_the_active_step() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "two"]);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 0);
    assert!(run.text.contains("Two"));
    assert!(run.text.contains("step 1 of 2"));
    assert!(run.text.contains("Write the first file"));
    assert!(line_with(&run.text, "first.txt").contains("file"));
  }

  #[test]
  fn prints_a_rejected_reviews_findings() {
    let project = Project::new();
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "reviews"]);
    project.review("reject\nthe intro is vague");

    let run = project.saga(&["current"]);

    assert!(run.text.contains("the intro is vague"));
  }

  #[test]
  fn prints_complete_once_every_step_has_passed() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);
    project.advance(&[]);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 0);
    assert!(run.says_complete());
  }

  #[test]
  fn exits_2_with_no_saga_started() {
    let project = Project::new();

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }
}

mod advance {
  use super::*;

  #[test]
  fn a_passing_check_prints_none_of_its_output() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "echo said-on-pass" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!run.text.contains("said-on-pass"), "{}", run.text);
  }

  #[test]
  fn a_failing_check_prints_its_output() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "echo said-on-fail; echo erred >&2; false" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("said-on-fail") && run.text.contains("erred"), "{}", run.text);
  }

  #[test]
  fn a_missing_file_fails_the_check_and_exits_1() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "two"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("first.txt"));
    assert!(project.saga(&["current"]).text.contains("step 1 of 2"));
  }

  #[test]
  fn a_folder_at_the_path_fails_a_file_check() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt/inside", "");
    project.saga(&["start", "two"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_check_cannot_drop_its_own_saga() {
    let project = Project::new();
    let dropping = format!("'{}' drop --force one; echo $? > code.txt", env!("CARGO_BIN_EXE_saga"));
    let check = format!("{{ gate = \"command_succeed\", run = \"{}\" }}", dropping);
    project.write("sagas/one.toml", &one_step(&check));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(project.read("code.txt").trim(), "2");
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.saga(&["list"]).text.starts_with("one complete"), "{}", project.saga(&["list"]).text);
  }

  #[test]
  fn a_check_cannot_restart_its_own_saga() {
    let project = Project::new();
    let restart = format!("'{}' start --force elsewhere/two.toml; echo $? > code.txt", env!("CARGO_BIN_EXE_saga"));
    let saga = TWO_FILE_CHAPTERS.replacen(r#"{ gate = "file_exists", path = "first.txt" }"#, &format!("{{ gate = \"command_succeed\", run = \"{}\" }}", restart), 1);
    project.write("elsewhere/two.toml", &saga);
    project.saga(&["start", "elsewhere/two.toml"]);

    let run = project.advance(&[]);

    assert_eq!(project.read("code.txt").trim(), "2");
    assert_eq!(run.code, 2, "{}", run.text);
    assert!(project.saga(&["current"]).text.contains("step 2 of 2"));
  }

  #[test]
  fn a_present_file_passes_the_check_and_prints_the_next_step() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(project.saga(&["current"]).text.contains("Write the second file"));
  }

  #[test]
  fn the_last_step_passing_prints_complete() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0);
    assert!(run.says_complete());
  }

  #[test]
  fn a_complete_saga_prints_complete_and_exits_0() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);
    project.advance(&[]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0);
    assert!(run.says_complete());
  }

  #[test]
  fn a_command_exiting_0_passes_by_default() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0);
    assert!(run.says_complete());
  }

  #[test]
  fn a_command_exiting_nonzero_fails_by_default() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 3" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_negated_run_passes_on_a_nonzero_exit() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "! (exit 3)" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0);
    assert!(run.says_complete());
  }

  #[test]
  fn a_negated_run_fails_on_exit_0() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "! (exit 0)" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_command_runs_in_the_directory_saga_runs_in() {
    let project = Project::new();
    project.write("elsewhere/one.toml", &one_step(r#"{ gate = "command_succeed", run = "test -f marker" }"#));
    project.write("marker", "");
    project.saga(&["start", "elsewhere/one.toml"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0);
    assert!(run.says_complete());
  }

  #[test]
  fn a_file_path_resolves_from_the_directory_saga_runs_in() {
    let project = Project::new();
    project.write("elsewhere/two.toml", TWO_FILE_CHAPTERS);
    project.write("elsewhere/first.txt", "");
    project.saga(&["start", "elsewhere/two.toml"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn advance_hands_a_verdict_check_to_the_reviewer() {
    let project = Project::new();
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "reviews"]);

    let run = project.advance(&[]);

    assert!(run.text.contains("reviewed 1. Review the first draft (approved, 1 rounds)"), "{}", run.text);
  }

  #[test]
  fn a_dirty_verdict_fails_and_prints_its_reason() {
    let project = Project::new();
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "reviews"]);
    let run = project.review("reject\nthe intro is vague");

    assert_eq!(run.code, 2);
    assert!(run.text.contains("the intro is vague"));
  }

  #[test]
  fn a_clean_verdict_passes() {
    let project = Project::new();
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "reviews"]);
    let run = project.review("approve");

    assert_eq!(run.code, 0);
    assert!(run.text.contains("Review the second draft"));
  }

  #[test]
  fn an_edit_to_a_pending_step_takes_effect_at_once() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);
    project.write("sagas/two.toml", &TWO_FILE_CHAPTERS.replace("Write the second file", "Write the ready file"));

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(project.saga(&["current"]).text.contains("Write the ready file"));
  }

  #[test]
  fn an_edit_to_the_active_step_exits_2() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "two"]);
    project.write("sagas/two.toml", &TWO_FILE_CHAPTERS.replacen("first.txt\" }", "ready.txt\" }", 1));
    project.write("ready.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_deleted_saga_file_exits_2() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "two"]);
    project.remove("sagas/two.toml");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_unknown_gate_written_after_start_exits_2() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "two"]);
    project.write("sagas/two.toml", &TWO_FILE_CHAPTERS.replacen("gate = \"file_exists\"", "gate = \"vibes\"", 1));

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_saga_file_ending_before_the_active_step_exits_2() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);
    project.write(
      "sagas/two.toml",
      r#"version = 1
name = "Two"

[[step]]
goal = "Write the first file"
check = { gate = "file_exists", path = "first.txt" }
"#,
    );

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn exits_2_with_no_saga_started() {
    let project = Project::new();

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }
}

mod status {
  use super::*;

  #[test]
  fn lists_passed_active_and_locked_steps_and_exits_1_while_unfinished() {
    let project = Project::new();
    let three = format!("{}\n[[step]]\ngoal = \"Write the third file\"\ncheck = {{ gate = \"file_exists\", path = \"third.txt\" }}\n", TWO_FILE_CHAPTERS);
    project.write("sagas/three.toml", &three);
    project.write("first.txt", "");
    project.saga(&["start", "three"]);
    project.advance(&[]);

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 1);
    assert!(line_with(&run.text, "the first file").contains("passed"));
    assert!(line_with(&run.text, "the second file").contains("active"));
    assert!(line_with(&run.text, "the third file").contains("locked"));
  }

  #[test]
  fn a_step_appended_to_a_complete_saga_becomes_active() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    project.advance(&[]);
    let one = one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#);
    let two = format!("{}\n[[step]]\ngoal = \"Pass again\"\ncheck = {{ gate = \"command_succeed\", run = \"exit 0\" }}\n", one);
    project.write("sagas/one.toml", &two);

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 1);
    assert!(project.saga(&["current"]).text.contains("step 2 of 2"));
  }

  #[test]
  fn exits_0_once_complete() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);
    project.advance(&[]);

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 0);
  }

  #[test]
  fn exits_2_with_no_saga_started() {
    let project = Project::new();

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 2);
  }
}

mod next {
  use super::*;

  const WORK: &str = "next: work toward the goal, then stop";
  const ASK: &str = "next: stop, and the run hands the work to your reviewer";
  const ADDRESS: &str = "next: fix each open finding, then run saga resolve <k> for it";

  fn last_line(run: &Run) -> &str {
    run.text.lines().last().unwrap_or("")
  }

  #[test]
  fn a_file_step_ends_with_work_toward_the_goal() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "two"]);

    let run = project.saga(&["current"]);

    assert_eq!(last_line(&run), WORK);
  }

  #[test]
  fn a_command_step_ends_with_work_toward_the_goal() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);

    let run = project.saga(&["current"]);

    assert_eq!(last_line(&run), WORK);
  }

  #[test]
  fn a_verdict_step_with_no_verdict_ends_with_ask_your_reviewer() {
    let project = Project::new();
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "reviews"]);

    let run = project.saga(&["current"]);

    assert_eq!(last_line(&run), ASK);
  }

  #[test]
  fn a_verdict_step_with_a_dirty_verdict_ends_with_address_the_reason() {
    let project = Project::new();
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "reviews"]);
    project.review("reject\nthe intro is vague");

    let run = project.saga(&["current"]);

    assert_eq!(last_line(&run), ADDRESS);
  }

  #[test]
  fn start_ends_its_step_with_a_next_line() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);

    let run = project.saga(&["start", "two"]);

    assert_eq!(last_line(&run), WORK);
  }

  #[test]
  fn advance_ends_the_unlocked_step_with_a_next_line() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);

    let run = project.advance(&[]);

    assert_eq!(last_line(&run), "next: fix what failed, then run saga retry");
  }

  #[test]
  fn current_on_a_complete_saga_prints_no_next_line() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    project.advance(&[]);

    let run = project.saga(&["current"]);

    assert!(!run.text.contains("next:"));
  }

  #[test]
  fn advance_to_complete_prints_no_next_line() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);

    let run = project.advance(&[]);

    assert!(!run.text.contains("next:"));
  }
}

mod compose {
  use super::*;

  const WRAPS_TWO: &str = r#"
version = 1
name = "Wrapper"

[[step]]
saga = "two"

[[step]]
goal = "Write the closing file"
check = { gate = "file_exists", path = "closing.txt" }
"#;

  #[test]
  fn an_include_by_name_never_reads_a_saga_in_sagas() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"two\"\n");

    let run = project.saga(&["start", "wrapper"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("no chapter two: looked in chapters, .saga/chapters, "), "{}", run.text);
  }

  #[test]
  fn an_include_by_path_reads_whichever_folder_it_names() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"sagas/two.toml\"\n");

    let run = project.saga(&["start", "wrapper"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("goal: Write the first file\n"), "{}", run.text);
  }

  #[test]
  fn an_included_saga_splices_its_steps_in_place() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", WRAPS_TWO);

    let run = project.saga(&["start", "wrapper"]);

    assert_eq!(run.code, 0);
    assert!(run.text.contains("Wrapper: step 1 of 3"));
    assert!(run.text.contains("Write the first file"));
  }

  #[test]
  fn status_numbers_the_spliced_steps_as_one_list() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", WRAPS_TWO);
    project.saga(&["start", "wrapper"]);

    let run = project.saga(&["status"]);

    assert!(line_with(&run.text, "the first file").contains("1."));
    assert!(line_with(&run.text, "the second file").contains("2."));
    assert!(line_with(&run.text, "the closing file").contains("3."));
  }

  #[test]
  fn advance_crosses_from_an_included_step_to_the_next() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", WRAPS_TWO);
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "wrapper"]);
    project.advance(&[]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(project.saga(&["current"]).text.contains("Write the closing file"));
  }

  #[test]
  fn an_include_inside_an_include_resolves_from_the_directory_saga_runs_in() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("elsewhere/wrapper.toml", WRAPS_TWO);
    project.write("elsewhere/outer.toml", "version = 1\nname = \"Outer\"\n\n[[step]]\nsaga = \"elsewhere/wrapper.toml\"\n");

    let run = project.saga(&["start", "elsewhere/outer.toml"]);

    assert_eq!(run.code, 0);
    assert!(run.text.contains("step 1 of 3"));
  }

  #[test]
  fn a_saga_included_twice_without_a_cycle_is_allowed() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/twice.toml", "version = 1\nname = \"Twice\"\n\n[[step]]\nsaga = \"two\"\n\n[[step]]\nsaga = \"two\"\n");

    let run = project.saga(&["start", "twice"]);

    assert_eq!(run.code, 0);
    assert!(run.text.contains("step 1 of 4"));
  }

  #[test]
  fn a_step_holding_saga_beside_a_goal_exits_2() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/mixed.toml", "version = 1\nname = \"Mixed\"\n\n[[step]]\nsaga = \"two\"\ngoal = \"Also this\"\ncheck = { gate = \"agent_review\" }\n");

    let run = project.saga(&["start", "mixed"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_step_holding_neither_saga_nor_goal_and_check_exits_2() {
    let project = Project::new();
    project.write("sagas/bare.toml", "version = 1\nname = \"Bare\"\n\n[[step]]\n");

    let run = project.saga(&["start", "bare"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn includes_nested_64_deep_are_allowed() {
    let project = Project::new();
    project.write("sagas/s0.toml", "version = 1\nname = \"S\"\n\n[[step]]\nsaga = \"s1\"\n");
    for depth in 1..63 {
      project.write(&format!("chapters/s{}.toml", depth), &format!("version = 1\nname = \"S\"\n\n[[step]]\nsaga = \"s{}\"\n", depth + 1));
    }
    project.write("chapters/s63.toml", &one_step(r#"{ gate = "agent_review" }"#));

    let run = project.saga(&["start", "s0"]);

    assert_eq!(run.code, 0);
  }

  #[test]
  fn includes_nested_deeper_than_64_exit_2() {
    let project = Project::new();
    project.write("sagas/s0.toml", "version = 1\nname = \"S\"\n\n[[step]]\nsaga = \"s1\"\n");
    for depth in 1..64 {
      project.write(&format!("chapters/s{}.toml", depth), &format!("version = 1\nname = \"S\"\n\n[[step]]\nsaga = \"s{}\"\n", depth + 1));
    }
    project.write("chapters/s64.toml", &one_step(r#"{ gate = "agent_review" }"#));

    let run = project.saga(&["start", "s0"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_restart_while_a_check_runs_exits_2_and_the_check_still_lands() {
    let project = Project::new();
    let check = r#"{ gate = "command_succeed", run = "touch checking; i=0; while [ ! -f go ] && [ $i -lt 200 ]; do sleep 0.05; i=$((i+1)); done" }"#;
    project.write("sagas/slow.toml", &one_step(check));
    project.saga(&["start", "slow"]);

    let advancing = project.spawn(&["go"]);
    assert!(wait_until(|| project.root.join("checking").exists()));
    let restarted = project.saga(&["start", "--force", "slow"]);
    project.write("go", "");
    let advanced = Run::from(advancing.wait_with_output().unwrap());

    assert_eq!(restarted.code, 2, "{}", restarted.text);
    assert!(restarted.text.contains("slow"), "{}", restarted.text);
    assert_eq!(advanced.code, 0, "{}", advanced.text);
    assert_eq!(project.saga(&["current"]).text.trim(), "complete");
  }

  #[test]
  fn a_missing_included_saga_exits_2() {
    let project = Project::new();
    project.write("sagas/wrapper.toml", WRAPS_TWO);

    let run = project.saga(&["start", "wrapper"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_included_saga_with_no_steps_exits_2() {
    let project = Project::new();
    project.write("chapters/two.toml", "version = 1\nname = \"Empty\"\n");
    project.write("sagas/wrapper.toml", WRAPS_TWO);

    let run = project.saga(&["start", "wrapper"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_step_holding_saga_beside_a_check_exits_2() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/mixed.toml", "version = 1\nname = \"Mixed\"\n\n[[step]]\nsaga = \"two\"\ncheck = { gate = \"agent_review\" }\n");

    let run = project.saga(&["start", "mixed"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_invalid_included_saga_exits_2() {
    let project = Project::new();
    project.write("chapters/two.toml", &TWO_FILE_CHAPTERS.replacen("gate = \"file_exists\"", "gate = \"vibes\"", 1));
    project.write("sagas/wrapper.toml", WRAPS_TWO);

    let run = project.saga(&["start", "wrapper"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_step_added_ahead_of_the_active_one_in_an_included_saga_exits_2() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", WRAPS_TWO);
    project.write("first.txt", "");
    project.saga(&["start", "wrapper"]);
    project.advance(&[]);
    let grown = TWO_FILE_CHAPTERS.replacen("[[step]]", "[[step]]\ngoal = \"Write the opening file\"\ncheck = { gate = \"file_exists\", path = \"opening.txt\" }\n\n[[step]]", 1);
    project.write("chapters/two.toml", &grown);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_saga_including_itself_under_another_name_exits_2() {
    let project = Project::new();
    project.write("sagas/loop.toml", "version = 1\nname = \"Loop\"\n\n[[step]]\nsaga = \"./sagas/loop.toml\"\n");

    let run = project.saga(&["start", "loop"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_cycle_through_a_chain_exits_2() {
    let project = Project::new();
    project.write("sagas/first.toml", "version = 1\nname = \"First\"\n\n[[step]]\nsaga = \"second\"\n");
    project.write("chapters/first.toml", "version = 1\nname = \"First\"\n\n[[step]]\nsaga = \"second\"\n");
    project.write("chapters/second.toml", "version = 1\nname = \"Second\"\n\n[[step]]\nsaga = \"first\"\n");

    let run = project.saga(&["start", "first"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_included_saga_removed_after_start_exits_2() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", WRAPS_TWO);
    project.saga(&["start", "wrapper"]);
    project.remove("chapters/two.toml");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }
}

mod many {
  use super::*;

  const PLANNING: &str = r#"
version = 1
name = "Planning work"

[[step]]
goal = "Write the plan"
check = { gate = "file_exists", path = "plan.md" }

[[step]]
goal = "Review the plan"
check = { gate = "agent_review" }
"#;

  fn last_line(run: &Run) -> &str {
    run.text.lines().last().unwrap_or("")
  }

  // Starts `reviews` and leaves it on its second step with an open finding, returning its state,
  // so a test can show a command on another saga leaves it exactly as it was.
  fn busy_neighbor(project: &Project) -> String {
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "reviews"]);
    project.write(".answer-1", "approve");
    project.review_saga("reviews", "reject\nkeep me");
    project.remove(".answer-1");
    assert!(project.saga(&["current", "--saga", "reviews"]).text.starts_with("Reviews: step 2 of 2"));
    let state = project.read(".saga/state/reviews.toml");
    assert!(state.contains("keep me"));
    state
  }

  #[test]
  fn start_writes_the_state_under_the_saga_name() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);

    project.saga(&["start", "plan"]);

    assert!(project.read(".saga/state/plan.toml").contains("sagas/plan.toml"));
  }

  #[test]
  fn a_name_only_in_the_one_off_folder_starts_from_there() {
    let project = Project::new();
    project.write(".saga/sagas/once.toml", PLANNING);

    let run = project.saga(&["start", "once"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.read(".saga/state/once.toml").contains(".saga/sagas/once.toml"));
  }

  #[test]
  fn a_name_in_both_folders_exits_2_and_starts_neither() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.write(".saga/sagas/plan.toml", PLANNING);

    let run = project.saga(&["start", "plan"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("plan is in both sagas/ and .saga/sagas/: rename one"), "{}", run.text);
    assert!(!project.root.join(".saga/state/plan.toml").exists());
  }

  #[test]
  fn a_name_found_nowhere_exits_2_naming_each_folder_looked_in() {
    let project = Project::new();

    let run = project.saga(&["start", "nowhere"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("no saga nowhere: looked in ") && run.text.contains(&project.root.join("sagas").display().to_string()), "{}", run.text);
  }

  #[test]
  fn lint_reads_a_one_off_by_name() {
    let project = Project::new();
    project.write(".saga/sagas/once.toml", PLANNING);

    let run = project.saga(&["lint", "once"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert!(run.text.contains("warning: step 1: an empty file at plan.md passes"), "{}", run.text);
  }

  #[test]
  fn a_name_holding_whitespace_exits_2() {
    let project = Project::new();
    project.write("my plan.toml", PLANNING);

    let run = project.saga(&["start", "my plan.toml"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_name_started_from_another_path_refuses_a_start_without_force() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.write("other/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    let before = project.read(".saga/state/plan.toml");

    let run = project.saga(&["start", "other/plan.toml"]);

    assert_eq!(run.code, 2);
    assert_eq!(project.read(".saga/state/plan.toml"), before);
  }

  #[test]
  fn a_complete_name_started_from_another_path_refuses_a_start_without_force() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("other/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    project.advance(&[]);

    let run = project.saga(&["start", "other/one.toml"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn force_replaces_a_name_from_another_path_and_no_other_saga() {
    let project = Project::new();
    let neighbor = busy_neighbor(&project);
    project.write("sagas/plan.toml", PLANNING);
    project.write("other/plan.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "plan"]);

    let run = project.saga(&["start", "--force", "other/plan.toml"]);

    assert_eq!(run.code, 0);
    assert!(project.read(".saga/state/plan.toml").contains("other/plan.toml"));
    assert_eq!(project.read(".saga/state/reviews.toml"), neighbor);
  }

  #[test]
  fn force_with_a_missing_saga_file_exits_2_and_keeps_the_state() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    let before = project.read(".saga/state/plan.toml");
    project.remove("sagas/plan.toml");

    let run = project.saga(&["start", "--force", "plan"]);

    assert_eq!(run.code, 2);
    assert_eq!(project.read(".saga/state/plan.toml"), before);
  }

  #[test]
  fn current_with_saga_prints_that_saga_under_its_toml_name() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "plan"]);
    project.saga(&["start", "two"]);

    let run = project.saga(&["current", "--saga", "plan"]);

    assert_eq!(run.code, 0);
    assert!(run.text.starts_with("Planning work: step 1 of 2\ngoal: Write the plan\n"));
  }

  #[test]
  fn a_saga_flag_naming_no_started_saga_exits_2_on_every_command() {
    let commands: Vec<Vec<&str>> = vec![vec!["current", "--saga", "other"], vec!["go", "--saga", "other"], vec!["status", "--saga", "other"]];
    for command in commands {
      let project = Project::new();
      let neighbor = busy_neighbor(&project);

      let run = project.saga(&command);

      assert_eq!(run.code, 2, "{:?}", command);
      assert_eq!(project.read(".saga/state/reviews.toml"), neighbor, "{:?}", command);
    }
  }

  #[test]
  fn a_saga_flag_naming_a_complete_saga_answers_as_a_complete_saga_does() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "one"]);
    project.advance(&[]);
    project.saga(&["start", "plan"]);

    let current = project.saga(&["current", "--saga", "one"]);
    let advance = project.advance(&["--saga", "one"]);
    let status = project.saga(&["status", "--saga", "one"]);

    assert_eq!((current.code, current.text.trim()), (0, "complete"));
    assert_eq!((advance.code, advance.text.trim()), (0, "complete"));
    assert_eq!(status.code, 0);
  }

  #[test]
  fn bare_current_prints_each_running_saga_sorted_with_a_blank_line_between() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.write("sagas/alpha.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "plan"]);
    project.saga(&["start", "alpha"]);

    let run = project.saga(&["current"]);

    assert!(run.text.starts_with("Two: step 1 of 2"), "{}", run.text);
    let Some((_, second)) = run.text.split_once("\n\nPlanning work: step 1 of 2") else {
      panic!("{}", run.text);
    };
    assert!(!second.contains("Two: step"), "{}", run.text);
  }

  #[test]
  fn bare_current_leaves_out_complete_sagas() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "one"]);
    project.advance(&["--saga", "one"]);
    project.saga(&["start", "plan"]);

    let run = project.saga(&["current"]);

    assert!(run.text.starts_with("Planning work: step 1 of 2"));
    assert!(!run.text.contains("One"));
  }

  #[test]
  fn bare_current_with_every_saga_complete_prints_complete() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    project.advance(&[]);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 0);
    assert_eq!(run.text.trim(), "complete");
  }

  #[test]
  fn bare_advance_with_several_running_exits_2_naming_them() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "plan"]);
    project.saga(&["start", "two"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("plan"));
    assert!(run.text.contains("two"));
  }

  #[test]
  fn bare_advance_acts_on_the_one_running_saga() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.saga(&["start", "one"]);
    project.advance(&[]);
    project.saga(&["start", "two"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(project.saga(&["current", "--saga", "two"]).text.contains("step 2 of 2"));
  }

  #[test]
  fn advance_with_saga_moves_only_that_saga() {
    let project = Project::new();
    let neighbor = busy_neighbor(&project);
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);

    let run = project.advance(&["--saga", "two"]);

    assert_eq!(run.code, 2);
    assert!(project.saga(&["current", "--saga", "two"]).text.contains("step 2 of 2"));
    assert_eq!(project.read(".saga/state/reviews.toml"), neighbor);
  }

  #[test]
  fn bare_advance_with_none_running_but_some_started_prints_complete() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    project.advance(&[]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0);
    assert!(run.says_complete());
  }

  #[test]
  fn review_with_saga_reviews_that_saga() {
    let project = Project::new();
    let neighbor = busy_neighbor(&project);
    project.write("sagas/second.toml", REVIEW_TWICE);
    project.saga(&["start", "second"]);

    let run = project.review_saga("second", "reject\ntoo long");

    assert_eq!(run.code, 2);
    assert!(project.saga(&["current", "--saga", "second"]).text.contains("finding: 1. too long (open)"));
    assert_eq!(project.read(".saga/state/reviews.toml"), neighbor);
  }

  #[test]
  fn bare_review_acts_on_the_one_running_saga_beside_a_complete_one() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "one"]);
    project.advance(&[]);
    project.saga(&["start", "reviews"]);

    let run = project.review("reject\ntoo long");

    assert_eq!(run.code, 2);
    assert!(project.saga(&["current", "--saga", "reviews"]).text.contains("finding: 1. too long (open)"));
  }

  #[test]
  fn next_names_the_saga_when_several_are_started() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "plan"]);
    project.saga(&["start", "reviews"]);

    let run = project.saga(&["current", "--saga", "reviews"]);

    let named = "next: stop, and the run hands the work to your reviewer";
    assert_eq!(last_line(&run), named);
  }

  #[test]
  fn next_names_the_saga_with_one_running_beside_a_complete_one() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "one"]);
    project.advance(&[]);

    let started = project.saga(&["start", "reviews"]);
    project.review_saga("reviews", "reject\nagain");
    let dirty = project.saga(&["current", "--saga", "reviews"]);
    project.drop_yes("reviews");
    let file = project.saga(&["start", "two"]);

    let asking = "next: stop, and the run hands the work to your reviewer";
    let addressing = "next: fix each open finding, then run saga resolve --saga reviews <k> for it";
    assert_eq!(last_line(&started), asking);
    assert_eq!(last_line(&dirty), addressing);
    assert_eq!(last_line(&file), "next: work toward the goal, then stop");
  }

  #[test]
  fn next_names_no_saga_when_one_is_started() {
    let project = Project::new();
    project.write("sagas/reviews.toml", REVIEW_TWICE);

    let run = project.saga(&["start", "reviews"]);

    assert_eq!(last_line(&run), "next: stop, and the run hands the work to your reviewer");
  }

  #[test]
  fn status_with_saga_prints_that_saga_alone() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.saga(&["start", "plan"]);
    project.saga(&["start", "two"]);

    let run = project.saga(&["status", "--saga", "plan"]);

    assert_eq!(run.code, 1);
    assert_eq!(run.text, "Planning work\n  active  1. Write the plan\n  locked  2. Review the plan\n");
  }

  #[test]
  fn bare_status_prints_every_saga_sorted_and_exits_1_while_any_runs() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.saga(&["start", "one"]);
    project.advance(&["--saga", "one"]);

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 1);
    let blocks: Vec<&str> = run.text.split("\n\n").collect();
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0].starts_with("One\n"));
    assert!(blocks[1].starts_with("Planning work\n"));
  }

  #[test]
  fn bare_status_exits_0_once_every_saga_is_complete() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("sagas/also.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    project.advance(&["--saga", "one"]);
    project.saga(&["start", "also"]);
    project.advance(&["--saga", "also"]);

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 0);
  }

  #[test]
  fn list_prints_each_started_saga_sorted_with_its_state() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.saga(&["start", "one"]);
    project.advance(&["--saga", "one"]);

    let run = project.saga(&["list"]);

    assert_eq!(run.code, 0);
    assert_eq!(without_runs(&run.text), "one complete\nplan in progress\n");
  }

  #[test]
  fn list_with_no_saga_started_prints_nothing_and_exits_0() {
    let project = Project::new();

    let run = project.saga(&["list"]);

    assert_eq!(run.code, 0);
    assert_eq!(run.text, "");
  }

  #[test]
  fn drop_removes_a_complete_saga() {
    let project = Project::new();
    let neighbor = busy_neighbor(&project);
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    project.advance(&["--saga", "one"]);

    let run = project.saga(&["drop", "--reason", "done with it", "one"]);

    assert_eq!(run.code, 0);
    assert_eq!(run.text.lines().next(), Some("dropped one"));
    assert_eq!(without_runs(&project.saga(&["list"]).text), "reviews in progress\n");
    assert_eq!(project.read(".saga/state/reviews.toml"), neighbor);
  }

  #[test]
  fn drop_of_a_running_saga_waits_for_the_user_and_removes_nothing() {
    let project = Project::new();
    let neighbor = busy_neighbor(&project);

    let run = project.saga(&["drop", "--reason", "done with it", "reviews"]);

    assert_eq!(run.code, 3, "{}", run.text);
    assert!(run.text.starts_with("drop of reviews waits for the user"), "{}", run.text);
    assert_eq!(project.read(".saga/state/reviews.toml"), neighbor);
  }

  #[test]
  fn drop_with_force_removes_a_running_saga_alone() {
    let project = Project::new();
    let neighbor = busy_neighbor(&project);
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);

    let run = project.drop_yes("plan");

    assert_eq!(run.code, 0);
    assert_eq!(without_runs(&project.saga(&["list"]).text), "reviews in progress\n");
    assert_eq!(project.read(".saga/state/reviews.toml"), neighbor);
  }

  #[test]
  fn drop_without_a_reason_exits_2() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    project.advance(&["--saga", "one"]);

    let run = project.saga(&["drop", "one"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(project.root.join(".saga/state/one.toml").exists());
  }

  #[test]
  fn a_drop_key_taken_writes_a_done_record_with_its_reason() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);

    let run = project.drop_yes("plan");

    assert_eq!(run.code, 0, "{}", run.text);
    let records: Vec<String> = fs::read_dir(project.root.join(".saga/dropped")).unwrap().map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap()).collect();
    assert_eq!(records.len(), 1);
    assert!(records[0].contains("reason = \"done with it\"") && records[0].contains("done = true"), "{}", records[0]);
  }

  #[test]
  fn a_drop_of_a_saga_waiting_to_begin_retires_its_begin_request() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    Run::from(project.command(&["start", "plan"]).output().unwrap());

    let run = project.drop_yes("plan");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!project.root.join(".saga/state/plan.begin").exists());
    assert!(project.key_files().is_empty(), "{:?}", project.key_files());
    let after = project.saga(&["list"]);
    assert!(!after.text.contains("cannot remove"), "{}", after.text);
  }

  #[test]
  fn a_drop_request_writes_no_record_until_its_key_is_taken() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);

    project.saga(&["drop", "--reason", "done with it", "plan"]);
    project.saga(&["status"]);

    assert!(!project.root.join(".saga/dropped").exists());
    assert!(project.root.join(".saga/state/plan.toml").exists());
  }

  #[test]
  fn keep_with_the_current_request_key_removes_the_request() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.saga(&["drop", "--reason", "done with it", "plan"]);

    let run = project.decide(&project.drop_request(), "reject");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("kept plan"), "{}", run.text);
    assert!(project.key_files().iter().all(|path| !path.ends_with("drop")));
    assert!(project.root.join(".saga/state/plan.toml").exists());
  }

  #[test]
  fn keep_with_a_replaced_request_key_exits_2_and_keeps_the_new_request() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.saga(&["drop", "--reason", "first", "plan"]);
    let old = project.drop_request();
    project.saga(&["drop", "--reason", "second", "plan"]);
    let current = project.drop_request();
    let state = project.read(".saga/state/plan.toml");

    let run = project.decide(&old, "reject");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.drop_request(), current);
    assert_eq!(project.read(".saga/state/plan.toml"), state);
    assert_eq!(project.decide(&current, "accept").code, 0);
  }

  #[test]
  fn a_drop_reason_holding_a_newline_exits_2() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);

    let run = project.saga(&["drop", "--reason", "two\nlines", "plan"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(project.key_files().iter().all(|path| !path.ends_with("drop")));
  }

  #[test]
  fn a_drop_key_given_for_a_saga_since_complete_is_still_checked() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    project.saga(&["drop", "--reason", "first", "one"]);
    project.advance(&["--saga", "one"]);

    let request = project.drop_request();
    let run = project.saga(&["decide", &request.id, "accept", "--key", "0123456789abcdef0123456789abcdef"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(project.root.join(".saga/state/one.toml").exists());
  }

  #[test]
  fn keep_from_before_a_restart_exits_2() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.saga(&["drop", "--reason", "first", "plan"]);
    let key = project.drop_request();
    project.saga(&["start", "--force", "plan"]);
    let state = project.read(".saga/state/plan.toml");

    let run = project.decide(&key, "reject");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/plan.toml"), state);
  }

  #[test]
  fn drop_with_force_is_refused_as_an_unknown_flag() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    let state = project.read(".saga/state/plan.toml");

    let legacy = project.saga(&["drop", "--force", "plan"]);
    let run = project.saga(&["drop", "--force", "--reason", "done with it", "plan"]);

    assert_eq!(legacy.code, 2, "{}", legacy.text);
    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/plan.toml"), state);
  }

  #[test]
  fn a_drop_key_is_refused_once_the_saga_moves_on() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.saga(&["drop", "--reason", "first", "plan"]);
    let key = project.drop_request();
    project.write("plan.md", "the plan");
    assert_eq!(project.advance(&[]).code, 0);
    let state = project.read(".saga/state/plan.toml");

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/plan.toml"), state);
  }

  #[test]
  fn a_drop_whose_record_cannot_be_written_exits_2_and_removes_nothing() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    let request = project.saga(&["drop", "--reason", "done with it", "plan"]);
    assert_eq!(request.code, 3, "{}", request.text);
    let key = project.drop_request();
    project.write(".saga/dropped", "a file where the folder goes");
    let state = project.read(".saga/state/plan.toml");

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/plan.toml"), state);
  }

  // Makes a folder read-only, so a drop's removal there fails after its record is written.
  fn read_only(project: &Project, folder: &str, locked: bool) {
    let mode = if locked { "555" } else { "755" };
    assert!(Command::new("chmod").arg(mode).arg(project.root.join(folder)).status().unwrap().success());
  }

  // Requests a drop, then takes its key with `folder` read-only, so the drop stops after writing its record.
  fn cut_drop(project: &Project, folder: &str) -> Run {
    let request = project.saga(&["drop", "--reason", "done with it", "plan"]);
    assert_eq!(request.code, 3, "{}", request.text);
    let key = project.drop_request();
    read_only(project, folder, true);
    let cut = project.decide(&key, "accept");
    read_only(project, folder, false);
    assert!(fs::read_to_string(&records(project)[0]).unwrap().contains("done = false"));
    cut
  }

  fn records(project: &Project) -> Vec<PathBuf> {
    fs::read_dir(project.root.join(".saga/dropped")).unwrap().map(|entry| entry.unwrap().path()).collect()
  }

  #[test]
  fn a_drop_cut_off_before_its_state_is_removed_finishes_at_the_next_command() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);

    let cut = cut_drop(&project, ".saga/state");
    let pending = fs::read_to_string(&records(&project)[0]).unwrap();
    project.saga(&["status"]);

    assert_ne!(cut.code, 0, "{}", cut.text);
    assert!(pending.contains("done = false"), "{}", pending);
    assert!(!project.root.join(".saga/state/plan.toml").exists());
    assert!(fs::read_to_string(&records(&project)[0]).unwrap().contains("done = true"));
  }

  #[test]
  fn lint_leaves_a_cut_off_drop_for_the_next_command() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    cut_drop(&project, ".saga/state");

    project.command(&["lint", "plan"]).output().unwrap();

    assert!(fs::read_to_string(&records(&project)[0]).unwrap().contains("done = false"));
  }

  #[test]
  fn a_drop_cut_off_after_its_state_is_removed_finishes_at_the_next_command() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.advance(&[]);

    let cut = cut_drop(&project, ".saga/history");
    let pending = fs::read_to_string(&records(&project)[0]).unwrap();
    project.saga(&["list"]);

    assert_ne!(cut.code, 0, "{}", cut.text);
    assert!(pending.contains("done = false"), "{}", pending);
    assert!(!project.root.join(".saga/state/plan.toml").exists());
    assert!(!project.root.join(".saga/history/plan.log").exists());
    assert!(fs::read_to_string(&records(&project)[0]).unwrap().contains("done = true"));
  }

  #[test]
  fn a_cut_off_drop_of_a_broken_state_finishes_at_the_next_command() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.write(".saga/state/plan.toml", "broken");

    let cut = cut_drop(&project, ".saga/state");
    project.saga(&["list"]);

    assert_ne!(cut.code, 0, "{}", cut.text);
    assert!(!project.root.join(".saga/state/plan.toml").exists());
  }

  #[test]
  fn a_pending_record_leaves_a_new_run_of_the_same_name_untouched() {
    let project = Project::new();
    project.write(
      "sagas/plan.toml",
      "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Sign off\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Then this\"\ncheck = { gate = \"user_review\" }\n",
    );
    project.saga(&["start", "plan"]);
    assert_eq!(project.advance(&[]).code, 0);
    cut_drop(&project, ".saga/history");
    let record = records(&project).remove(0);
    let pending = fs::read(&record).unwrap();
    fs::remove_file(project.root.join(".saga/history/plan.log")).unwrap();
    project.saga(&["start", "plan"]);
    assert_eq!(project.advance(&[]).code, 0);
    assert!(!project.read(".saga/history/plan.log").is_empty());
    fs::write(&record, &pending).unwrap();
    assert!(!project.key_files().is_empty());
    let state = project.read(".saga/state/plan.toml");
    let history = project.read(".saga/history/plan.log");
    let keys = project.key_files();

    project.saga(&["status"]);

    assert_eq!(project.read(".saga/state/plan.toml"), state);
    assert_eq!(project.read(".saga/history/plan.log"), history);
    assert_eq!(project.key_files(), keys);
  }

  #[test]
  fn a_drop_whose_keys_cannot_be_removed_stays_pending_until_they_are() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.saga(&["drop", "--reason", "done with it", "plan"]);
    let key = project.drop_request();
    project.freeze_requests();

    let cut = project.decide(&key, "accept");
    let pending = fs::read_to_string(&records(&project)[0]).unwrap();
    project.thaw_requests();
    project.saga(&["status"]);

    assert_ne!(cut.code, 0, "{}", cut.text);
    assert!(pending.contains("done = false"), "{}", pending);
    assert!(fs::read_to_string(&records(&project)[0]).unwrap().contains("done = true"));
    assert!(project.key_files().is_empty());
  }

  #[test]
  fn a_pending_record_edited_outside_saga_removes_nothing() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    cut_drop(&project, ".saga/state");
    let record = records(&project).remove(0);
    let text = fs::read_to_string(&record).unwrap();
    fs::write(&record, text.replace("done with it", "forged")).unwrap();
    // The user's press stands in the ledger and would rightly finish the drop, so only the forged record is left.
    let root = fs::canonicalize(&project.root).unwrap();
    fs::remove_dir_all(project.state_home().join("saga").join(root.strip_prefix("/").unwrap()).join("decided")).unwrap();

    project.saga(&["status"]);

    assert!(project.root.join(".saga/state/plan.toml").exists());
  }

  #[test]
  fn a_drop_key_is_refused_once_the_tools_config_changes() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.saga(&["drop", "--reason", "first", "plan"]);
    let key = project.drop_request();
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    let state = project.read(".saga/state/plan.toml");

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/plan.toml"), state);
  }

  #[test]
  fn a_drop_key_from_another_project_is_refused() {
    let first = Project::new();
    let second = Project::new();
    for project in [&first, &second] {
      project.write("sagas/plan.toml", PLANNING);
      project.saga(&["start", "plan"]);
      project.saga(&["drop", "--reason", "first", "plan"]);
    }
    let foreign = first.drop_request();
    let own = second.drop_request();
    let state = second.read(".saga/state/plan.toml");

    let run = second.decide(&foreign, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(second.read(".saga/state/plan.toml"), state);
    assert_eq!(second.drop_request(), own);
    assert_eq!(second.decide(&own, "accept").code, 0);
  }

  #[test]
  fn a_drop_key_from_before_a_restart_is_refused() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.saga(&["drop", "--reason", "first", "plan"]);
    let key = project.drop_request();
    project.saga(&["start", "--force", "plan"]);
    let state = project.read(".saga/state/plan.toml");

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/plan.toml"), state);
  }

  #[test]
  fn a_done_record_leaves_a_new_run_of_the_same_name_untouched() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLANNING);
    project.saga(&["start", "plan"]);
    project.drop_yes("plan");
    project.saga(&["start", "plan"]);
    let state = project.read(".saga/state/plan.toml");

    project.saga(&["status"]);

    assert_eq!(project.read(".saga/state/plan.toml"), state);
  }

  #[test]
  fn drop_of_a_saga_never_started_exits_2() {
    let project = Project::new();

    let run = project.saga(&["drop", "--reason", "done with it", "plan"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_complete_saga_whose_file_is_gone_exits_2_on_bare_commands() {
    let commands: Vec<Vec<&str>> = vec![vec!["current"], vec!["go"]];
    for command in commands {
      let project = Project::new();
      project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n");
      project.saga(&["start", "one"]);
      project.advance(&[]);
      fs::remove_file(project.root.join("sagas/one.toml")).unwrap();

      let run = project.saga(&command);

      assert_eq!(run.code, 2, "{:?}", command);
    }
  }

  #[test]
  fn list_reports_a_complete_saga_reopened_by_an_appended_step_as_in_progress() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n");
    project.saga(&["start", "one"]);
    project.advance(&[]);
    project.write(
      "sagas/one.toml",
      "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n\n[[step]]\ngoal = \"More\"\ncheck = { gate = \"user_review\" }\n",
    );

    let run = project.saga(&["list"]);

    assert!(run.text.starts_with("one in progress run "), "{}", run.text);
  }

  #[test]
  fn list_leaves_out_a_saga_with_a_broken_seal_and_keeps_its_neighbor() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"file_exists\", path = \"x\" }\n");
    project.write("sagas/two.toml", "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"file_exists\", path = \"x\" }\n");
    project.saga(&["start", "one"]);
    project.saga(&["start", "two"]);
    let state = project.read(".saga/state/one.toml");
    project.write(".saga/state/one.toml", &state.replacen("# seal = ", "# seal = 0", 1));

    let run = project.saga(&["list"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("two in progress run "), "{}", run.text);
    assert!(!run.text.contains("one "), "{}", run.text);
  }

  #[test]
  fn list_leaves_out_a_saga_whose_file_is_gone_or_declares_no_current_version() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"file_exists\", path = \"x\" }\n");
    project.write("sagas/two.toml", "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"file_exists\", path = \"x\" }\n");
    project.saga(&["start", "one"]);
    project.saga(&["start", "two"]);
    fs::remove_file(project.root.join("sagas/one.toml")).unwrap();
    project.write("sagas/two.toml", "name = \"Two\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"file_exists\", path = \"x\" }\n");
    project.write("sagas/three.toml", "version = 1\nname = \"Three\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"file_exists\", path = \"x\" }\n");
    project.saga(&["start", "three"]);

    let run = project.saga(&["list"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("three in progress run "), "{}", run.text);
    assert_eq!(run.text.lines().filter(|line| line.contains(" run ")).count(), 1, "{}", run.text);
  }

  #[test]
  fn a_complete_saga_whose_file_is_gone_warns_no_later_command() {
    let project = Project::new();
    project.write("sagas/done.toml", "version = 1\nname = \"Done\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"file_exists\", path = \"x\" }\n");
    project.write("sagas/two.toml", "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Go\"\ncheck = { gate = \"file_exists\", path = \"y\" }\n");
    project.saga(&["start", "done"]);
    project.write("x", "");
    assert_eq!(project.advance(&["--saga", "done"]).code, 0);
    project.saga(&["start", "two"]);
    fs::remove_file(project.root.join("sagas/done.toml")).unwrap();

    let current = project.saga(&["current", "--saga", "two"]);
    let advance = project.advance(&["--saga", "two"]);

    assert!(!current.text.contains("warning:"), "{}", current.text);
    assert!(!advance.text.contains("warning:"), "{}", advance.text);
    assert_eq!((current.code, advance.code), (0, 2), "{}{}", current.text, advance.text);
    project.write("sagas/done.toml", "version = 1\nname = \"Done\"\n\n[[step]]\ngoal = \"Changed\"\ncheck = { gate = \"file_exists\", path = \"x\" }\n");
    let changed = project.saga(&["status", "--saga", "done"]);
    assert_eq!(changed.code, 2, "{}", changed.text);
    assert!(changed.text.contains("step 1"), "{}", changed.text);
  }

  #[test]
  fn each_sagas_check_runs_with_saga_state_naming_its_own_checkpoint() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "test -f \"$SAGA_STATE\" && echo \"$SAGA_STATE\" > one.txt" }"#));
    project.write("sagas/two.toml", &one_step(r#"{ gate = "command_succeed", run = "test -f \"$SAGA_STATE\" && echo \"$SAGA_STATE\" > two.txt" }"#));
    project.saga(&["start", "one"]);
    project.saga(&["start", "two"]);

    let one = project.advance(&["--saga", "one"]);
    let two = project.advance(&["--saga", "two"]);

    assert_eq!((one.code, two.code), (0, 0), "{}{}", one.text, two.text);
    assert!(project.read("one.txt").contains(".saga/checkpoints/"), "{}", project.read("one.txt"));
    assert!(project.read("two.txt").contains(".saga/checkpoints/"), "{}", project.read("two.txt"));
    assert_ne!(project.read("one.txt"), project.read("two.txt"));
  }
}

const THREE_PASSING: &str = r#"
version = 1
name = "Three"

# The first part.

[[step]]
goal = "Pass the first"
check = { gate = "command_succeed", run = "exit 0" }

[[step]]
goal = "Pass the second"
check = { gate = "agent_review" }

[[step]]
goal = "Pass the third"
check = { gate = "command_succeed", run = "exit 0" }
"#;

// The line right above the step line holding `needle`, so a test can check what heads a step.
// The line above the first holding `needle`, past a chapter's `began` line, which only times the heading above it.
fn line_above<'a>(text: &'a str, needle: &str) -> &'a str {
  let lines: Vec<&str> = text.lines().filter(|line| !line.starts_with("    began ")).collect();
  let Some(index) = lines.iter().position(|line| line.contains(needle)) else { return "" };
  if index == 0 {
    return "";
  }
  lines[index - 1]
}

mod chapters {
  use super::*;

  #[test]
  fn labeled_chapters_are_numbered_from_1_after_unlabeled_steps() {
    let project = Project::new();
    let labeled = THREE_PASSING
      .replacen("goal = \"Pass the second\"", "label = \"middle\"\ngoal = \"Pass the second\"", 1)
      .replacen("goal = \"Pass the third\"", "label = \"last\"\ngoal = \"Pass the third\"", 1);
    project.write("sagas/three.toml", &labeled);
    project.saga(&["start", "three"]);

    let run = project.saga(&["status"]);

    assert_eq!(line_above(&run.text, "2. Pass the second"), "chapter 1: middle");
    assert_eq!(line_above(&run.text, "3. Pass the third"), "chapter 2: last");
  }

  const WRAPS_TWO: &str = "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"two\"\n\n[[step]]\ngoal = \"Write the closing file\"\ncheck = { gate = \"file_exists\", path = \"closing.txt\" }\n";

  const NEEDING: &str = "version = 1\nname = \"Needing\"\n\n[[step]]\nid = \"setup\"\ngoal = \"Set up\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\n\n[[step]]\nid = \"build\"\nlabel = \"Build\"\ngoal = \"Build it\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n\n[[step]]\nid = \"ship\"\nlabel = \"Ship\"\nneeds = [\"setup\", \"build\"]\ngoal = \"Ship it\"\ncheck = { gate = \"file_exists\", path = \"c.txt\" }\n\n[[step]]\nid = \"land\"\nlabel = \"Land\"\nneeds = []\ngoal = \"Land it\"\ncheck = { gate = \"file_exists\", path = \"d.txt\" }\n";

  #[test]
  fn a_chapter_whose_entry_writes_needs_is_followed_by_a_needs_line() {
    let project = Project::new();
    project.write("sagas/needing.toml", NEEDING);
    project.saga(&["start", "needing"]);

    let run = project.saga(&["status"]);

    assert_eq!(line_above(&run.text, "3. Ship it"), "    needs id:setup, 1");
  }

  #[test]
  fn a_chapter_whose_entry_writes_empty_needs_has_no_needs_line() {
    let project = Project::new();
    project.write("sagas/needing.toml", NEEDING);
    project.saga(&["start", "needing"]);

    let run = project.saga(&["status"]);

    assert_eq!(line_above(&run.text, "4. Land it"), "chapter 3: Land");
  }

  const RELEASING: &str = "version = 1\nname = \"Releasing\"\n\n[[step]]\nmilestone = \"Release 1\"\n\n[[step]]\nlabel = \"Build\"\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n\n[[step]]\nlabel = \"Ship\"\ngoal = \"Ship it\"\ncheck = { gate = \"file_exists\", path = \"shipped.txt\" }\n\n[[step]]\nmilestone = \"Release 2\"\n\n[[step]]\nlabel = \"Next\"\ngoal = \"Start the next\"\ncheck = { gate = \"file_exists\", path = \"next.txt\" }\n";

  #[test]
  fn a_milestone_heads_the_chapters_it_holds_in_status() {
    let project = Project::new();
    project.write("sagas/releasing.toml", RELEASING);
    project.saga(&["start", "releasing"]);

    let run = project.saga(&["status"]);

    assert_eq!(line_above(&run.text, "chapter 1: Build"), "milestone 1: Release 1");
    assert_eq!(line_above(&run.text, "2. Ship it"), "chapter 2: Ship");
    assert_eq!(line_above(&run.text, "chapter 3: Next"), "milestone 2: Release 2");
  }

  #[test]
  fn a_milestone_without_a_label_exits_2() {
    let project = Project::new();
    project.write("sagas/releasing.toml", &RELEASING.replace("milestone = \"Release 1\"", "milestone = \"\""));

    let run = project.saga(&["start", "releasing"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("a milestone needs a label"), "{}", run.text);
  }

  #[test]
  fn a_milestone_entry_holding_another_key_exits_2() {
    let project = Project::new();
    project.write("sagas/releasing.toml", &RELEASING.replace("milestone = \"Release 1\"\n", "milestone = \"Release 1\"\nid = \"one\"\n"));

    let run = project.saga(&["start", "releasing"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("a milestone entry holds only its label"), "{}", run.text);
  }

  #[test]
  fn a_milestone_holding_no_chapters_exits_2() {
    let project = Project::new();
    project.write("sagas/releasing.toml", &format!("{}\n[[step]]\nmilestone = \"Empty\"\n", RELEASING));

    let run = project.saga(&["start", "releasing"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("milestone Empty holds no chapters"), "{}", run.text);
  }

  #[test]
  fn the_old_milestone_flag_exits_2() {
    let project = Project::new();
    project.write("sagas/releasing.toml", &RELEASING.replace("label = \"Ship\"\n", "label = \"Ship\"\nmilestone = true\n"));

    let run = project.saga(&["start", "releasing"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("milestone is a label now"), "{}", run.text);
  }

  #[test]
  fn a_milestone_passes_with_its_last_chapter() {
    let project = Project::new();
    project.write("sagas/releasing.toml", RELEASING);
    project.write("done.txt", "");
    project.saga(&["start", "releasing"]);
    project.advance(&[]);
    let before = history::events(&project, "releasing");
    project.write("shipped.txt", "");

    project.advance(&[]);

    let recorded = history::events(&project, "releasing");
    assert!(!before.iter().any(|event| event.starts_with("Milestone")), "{:?}", before);
    assert!(recorded.contains(&String::from("Milestone 1 passed: Release 1")), "{:?}", recorded);
  }

  #[test]
  fn add_places_a_milestone_before_a_step_without_an_id() {
    let project = Project::new();
    project.write("sagas/releasing.toml", RELEASING);
    project.saga(&["start", "releasing"]);

    let run = project.saga(&["add", "--before", "2", "{ milestone = \"Release 1b\" }"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(line_above(&project.saga(&["status"]).text, "chapter 2: Ship"), "milestone 2: Release 1b");
    assert!(project.read("sagas/releasing.toml").contains("[[step]]\nmilestone = \"Release 1b\"\n\n"), "{}", project.read("sagas/releasing.toml"));
  }

  #[test]
  fn a_labeled_step_heads_its_chapter_in_status() {
    let project = Project::new();
    project.write("sagas/three.toml", &THREE_PASSING.replacen("goal = \"Pass the second\"", "label = \"later\"\ngoal = \"Pass the second\"", 1));
    project.saga(&["start", "three"]);

    let run = project.saga(&["status"]);

    assert_eq!(line_above(&run.text, "2. Pass the second"), "chapter 1: later");
  }

  #[test]
  fn steps_before_any_label_have_no_chapter_line() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    let run = project.saga(&["status"]);

    assert!(!run.text.lines().any(|line| line.starts_with("chapter ")), "{}", run.text);
  }

  #[test]
  fn an_unlabeled_include_starts_no_chapter() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", WRAPS_TWO);
    project.saga(&["start", "wrapper"]);

    let run = project.saga(&["status"]);

    assert!(!run.text.lines().any(|line| line.starts_with("chapter ")), "{}", run.text);
  }

  #[test]
  fn an_unlabeled_include_stays_in_the_labeled_chapter_above_it() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    let labeled = "version = 1\nname = \"Parted\"\n\n[[step]]\nlabel = \"Part\"\ngoal = \"Write the zero file\"\ncheck = { gate = \"file_exists\", path = \"zero.txt\" }\n\n[[step]]\nsaga = \"two\"\n";
    project.write("sagas/parted.toml", labeled);
    project.saga(&["start", "parted"]);

    let run = project.saga(&["status"]);

    assert_eq!(line_above(&run.text, "2. Write the first file"), "  active  1. Write the zero file");
    assert_eq!(run.text.lines().filter(|line| line.starts_with("chapter ")).count(), 1, "{}", run.text);
  }

  #[test]
  fn a_labeled_include_is_a_chapter_named_by_its_label() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", &WRAPS_TWO.replacen("saga = \"two\"", "saga = \"two\"\nlabel = \"files\"", 1));
    project.saga(&["start", "wrapper"]);

    let run = project.saga(&["status"]);

    assert_eq!(line_above(&run.text, "1. Write the first file"), "chapter 1: files");
  }

  #[test]
  fn a_nested_include_stays_in_its_parents_chapter() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    let labeled = WRAPS_TWO.replacen("saga = \"two\"", "saga = \"two\"\nlabel = \"files\"", 1);
    project.write("chapters/wrapper.toml", &labeled);
    project.write("sagas/outer.toml", "version = 1\nname = \"Outer\"\n\n[[step]]\nsaga = \"wrapper\"\nlabel = \"outer\"\n");
    project.saga(&["start", "outer"]);

    let run = project.saga(&["status"]);

    assert_eq!(line_above(&run.text, "1. Write the first file"), "chapter 1: outer");
    assert!(!run.text.contains(": files"));
  }

  #[test]
  fn the_step_after_an_include_starts_no_chapter_of_its_own() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", WRAPS_TWO);
    project.saga(&["start", "wrapper"]);

    let run = project.saga(&["status"]);

    assert_eq!(line_above(&run.text, "3. Write the closing file"), "  locked  2. Write the second file");
  }

  #[test]
  fn two_entries_sharing_an_id_exit_2() {
    let project = Project::new();
    project.write("sagas/two.toml", &TWO_FILE_CHAPTERS.replace("[[step]]", "[[step]]\nid = \"same\""));

    let run = project.saga(&["start", "two"]);

    assert_eq!(run.code, 2);
  }
}

mod reorganize {
  use super::*;

  const VERDICT_TABLE: &str = r#"{ goal = "Review the middle", check = { gate = "agent_review" } }"#;

  fn status_line(project: &Project, number: usize) -> String {
    let text = project.saga(&["status"]).text;
    let wanted = format!(" {}. ", number);
    String::from(text.lines().find(|line| line.starts_with("  ") && line.contains(&wanted)).unwrap_or(""))
  }

  #[test]
  fn add_after_inserts_an_entry_after_the_named_step() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    let run = project.saga(&["add", "--after", "2", VERDICT_TABLE]);

    assert_eq!(run.code, 0);
    assert!(status_line(&project, 3).ends_with("3. Review the middle"));
    assert!(status_line(&project, 4).ends_with("4. Pass the third"));
  }

  #[test]
  fn add_before_inserts_an_entry_before_the_named_step() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    project.saga(&["add", "--before", "3", VERDICT_TABLE]);

    assert!(status_line(&project, 3).ends_with("3. Review the middle"));
  }

  #[test]
  fn add_before_a_held_step_renames_its_sign_off_request_to_its_new_number() {
    let project = Project::new();
    project.write("first.txt", "");
    project.write(
      "chapters/signed.toml",
      "version = 1\nname = \"Signed\"\n\n[[step]]\ngoal = \"Sign it\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Then this\"\ncheck = { gate = \"file_exists\", path = \"first.txt\" }\n",
    );
    project.write(
      "sagas/held.toml",
      "version = 1\nname = \"Held\"\n\n[[step]]\ngoal = \"First\"\ncheck = { gate = \"file_exists\", path = \"first.txt\" }\n\n[[step]]\nsaga = \"signed\"\n",
    );
    project.saga(&["start", "held"]);
    assert_eq!(project.advance(&[]).code, 0);
    project.request("sign-off", "held: step 2. Sign it");

    let run = project.saga(&["add", "--saga", "held", "--before", "2", r#"{ goal = "Inserted", check = { gate = "file_exists", path = "first.txt" } }"#]);

    assert_eq!(run.code, 0, "{}", run.text);
    project.request("sign-off", "held: step 3. Sign it");
  }

  #[test]
  fn add_gives_every_top_level_entry_an_id_and_keeps_comments() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    project.saga(&["add", "--after", "3", VERDICT_TABLE]);

    let file = project.read("sagas/three.toml");
    assert_eq!(file.matches("id = \"").count(), 4);
    assert!(file.contains("# The first part."));
  }

  #[test]
  fn add_keeps_the_id_an_added_entry_carries_so_a_later_needs_can_name_it() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);
    project.saga(&["add", "--after", "3", r#"{ id = "replay", goal = "Replay", check = { gate = "agent_review" } }"#]);

    let run = project.saga(&["add", "--after", "4", r#"{ goal = "Land", needs = ["replay"], check = { gate = "agent_review" } }"#]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.read("sagas/three.toml").contains("id = \"replay\""));
  }

  #[test]
  fn add_with_an_id_another_entry_holds_exits_2_and_writes_nothing() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);
    project.saga(&["add", "--after", "3", r#"{ id = "replay", goal = "Replay", check = { gate = "agent_review" } }"#]);
    let file = project.read("sagas/three.toml");

    let run = project.saga(&["add", "--after", "4", r#"{ id = "replay", goal = "Again", check = { gate = "agent_review" } }"#]);

    assert_eq!(run.code, 2);
    assert_eq!(project.read("sagas/three.toml"), file);
  }

  #[test]
  fn a_passed_entry_moved_after_unfinished_work_is_refused_naming_how_to_move_it_back() {
    let project = Project::new();
    let ordered = "version = 1\nname = \"Order\"\n\n[[step]]\nid = \"a\"\ngoal = \"First\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n\n[[step]]\nid = \"b\"\ngoal = \"Second\"\ncheck = { gate = \"command_succeed\", run = \"test -f b\" }\n\n[[step]]\nid = \"c\"\ngoal = \"Third\"\ncheck = { gate = \"agent_review\" }\n";
    project.write("sagas/order.toml", ordered);
    project.saga(&["start", "order"]);
    project.write("b", "");
    project.write(".answer", "reject\n1. not yet");
    assert_eq!(project.advance(&[]).code, 2);
    let (head, rest) = ordered.split_once("[[step]]\nid = \"b\"").unwrap();
    let (second, third) = rest.split_once("[[step]]\nid = \"c\"").unwrap();
    project.write("sagas/order.toml", &format!("{}[[step]]\nid = \"c\"{}[[step]]\nid = \"b\"{}", head, third.trim_end().to_owned() + "\n\n", second.trim_end()));

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 2, "{}", run.text);
    let expected = "saga: entry b passed but sagas/order.toml now puts it after c, which is not done; put b back before c in the file\n";
    assert!(run.text.starts_with(expected), "{}", run.text);
  }

  #[test]
  fn a_passed_entry_moved_after_unfinished_work_and_a_dropped_entry_names_the_unfinished_one() {
    let project = Project::new();
    let step = |id: &str, label: &str| {
      let check = if id == "c" { r#"{ gate = "agent_review" }"# } else { r#"{ gate = "command_succeed", run = "exit 0" }"# };
      format!("[[step]]\nid = \"{}\"\n{}goal = \"Do {}\"\ncheck = {}\n\n", id, label, id, check)
    };
    let head = "version = 1\nname = \"Order\"\n\n";
    let file = |ids: &[(&str, &str)]| format!("{}{}", head, ids.iter().map(|(id, label)| step(id, label)).collect::<String>());
    project.write("sagas/order.toml", &file(&[("a", "label = \"A\"\n"), ("b", ""), ("c", "label = \"C\"\n"), ("d", "label = \"D\"\n")]));
    project.saga(&["start", "order"]);
    project.write(".answer", "reject\n1. not yet");
    assert_eq!(project.advance(&[]).code, 2);
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "order"]).code, 3);
    assert_eq!(project.decide(&project.drop_request(), "accept").code, 0);
    project.write("sagas/order.toml", &file(&[("a", "label = \"A\"\n"), ("c", "label = \"C\"\n"), ("d", "label = \"D\"\n"), ("b", "")]));

    let run = project.saga(&["status"]);

    let expected = "saga: entry b passed but sagas/order.toml now puts it after c, which is not done; put b back before c in the file\n";
    assert!(run.text.starts_with(expected), "{}", run.text);
  }

  #[test]
  fn add_before_the_active_entry_exits_2_and_writes_nothing() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);
    project.write(".answer", "reject\n1. not yet");
    assert_eq!(project.advance(&[]).code, 2);
    assert_eq!(project.saga(&["label", "3", "last"]).code, 0);
    let file = project.read("sagas/three.toml");
    let state = project.read(".saga/state/three.toml");

    let run = project.saga(&["add", "--before", "2", VERDICT_TABLE]);

    assert_eq!(run.code, 2);
    assert_eq!(project.read("sagas/three.toml"), file);
    assert_eq!(project.read(".saga/state/three.toml"), state);
  }

  #[test]
  fn add_after_a_step_of_an_include_lands_after_the_whole_include() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"two\"\n");
    project.saga(&["start", "wrapper"]);

    project.saga(&["add", "--after", "1", VERDICT_TABLE]);

    assert!(status_line(&project, 2).ends_with("2. Write the second file"));
    assert!(status_line(&project, 3).ends_with("3. Review the middle"));
    assert_eq!(project.read("chapters/two.toml"), TWO_FILE_CHAPTERS);
  }

  #[test]
  fn add_with_an_invalid_table_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    let run = project.saga(&["add", "--after", "3", "goal = \"Missing braces\""]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn move_reorders_pending_entries() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    let run = project.saga(&["move", "3", "--before", "2"]);

    assert_eq!(run.code, 0);
    assert!(status_line(&project, 2).ends_with("2. Pass the third"));
    assert!(status_line(&project, 3).ends_with("3. Pass the second"));
  }

  #[test]
  fn move_of_the_active_entry_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    let run = project.saga(&["move", "1", "--after", "3"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn move_of_a_passed_entry_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);
    project.advance(&[]);

    let run = project.saga(&["move", "1", "--after", "3"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn move_before_the_active_entry_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);
    project.advance(&[]);

    let run = project.saga(&["move", "3", "--before", "2"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_label_keeps_a_file_written_for_the_active_step_newer_than_the_state() {
    let project = Project::new();
    let fresh = "version = 1\nname = \"Fresh\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"command_succeed\", run = \"test done -nt \\\"$SAGA_STATE\\\"\" }\n\n[[step]]\ngoal = \"Then this\"\ncheck = { gate = \"file_exists\", path = \"then\" }\n";
    project.write("sagas/fresh.toml", fresh);
    project.saga(&["start", "fresh"]);
    std::thread::sleep(std::time::Duration::from_millis(20));
    project.write("done", "");
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(project.saga(&["label", "1", "now"]).code, 0);
    assert_eq!(project.saga(&["add", "--after", "1", "{ goal = \"Later\", check = { gate = \"file_exists\", path = \"later\" } }"]).code, 0);
    assert_eq!(project.saga(&["move", "3", "--before", "2"]).code, 0);

    project.advance(&[]);

    assert!(status_line(&project, 1).starts_with("  passed "), "{}", project.saga(&["status"]).text);
  }

  #[test]
  fn label_sets_and_removes_a_chapter() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    let labeled = project.saga(&["label", "2", "later"]);
    let shown = project.saga(&["status"]).text;
    project.saga(&["label", "2", ""]);

    assert_eq!(labeled.code, 0);
    assert_eq!(line_above(&shown, "2. Pass the second"), "chapter 1: later");
    assert!(!project.saga(&["status"]).text.lines().any(|line| line.starts_with("chapter ")));
  }

  #[test]
  fn the_agent_stays_on_its_step_when_entries_are_added_after_it() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    project.saga(&["add", "--after", "2", VERDICT_TABLE]);

    assert!(project.saga(&["current"]).text.contains("goal: Pass the first"));
  }

  #[test]
  fn a_hand_inserted_entry_before_the_active_one_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);
    project.advance(&[]);
    project.saga(&["label", "3", "last"]);
    let file = project.read("sagas/three.toml");
    let inserted = file.replacen("[[step]]", "[[step]]\ngoal = \"Sneak in\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]", 1);
    project.write("sagas/three.toml", &inserted);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_edit_to_a_passed_include_exits_2() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
    project.write(
      "sagas/wrapper.toml",
      r#"version = 1
name = "Wrapper"

[[step]]
saga = "two"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }
"#,
    );
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "wrapper"]);
    project.advance(&[]);
    project.advance(&[]);
    project.write("sagas/two.toml", &TWO_FILE_CHAPTERS.replace("Write the first file", "Write the opening file"));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn steps_appended_to_the_last_passed_include_reopen_it_and_restart_the_entry_after_it() {
    let project = Project::new();
    project.write("chapters/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.write("chapters/reviews.toml", REVIEW_TWICE);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"one\"\n\n[[step]]\nsaga = \"reviews\"\n");
    project.saga(&["start", "wrapper"]);
    project.write(".answer", "reject\nnot yet");
    assert_eq!(project.advance(&[]).code, 2);
    let pass = r#"{ gate = "command_succeed", run = "exit 0" }"#;
    let grown = format!("{}\n[[step]]\ngoal = \"Pass the new one\"\ncheck = {}\n", one_step(pass), pass);
    project.write("chapters/one.toml", &grown);

    let reopened = project.saga(&["current"]);
    let advanced = project.advance(&[]);

    assert!(reopened.text.starts_with("Wrapper: step 2 of 4"), "{}", reopened.text);
    assert!(reopened.text.contains("goal: Pass the new one"));
    assert_eq!(advanced.code, 2);
    assert!(advanced.text.starts_with("passed step 2\nWrapper: stopped at step 3 of 4"), "{}", advanced.text);
    assert!(advanced.text.contains("stop: review rejected (round 1)"), "{}", advanced.text);
  }

  #[test]
  fn steps_appended_to_the_last_passed_include_with_the_active_entry_deleted_exit_2() {
    let project = Project::new();
    let pass = r#"{ gate = "command_succeed", run = "exit 0" }"#;
    project.write("chapters/one.toml", &one_step(pass));
    let included = "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"one\"\n";
    project.write("sagas/wrapper.toml", &format!("{}\n[[step]]\nid = \"b\"\ngoal = \"Review it\"\ncheck = {{ gate = \"agent_review\" }}\n", included));
    project.saga(&["start", "wrapper"]);
    assert_eq!(project.advance(&[]).code, 0);
    project.write("chapters/one.toml", &format!("{}\n[[step]]\ngoal = \"Pass the new one\"\ncheck = {}\n", one_step(pass), pass));
    project.write("sagas/wrapper.toml", included);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_goal_holding_a_nul_cannot_start_so_no_text_crosses_a_field_boundary() {
    let project = Project::new();
    project.write(
      "sagas/split.toml",
      "version = 1\nname = \"Split\"\n\n[[step]]\ngoal = \"g\\u0000file x must exist\"\ncheck = { gate = \"file_exists\", path = \"y\" }\n",
    );

    let run = project.saga(&["start", "split"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("holds a control character"), "{}", run.text);
  }

  #[test]
  fn steps_appended_to_an_earlier_passed_include_exit_2() {
    let project = Project::new();
    let pass = r#"{ gate = "command_succeed", run = "exit 0" }"#;
    project.write("chapters/one.toml", &one_step(pass));
    let wrapper = format!(
      "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"one\"\n\n[[step]]\ngoal = \"Pass the middle\"\ncheck = {}\n\n[[step]]\ngoal = \"Review it\"\ncheck = {{ gate = \"agent_review\" }}\n",
      pass
    );
    project.write("sagas/wrapper.toml", &wrapper);
    project.saga(&["start", "wrapper"]);
    assert_eq!(project.advance(&[]).code, 0);
    assert_eq!(project.advance(&[]).code, 0);
    project.write("chapters/one.toml", &format!("{}\n[[step]]\ngoal = \"Pass again\"\ncheck = {}\n", one_step(pass), pass));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_edit_to_an_earlier_worked_step_of_the_active_include_exits_2() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"two\"\n");
    project.write("first.txt", "");
    project.saga(&["start", "wrapper"]);
    assert_eq!(project.advance(&[]).code, 2);
    project.write("chapters/two.toml", &TWO_FILE_CHAPTERS.replacen("first.txt\" }", "other.txt\" }", 1));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_step_sharing_the_active_goal_inserted_before_it_with_another_check_exits_2() {
    let project = Project::new();
    project.write("chapters/reviews.toml", REVIEW_TWICE);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"reviews\"\n");
    project.saga(&["start", "wrapper"]);
    project.review("approve");
    let inserted = REVIEW_TWICE.replacen(
      "[[step]]\ngoal = \"Review the second draft\"",
      "[[step]]\ngoal = \"Review the second draft\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n\n[[step]]\ngoal = \"Review the second draft\"",
      1,
    );
    project.write("chapters/reviews.toml", &inserted);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_edit_to_a_pending_step_of_the_active_include_takes_effect() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"two\"\n");
    project.saga(&["start", "wrapper"]);
    project.write("chapters/two.toml", &TWO_FILE_CHAPTERS.replace("Write the second file", "Write the ready file"));

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 1);
    assert!(run.text.contains("  locked  2. Write the ready file"));
  }

  #[test]
  fn a_missing_active_id_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);
    project.write(".answer", "reject\n1. not yet");
    assert_eq!(project.advance(&[]).code, 2);
    assert_eq!(project.saga(&["label", "3", "last"]).code, 0);
    let file = project.read("sagas/three.toml");
    let active_id = String::from(file.lines().filter(|line| line.starts_with("id = ")).nth(1).unwrap());
    project.write("sagas/three.toml", &file.replacen(&active_id, "id = \"renamed\"", 1));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_missing_passed_id_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);
    project.write(".answer", "reject\n1. not yet");
    assert_eq!(project.advance(&[]).code, 2);
    assert_eq!(project.saga(&["label", "3", "last"]).code, 0);
    let file = project.read("sagas/three.toml");
    let passed_id = String::from(file.lines().find(|line| line.starts_with("id = ")).unwrap());
    project.write("sagas/three.toml", &file.replacen(&passed_id, "id = \"renamed\"", 1));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_passed_entry_moved_by_hand_after_the_active_one_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);
    project.write(".answer", "reject\n1. not yet");
    assert_eq!(project.advance(&[]).code, 2);
    assert_eq!(project.saga(&["label", "3", "last"]).code, 0);
    let file = project.read("sagas/three.toml");
    let entries: Vec<&str> = file.split("[[step]]").collect();
    let moved = format!("{}[[step]]{}[[step]]{}[[step]]{}", entries[0], entries[2], entries[1], entries[3]);
    project.write("sagas/three.toml", &moved);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn an_id_starting_with_at_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", &THREE_PASSING.replacen("goal = \"Pass the first\"", "id = \"@1\"\ngoal = \"Pass the first\"", 1));

    let run = project.saga(&["start", "three"]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn start_and_advance_never_write_the_saga_file() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);

    project.saga(&["start", "three"]);
    assert_eq!(project.advance(&[]).code, 0);

    assert_eq!(project.read("sagas/three.toml"), THREE_PASSING);
  }

  #[test]
  fn add_with_saga_changes_only_that_saga() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "reviews"]);
    project.review_saga("reviews", "approve");
    project.saga(&["start", "three"]);
    let neighbor_file = project.read("sagas/reviews.toml");
    let neighbor_state = project.read(".saga/state/reviews.toml");

    let run = project.saga(&["add", "--saga", "three", "--after", "3", VERDICT_TABLE]);

    assert_eq!(run.code, 0);
    assert!(project.saga(&["status", "--saga", "three"]).text.contains("4. Review the middle"));
    assert_eq!(project.read("sagas/reviews.toml"), neighbor_file);
    assert_eq!(project.read(".saga/state/reviews.toml"), neighbor_state);
  }

  #[test]
  fn a_bare_reorganizing_command_with_several_running_exits_2() {
    let commands: Vec<Vec<&str>> = vec![vec!["add", "--after", "2", VERDICT_TABLE], vec!["move", "2", "--after", "1"], vec!["label", "2", "later"]];
    for command in commands {
      let project = Project::new();
      project.write("sagas/three.toml", THREE_PASSING);
      project.write("sagas/reviews.toml", REVIEW_TWICE);
      project.saga(&["start", "three"]);
      project.saga(&["start", "reviews"]);

      let run = project.saga(&command);

      assert_eq!(run.code, 2, "{:?}", command);
      assert_eq!(project.read("sagas/three.toml"), THREE_PASSING, "{:?}", command);
      assert_eq!(project.read("sagas/reviews.toml"), REVIEW_TWICE, "{:?}", command);
    }
  }

  #[test]
  fn move_after_places_the_entry_after_the_named_one() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE_PASSING);
    project.saga(&["start", "three"]);

    let run = project.saga(&["move", "2", "--after", "3"]);

    assert_eq!(run.code, 0);
    assert!(status_line(&project, 2).ends_with("2. Pass the third"));
    assert!(status_line(&project, 3).ends_with("3. Pass the second"));
  }

  #[test]
  fn moving_a_step_of_an_include_moves_the_whole_include() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    let first = "version = 1\nname = \"Wrapper\"\n\n[[step]]\ngoal = \"Start here\"\ncheck = { gate = \"agent_review\" }\n";
    let closing = "\n[[step]]\nsaga = \"two\"\n\n[[step]]\ngoal = \"Write the closing file\"\ncheck = { gate = \"file_exists\", path = \"closing.txt\" }\n";
    let wrapper = [first, closing].concat();
    project.write("sagas/wrapper.toml", &wrapper);
    project.saga(&["start", "wrapper"]);

    let run = project.saga(&["move", "3", "--after", "4"]);

    assert_eq!(run.code, 0);
    assert!(status_line(&project, 2).ends_with("2. Write the closing file"));
    assert!(status_line(&project, 3).ends_with("3. Write the first file"));
    assert!(status_line(&project, 4).ends_with("4. Write the second file"));
    assert_eq!(project.read("chapters/two.toml"), TWO_FILE_CHAPTERS);
  }

  #[test]
  fn labeling_a_step_of_an_include_labels_the_whole_include() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"two\"\n");
    project.saga(&["start", "wrapper"]);

    project.saga(&["label", "2", "files"]);

    let shown = project.saga(&["status"]).text;
    assert_eq!(line_above(&shown, "1. Write the first file"), "chapter 1: files");
    assert!(!shown.contains(": Two"));
    assert_eq!(project.read("chapters/two.toml"), TWO_FILE_CHAPTERS);
  }

  #[test]
  fn steps_appended_to_a_complete_sagas_include_reopen_it() {
    let project = Project::new();
    project.write("chapters/two.toml", TWO_FILE_CHAPTERS);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"two\"\n");
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "wrapper"]);
    project.advance(&[]);
    project.advance(&[]);
    let grown = format!("{}\n[[step]]\ngoal = \"Write the third file\"\ncheck = {{ gate = \"file_exists\", path = \"third.txt\" }}\n", TWO_FILE_CHAPTERS);
    project.write("chapters/two.toml", &grown);

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 1);
    assert!(project.saga(&["current"]).text.starts_with("Wrapper: step 3 of 3"));
  }

  #[test]
  fn a_check_reorganizing_its_saga_is_refused_and_fails() {
    let project = Project::new();
    let adding = format!("'{}' add --after 1 '{{ goal = \\\"Late\\\", check = {{ gate = \\\"agent_review\\\" }} }}'", env!("CARGO_BIN_EXE_saga"));
    let saga = format!(
      "version = 1\nname = \"Slow\"\n\n[[step]]\ngoal = \"Reorganize\"\ncheck = {{ gate = \"command_succeed\", run = \"{}\" }}\n\n[[step]]\ngoal = \"Then this\"\ncheck = {{ gate = \"agent_review\" }}\n",
      adding
    );
    project.write("sagas/slow.toml", &saga);
    project.saga(&["start", "slow"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read("sagas/slow.toml"), saga);
    assert!(project.saga(&["current"]).text.contains("goal: Reorganize"));
  }

  #[test]
  fn an_advance_whose_own_step_was_edited_during_its_check_exits_2() {
    let project = Project::new();
    // The edit lives in a script, so the active step's own check text never holds the pattern it rewrites.
    project.write("edit.sh", "sed -i 's/goal = \"Edit\"/goal = \"Edited\"/' sagas/slow.toml\n");
    let saga = "version = 1\nname = \"Slow\"\n\n[[step]]\ngoal = \"Edit\"\ncheck = { gate = \"command_succeed\", run = \"sh edit.sh\" }\n\n[[step]]\ngoal = \"Then this\"\ncheck = { gate = \"file_exists\", path = \"second-before\" }\n";
    project.write("sagas/slow.toml", saga);
    project.saga(&["start", "slow"]);

    let run = project.advance(&[]);

    assert_eq!(project.read("sagas/slow.toml"), saga.replace("goal = \"Edit\"", "goal = \"Edited\""));
    assert_eq!(run.code, 2);
    let current = project.saga(&["current"]);
    assert_eq!(current.code, 0);
    assert!(current.text.contains("goal: Edit"));
  }

  #[test]
  fn an_advance_whose_later_entry_was_edited_during_its_check_passes() {
    let project = Project::new();
    project.write("edit.sh", "sed -i s/second-before/second-after/ sagas/slow.toml\n");
    let saga = "version = 1\nname = \"Slow\"\n\n[[step]]\ngoal = \"Edit\"\ncheck = { gate = \"command_succeed\", run = \"sh edit.sh\" }\n\n[[step]]\ngoal = \"Then this\"\ncheck = { gate = \"file_exists\", path = \"second-before\" }\n";
    project.write("sagas/slow.toml", saga);
    project.saga(&["start", "slow"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(project.saga(&["current"]).text.contains("goal: Then this\n"));
  }
}

mod held {
  use super::*;

  const USER_THEN_FILE: &str = "version = 1\nname = \"Shown\"\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  const FILE_THEN_USER: &str = "version = 1\nname = \"Shown\"\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n";

  const FAIL_THEN_FILE: &str = concat!(
    "version = 1\nname = \"Stuck\"\n\n",
    "[[step]]\ngoal = \"Write the fixed file\"\ncheck = { gate = \"file_exists\", path = \"fixed.txt\" }\n\n",
    "[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n",
  );

  // An include whose first step only the user passes, followed by a step of its own.
  const PAIR: &str = "version = 1\nname = \"Pair\"\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  // PAIR included, then a step of the including saga's own.
  const PAIR_THEN_LAST: &str = "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"pair\"\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n";

  fn status_line(project: &Project, saga: &str, number: usize) -> String {
    let text = project.saga(&["status", "--saga", saga]).text;
    let wanted = format!(" {}. ", number);
    String::from(text.lines().find(|line| line.starts_with("  ") && line.contains(&wanted)).unwrap_or(""))
  }

  // Fails the active step's check until the advance that holds it.
  fn hold_by_failing(project: &Project) -> Run {
    for _ in 1..HOLD_AFTER {
      assert_eq!(project.advance(&[]).code, 2);
    }
    project.advance(&[])
  }

  // Starts `shown` from FILE_THEN_USER and works it until only its held second step is left.
  fn start_held_only(project: &Project) {
    project.write("sagas/shown.toml", FILE_THEN_USER);
    project.write("done.txt", "");
    project.saga(&["start", "shown"]);
    project.advance(&["--saga", "shown"]);
    project.advance(&["--saga", "shown"]);
    assert!(status_line(project, "shown", 2).starts_with("  held    2. Show the user"));
  }

  mod holding {
    use super::*;

    #[test]
    fn a_user_step_is_held_the_moment_it_is_reached_and_stops_the_saga() {
      let project = Project::new();
      project.write("sagas/shown.toml", USER_THEN_FILE);

      let run = project.saga(&["start", "shown"]);

      assert_eq!(run.code, 0);
      assert!(run.text.starts_with("held step 1: by user\nShown: step 1 of 2\ngoal: Show the user\n"), "{}", run.text);
      assert!(status_line(&project, "shown", 1).starts_with("  held   "));
      assert!(status_line(&project, "shown", 2).starts_with("  locked "));
    }

    #[test]
    fn a_user_step_after_a_held_one_is_held_once_the_user_accepts_the_first() {
      let project = Project::new();
      let saga = "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Show one\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Show two\"\ncheck = { gate = \"user_review\" }\n";
      project.write("sagas/two.toml", saga);
      project.saga(&["start", "two"]);
      assert!(status_line(&project, "two", 2).starts_with("  locked "), "{}", project.saga(&["status", "--saga", "two"]).text);

      let run = project.decide(&project.held_request_of("two", "Show one"), "accept");

      assert!(run.text.contains("held step 2: by user\n"), "{}", run.text);
      assert!(status_line(&project, "two", 2).starts_with("  held   "));
    }

    #[test]
    fn advance_on_a_user_step_left_active_holds_it_and_stops_before_the_next() {
      let project = Project::new();
      let files = "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Show one\"\ncheck = { gate = \"file_exists\", path = \"one\" }\n\n[[step]]\ngoal = \"Show two\"\ncheck = { gate = \"file_exists\", path = \"two\" }\n";
      project.write("sagas/two.toml", files);
      project.saga(&["start", "two"]);
      let users = files
        .replace("{ gate = \"file_exists\", path = \"one\" }", "{ gate = \"user_review\" }")
        .replace("{ gate = \"file_exists\", path = \"two\" }", "{ gate = \"user_review\" }");
      project.write("sagas/two.toml", &users);
      assert_eq!(project.accept_yes(&[]).code, 0);

      let run = project.advance(&[]);

      assert!(run.text.starts_with("held step 1: by user\nTwo: held\n"), "{}", run.text);
      assert!(status_line(&project, "two", 1).starts_with("  held   "));
      assert!(status_line(&project, "two", 2).starts_with("  locked "));
    }

    #[test]
    fn the_users_key_passes_a_user_step() {
      let project = Project::new();
      project.write("sagas/shown.toml", USER_THEN_FILE);
      project.saga(&["start", "shown"]);

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0);
      assert!(status_line(&project, "shown", 1).starts_with("  passed "));
    }

    #[test]
    fn a_verdict_check_exits_2_before_any_state() {
      let project = Project::new();
      project.write("sagas/old.toml", "version = 1\nname = \"Old\"\n\n[[step]]\ngoal = \"Review\"\ncheck = { kind = \"verdict\" }\n");

      let run = project.saga(&["start", "old"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(!project.root.join(".saga/state").exists());
    }

    // A state saga wrote before the gate rename, its fingerprints taken from a file whose gates were `verdict` checks, one
    // held for the user.
    #[test]
    fn a_step_holding_by_exits_2_before_any_state() {
      let project = Project::new();
      project.write(
        "sagas/bad.toml",
        r#"version = 1
name = "Bad"

[[step]]
goal = "Pass"
check = { gate = "command_succeed", run = "exit 0" }
by = "user"
"#,
      );
      project.write("sagas/good.toml", "version = 1\nname = \"Good\"\n\n[[step]]\ngoal = \"Pass\"\ncheck = { gate = \"user_review\" }\n");
      assert_eq!(project.saga(&["start", "good"]).code, 0);

      let run = project.saga(&["start", "bad"]);

      assert_eq!(run.code, 2);
      assert!(!project.root.join(".saga/state/bad.toml").exists());
    }

    #[test]
    fn holding_the_last_step_prints_the_held_block() {
      let project = Project::new();
      project.write("sagas/shown.toml", FILE_THEN_USER);
      project.write("done.txt", "");
      project.saga(&["start", "shown"]);

      let run = project.advance(&[]);

      assert_eq!(run.code, 0);
      let expected = "passed step 1\nheld step 2: by user\nShown: held\nheld: 2. Show the user (by user)\n\nhint: held steps wait on the user's sign-off, given with the window's buttons, which hold the only key\nskill: read saga's SKILL.md before acting on this output\nnext: tell the user these steps wait on them, then stop\n";
      assert_eq!(run.text, expected);
    }

    #[test]
    fn a_held_sign_off_keeps_the_next_entry_by_file_order_locked_until_the_user_answers() {
      let project = Project::new();
      project.write("chapters/pair.toml", PAIR);
      project.write("sagas/wrapper.toml", PAIR_THEN_LAST);

      project.saga(&["start", "wrapper"]);

      assert!(status_line(&project, "wrapper", 2).starts_with("  locked "), "{}", status_line(&project, "wrapper", 2));
      assert!(status_line(&project, "wrapper", 3).starts_with("  locked "), "{}", status_line(&project, "wrapper", 3));
    }

    #[test]
    fn steps_appended_to_a_passed_entry_wait_behind_a_hold_until_the_user_answers() {
      let project = Project::new();
      let first = "version = 1\nname = \"First\"\n\n[[step]]\ngoal = \"Write a\"\ncheck = { gate = \"file_exists\", path = \"a\" }\n";
      project.write("chapters/first.toml", first);
      project.write(
        "sagas/grown.toml",
        "version = 1\nname = \"Grown\"\n\n[[step]]\nid = \"first\"\nsaga = \"first\"\n\n[[step]]\nid = \"shown\"\nneeds = []\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n",
      );
      project.saga(&["start", "grown"]);
      project.write("a", "");
      project.advance(&["--saga", "grown"]);
      assert!(status_line(&project, "grown", 2).starts_with("  held   "), "{}", project.saga(&["status", "--saga", "grown"]).text);
      project.write("chapters/first.toml", &format!("{}\n[[step]]\ngoal = \"Write b\"\ncheck = {{ gate = \"file_exists\", path = \"b\" }}\n", first));

      let held = project.saga(&["status", "--saga", "grown"]);
      project.decide(&project.held_request_of("grown", "Show the user"), "accept");

      assert!(held.text.contains("  locked  2. Write b"), "{}", held.text);
      assert!(status_line(&project, "grown", 2).starts_with("  active "), "{}", project.saga(&["status", "--saga", "grown"]).text);
    }

    #[test]
    fn a_hold_inside_an_entry_opens_no_later_entry_and_accepting_it_resumes_its_own_entry() {
      let project = Project::new();
      let chapter = "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write one1\"\ncheck = { gate = \"file_exists\", path = \"one1\" }\n\n[[step]]\ngoal = \"Show one\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write one3\"\ncheck = { gate = \"file_exists\", path = \"one3\" }\n";
      project.write("chapters/one.toml", chapter);
      project.write(
        "sagas/stops.toml",
        "version = 1\nname = \"Stops\"\n\n[[step]]\nsaga = \"one\"\n\n[[step]]\ngoal = \"Write last\"\ncheck = { gate = \"file_exists\", path = \"last\" }\n",
      );
      project.saga(&["start", "stops"]);
      project.write("one1", "");
      project.advance(&["--saga", "stops"]);
      assert!(status_line(&project, "stops", 4).starts_with("  locked "), "{}", project.saga(&["status", "--saga", "stops"]).text);

      project.decide(&project.held_request_of("stops", "Show one"), "accept");

      assert!(status_line(&project, "stops", 3).starts_with("  active "), "{}", project.saga(&["status", "--saga", "stops"]).text);
      assert!(status_line(&project, "stops", 4).starts_with("  locked "), "{}", project.saga(&["status", "--saga", "stops"]).text);
    }

    #[test]
    fn an_entry_paused_at_a_held_step_keeps_the_steps_before_it_passed() {
      let project = Project::new();
      let chapter = "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write one1\"\ncheck = { gate = \"file_exists\", path = \"one1\" }\n\n[[step]]\ngoal = \"Show one\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write one3\"\ncheck = { gate = \"file_exists\", path = \"one3\" }\n";
      project.write("chapters/one.toml", chapter);
      project.write(
        "sagas/paused.toml",
        "version = 1\nname = \"Paused\"\n\n[[step]]\nsaga = \"one\"\n\n[[step]]\ngoal = \"Write last\"\ncheck = { gate = \"file_exists\", path = \"last\" }\n",
      );
      project.saga(&["start", "paused"]);
      project.write("one1", "");

      project.advance(&["--saga", "paused"]);

      assert!(status_line(&project, "paused", 1).starts_with("  passed "), "{}", project.saga(&["status", "--saga", "paused"]).text);
      assert!(status_line(&project, "paused", 2).starts_with("  held "), "{}", project.saga(&["status", "--saga", "paused"]).text);
    }

    #[test]
    fn a_held_sign_off_entry_keeps_the_next_entry_of_its_chapter_locked_until_the_user_passes_it() {
      let project = Project::new();
      project.write("chapters/show.toml", "version = 1\nname = \"Show\"\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n");
      project.write(
        "chapters/write.toml",
        "version = 1\nname = \"Write\"\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n",
      );
      project.write(
        "sagas/release.toml",
        "version = 1\nname = \"Release\"\n\n[[step]]\ngoal = \"Write the first file\"\ncheck = { gate = \"file_exists\", path = \"first.txt\" }\n\n[[step]]\nlabel = \"Release\"\nsaga = \"show\"\n\n[[step]]\nsaga = \"write\"\n",
      );
      project.saga(&["start", "release"]);
      project.write("first.txt", "");

      let run = project.advance(&["--saga", "release"]);

      assert!(run.text.contains("held step 2"), "{}", run.text);
      assert!(status_line(&project, "release", 3).starts_with("  locked "), "{}", project.saga(&["status", "--saga", "release"]).text);
    }

    #[test]
    fn a_held_sign_off_keeps_the_rest_of_its_chapter_locked_until_the_user_passes_it() {
      let project = Project::new();
      project.write("chapters/pair.toml", PAIR);
      project.write("sagas/wrapper.toml", PAIR_THEN_LAST);
      assert!(project.saga(&["start", "wrapper"]).text.starts_with("held step 1: by user\n"));
      assert!(status_line(&project, "wrapper", 2).starts_with("  locked "), "{}", status_line(&project, "wrapper", 2));

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(status_line(&project, "wrapper", 1).starts_with("  passed "));
      assert!(status_line(&project, "wrapper", 2).starts_with("  active "), "{}", project.saga(&["status"]).text);
      assert!(status_line(&project, "wrapper", 3).starts_with("  locked "), "{}", project.saga(&["status"]).text);
    }
  }

  mod failures {
    use super::*;

    #[test]
    fn a_failing_check_that_tried_to_restart_its_saga_counts_its_failure() {
      let project = Project::new();
      let restart = format!("'{}' start --force stuck; exit 1", env!("CARGO_BIN_EXE_saga"));
      project.write("sagas/stuck.toml", &one_step(&format!("{{ gate = \"command_succeed\", run = \"{}\" }}", restart)));
      project.saga(&["start", "stuck"]);

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(project.read(".saga/state/stuck.toml").contains("failures"));
    }

    #[test]
    fn a_failing_advance_below_hold_after_exits_1() {
      let project = Project::new();
      project.write("sagas/stuck.toml", FAIL_THEN_FILE);
      project.saga(&["start", "stuck"]);
      for _ in 2..HOLD_AFTER {
        assert_eq!(project.advance(&[]).code, 2);
      }

      let run = project.advance(&[]);

      assert_eq!(run.code, 2);
      assert!(status_line(&project, "stuck", 1).starts_with("  active "));
    }

    #[test]
    fn the_failing_advance_reaching_hold_after_holds_a_file_step() {
      let project = Project::new();
      project.write("sagas/stuck.toml", FAIL_THEN_FILE);
      project.saga(&["start", "stuck"]);

      let run = hold_by_failing(&project);

      assert_eq!(run.code, 0);
      assert!(run.text.starts_with("held step 1: fixed.txt is not a file\nStuck: held\n"), "{}", run.text);
      assert!(status_line(&project, "stuck", 2).starts_with("  locked "));
      assert!(status_line(&project, "stuck", 1).starts_with("  held   "));
    }

    #[test]
    fn the_failing_advance_reaching_hold_after_holds_a_command_step() {
      let project = Project::new();
      let failing = "version = 1\nname = \"Stuck\"\n\n[[step]]\ngoal = \"Pass the command\"\ncheck = { gate = \"command_succeed\", run = \"exit 1\" }\n";
      project.write("sagas/stuck.toml", &format!("{}\n[[step]]\ngoal = \"Review it\"\ncheck = {{ gate = \"agent_review\" }}\n", failing));
      project.saga(&["start", "stuck"]);

      let run = hold_by_failing(&project);

      assert_eq!(run.code, 0);
      assert!(run.text.starts_with("held step 1: `exit 1` exited with "), "{}", run.text);
      assert!(status_line(&project, "stuck", 2).starts_with("  locked "));
    }

    #[test]
    fn a_failure_hold_keeps_the_rest_of_its_entry_and_the_next_entry_locked() {
      let project = Project::new();
      project.write(
        "chapters/stuckpair.toml",
        "version = 1\nname = \"Stuck pair\"\n\n[[step]]\ngoal = \"Pass the command\"\ncheck = { gate = \"command_succeed\", run = \"exit 1\" }\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n",
      );
      project.write(
        "sagas/stuck.toml",
        "version = 1\nname = \"Stuck\"\n\n[[step]]\nsaga = \"stuckpair\"\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n",
      );
      project.saga(&["start", "stuck"]);

      hold_by_failing(&project);

      assert!(status_line(&project, "stuck", 1).starts_with("  held   "), "{}", status_line(&project, "stuck", 1));
      assert!(status_line(&project, "stuck", 2).starts_with("  locked "), "{}", status_line(&project, "stuck", 2));
      assert!(status_line(&project, "stuck", 3).starts_with("  locked "), "{}", status_line(&project, "stuck", 3));
    }

    #[test]
    fn sending_a_held_check_back_reopens_it_to_the_agent_with_a_fresh_count() {
      let project = Project::new();
      let stuck = "version = 1\nname = \"Stuck\"\n\n[[step]]\ngoal = \"Pass the command\"\ncheck = { gate = \"command_succeed\", run = \"exit 1\" }\n";
      project.write("sagas/stuck.toml", stuck);
      project.saga(&["start", "stuck"]);
      hold_by_failing(&project);

      let run = project.decide(&project.held_request(), "send-back");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(status_line(&project, "stuck", 1).starts_with("  active"), "{}", status_line(&project, "stuck", 1));
      assert_eq!(project.advance(&[]).code, 2);
    }

    #[test]
    fn rejecting_a_held_check_s_request_files_no_new_request_for_it() {
      let project = Project::new();
      let stuck = "version = 1\nname = \"Stuck\"\n\n[[step]]\ngoal = \"Pass the command\"\ncheck = { gate = \"command_succeed\", run = \"exit 1\" }\n";
      project.write("sagas/stuck.toml", stuck);
      project.saga(&["start", "stuck"]);
      hold_by_failing(&project);

      project.decide(&project.held_request(), "reject");

      let left: Vec<Request> = project.requests().into_iter().filter(|request| request.toml.contains("kind = \"sign-off\"")).collect();
      assert!(left.is_empty(), "{:?}", left);
    }

    #[test]
    fn status_names_the_failure_under_a_check_held_by_its_failures() {
      let project = Project::new();
      let stuck = "version = 1\nname = \"Stuck\"\n\n[[step]]\ngoal = \"Pass the command\"\ncheck = { gate = \"command_succeed\", run = \"exit 1\" }\n";
      project.write("sagas/stuck.toml", stuck);
      project.saga(&["start", "stuck"]);

      hold_by_failing(&project);

      let line = format!("\n    failed  {} times: `exit 1` exited with ", HOLD_AFTER);
      assert!(project.saga(&["status"]).text.contains(&line), "{}", project.saga(&["status"]).text);
    }

    #[test]
    fn rejected_reviews_count_toward_a_hold_while_reads_never_change_the_count() {
      let project = Project::new();
      project.write("sagas/reviews.toml", REVIEW_TWICE);
      project.saga(&["start", "reviews"]);
      project.saga(&["current"]);
      project.saga(&["status"]);
      project.saga(&["list"]);
      assert_eq!(project.review("reject\nround 1").code, 2);
      for round in 2..HOLD_AFTER {
        project.write(".answer", &format!("reject\nround {}", round));
        assert_eq!(project.saga(&["resolve", "1"]).code, 2);
      }
      project.write(".answer", "reject\nthe last round");

      let run = project.saga(&["resolve", "1"]);

      assert_eq!(run.code, 0);
      assert!(run.text.contains("held step 1: the last round\n"), "{}", run.text);
      assert!(status_line(&project, "reviews", 2).starts_with("  locked "));
    }

    #[test]
    fn the_count_clears_when_the_step_passes() {
      let project = Project::new();
      project.write("sagas/stuck.toml", FAIL_THEN_FILE);
      project.saga(&["start", "stuck"]);
      for _ in 1..HOLD_AFTER {
        project.advance(&[]);
      }
      project.write("fixed.txt", "");
      assert_eq!(project.advance(&[]).code, 2);

      let run = project.advance(&[]);

      assert_eq!(run.code, 2);
    }

    #[test]
    fn the_count_clears_when_the_step_is_held() {
      let project = Project::new();
      project.write("sagas/stuck.toml", FAIL_THEN_FILE);
      project.saga(&["start", "stuck"]);
      assert!(hold_by_failing(&project).text.starts_with("held step 1: "));
      project.write("fixed.txt", "");
      project.decide(&project.held_request(), "send-back");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(status_line(&project, "stuck", 2).starts_with("  active "));
    }

    #[test]
    fn starting_over_clears_the_count() {
      let project = Project::new();
      project.write("sagas/stuck.toml", FAIL_THEN_FILE);
      project.saga(&["start", "stuck"]);
      for _ in 1..HOLD_AFTER {
        project.advance(&[]);
      }
      project.saga(&["start", "--force", "stuck"]);

      let run = project.advance(&[]);

      assert_eq!(run.code, 2);
    }
  }

  mod lifecycle {
    use super::*;

    #[test]
    fn status_exits_3_while_a_held_step_stops_the_saga_before_its_next_step() {
      let project = Project::new();
      project.write("sagas/shown.toml", USER_THEN_FILE);
      project.saga(&["start", "shown"]);
      project.advance(&[]);

      let run = project.saga(&["status", "--saga", "shown"]);

      assert_eq!(run.code, 3);
      assert!(status_line(&project, "shown", 1).starts_with("  held    1. Show the user"));
    }

    #[test]
    fn status_exits_3_once_only_held_steps_are_left() {
      let project = Project::new();
      start_held_only(&project);

      let run = project.saga(&["status", "--saga", "shown"]);

      assert_eq!(run.code, 3);
    }

    #[test]
    fn current_on_a_held_saga_prints_the_held_block() {
      let project = Project::new();
      start_held_only(&project);

      let run = project.saga(&["current", "--saga", "shown"]);

      assert_eq!(run.code, 0);
      let expected = "Shown: held\nheld: 2. Show the user (by user)\n\nhint: held steps wait on the user's sign-off, given with the window's buttons, which hold the only key\nskill: read saga's SKILL.md before acting on this output\nnext: tell the user these steps wait on them, then stop\n";
      assert_eq!(run.text, expected);
    }

    #[test]
    fn list_prints_held_for_a_held_saga() {
      let project = Project::new();
      start_held_only(&project);

      let run = project.saga(&["list"]);

      assert_eq!(without_runs(&run.text), "shown held\n");
    }

    #[test]
    fn bare_status_exits_1_while_any_saga_is_in_progress_beside_a_held_one() {
      let project = Project::new();
      start_held_only(&project);
      project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
      project.saga(&["start", "two"]);

      let run = project.saga(&["status"]);

      assert_eq!(run.code, 1);
    }

    #[test]
    fn bare_status_exits_3_with_only_held_and_complete_sagas() {
      let project = Project::new();
      start_held_only(&project);
      project.write("sagas/two.toml", TWO_FILE_CHAPTERS);
      project.write("first.txt", "");
      project.write("second.txt", "");
      project.saga(&["start", "two"]);
      project.advance(&["--saga", "two"]);
      project.advance(&["--saga", "two"]);

      let run = project.saga(&["status"]);

      assert_eq!(run.code, 3);
    }

    #[test]
    fn bare_current_prints_in_progress_blocks_before_held_ones() {
      let project = Project::new();
      start_held_only(&project);
      // Named to sort after the held `shown`, so name order alone would print the held block first.
      project.write("sagas/zeta.toml", REVIEW_TWICE);
      project.saga(&["start", "zeta"]);

      let run = project.saga(&["current"]);

      assert!(run.text.starts_with("Reviews: step 1 of 2\n"), "{}", run.text);
      let held_block = "\n\nShown: held\nheld: 2. Show the user (by user)\n\nhint: held steps wait on the user's sign-off, given with the window's buttons, which hold the only key\nskill: read saga's SKILL.md before acting on this output\nnext: tell the user these steps wait on them, then stop\n";
      assert!(run.text.ends_with(held_block), "{}", run.text);
    }

    #[test]
    fn bare_advance_with_only_a_held_saga_prints_its_held_block() {
      let project = Project::new();
      start_held_only(&project);

      let run = project.advance(&[]);

      assert_eq!(run.code, 0);
      assert!(run.text.starts_with("Shown: held\n"), "{}", run.text);
    }

    #[test]
    fn bare_review_acts_on_the_one_in_progress_saga_beside_a_held_one() {
      let project = Project::new();
      start_held_only(&project);
      let held_state = project.read(".saga/state/shown.toml");
      project.write("sagas/reviews.toml", REVIEW_TWICE);
      project.saga(&["start", "reviews"]);

      let review = project.review("approve");

      assert_eq!(review.code, 0);
      assert!(review.text.contains("reviewed 1. Review the first draft"));
      assert_eq!(project.read(".saga/state/shown.toml"), held_state);
    }

    #[test]
    fn start_without_force_refuses_a_held_saga_and_with_force_starts_it_over() {
      let project = Project::new();
      start_held_only(&project);
      let held_state = project.read(".saga/state/shown.toml");

      let refused = project.saga(&["start", "shown"]);
      let unchanged = project.read(".saga/state/shown.toml");
      let forced = project.saga(&["start", "--force", "shown"]);

      assert_eq!(refused.code, 2);
      assert_eq!(unchanged, held_state);
      assert_eq!(forced.code, 0);
      assert!(status_line(&project, "shown", 1).starts_with("  active "));
    }

    #[test]
    fn drop_without_force_refuses_a_held_saga_and_with_force_drops_it() {
      let project = Project::new();
      start_held_only(&project);
      let held_state = project.read(".saga/state/shown.toml");

      let refused = project.saga(&["drop", "shown"]);
      let unchanged = project.read(".saga/state/shown.toml");
      let forced = project.drop_yes("shown");

      assert_eq!(refused.code, 2);
      assert_eq!(unchanged, held_state);
      assert_eq!(forced.code, 0);
      assert!(!project.root.join(".saga/state/shown.toml").exists());
    }
  }

  mod resolving {
    use super::*;

    #[test]
    fn a_held_retry_whose_own_step_changed_meanwhile_exits_2_keeping_the_hold() {
      let project = Project::new();
      let saga = "version = 1\nname = \"Stuck\"\n\n[[step]]\ngoal = \"Pass the script\"\ncheck = { gate = \"command_succeed\", run = \"sh check.sh\" }\n\n[[step]]\ngoal = \"Write the next file\"\ncheck = { gate = \"file_exists\", path = \"next.txt\" }\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n";
      project.write("sagas/stuck.toml", saga);
      project.write("check.sh", "exit 1\n");
      project.saga(&["start", "stuck"]);
      assert_eq!(hold_by_failing(&project).code, 0);
      let edited = saga.replace("Pass the script", "Pass the check script");
      project.write("edited.toml", &edited);
      project.write("check.sh", "cp edited.toml sagas/stuck.toml\nexit 0\n");
      let first = project.held_request();

      let run = project.decide(&first, "accept");
      let fresh = project.held_request();
      project.accept_yes(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert_ne!(fresh.id, first.id);
      assert!(status_line(&project, "stuck", 1).starts_with("  held"), "{}", status_line(&project, "stuck", 1));
    }

    #[test]
    fn a_clean_verdict_on_the_last_held_step_completes_a_saga_with_no_active_step() {
      let project = Project::new();
      start_held_only(&project);

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0);
      assert_eq!(without_runs(&project.saga(&["list"]).text), "shown complete\n");
      assert_eq!(project.saga(&["status"]).code, 0);
    }

    #[test]
    fn a_clean_verdict_on_a_held_step_leaves_the_active_step_in_progress() {
      let project = Project::new();
      project.write("sagas/shown.toml", USER_THEN_FILE);
      project.saga(&["start", "shown"]);
      project.advance(&[]);

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0);
      assert!(status_line(&project, "shown", 1).starts_with("  passed "));
      assert!(status_line(&project, "shown", 2).starts_with("  active "));
      assert_eq!(project.saga(&["status"]).code, 1);
    }

    #[test]
    fn advance_step_passes_a_held_step_whose_check_now_passes() {
      let project = Project::new();
      project.write("sagas/stuck.toml", FAIL_THEN_FILE);
      project.saga(&["start", "stuck"]);
      hold_by_failing(&project);
      project.write("fixed.txt", "");

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0);
      assert_eq!(run.text.lines().next(), Some("passed step 1"));
      assert!(status_line(&project, "stuck", 1).starts_with("  passed "));
      assert!(status_line(&project, "stuck", 2).starts_with("  active "));
    }

    #[test]
    fn advance_step_on_a_held_step_still_failing_exits_1_and_keeps_it_held() {
      let project = Project::new();
      project.write("sagas/stuck.toml", FAIL_THEN_FILE);
      project.saga(&["start", "stuck"]);
      hold_by_failing(&project);

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 1);
      assert!(run.text.starts_with("not yet: "));
      assert!(status_line(&project, "stuck", 1).starts_with("  held   "));
    }

    #[test]
    fn a_held_child_of_an_include_resolves_without_moving_the_active_step() {
      let project = Project::new();
      project.write("chapters/pair.toml", PAIR);
      project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"pair\"\n");
      project.saga(&["start", "wrapper"]);
      project.advance(&[]);
      assert!(status_line(&project, "wrapper", 2).starts_with("  locked "));

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0);
      assert!(status_line(&project, "wrapper", 1).starts_with("  passed "));
      assert!(project.saga(&["current"]).text.contains("goal: Write the done file"));
    }
  }

  mod edits {
    use super::*;

    #[test]
    fn changing_by_on_a_held_step_exits_2() {
      let project = Project::new();
      project.write("sagas/shown.toml", USER_THEN_FILE);
      project.saga(&["start", "shown"]);
      project.advance(&[]);
      assert!(status_line(&project, "shown", 1).starts_with("  held   "));
      project.write("sagas/shown.toml", &USER_THEN_FILE.replace("gate = \"user_review\"", "gate = \"agent_review\""));

      let run = project.saga(&["current"]);

      assert_eq!(run.code, 2);
    }

    #[test]
    fn a_missing_held_step_exits_2() {
      let project = Project::new();
      project.write("chapters/pair.toml", PAIR);
      project.write("sagas/wrapper.toml", &PAIR_THEN_LAST.replace("saga = \"pair\"", "id = \"shown\"\nsaga = \"pair\""));
      project.write("done.txt", "");
      project.saga(&["start", "wrapper"]);
      project.advance(&[]);
      project.advance(&[]);
      assert!(status_line(&project, "wrapper", 1).starts_with("  held   "));
      project.write(
        "sagas/wrapper.toml",
        r#"version = 1
name = "Wrapper"

[[step]]
goal = "Write the last file"
check = { gate = "file_exists", path = "last.txt" }
"#,
      );

      let run = project.saga(&["current"]);

      assert_eq!(run.code, 2);
    }

    #[test]
    fn moving_an_entry_ahead_of_a_held_one_exits_2_writing_nothing() {
      let project = Project::new();
      let saga = format!("{}\n[[step]]\ngoal = \"Write the last file\"\ncheck = {{ gate = \"file_exists\", path = \"last.txt\" }}\n", FILE_THEN_USER);
      project.write("sagas/shown.toml", &saga);
      project.write("done.txt", "");
      project.saga(&["start", "shown"]);
      project.advance(&[]);
      project.advance(&[]);
      assert!(status_line(&project, "shown", 2).starts_with("  held   "));
      let before = project.read(".saga/state/shown.toml");

      let run = project.saga(&["move", "3", "--before", "2"]);

      assert_eq!(run.code, 2);
      assert_eq!(project.read("sagas/shown.toml"), saga);
      assert_eq!(project.read(".saga/state/shown.toml"), before);
    }

    #[test]
    fn labeling_restamps_a_held_child_of_an_include_and_keeps_it_held() {
      let project = Project::new();
      project.write("chapters/pair.toml", PAIR);
      project.write("sagas/wrapper.toml", PAIR_THEN_LAST);
      project.saga(&["start", "wrapper"]);
      project.advance(&[]);

      let run = project.saga(&["label", "--saga", "wrapper", "3", "last"]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(project.read("sagas/wrapper.toml").contains("id = \"c1\""));
      assert!(status_line(&project, "wrapper", 1).starts_with("  held   "));
      assert!(status_line(&project, "wrapper", 2).starts_with("  locked "));
      assert_eq!(project.decide(&project.held_request(), "accept").code, 0);
    }
  }
}

mod gated {
  use super::*;

  // Two file steps: reproduce, then fix.
  const STEPS: &str = r#"version = 1
name = "Steps"

[[step]]
goal = "Reproduce it"
check = { gate = "file_exists", path = "repro.txt" }

[[step]]
goal = "Fix it"
check = { gate = "file_exists", path = "fixed.txt" }
"#;

  // A review gated by STEPS, then a file step.
  const GATED: &str = r#"version = 1
name = "Gated"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }
on_dirty = "steps"

[[step]]
goal = "Write the last file"
check = { gate = "file_exists", path = "last.txt" }
"#;

  // A plain review, then a file step.
  const PLAIN: &str = r#"version = 1
name = "Plain"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }

[[step]]
goal = "Write the last file"
check = { gate = "file_exists", path = "last.txt" }
"#;

  fn start_gated(project: &Project) {
    project.write("chapters/steps.toml", STEPS);
    project.write("sagas/gated.toml", GATED);
    assert_eq!(project.saga(&["start", "gated"]).code, 0);
  }

  // Works a rejected round through: both fixes pass and its one finding is resolved, so the next review can run.
  fn fix_round(project: &Project) {
    project.write("repro.txt", "");
    project.write("fixed.txt", "");
    assert_eq!(project.advance(&[]).code, 2);
    project.write(".answer", "approve");
    project.saga(&["resolve", "1"]);
  }

  // Rejects the review once, entering the first fix.
  fn reject(project: &Project, reason: &str) -> Run {
    let run = project.review(&format!("reject\n{}", reason));
    assert_eq!(run.code, 2, "{}", run.text);
    run
  }

  fn status_line(project: &Project, number: usize) -> String {
    let text = project.saga(&["status"]).text;
    let wanted = format!(" {}. ", number);
    String::from(text.lines().find(|line| line.starts_with("  ") && !line.starts_with("    ") && line.contains(&wanted)).unwrap_or(""))
  }

  mod held_fix {
    use super::*;

    fn held_on_its_first_fix(project: &Project) {
      start_gated(project);
      reject(project, "1. the name is wrong");
      for _ in 0..HOLD_AFTER * 2 {
        if status_line(project, 1).starts_with("  held ") {
          return;
        }
        project.advance(&[]);
      }
      panic!("{}", project.saga(&["status"]).text);
    }

    #[test]
    fn accepting_a_review_held_by_its_failing_fix_reruns_that_fix_and_goes_on_to_the_next_rather_than_passing_the_review() {
      let project = Project::new();
      held_on_its_first_fix(&project);
      project.write("repro.txt", "");

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  active "), "{}", project.saga(&["status"]).text);
      assert!(project.saga(&["current"]).text.contains("step 1 of 2, fix 2 of 2\n"), "{}", project.saga(&["current"]).text);
    }

    #[test]
    fn accepting_a_review_held_by_its_failing_fix_whose_check_still_fails_keeps_the_hold() {
      let project = Project::new();
      held_on_its_first_fix(&project);

      let before = (project.held_request(), project.saga(&["status"]).text);

      let run = project.decide(&before.0, "accept");

      let fresh = project.held_request();
      assert_eq!(run.code, 1, "{}", run.text);
      assert_ne!(fresh.id, before.0.id);
      assert_eq!(project.saga(&["status"]).text, before.1);
      project.write("repro.txt", "");
      assert_eq!(project.decide(&fresh, "accept").code, 0);
      assert!(project.saga(&["current"]).text.contains("step 1 of 2, fix 2 of 2\n"), "{}", project.saga(&["current"]).text);
    }

    #[test]
    fn sending_back_a_review_held_by_its_failing_fix_is_refused_and_keeps_the_hold_and_its_request() {
      let project = Project::new();
      held_on_its_first_fix(&project);
      let request = project.held_request();

      let run = project.decide(&request, "send-back");

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  held "), "{}", project.saga(&["status"]).text);
      assert_eq!(project.held_request().id, request.id);
    }

    #[test]
    fn accepting_a_held_fix_after_saga_add_stamps_the_entry_ids_reopens_the_renamed_review() {
      let project = Project::new();
      held_on_its_first_fix(&project);
      let added = project.saga(&["add", "--saga", "gated", "--after", "2", "{ goal = \"Write more\", check = { gate = \"file_exists\", path = \"more.txt\" } }"]);
      assert_eq!(added.code, 0, "{}", added.text);
      project.write("repro.txt", "");

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(project.saga(&["current"]).text.contains("step 1 of 3, fix 2 of 2\n"), "{}", project.saga(&["current"]).text);
    }

    #[test]
    fn a_held_fix_reopened_inside_a_longer_entry_leaves_no_paused_copy_of_the_step_after_it() {
      let project = Project::new();
      project.write("chapters/steps.toml", STEPS);
      project.write(
        "chapters/pair.toml",
        "version = 1\nname = \"Pair\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"steps\"\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n",
      );
      project.write("sagas/paired.toml", "version = 1\nname = \"Paired\"\n\n[[step]]\nsaga = \"pair\"\n");
      assert_eq!(project.saga(&["start", "paired"]).code, 0);
      reject(&project, "1. the name is wrong");
      for _ in 0..HOLD_AFTER * 2 {
        if status_line(&project, 1).starts_with("  held ") {
          break;
        }
        project.advance(&[]);
      }
      project.write("repro.txt", "");
      project.decide(&project.held_request(), "accept");

      let state = project.read(".saga/state/paired.toml");

      assert!(!state.contains("[[paused]]"), "{}", state);
      assert!(status_line(&project, 1).starts_with("  active "), "{}", project.saga(&["status"]).text);
    }

    #[test]
    fn rejecting_a_review_held_by_its_failing_fix_keeps_the_fix_in_its_reason_and_records_the_rejection() {
      let project = Project::new();
      held_on_its_first_fix(&project);

      let run = project.decide(&project.held_request(), "reject");

      let history = project.read(".saga/history/gated.log");
      assert_eq!(run.code, 0, "{}", run.text);
      assert!(
        project.saga(&["current"]).text.contains("held: 1. Review it (fix 1, Reproduce it: repro.txt is not a file)\n"),
        "{}",
        project.saga(&["current"]).text
      );
      assert!(history.contains("Sign-off rejected on step 1"), "{}", history);
    }

    #[test]
    fn a_review_held_by_its_failing_fix_names_that_fix_in_its_hold() {
      let project = Project::new();
      held_on_its_first_fix(&project);

      let run = project.saga(&["current"]);

      assert!(run.text.contains("held: 1. Review it (fix 1, Reproduce it: repro.txt is not a file)\n"), "{}", run.text);
    }

    #[test]
    fn a_review_whose_rerun_fix_passes_reviews_again_once_its_last_fix_passes_and_its_finding_is_resolved() {
      let project = Project::new();
      held_on_its_first_fix(&project);
      project.write("repro.txt", "");
      project.decide(&project.held_request(), "accept");
      project.write("fixed.txt", "");
      project.advance(&[]);
      let unreviewed = status_line(&project, 1);
      project.write(".answer", "approve");

      let run = project.saga(&["resolve", "1"]);

      let history = project.read(".saga/history/gated.log");
      assert!(unreviewed.starts_with("  active "), "{}", unreviewed);
      assert_eq!(run.code, 2, "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  passed "), "{}", project.saga(&["status"]).text);
      assert!(history.contains("Run ended on step 1: reviewer approved"), "{}", history);
    }
  }

  mod validation {
    use super::*;

    #[test]
    fn a_verdict_step_exits_2() {
      let project = Project::new();
      project.write("chapters/steps.toml", "version = 1\nname = \"Steps\"\n\n[[step]]\ngoal = \"Ask\"\ncheck = { gate = \"agent_review\" }\n");
      project.write("sagas/gated.toml", GATED);

      let run = project.saga(&["start", "gated"]);

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn a_step_holding_by_exits_2() {
      let project = Project::new();
      project.write("chapters/steps.toml", &STEPS.replacen("path = \"repro.txt\" }\n", "path = \"repro.txt\" }\nby = \"user\"\n", 1));
      project.write("sagas/gated.toml", GATED);

      let run = project.saga(&["start", "gated"]);

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn a_step_saga_naming_its_own_on_dirty_exits_2() {
      let project = Project::new();
      project.write("chapters/inner.toml", STEPS);
      project.write("chapters/steps.toml", &format!("{}\n[[step]]\ngoal = \"Review the fix\"\ncheck = {{ gate = \"agent_review\" }}\non_dirty = \"inner\"\n", STEPS));
      project.write("sagas/gated.toml", GATED);

      let run = project.saga(&["start", "gated"]);

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn on_dirty_on_a_user_step_exits_2() {
      let project = Project::new();
      project.write("chapters/steps.toml", STEPS);
      project.write("sagas/gated.toml", &GATED.replacen("gate = \"agent_review\"", "gate = \"user_review\"", 1));

      let run = project.saga(&["start", "gated"]);

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn a_missing_step_saga_exits_2() {
      let project = Project::new();
      project.write("sagas/gated.toml", GATED);

      let run = project.saga(&["start", "gated"]);

      assert_eq!(run.code, 2, "{}", run.text);
    }
  }

  mod steps {
    use super::*;

    #[test]
    fn moving_a_step_into_a_passed_gate_exits_2() {
      let project = Project::new();
      let gate = "version = 1\nname = \"Gate\"\n\n[[step]]\ngoal = \"Step X\"\ncheck = { gate = \"file_exists\", path = \"x.txt\" }\n";
      let file_b = "\n[[step]]\ngoal = \"Write B\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n";
      let review = "version = 1\nname = \"Part\"\n\n[[step]]\ngoal = \"Review A\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"gate\"\n";
      project.write("chapters/gate.toml", gate);
      project.write("chapters/part.toml", &format!("{}{}", review, file_b));
      project.write("sagas/whole.toml", "version = 1\nname = \"Whole\"\n\n[[step]]\nsaga = \"part\"\n");
      project.write("b.txt", "");
      project.saga(&["start", "whole"]);
      project.review("approve");
      project.advance(&[]);
      project.write("chapters/part.toml", review);
      project.write("chapters/gate.toml", &format!("{}{}", gate, file_b));

      assert_eq!(project.saga(&["current"]).code, 2);
    }

    // An include holding the reproduce step, then a command step leaving ran.txt behind.
    const MIXED_STEPS: &str = "version = 1\nname = \"Mixed\"\n\n[[step]]\nsaga = \"repro\"\n\n[[step]]\ngoal = \"Run the fix\"\ncheck = { gate = \"command_succeed\", run = \"touch ran.txt\" }\n";
    const REPRO: &str = "version = 1\nname = \"Repro\"\n\n[[step]]\ngoal = \"Reproduce it\"\ncheck = { gate = \"file_exists\", path = \"repro.txt\" }\n";

    #[test]
    fn an_included_step_and_a_command_step_run_in_order() {
      let project = Project::new();
      project.write("chapters/repro.toml", REPRO);
      project.write("chapters/steps.toml", MIXED_STEPS);
      project.write("sagas/gated.toml", GATED);
      project.saga(&["start", "gated"]);
      let first = reject(&project, "too vague");
      project.write("repro.txt", "");

      let back = project.advance(&[]);

      assert!(first.text.contains("stopped at step 1 of 2, fix 1 of 2\n"), "{}", first.text);
      assert_eq!(back.code, 2, "{}", back.text);
      assert!(project.read("ran.txt").is_empty());
      assert!(back.text.starts_with("passed fix 1\npassed fix 2\n") && back.text.contains("stop: review rejected"), "{}", back.text);
    }

    #[test]
    fn a_nested_verdict_step_written_later_exits_2_on_the_next_read() {
      let project = Project::new();
      project.write("chapters/repro.toml", REPRO);
      project.write("chapters/steps.toml", MIXED_STEPS);
      project.write("sagas/gated.toml", GATED);
      project.saga(&["start", "gated"]);
      project.write("chapters/repro.toml", "version = 1\nname = \"Repro\"\n\n[[step]]\ngoal = \"Ask\"\ncheck = { gate = \"agent_review\" }\n");

      assert_eq!(project.saga(&["current"]).code, 2);
    }

    #[test]
    fn editing_a_passed_steps_step_saga_exits_2() {
      let project = Project::new();
      start_gated(&project);
      project.review("approve");
      project.write("chapters/steps.toml", &STEPS.replace("fixed.txt", "mended.txt"));

      assert_eq!(project.saga(&["current"]).code, 2);
    }

    #[test]
    fn editing_a_held_steps_step_saga_exits_2() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      for _ in 1..HOLD_AFTER {
        project.advance(&[]);
      }
      project.write("chapters/steps.toml", &STEPS.replace("fixed.txt", "mended.txt"));

      assert_eq!(project.saga(&["current"]).code, 2);
    }

    #[test]
    fn a_step_check_editing_its_step_saga_cancels_its_attempt_counting_nothing() {
      let project = Project::new();
      let editing = "version = 1\nname = \"Steps\"\n\n[[step]]\ngoal = \"Edit the steps\"\ncheck = { gate = \"command_succeed\", run = \"cp edited.toml chapters/steps.toml\" }\n";
      project.write("chapters/steps.toml", editing);
      project.write("edited.toml", &editing.replace("Edit the steps", "Edit them"));
      project.write("sagas/gated.toml", GATED);
      project.saga(&["start", "gated"]);

      let run = reject(&project, "too vague");

      assert!(run.text.contains("changed"), "{}", run.text);
      let after = project.read(".saga/state/gated.toml");
      assert_eq!(after.lines().find(|line| line.starts_with("failures")), Some("failures = 1"), "{}", after);
      assert!(!project.saga(&["current"]).text.contains("running: "));
    }

    #[test]
    fn a_rejecting_review_exits_1_and_prints_the_first_step() {
      let project = Project::new();
      start_gated(&project);

      let run = reject(&project, "too vague");

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("Gated: stopped at step 1 of 2, fix 1 of 2\n"), "{}", run.text);
      assert!(run.text.contains("stop: check failed: repro.txt is not a file\n"), "{}", run.text);
    }

    #[test]
    fn current_on_a_step_prints_its_goal_check_and_the_open_finding() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");

      let run = project.saga(&["current"]);

      assert!(run.text.starts_with("Gated: step 1 of 2, fix 1 of 2\n"), "{}", run.text);
      assert!(run.text.contains("goal: Reproduce it\ncheck: file repro.txt must exist\n"), "{}", run.text);
      assert!(run.text.contains("finding: 1. too vague (open)\n"), "{}", run.text);
      assert!(run.text.contains("\nnext: "), "{}", run.text);
    }

    #[test]
    fn a_failing_step_prints_not_yet_and_exits_1() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2);
      assert!(run.text.contains("stop: check failed: repro.txt is not a file"), "{}", run.text);
    }

    #[test]
    fn a_passing_step_moves_to_the_next_step() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      project.write("repro.txt", "");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("passed fix 1\n") && run.text.contains("stop: check failed: fixed.txt is not a file\n"), "{}", run.text);
      assert!(project.saga(&["current"]).text.contains("Gated: step 1 of 2, fix 2 of 2\n"));
    }

    #[test]
    fn passing_the_last_step_returns_to_the_review() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      project.write("repro.txt", "");
      project.write("fixed.txt", "");
      assert_eq!(project.saga(&["resolve", "1"]).code, 2);
      project.write(".answer", "approve");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("passed fix 1\npassed fix 2\nreviewed 1. Review it (approved, 2 rounds)\n"), "{}", run.text);
    }

    #[test]
    fn a_review_after_the_steps_and_findings_passes_the_step() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      project.write("repro.txt", "");
      project.write("fixed.txt", "");
      project.advance(&[]);
      project.write(".answer", "approve");

      let run = project.saga(&["resolve", "1"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("Gated: stopped at step 2 of 2\n"), "{}", run.text);
    }

    #[test]
    fn status_lists_the_steps_under_the_active_step() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      project.write("repro.txt", "");
      project.advance(&[]);

      let run = project.saga(&["status"]);

      assert!(run.text.contains("\n    done    Reproduce it\n    active  Fix it\n"), "{}", run.text);
    }

    #[test]
    fn a_kept_round_lists_the_fixes_that_ran_in_answer_to_it() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      project.write("repro.txt", "");
      project.write("fixed.txt", "");
      project.advance(&[]);
      project.write(".answer", "approve");
      project.saga(&["resolve", "1"]);

      let run = project.saga(&["status"]);

      assert!(run.text.contains("    fixed   1. too vague\n    done    Reproduce it\n    done    Fix it\n"), "{}", run.text);
    }

    #[test]
    fn a_round_that_approved_lists_no_fixes() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      project.write("repro.txt", "");
      project.write("fixed.txt", "");
      project.advance(&[]);
      project.write(".answer", "approve");
      project.saga(&["resolve", "1"]);

      let run = project.saga(&["status"]);

      let after = run.text.split("\n    round 2").nth(1).unwrap_or_else(|| panic!("{}", run.text));
      let block: Vec<&str> = after.lines().skip(1).take_while(|line| line.starts_with("    ")).collect();
      assert!(block.is_empty(), "{}", run.text);
    }

    #[test]
    fn failed_steps_count_toward_hold_after_with_the_rejected_review() {
      let project = Project::new();
      start_gated(&project);
      assert_eq!(reject(&project, "too vague").code, 2);
      for _ in 3..HOLD_AFTER {
        assert_eq!(project.advance(&[]).code, 2);
      }

      let run = project.advance(&[]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("held step 1: "), "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  held    1. Review it"), "{}", status_line(&project, 1));
    }

    #[test]
    fn a_held_gate_never_resumes_its_step_once_the_rest_passes() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      for _ in 1..HOLD_AFTER {
        project.advance(&[]);
      }
      project.write("last.txt", "");
      project.advance(&[]);

      let run = project.saga(&["current"]);

      assert!(run.text.starts_with("Gated: held\nheld: 1. Review it ("), "{}", run.text);
      assert!(!run.text.contains(", fix "), "{}", run.text);
    }

    #[test]
    fn holding_clears_the_running_step() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      for _ in 1..HOLD_AFTER {
        project.advance(&[]);
      }

      let run = project.saga(&["current"]);

      assert!(run.text.starts_with("Gated: held\nheld: 1. Review it"), "{}", run.text);
      assert!(!run.text.contains(", fix "), "{}", run.text);
    }

    #[test]
    fn a_dirty_verdict_on_a_held_step_starts_no_step() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      for _ in 1..HOLD_AFTER {
        project.advance(&[]);
      }

      project.decide(&project.held_request(), "reject");
      let run = project.saga(&["current"]);

      assert!(run.text.starts_with("Gated: held\nheld: 1. Review it"), "{}", run.text);
      assert!(!run.text.contains(", fix "), "{}", run.text);
    }

    #[test]
    fn starting_over_clears_the_running_step() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");

      project.saga(&["start", "--force", "gated"]);
      let run = project.saga(&["current"]);

      assert!(run.text.starts_with("Gated: step 1 of 2\n"), "{}", run.text);
    }

    #[test]
    fn editing_the_step_saga_of_the_active_step_exits_2() {
      let project = Project::new();
      start_gated(&project);
      project.write("chapters/steps.toml", &STEPS.replace("Fix it", "Fix it well"));

      let run = project.saga(&["current"]);

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn several_started_sagas_name_theirs_in_a_steps_next_line() {
      let project = Project::new();
      start_gated(&project);
      project.write("sagas/other.toml", PLAIN);
      project.saga(&["start", "other"]);
      project.review_saga("gated", "reject\ntoo vague");

      let run = project.saga(&["current", "--saga", "gated"]);

      assert!(line_with(&run.text, "next: ").contains("saga retry --saga gated"), "{}", run.text);
    }
  }

  mod rounds {
    use super::*;

    #[test]
    fn a_goal_ending_like_a_round_suffix_always_carries_a_real_one() {
      let project = Project::new();
      project.write(
        "sagas/one.toml",
        r#"version = 1
name = "One"

[[step]]
goal = "Deliver (2 rounds)"
check = { gate = "file_exists", path = "a.txt" }

[[step]]
goal = "Ship (round 4)"
check = { gate = "file_exists", path = "b.txt" }
"#,
      );
      project.write("a.txt", "");
      project.saga(&["start", "one"]);
      let active = status_line(&project, 1);

      project.advance(&[]);

      assert_eq!(active, "  active  1. Deliver (2 rounds) (round 1)");
      assert_eq!(status_line(&project, 1), "  passed  1. Deliver (2 rounds) (1 rounds)");
      assert_eq!(status_line(&project, 2), "  active  2. Ship (round 4) (round 1)");
    }

    #[test]
    fn rejected_reviews_with_passing_steps_hold_on_the_last_with_a_round_each() {
      let project = Project::new();
      start_gated(&project);
      project.write("repro.txt", "");
      project.write("fixed.txt", "");
      let mut codes = Vec::new();
      codes.push(project.review("reject\nno").code);
      for _ in 1..HOLD_AFTER {
        codes.push(project.saga(&["resolve", "1"]).code);
      }

      let mut expected = vec![2; HOLD_AFTER - 1];
      expected.push(0);
      assert_eq!(codes, expected);
      assert_eq!(status_line(&project, 1), format!("  held    1. Review it ({} rounds)", HOLD_AFTER));
    }

    #[test]
    fn a_hold_on_a_failed_step_saves_round_2() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      for _ in 1..HOLD_AFTER {
        project.advance(&[]);
      }

      assert_eq!(status_line(&project, 1), "  held    1. Review it (2 rounds)");
    }

    #[test]
    fn returning_after_the_last_step_keeps_the_round() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      project.write("repro.txt", "");
      project.write("fixed.txt", "");
      project.advance(&[]);

      project.advance(&[]);

      assert_eq!(status_line(&project, 1), "  active  1. Review it (round 2)");
    }

    #[test]
    fn labeling_keeps_a_held_steps_round_count() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      for _ in 1..HOLD_AFTER {
        project.advance(&[]);
      }

      let labeled = project.saga(&["label", "--saga", "gated", "2", "Last"]);

      assert_eq!(labeled.code, 0, "{}", labeled.text);
      assert_eq!(status_line(&project, 1), "  held    1. Review it (2 rounds)");
    }

    #[test]
    fn a_first_round_shows_no_round() {
      let project = Project::new();
      start_gated(&project);

      let current = project.saga(&["current"]);

      assert!(!current.text.contains("round"), "{}", current.text);
      assert_eq!(status_line(&project, 1), "  active  1. Review it");
    }

    #[test]
    fn a_rejected_review_starts_round_2_in_current_and_status() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");

      let current = project.saga(&["current"]);

      assert!(current.text.contains("\nround: 2\n"), "{}", current.text);
      assert_eq!(status_line(&project, 1), "  active  1. Review it (round 2)");
    }

    #[test]
    fn a_failed_step_adds_no_round() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");

      project.advance(&[]);

      assert_eq!(status_line(&project, 1), "  active  1. Review it (round 2)");
    }

    #[test]
    fn returning_to_the_review_keeps_the_round() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");

      project.review("approve");

      assert_eq!(status_line(&project, 1), "  active  1. Review it (round 2)");
    }

    #[test]
    fn a_step_passed_after_two_rounds_shows_its_count() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      fix_round(&project);
      project.review("approve");

      assert_eq!(status_line(&project, 1), "  passed  1. Review it (2 rounds)");
    }

    #[test]
    fn a_step_passed_in_one_round_shows_no_count() {
      let project = Project::new();
      start_gated(&project);
      project.review("approve");

      assert_eq!(status_line(&project, 1), "  passed  1. Review it");
    }

    #[test]
    fn a_plain_review_held_on_its_last_rejection_records_a_round_per_rejection() {
      let project = Project::new();
      project.write("sagas/plain.toml", PLAIN);
      project.saga(&["start", "plain"]);
      for _ in 0..HOLD_AFTER {
        project.review("reject\nno");
        project.saga(&["resolve", "1"]);
      }

      assert_eq!(status_line(&project, 1), format!("  held    1. Review it ({} rounds)", HOLD_AFTER));
    }

    #[test]
    fn a_plain_review_rejected_once_is_in_round_2() {
      let project = Project::new();
      project.write("sagas/plain.toml", PLAIN);
      project.saga(&["start", "plain"]);
      project.review("reject\nno");

      assert_eq!(project.advance(&[]).code, 2);

      assert_eq!(status_line(&project, 1), "  active  1. Review it (round 2)");
    }

    #[test]
    fn starting_over_clears_the_round() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");

      project.saga(&["start", "--force", "gated"]);

      assert_eq!(status_line(&project, 1), "  active  1. Review it");
    }

    #[test]
    fn labeling_keeps_a_passed_steps_round_count() {
      let project = Project::new();
      start_gated(&project);
      reject(&project, "too vague");
      fix_round(&project);
      project.review("approve");

      assert_eq!(project.saga(&["label", "2", "Last"]).code, 0);

      assert_eq!(status_line(&project, 1), "  passed  1. Review it (2 rounds)");
      assert!(!project.read("sagas/gated.toml").contains("@"));
    }

    #[test]
    fn an_appended_child_displacing_the_active_review_drops_its_round_and_step() {
      let project = Project::new();
      project.write("chapters/steps.toml", STEPS);
      let first = "version = 1\nname = \"First\"\n\n[[step]]\ngoal = \"Write the first file\"\ncheck = { gate = \"file_exists\", path = \"first.txt\" }\n";
      project.write("chapters/first.toml", first);
      project.write("sagas/gated.toml", &GATED.replacen("version = 1\nname = \"Gated\"\n", "version = 1\nname = \"Gated\"\n\n[[step]]\nsaga = \"first\"\n", 1));
      project.write("first.txt", "");
      project.saga(&["start", "gated"]);
      reject(&project, "too vague");
      let extra = format!("{}\n[[step]]\ngoal = \"Write the extra file\"\ncheck = {{ gate = \"file_exists\", path = \"extra.txt\" }}\n", first);
      project.write("chapters/first.toml", &extra);
      project.write("extra.txt", "");

      let reopened = project.saga(&["current"]);
      let advanced = project.advance(&[]);

      assert!(reopened.text.starts_with("Gated: step 2 of 4\n"), "{}", reopened.text);
      assert_eq!(advanced.code, 2, "{}", advanced.text);
      assert!(advanced.text.starts_with("passed step 2\nGated: stopped at step 3 of 4, fix 1 of 2\n"), "{}", advanced.text);
      assert_eq!(status_line(&project, 3), "  active  3. Review it (round 2)");
    }
  }
}

mod guidance {
  use super::*;

  // One file step, `extra` added to it.
  fn file_step(extra: &str) -> String {
    format!("version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = {{ gate = \"file_exists\", path = \"a.txt\" }}\n{}", extra)
  }

  #[test]
  fn a_steps_next_replaces_a_file_steps_line() {
    let project = Project::new();
    project.write("sagas/one.toml", &file_step("next = \"write a.txt, then run saga retry\"\n"));

    let run = project.saga(&["start", "one"]);

    assert!(run.text.ends_with("\nnext: write a.txt, then run saga retry\n"), "{}", run.text);
  }

  #[test]
  fn next_review_replaces_a_verdict_steps_line_with_no_verdict() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      r#"version = 1
name = "One"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }
next_review = "send it to codex"
"#,
    );

    let run = project.saga(&["start", "one"]);

    assert!(run.text.ends_with("\nnext: send it to codex\n"), "{}", run.text);
  }

  #[test]
  fn next_dirty_replaces_the_line_after_a_dirty_verdict() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      r#"version = 1
name = "One"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }
next_dirty = "prove each finding"
"#,
    );
    project.saga(&["start", "one"]);
    project.review("reject\nno");

    let run = project.saga(&["current"]);

    assert!(run.text.ends_with("\nnext: prove each finding\n"), "{}", run.text);
  }

  #[test]
  fn a_top_level_default_applies_to_steps_without_their_own() {
    let project = Project::new();
    project.write("sagas/one.toml", &file_step("").replacen("\n\n", "\nnext = \"the default\"\n\n", 1));

    let run = project.saga(&["start", "one"]);

    assert!(run.text.ends_with("\nnext: the default\n"), "{}", run.text);
  }

  #[test]
  fn a_steps_own_key_wins_over_the_default() {
    let project = Project::new();
    project.write("sagas/one.toml", &file_step("next = \"its own\"\n").replacen("\n\n", "\nnext = \"the default\"\n\n", 1));

    let run = project.saga(&["start", "one"]);

    assert!(run.text.ends_with("\nnext: its own\n"), "{}", run.text);
  }

  #[test]
  fn an_included_step_takes_its_own_files_defaults_rather_than_the_including_files() {
    let project = Project::new();
    project.write(
      "chapters/inner.toml",
      r#"version = 1
name = "Inner"
next = "the inner default"

[[step]]
goal = "Write it"
check = { gate = "file_exists", path = "a.txt" }
"#,
    );
    project.write("sagas/outer.toml", "version = 1\nname = \"Outer\"\nnext = \"the outer default\"\n\n[[step]]\nsaga = \"inner\"\n");

    let run = project.saga(&["start", "outer"]);

    assert!(run.text.ends_with("\nnext: the inner default\n"), "{}", run.text);
  }

  #[test]
  fn an_included_step_without_its_own_files_default_takes_the_built_in_line() {
    let project = Project::new();
    project.write("chapters/inner.toml", "version = 1\nname = \"Inner\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\n");
    project.write("sagas/outer.toml", "version = 1\nname = \"Outer\"\nnext = \"the outer default\"\n\n[[step]]\nsaga = \"inner\"\n");

    let run = project.saga(&["start", "outer"]);

    assert!(run.text.ends_with("\nnext: work toward the goal, then stop\n"), "{}", run.text);
  }

  #[test]
  fn top_level_review_defaults_apply_in_each_review_state() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      r#"version = 1
name = "One"
next_review = "default review"
next_dirty = "default dirty"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }
"#,
    );

    let started = project.saga(&["start", "one"]);
    project.review("reject\nno");
    let dirty = project.saga(&["current"]);

    assert!(started.text.ends_with("\nnext: default review\n"), "{}", started.text);
    assert!(dirty.text.ends_with("\nnext: default dirty\n"), "{}", dirty.text);
  }

  #[test]
  fn a_steps_own_verdict_key_wins_over_the_default() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      r#"version = 1
name = "One"
next_review = "default review"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }
next_review = "its own review"
"#,
    );

    let run = project.saga(&["start", "one"]);

    assert!(run.text.ends_with("\nnext: its own review\n"), "{}", run.text);
  }

  #[test]
  fn a_command_steps_next_replaces_its_line() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      r#"version = 1
name = "One"

[[step]]
goal = "Pass it"
check = { gate = "command_succeed", run = "exit 1" }
next = "make it pass"
"#,
    );

    let run = project.saga(&["start", "one"]);

    assert!(run.text.ends_with("\nnext: make it pass\n"), "{}", run.text);
  }

  #[test]
  fn a_fixes_own_next_replaces_its_line_and_its_edit_is_read_at_once() {
    let project = Project::new();
    let steps = "version = 1\nname = \"Steps\"\n\n[[step]]\ngoal = \"Reproduce it\"\ncheck = { gate = \"file_exists\", path = \"repro.txt\" }\nnext = \"old step words\"\n";
    project.write("chapters/steps.toml", steps);
    project.write(
      "sagas/gated.toml",
      r#"version = 1
name = "Gated"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }
on_dirty = "steps"
"#,
    );
    project.saga(&["start", "gated"]);
    let entered = project.review("reject\nno");
    project.write("chapters/steps.toml", &steps.replace("old step words", "new step words"));

    let run = project.saga(&["current"]);

    assert!(entered.text.ends_with("\nnext: old step words\n"), "{}", entered.text);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.ends_with("\nnext: new step words\n"), "{}", run.text);
  }

  #[test]
  fn next_on_a_verdict_step_exits_2() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\nnext = \"no\"\n");

    assert_eq!(project.saga(&["start", "one"]).code, 2);
  }

  #[test]
  fn a_user_steps_next_replaces_its_hand_off() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Show it\"\ncheck = { gate = \"user_review\" }\nnext = \"show the demo\"\n");

    let run = project.saga(&["start", "one"]);

    assert!(run.text.ends_with("\nnext: show the demo\n"), "{}", run.text);
  }

  #[test]
  fn a_user_step_takes_its_files_default_next() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\nnext = \"default words\"\n\n[[step]]\ngoal = \"Show it\"\ncheck = { gate = \"user_review\" }\n");

    let run = project.saga(&["start", "one"]);

    assert!(run.text.ends_with("\nnext: default words\n"), "{}", run.text);
  }

  #[test]
  fn a_user_steps_own_next_wins_over_the_default() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      "version = 1\nname = \"One\"\nnext = \"default words\"\n\n[[step]]\ngoal = \"Show it\"\ncheck = { gate = \"user_review\" }\nnext = \"its own words\"\n",
    );

    let run = project.saga(&["start", "one"]);

    assert!(run.text.ends_with("\nnext: its own words\n"), "{}", run.text);
  }

  #[test]
  fn next_review_on_a_user_step_exits_2() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Show it\"\ncheck = { gate = \"user_review\" }\nnext_review = \"no\"\n");

    assert_eq!(project.saga(&["start", "one"]).code, 2);
  }

  #[test]
  fn next_dirty_on_a_user_step_exits_2() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Show it\"\ncheck = { gate = \"user_review\" }\nnext_dirty = \"no\"\n");

    assert_eq!(project.saga(&["start", "one"]).code, 2);
  }

  #[test]
  fn next_review_on_a_file_step_exits_2() {
    let project = Project::new();
    project.write("sagas/one.toml", &file_step("next_review = \"no\"\n"));

    assert_eq!(project.saga(&["start", "one"]).code, 2);
  }

  #[test]
  fn a_text_holding_a_newline_exits_2() {
    let project = Project::new();
    project.write("sagas/one.toml", &file_step("next = \"one\\ntwo\"\n"));

    assert_eq!(project.saga(&["start", "one"]).code, 2);
  }

  #[test]
  fn several_started_sagas_name_theirs_in_every_written_command() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      r#"version = 1
name = "One"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }
next_review = "have it run saga retry, then saga retry again"
"#,
    );
    project.write("sagas/two.toml", "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n");
    project.saga(&["start", "one"]);
    project.saga(&["start", "two"]);

    let run = project.saga(&["current", "--saga", "one"]);

    let expected = "\nnext: have it run saga retry --saga one, then saga retry --saga one again\n";
    assert!(run.text.ends_with(expected), "{}", run.text);
  }

  #[test]
  fn a_written_command_already_naming_its_saga_is_left_as_written() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      r#"version = 1
name = "One"

[[step]]
goal = "Review it"
check = { gate = "agent_review" }
next_review = "have it run saga retry --saga one, then saga retry"
"#,
    );
    project.write("sagas/two.toml", "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n");
    project.saga(&["start", "one"]);
    project.saga(&["start", "two"]);

    let run = project.saga(&["current", "--saga", "one"]);

    let expected = "\nnext: have it run saga retry --saga one, then saga retry --saga one\n";
    assert!(run.text.ends_with(expected), "{}", run.text);
  }

  #[test]
  fn a_written_command_quotes_a_name_the_shell_would_split() {
    let project = Project::new();
    project.write("sagas/o'ne.toml", &file_step("next = \"run saga retry\"\n"));
    project.write("sagas/two.toml", "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n");
    project.saga(&["start", "o'ne"]);
    project.saga(&["start", "two"]);

    let run = project.saga(&["current", "--saga", "o'ne"]);

    assert!(run.text.ends_with("\nnext: run saga retry --saga 'o'\\''ne'\n"), "{}", run.text);
  }

  #[test]
  fn editing_the_active_steps_text_mid_run_is_read_at_once() {
    let project = Project::new();
    let saga = "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\nnext = \"old words\"\n";
    project.write("sagas/one.toml", saga);
    project.saga(&["start", "one"]);
    project.write("sagas/one.toml", &saga.replace("old words", "new words"));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.ends_with("\nnext: new words\n"), "{}", run.text);
  }

  #[test]
  fn editing_a_passed_steps_text_is_no_change_to_its_work() {
    let project = Project::new();
    let saga =
      "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\nnext = \"old words\"\n\n[[step]]\ngoal = \"Write more\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n";
    project.write("sagas/two.toml", saga);
    project.write("a.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);
    project.write("sagas/two.toml", &saga.replace("old words", "new words"));

    assert_eq!(project.saga(&["current"]).code, 0);
  }

  #[test]
  fn an_advance_over_a_text_only_edit_stands_and_prints_the_new_wording() {
    let project = Project::new();
    let editing = "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Edit it\"\ncheck = { gate = \"command_succeed\", run = \"cp edited.toml sagas/two.toml\" }\n";
    let saga = format!("{}\n[[step]]\ngoal = \"Write more\"\ncheck = {{ gate = \"file_exists\", path = \"b.txt\" }}\nnext = \"old words\"\n", editing);
    project.write("sagas/two.toml", &saga);
    project.write("edited.toml", &saga.replace("old words", "new words"));
    project.saga(&["start", "two"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.ends_with("\nnext: new words\n"), "{}", run.text);
  }

  #[test]
  fn the_held_blocks_next_line_never_changes() {
    let project = Project::new();
    let shown = "version = 1\nname = \"Shown\"\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n";
    project.write("sagas/shown.toml", &format!("{}next = \"custom\"\n", shown));
    assert_eq!(project.saga(&["start", "shown"]).code, 0);
    assert_eq!(project.advance(&[]).code, 0);

    let run = project.saga(&["current"]);

    assert!(run.text.ends_with("\nnext: tell the user these steps wait on them, then stop\n"), "{}", run.text);
  }
}

mod registry {
  use super::*;

  const ONE: &str = "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";
  const TWO: &str = "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  fn absolute(project: &Project) -> String {
    fs::canonicalize(&project.root).unwrap().to_string_lossy().into_owned()
  }

  fn listed(file: &Path) -> Vec<String> {
    let Ok(bytes) = fs::read(file) else { return Vec::new() };
    bytes.split(|byte| *byte == 0).filter(|path| !path.is_empty()).map(|path| String::from_utf8_lossy(path).into_owned()).collect()
  }

  fn registry(project: &Project) -> PathBuf {
    project.state_home().join("saga/projects")
  }

  #[test]
  fn start_adds_its_project_as_an_absolute_path_ended_by_nul() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(fs::read(registry(&project)).unwrap(), format!("{}\0", absolute(&project)).into_bytes());
  }

  #[test]
  fn lint_adds_no_project_to_the_registry() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "one"]);
    fs::remove_file(registry(&project)).unwrap();

    project.command(&["lint", "one"]).output().unwrap();

    assert!(!registry(&project).exists());
  }

  #[test]
  fn a_listed_project_is_not_added_again() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "one"]);

    project.saga(&["start", "two"]);
    project.saga(&["status", "--saga", "one"]);

    assert_eq!(listed(&registry(&project)), vec![absolute(&project)]);
  }

  const REVIEWED: &str = "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";

  // Every command that reads a started saga, with the exit it gives here: status reports one in progress, advance holds the
  // review its reviewer leaves unanswered, and drop refuses a running saga.
  const READING: [(&[&str], i32); 6] = [(&["current"], 0), (&["status"], 1), (&["list"], 0), (&["go"], 0), (&["drop", "one"], 2), (&["start", "two"], 0)];

  #[test]
  fn every_command_finding_a_started_saga_adds_an_unlisted_project_whatever_its_outcome() {
    for (command, code) in READING {
      let project = Project::new();
      project.write("sagas/one.toml", REVIEWED);
      project.write("sagas/two.toml", TWO);
      project.saga(&["start", "one"]);
      fs::remove_file(registry(&project)).unwrap();

      let run = project.saga(command);

      assert_eq!(run.code, code, "{:?}: {}", command, run.text);
      assert_eq!(listed(&registry(&project)), vec![absolute(&project)], "{:?}", command);
    }
  }

  #[test]
  fn a_refusal_after_reading_the_state_adds_the_project_and_leaves_the_state_alone() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "one"]);
    fs::remove_file(registry(&project)).unwrap();
    let state = project.read(".saga/state/one.toml");

    let run = project.saga(&["resolve", "1"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/one.toml"), state);
    assert_eq!(listed(&registry(&project)), vec![absolute(&project)]);
  }

  #[test]
  fn a_failed_addition_is_retried_by_the_next_command() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    project.write("state-home/saga/projects/blocked", "a folder where the registry file should be");
    project.saga(&["start", "one"]);
    fs::remove_dir_all(project.root.join("state-home/saga/projects")).unwrap();

    project.saga(&["status"]);

    assert_eq!(listed(&registry(&project)), vec![absolute(&project)]);
  }

  #[test]
  fn a_failed_addition_leaves_every_commands_output_and_exit_as_they_were() {
    for (command, _) in READING {
      let working = Project::new();
      let broken = Project::new();
      for project in [&working, &broken] {
        project.write("sagas/one.toml", REVIEWED);
        project.write("sagas/two.toml", TWO);
        project.saga(&["start", "one"]);
      }
      let _ = fs::remove_file(registry(&working));
      let _ = fs::remove_file(registry(&broken));
      fs::create_dir_all(registry(&broken)).unwrap();

      let expected = working.command(command).output().unwrap();
      let got = broken.command(command).output().unwrap();

      assert_eq!(got.status.code(), expected.status.code(), "{:?}", command);
      // Each run has its own id, so list lines are compared without them.
      let shown = |text: &[u8], project: &Project| {
        let text = String::from_utf8_lossy(text).replace(&absolute(project), "<project>");
        if command == ["list"] { without_runs(&text) } else { text }
      };
      assert_eq!(shown(&got.stdout, &broken), shown(&expected.stdout, &working), "{:?}", command);
      // The warning is added to whatever the command printed to stderr itself, never in its place.
      let (warnings, own): (Vec<&str>, Vec<&str>) = std::str::from_utf8(&got.stderr).unwrap().lines().partition(|line| line.starts_with("warning"));
      assert_eq!(warnings.len(), 1, "{:?}", command);
      assert_eq!(own.join("\n"), shown(&expected.stderr, &working).trim_end(), "{:?}", command);
    }
  }

  #[test]
  fn a_command_finding_no_started_saga_adds_nothing() {
    let project = Project::new();

    project.saga(&["current"]);

    assert!(!registry(&project).exists());
  }

  #[test]
  fn adding_drops_listed_projects_whose_state_folder_is_gone_and_keeps_live_ones() {
    let live = Project::new();
    live.write("sagas/one.toml", ONE);
    live.saga(&["start", "one"]);
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    let gone = project.root.join("no-such-checkout");
    fs::create_dir_all(project.state_home().join("saga")).unwrap();
    fs::write(registry(&project), format!("{}\0{}\0", gone.display(), absolute(&live))).unwrap();

    project.saga(&["start", "one"]);

    assert_eq!(listed(&registry(&project)), vec![absolute(&live), absolute(&project)]);
  }

  #[test]
  fn projects_adding_themselves_at_once_are_all_listed() {
    let state_home = Project::new();
    let projects: Vec<Project> = (0..8).map(|_| Project::new()).collect();
    for project in &projects {
      project.write("sagas/one.toml", ONE);
    }

    let starts: Vec<Child> = projects
      .iter()
      .map(|project| {
        let mut command = project.command(&["start", "one"]);
        command.env("XDG_STATE_HOME", state_home.state_home()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
      })
      .collect();
    for mut start in starts {
      start.wait().unwrap();
    }

    let mut found = listed(&registry(&state_home));
    found.sort();
    let mut expected: Vec<String> = projects.iter().map(absolute).collect();
    expected.sort();
    assert_eq!(found, expected);
  }

  #[test]
  fn with_xdg_state_home_unset_the_registry_lives_under_home() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    let home = project.root.join("home");

    let output = project.command(&["start", "one"]).env_remove("XDG_STATE_HOME").env("HOME", &home).output().unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(listed(&home.join(".local/state/saga/projects")), vec![absolute(&project)]);
  }

  #[test]
  fn with_neither_variable_set_start_exits_2_and_writes_nothing() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);

    let output = Run::from(project.command(&["start", "one"]).env_remove("XDG_STATE_HOME").env_remove("HOME").output().unwrap());

    assert_eq!(output.code, 2, "{}", output.text);
    assert!(!project.root.join(".saga/state/one.toml").exists());
  }

  #[test]
  fn a_registry_that_cannot_be_written_warns_and_keeps_the_commands_outcome() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    fs::create_dir_all(registry(&project)).unwrap();

    let output = project.command(&["start", "one"]).output().unwrap();

    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("One: waits for the user to begin it"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("warning"));
  }

  #[test]
  fn a_reader_always_finds_the_whole_old_or_new_list_while_projects_are_added() {
    let state = Project::new();
    let projects: Vec<Project> = (0..30).map(|_| Project::new()).collect();
    for project in &projects {
      project.write("sagas/one.toml", ONE);
    }
    let file = registry(&state);
    let first = &projects[0];
    first.command(&["start", "one"]).env("XDG_STATE_HOME", state.state_home()).output().unwrap();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reading = {
      let done = done.clone();
      let file = file.clone();
      std::thread::spawn(move || {
        let mut faults = Vec::new();
        while !done.load(Ordering::SeqCst) {
          match fs::read(&file) {
            Ok(bytes) if bytes.is_empty() || bytes.last() != Some(&0) => faults.push(String::from("a partial list")),
            Ok(_) => {}
            Err(error) => faults.push(error.to_string()),
          }
        }
        faults
      })
    };

    for project in &projects[1..] {
      let added = project.command(&["start", "one"]).env("XDG_STATE_HOME", state.state_home()).output().unwrap();
      assert_eq!(added.status.code(), Some(0));
    }
    done.store(true, Ordering::SeqCst);
    let faults = reading.join().unwrap();

    assert!(faults.is_empty(), "{:?}", faults.first());
    assert_eq!(listed(&file).len(), 30);
  }

  #[test]
  fn adding_waits_for_the_lock_and_reads_the_list_again_under_it() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    let other = Project::new();
    other.write("sagas/one.toml", ONE);
    other.saga(&["start", "one"]);
    fs::create_dir_all(project.state_home().join("saga")).unwrap();
    let lock = fs::File::create(project.state_home().join("saga/projects.lock")).unwrap();
    lock.lock().unwrap();

    let mut start = project.spawn(&["start", "one"]);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let waited = start.try_wait().unwrap().is_none();
    fs::write(registry(&project), format!("{}\0", absolute(&other))).unwrap();
    lock.unlock().unwrap();
    let ended = start.wait().unwrap();

    assert!(waited, "start finished while another held the lock");
    assert_eq!(ended.code(), Some(0));
    assert_eq!(listed(&registry(&project)), vec![absolute(&other), absolute(&project)]);
  }
}

mod inputs {
  use super::*;

  const OUTER: &str = "version = 1\nname = \"Outer\"\n\n[[step]]\nsaga = \"part\"\n\n[[step]]\nsaga = \"rest\"\n";
  const PART: &str = "version = 1\nname = \"Part\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  fn real(project: &Project, path: &str) -> String {
    project.root.canonicalize().unwrap().join(path).display().to_string()
  }

  #[test]
  fn inputs_list_the_saga_then_its_includes_in_splice_order_then_the_tools_config() {
    let project = Project::new();
    project.write("sagas/outer.toml", OUTER);
    project.write("chapters/part.toml", PART);
    project.write("chapters/rest.toml", PART);
    project.saga(&["start", "outer"]);

    let read = project.saga(&["status", "--saga", "outer", "--inputs"]);

    assert_eq!(read.code, 0, "{}", read.text);
    let expected = ["sagas/outer.toml", "chapters/part.toml", "chapters/rest.toml", "config-home/saga/config.toml", ".saga/config.toml"]
      .map(|path| real(&project, path) + "\n")
      .concat();
    assert_eq!(read.text, expected);
  }

  #[test]
  fn inputs_list_nested_external_and_on_dirty_includes() {
    let project = Project::new();
    let outside = Project::new();
    let external = outside.root.canonicalize().unwrap().join("far.toml");
    outside.write("far.toml", PART);
    let outer = format!(
      "version = 1\nname = \"Outer\"\n\n[[step]]\nsaga = \"nest\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = {{ gate = \"agent_review\" }}\non_dirty = \"fix\"\n\n[[step]]\nsaga = \"{}\"\n",
      external.display()
    );
    project.write("sagas/outer.toml", &outer);
    project.write("chapters/nest.toml", "version = 1\nname = \"Nest\"\n\n[[step]]\nsaga = \"part\"\n");
    project.write("chapters/part.toml", PART);
    project.write("chapters/fix.toml", PART);
    project.saga(&["start", "outer"]);

    let read = project.saga(&["status", "--saga", "outer", "--inputs"]);

    assert_eq!(read.code, 0, "{}", read.text);
    let local = ["sagas/outer.toml", "chapters/nest.toml", "chapters/part.toml", "chapters/fix.toml"].map(|path| real(&project, path) + "\n").concat();
    assert_eq!(
      read.text,
      format!("{}{}\n{}\n{}\n", local, external.display(), real(&project, "config-home/saga/config.toml"), real(&project, ".saga/config.toml"))
    );
  }

  #[test]
  fn a_missing_external_include_is_listed_and_listed_whole_once_created() {
    let project = Project::new();
    let outside = Project::new();
    let external = outside.root.canonicalize().unwrap().join("later/far.toml");
    project.write("sagas/outer.toml", OUTER);
    project.write("chapters/part.toml", PART);
    project.write("chapters/rest.toml", PART);
    project.saga(&["start", "outer"]);
    project.write("chapters/rest.toml", &format!("version = 1\nname = \"Rest\"\n\n[[step]]\nsaga = \"{}\"\n", external.display()));

    let missing = project.saga(&["status", "--saga", "outer", "--inputs"]);
    outside.write("later/far.toml", PART);
    let found = project.saga(&["status", "--saga", "outer", "--inputs"]);

    assert_eq!(missing.code, 2, "{}", missing.text);
    assert!(missing.text.contains(&format!("{}\n", external.display())), "{}", missing.text);
    assert_eq!(found.code, 0, "{}", found.text);
    assert!(found.text.contains(&format!("{}\n", external.display())), "{}", found.text);
  }

  #[test]
  fn a_missing_include_is_listed_before_inputs_exits_2() {
    let project = Project::new();
    project.write("sagas/outer.toml", OUTER);
    project.write("chapters/part.toml", PART);
    project.write("chapters/rest.toml", PART);
    project.saga(&["start", "outer"]);
    fs::remove_file(project.root.join("chapters/rest.toml")).unwrap();

    let read = project.saga(&["status", "--saga", "outer", "--inputs"]);

    assert_eq!(read.code, 2, "{}", read.text);
    let listed = ["sagas/outer.toml", "chapters/part.toml", "chapters/rest.toml"].map(|path| real(&project, path) + "\n").concat();
    assert!(read.text.starts_with(&format!("{}saga: ", listed)), "{}", read.text);
  }
}

mod history {
  use super::*;

  const TWO_FILES: &str =
    "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Write the first\"\ncheck = { gate = \"file_exists\", path = \"first.txt\" }\n\n[[step]]\ngoal = \"Write the second\"\ncheck = { gate = \"file_exists\", path = \"second.txt\" }\n";
  const REVIEW: &str = "version = 1\nname = \"Review\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";
  const FILE_THEN_FILE: &str =
    "version = 1\nname = \"Shown\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n\n[[step]]\ngoal = \"Write more\"\ncheck = { gate = \"file_exists\", path = \"more.txt\" }\n";
  const BY_USER: &str = "version = 1\nname = \"Shown\"\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n";

  // The history's events, each line's run, number and time checked and taken off: numbers counting up from 1 within each
  // run, the last line's run the one saga list names, and the time as epoch milliseconds.
  // The events other than each run's ended line, whose duration differs every run.
  pub(super) fn passes(project: &Project, name: &str) -> Vec<String> {
    events(project, name).into_iter().filter(|event| !event.starts_with("Run ended on step ")).collect()
  }

  pub(super) fn events(project: &Project, name: &str) -> Vec<String> {
    let Ok(text) = fs::read_to_string(project.root.join(format!(".saga/history/{}.log", name))) else { return Vec::new() };
    let current = run_id(project, name);
    let mut last: (String, u64) = (String::new(), 0);
    text
      .lines()
      .map(|line| {
        let mut fields = line.splitn(4, ' ');
        let (run, seq, time, event) = (fields.next().unwrap(), fields.next().unwrap(), fields.next().unwrap(), fields.next().unwrap());
        let seq: u64 = seq.parse().unwrap();
        let expected = if last.0 == run { last.1 + 1 } else { 1 };
        assert_eq!(seq, expected, "{:?}", line);
        last = (String::from(run), seq);
        assert!(time.parse::<u64>().unwrap() > 1_700_000_000_000, "{:?}", line);
        String::from(event)
      })
      .collect::<Vec<String>>()
      .into_iter()
      .inspect(|_| assert_eq!(last.0, current, "{}", text))
      .collect()
  }

  const CHAPTERED: &str = "version = 1\nname = \"Chaptered\"\n\n[[step]]\nlabel = \"Only\"\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  #[test]
  fn a_step_finishing_its_chapter_and_the_saga_records_step_then_chapter_then_saga() {
    let project = Project::new();
    project.write("sagas/chaptered.toml", CHAPTERED);
    project.write("done.txt", "");
    project.saga(&["start", "chaptered"]);

    assert_eq!(project.advance(&[]).code, 0);

    assert_eq!(events(&project, "chaptered"), vec!["Step 1 passed: Write it", "Chapter 1 passed: Only", "Saga complete"]);
  }

  #[test]
  fn resolving_the_last_open_finding_records_findings_cleared() {
    let project = Project::new();
    project.write("sagas/review.toml", REVIEW);
    project.saga(&["start", "review"]);
    assert_eq!(project.review("reject\n1. one\n2. two").code, 2);
    assert_eq!(project.saga(&["resolve", "1"]).code, 0);
    assert!(!events(&project, "review").iter().any(|event| event.starts_with("Findings cleared")));

    project.write(".answer", "approve");
    assert_eq!(project.saga(&["resolve", "2"]).code, 0);

    assert!(events(&project, "review").iter().any(|event| event == "Findings cleared on step 1"));
  }

  #[test]
  fn a_restarted_run_numbers_its_events_from_1() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    complete_two(&project);
    let old = run_id(&project, "two");
    complete_two(&project);
    let run = run_id(&project, "two");

    let read = project.saga(&["status", "--saga", "two", "--events-after", &format!("{}:0", run)]);

    assert_ne!(run, old);
    assert_eq!(read.text, "1 Saga restarted: two\n2 Step 1 passed: Write the first\n3 Step 2 passed: Write the second\n4 Saga complete\n");
  }

  #[test]
  fn declining_the_last_open_finding_records_findings_cleared_once() {
    let project = Project::new();
    project.write("sagas/review.toml", REVIEW);
    project.saga(&["start", "review"]);
    assert_eq!(project.review("reject\n1. one\n2. two").code, 2);
    assert_eq!(project.saga(&["decline", "1", "settled by the plan"]).code, 0);
    assert!(!events(&project, "review").iter().any(|event| event.starts_with("Findings cleared")));

    project.write(".answer", "approve");
    assert_eq!(project.saga(&["decline", "2", "settled by the plan"]).code, 0);

    assert_eq!(events(&project, "review").iter().filter(|event| *event == "Findings cleared on step 1").count(), 1);
  }

  #[test]
  fn events_after_a_number_print_the_runs_later_events() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    complete_two(&project);
    let run = run_id(&project, "two");

    let read = project.saga(&["status", "--saga", "two", "--events-after", &format!("{}:1", run)]);

    assert_eq!(read.code, 0, "{}", read.text);
    assert_eq!(read.text, "2 Step 2 passed: Write the second\n3 Saga complete\n");
  }

  #[test]
  fn events_after_naming_an_earlier_run_exits_2_printing_no_event() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    complete_two(&project);
    let old = run_id(&project, "two");
    complete_two(&project);

    let read = project.saga(&["status", "--saga", "two", "--events-after", &format!("{}:0", old)]);

    assert_eq!(read.code, 2, "{}", read.text);
    assert!(read.text.starts_with(&format!("saga: two was restarted since run {}; it acts on no other run", old)), "{}", read.text);
  }

  #[test]
  fn an_event_whose_append_failed_is_appended_once_by_the_next_command() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);
    project.write(".saga/history", "");

    let failed = project.advance(&[]);
    assert_eq!(failed.code, 2, "{}", failed.text);
    assert!(project.saga(&["current"]).text.starts_with("Two: step 2 of 2\n"));
    fs::remove_file(project.root.join(".saga/history")).unwrap();
    project.saga(&["accept", "--saga", "two"]);
    project.saga(&["accept", "--saga", "two"]);

    assert!(failed.text.contains("warning: cannot write"), "{}", failed.text);
    let history = project.read(".saga/history/two.log");
    let (run, rest) = history.lines().next().unwrap().split_once(' ').unwrap();
    let (seq, rest) = rest.split_once(' ').unwrap();
    assert_eq!((run, seq, rest.split_once(' ').unwrap().1), (run_id(&project, "two").as_str(), "1", "Step 1 passed: Write the first"));
  }

  #[test]
  fn a_history_that_cannot_be_read_keeps_its_lines_and_the_event_for_the_next_command() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "two"]);
    assert_eq!(project.advance(&[]).code, 0);
    let log = project.root.join(".saga/history/two.log");
    let before = fs::read(&log).unwrap();
    assert!(Command::new("chmod").arg("200").arg(&log).status().unwrap().success());

    let advanced = project.advance(&[]);
    assert!(Command::new("chmod").arg("644").arg(&log).status().unwrap().success());
    project.saga(&["current"]);

    assert_eq!(advanced.code, 0, "{}", advanced.text);
    assert!(fs::read(&log).unwrap().starts_with(&before));
    assert_eq!(events(&project, "two"), vec!["Step 1 passed: Write the first", "Step 2 passed: Write the second", "Saga complete"]);
  }

  #[test]
  fn a_history_line_cut_off_inside_a_character_is_dropped_before_the_next_append() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);
    assert_eq!(project.advance(&[]).code, 2);
    project.write("second.txt", "");
    let mut cut = fs::read(project.root.join(".saga/history/two.log")).unwrap();
    cut.extend(format!("{} 3 17 Step 2 passed: caf", run_id(&project, "two")).bytes());
    cut.push(0xc3);
    fs::write(project.root.join(".saga/history/two.log"), cut).unwrap();

    assert_eq!(project.advance(&[]).code, 0);

    assert_eq!(
      events(&project, "two"),
      vec!["Step 1 passed: Write the first", "Check failed on step 2: second.txt is not a file", "Step 2 passed: Write the second", "Saga complete"]
    );
  }

  #[test]
  fn a_history_line_cut_off_partway_is_dropped_before_the_next_append() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);
    assert_eq!(project.advance(&[]).code, 2);
    project.write("second.txt", "");
    let whole = project.read(".saga/history/two.log");
    project.write(".saga/history/two.log", &format!("{}{} 3 17", whole, run_id(&project, "two")));

    assert_eq!(project.advance(&[]).code, 0);

    assert_eq!(
      events(&project, "two"),
      vec!["Step 1 passed: Write the first", "Check failed on step 2: second.txt is not a file", "Step 2 passed: Write the second", "Saga complete"]
    );
  }

  fn run_id(project: &Project, name: &str) -> String {
    let listing = project.saga(&["list"]).text;
    let line = listing.lines().find(|line| line.starts_with(&format!("{} ", name))).unwrap().to_string();
    String::from(line.rsplit_once(" run ").unwrap().1)
  }

  // Starts saga two and passes both its steps, leaving it complete.
  fn complete_two(project: &Project) {
    project.write("first.txt", "");
    project.write("second.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);
    project.advance(&[]);
  }

  #[test]
  fn drop_naming_the_run_before_a_restart_exits_2_changing_nothing() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    complete_two(&project);
    let old = run_id(&project, "two");
    complete_two(&project);
    let state = project.read(".saga/state/two.toml");
    let history = project.read(".saga/history/two.log");

    let run = project.saga(&["drop", "--reason", "done with it", "--run", &old, "two"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains(&format!("two was restarted since run {}; it acts on no other run", old)), "{}", run.text);
    assert_eq!(project.read(".saga/state/two.toml"), state);
    assert_eq!(project.read(".saga/history/two.log"), history);
  }

  #[test]
  fn drop_naming_the_saga_with_the_saga_flag_and_the_run_before_a_restart_exits_2_changing_nothing() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    complete_two(&project);
    let old = run_id(&project, "two");
    complete_two(&project);
    let state = project.read(".saga/state/two.toml");

    let run = project.saga(&["drop", "--saga", "two", "--reason", "done with it", "--run", &old]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains(&format!("two was restarted since run {}; it acts on no other run", old)), "{}", run.text);
    assert_eq!(project.read(".saga/state/two.toml"), state);
    assert!(project.requests().iter().all(|request| !request.toml.contains("kind = \"drop")), "{:?}", project.requests());
  }

  #[test]
  fn drop_naming_the_saga_with_the_saga_flag_and_the_current_run_drops_it() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    complete_two(&project);

    let run = project.saga(&["drop", "--saga", "two", "--reason", "done with it", "--run", &run_id(&project, "two")]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!project.root.join(".saga/state/two.toml").exists());
  }

  #[test]
  fn drop_naming_the_current_run_drops_it() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    complete_two(&project);

    let run = project.saga(&["drop", "--reason", "done with it", "--run", &run_id(&project, "two"), "two"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!project.root.join(".saga/state/two.toml").exists());
  }

  #[test]
  fn an_accept_request_from_before_a_restart_exits_2_changing_nothing() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);
    project.write("sagas/two.toml", &TWO_FILES.replacen("goal = \"", "goal = \"Now ", 1));
    project.saga(&["status"]);
    let old = project.accept_request();
    project.write("sagas/two.toml", TWO_FILES);
    project.saga(&["start", "--force", "two"]);
    project.advance(&[]);
    project.write("sagas/two.toml", &TWO_FILES.replacen("goal = \"", "goal = \"Now ", 1));
    let state = project.read(".saga/state/two.toml");
    let history = project.read(".saga/history/two.log");

    let run = project.decide(&old, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/two.toml"), state);
    assert_eq!(project.read(".saga/history/two.log"), history);
  }

  #[test]
  fn accepting_the_current_runs_request_records_the_new_pins() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.write("first.txt", "");
    project.saga(&["start", "two"]);
    project.advance(&[]);
    project.write("sagas/two.toml", &TWO_FILES.replacen("goal = \"", "goal = \"Now ", 1));

    let run = project.accept_yes(&["--saga", "two"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("accepted 1. Now Write the first"), "{}", run.text);
    assert!(project.saga(&["accept", "--saga", "two"]).text.starts_with("nothing to accept"));
  }

  #[test]
  fn list_ends_each_line_with_its_runs_id_which_a_restart_changes() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.saga(&["start", "two"]);
    let first = run_id(&project, "two");

    project.saga(&["current"]);
    let same = run_id(&project, "two");
    project.saga(&["start", "--force", "two"]);

    assert_eq!(same, first);
    assert_ne!(run_id(&project, "two"), first);
  }

  fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
  }

  fn times(project: &Project, name: &str) -> Vec<u64> {
    let text = fs::read_to_string(project.root.join(format!(".saga/history/{}.log", name))).unwrap();
    text.lines().map(|line| line.split(' ').nth(2).unwrap().parse().unwrap()).collect()
  }

  #[test]
  fn each_event_is_stamped_with_when_its_command_ran() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.saga(&["start", "two"]);
    project.write("first.txt", "");

    let before_first = now_ms();
    project.advance(&[]);
    let after_first = now_ms();
    project.write("second.txt", "");
    std::thread::sleep(std::time::Duration::from_millis(20));
    let before_second = now_ms();
    project.advance(&[]);
    let after_second = now_ms();

    let stamped = times(&project, "two");
    assert!((before_first..=after_first).contains(&stamped[0]), "{:?}", stamped);
    assert!((before_first..=after_first).contains(&stamped[1]), "{:?}", stamped);
    assert!((before_second..=after_second).contains(&stamped[2]), "{:?}", stamped);
    assert!((before_second..=after_second).contains(&stamped[3]), "{:?}", stamped);
  }

  #[test]
  fn a_first_start_writes_no_event() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);

    project.saga(&["start", "two"]);

    assert!(events(&project, "two").is_empty());
  }

  #[test]
  fn advance_writes_the_step_it_passes() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.saga(&["start", "two"]);
    project.write("first.txt", "");

    project.advance(&[]);

    assert_eq!(events(&project, "two"), vec!["Step 1 passed: Write the first", "Check failed on step 2: second.txt is not a file"]);
  }

  #[test]
  fn a_failed_check_writes_its_failure_alone() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.saga(&["start", "two"]);

    project.advance(&[]);
    project.saga(&["current"]);
    project.saga(&["status"]);

    assert_eq!(events(&project, "two"), vec!["Check failed on step 1: first.txt is not a file"]);
  }

  #[test]
  fn the_advance_completing_a_saga_writes_complete_right_after_its_pass() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.saga(&["start", "two"]);
    project.write("first.txt", "");
    project.write("second.txt", "");

    project.advance(&[]);
    project.advance(&[]);

    assert_eq!(events(&project, "two"), vec!["Step 1 passed: Write the first", "Step 2 passed: Write the second", "Saga complete"]);
  }

  #[test]
  fn a_review_reject_writes_its_findings_with_a_newline_as_a_space() {
    let project = Project::new();
    project.write("sagas/review.toml", REVIEW);
    project.saga(&["start", "review"]);

    project.review(&format!("reject\n{}", "too vague\nand long"));

    assert_eq!(passes(&project, "review"), vec!["Review rejected on step 1: too vague and long"]);
  }

  #[test]
  fn a_held_step_writes_held_and_its_clean_verdict_writes_the_pass_then_complete() {
    let project = Project::new();
    project.write("sagas/shown.toml", BY_USER);
    project.saga(&["start", "shown"]);

    project.advance(&[]);
    let held = events(&project, "shown");
    project.decide(&project.held_request(), "accept");

    assert_eq!(held, vec!["Step 1 held: Show the user"]);
    assert_eq!(events(&project, "shown"), vec!["Step 1 held: Show the user", "Step 1 passed: Show the user", "Saga complete"]);
  }

  #[test]
  fn a_dirty_verdict_on_a_held_step_writes_its_reason() {
    let project = Project::new();
    project.write("sagas/shown.toml", BY_USER);
    project.saga(&["start", "shown"]);
    project.advance(&[]);

    project.decide(&project.held_request(), "reject");

    assert_eq!(events(&project, "shown").last().unwrap(), "Sign-off rejected on step 1: by the user");
  }

  #[test]
  fn advance_on_a_held_step_writes_the_pass() {
    let project = Project::new();
    project.write("sagas/shown.toml", FILE_THEN_FILE);
    project.saga(&["start", "shown"]);
    for _ in 0..HOLD_AFTER {
      project.advance(&[]);
    }
    project.write("done.txt", "");

    project.decide(&project.held_request(), "accept");

    let failed = std::iter::repeat_n("Check failed on step 1: done.txt is not a file", HOLD_AFTER);
    assert_eq!(events(&project, "shown"), failed.chain(["Step 1 held: Write it", "Step 1 passed: Write it"]).collect::<Vec<_>>());
  }

  #[test]
  fn start_force_over_a_running_saga_writes_a_restart() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    project.saga(&["start", "two"]);

    project.saga(&["start", "--force", "two"]);

    assert_eq!(events(&project, "two"), vec!["Saga restarted: two"]);
  }

  #[test]
  fn a_plain_start_over_a_complete_saga_writes_a_restart() {
    let project = Project::new();
    project.write("sagas/review.toml", REVIEW);
    project.saga(&["start", "review"]);
    project.review("approve");

    let run = project.saga(&["start", "review"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(passes(&project, "review"), vec!["Step 1 passed: Review it", "Saga complete", "Saga restarted: review"]);
  }

  #[test]
  fn a_saga_reopened_on_reading_writes_no_event() {
    let project = Project::new();
    project.write("sagas/review.toml", REVIEW);
    project.saga(&["start", "review"]);
    project.review("approve");
    project.write("sagas/review.toml", &format!("{}\n[[step]]\ngoal = \"Review again\"\ncheck = {{ gate = \"agent_review\" }}\n", REVIEW));

    project.saga(&["current"]);
    project.saga(&["status"]);

    assert_eq!(passes(&project, "review"), vec!["Step 1 passed: Review it", "Saga complete"]);
  }

  #[test]
  fn drop_removes_the_history_so_a_new_start_begins_with_none() {
    let project = Project::new();
    project.write("sagas/review.toml", REVIEW);
    project.saga(&["start", "review"]);
    project.review("reject\nno");

    project.drop_yes("review");
    project.saga(&["start", "review"]);

    assert!(!project.root.join(".saga/history/review.log").exists());
  }

  #[test]
  fn a_history_that_cannot_be_written_warns_once_and_keeps_the_outcome_and_state() {
    let working = Project::new();
    let broken = Project::new();
    for project in [&working, &broken] {
      project.write("sagas/two.toml", TWO_FILES);
      project.saga(&["start", "two"]);
      project.write("first.txt", "");
    }
    broken.write(".saga/history", "a file where a folder should be");

    let expected = working.command(&["go"]).output().unwrap();
    let got = broken.command(&["go"]).output().unwrap();

    assert_eq!(got.status.code(), expected.status.code());
    assert_eq!(got.stdout, expected.stdout);
    let stderr = String::from_utf8(got.stderr).unwrap();
    assert_eq!(stderr.lines().filter(|line| line.starts_with("warning: ")).count(), 1, "{}", stderr);
    assert_eq!(without_runs(&broken.saga(&["list"]).text), "two in progress\n");
    assert!(broken.saga(&["current"]).text.contains("goal: Write the second"));
  }
}

mod other_tools {
  use super::*;

  // Every file under `dir`, recursively.
  fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(next) = open.pop() {
      for entry in fs::read_dir(&next).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
          open.push(path);
        } else {
          found.push(path);
        }
      }
    }
    found
  }

  // Every spawn the CLI makes, each written out whole: `sh` running the command the user wrote, the reviewer, builder,
  // issues or a check's `run`, and saga's own two executables, so any other program or argument no longer matches.
  const SPAWNS: [&str; 4] = [
    "  let mut command = Command::new(\"sh\");\n  match start {\n    Start::Now => command.args([\"-c\", run]).stdin(Stdio::null()),\n    Start::Released => command.args([\"-c\", RELEASED_THEN.replace(\"{run}\", \"exec sh -c \\\"$1\\\"\").as_str(), \"sh\", run]).stdin(Stdio::piped()),\n    Start::ReleasedWithNoInput => command.args([\"-c\", RELEASED_THEN.replace(\"{run}\", \"exec sh -c \\\"$1\\\" < /dev/null\").as_str(), \"sh\", run]).stdin(Stdio::piped()),",
    "  let mut found = Vec::new();\n  if let Ok(executable) = std::env::current_exe() {\n    found.push(executable.with_file_name(\"saga-window\"));\n  }\n  found.push(PathBuf::from(\"saga-window\"));\n  for program in found {\n    if let Ok(status) = Command::new(program)",
    "    let Ok(program) = std::env::current_exe() else { return };\n    let _ = Command::new(program)",
    "  let mut command = std::process::Command::new(std::env::current_exe().context(\"cannot find saga's own executable\")?);",
  ];

  // Whether every spawn in `text` is one of SPAWNS, reaching `Command` under no other name.
  fn spawns_only_its_own(text: &str) -> bool {
    let known = SPAWNS.iter().map(|spawn| text.matches(spawn).count()).sum::<usize>();
    !text.contains("Command as") && text.matches("Command::new(").count() == known
  }

  #[test]
  fn a_spawn_of_a_program_saga_chose_is_found() {
    let [sh, window, decide, _] = SPAWNS;
    let mutated = [
      String::from("Command::new(\"curl\")"),
      String::from("let program = \"curl\";\nCommand::new(program)"),
      String::from("use std::process::Command as Run;"),
      sh.replace("Start::Now => command.args([\"-c\", run])", "Start::Now => command.args([\"curl\", run])"),
      sh.replace("\"sh\", run]).stdin(Stdio::piped()),\n    Start::ReleasedWithNoInput", "\"curl\", run]).stdin(Stdio::piped()),\n    Start::ReleasedWithNoInput"),
      window.replace("PathBuf::from(\"saga-window\")", "PathBuf::from(\"curl\")"),
      decide.replace("    let _ = Command::new(program)", "    let program = \"curl\";\n    let _ = Command::new(program)"),
    ];
    for text in &mutated {
      assert!(!spawns_only_its_own(text), "{}", text);
    }
    assert!(spawns_only_its_own(&SPAWNS.join("\n")));
  }

  #[test]
  fn a_window_found_nowhere_names_the_command_that_installs_it() {
    let project = Project::new();
    let alone = project.root.join("alone");
    fs::create_dir_all(&alone).unwrap();
    let saga = alone.join("saga");
    if fs::hard_link(env!("CARGO_BIN_EXE_saga"), &saga).is_err() {
      fs::copy(env!("CARGO_BIN_EXE_saga"), &saga).unwrap();
    }

    let mut tries = 0;
    let output = loop {
      tries += 1;
      match Command::new(&saga).arg("window").current_dir(&project.root).env("PATH", &alone).output() {
        Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 100 => std::thread::sleep(std::time::Duration::from_millis(20)),
        ran => break ran.unwrap(),
      }
    };

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "saga: saga-window not found; install it with cargo install --path crates/saga_window\n");
  }

  #[test]
  fn the_cli_spawns_only_sh_itself_and_its_window() {
    for path in files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
      let text = fs::read_to_string(&path).unwrap();

      assert!(spawns_only_its_own(&text), "{}", path.display());
    }
  }

  #[test]
  fn the_cli_and_its_readme_name_no_other_tool() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut read = files(&root.join("crates/saga/src"));
    read.push(root.join("README.md"));

    for path in read {
      let text = fs::read_to_string(&path).unwrap().to_lowercase();
      assert!(!text.contains("acpx"), "{} names acpx", path.display());
    }
  }
}

mod init {
  use super::*;

  const PROMPT: &str = "agent review command (the reviewer a run hands each review step to, a project or global script such as the saga-library repository's scripts/review): ";
  const UNSET_HINT: &str = "hint: set saga.hooks.review in .saga/config.toml or the global config before a run reaches a review";

  fn init_answering(project: &Project, answer: &str) -> Run {
    let mut child = project.command(&["init"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(answer.as_bytes());
    Run::from(child.wait_with_output().unwrap())
  }

  fn local_config(project: &Project) -> toml::Table {
    toml::from_str(&project.read(".saga/config.toml")).unwrap()
  }

  #[test]
  fn init_writes_no_chapter_saga_score_or_script() {
    let project = Project::new();
    for folder in ["chapters", "sagas", "scores"] {
      let _ = fs::remove_dir_all(project.root.join(folder));
    }
    let _ = fs::remove_file(project.root.join("scripts/check"));

    let run = project.saga(&["init"]);

    assert_eq!(run.code, 0, "{}", run.text);
    for path in ["chapters", "sagas", "scores", "scripts/check"] {
      assert!(!project.root.join(path).exists(), "{}: {}", path, run.text);
    }
    assert!(!run.text.contains("wrote chapters/") && !run.text.contains("kept chapters/"), "{}", run.text);
  }

  #[test]
  fn init_exits_2_naming_a_config_it_cannot_write() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new();
    fs::remove_file(project.root.join(".saga/config.toml")).unwrap();
    let folder = project.root.join(".saga");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();

    let run = init_answering(&project, "codex exec -\n");

    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("cannot write .saga/config.toml"), "{}", run.text);
  }

  #[test]
  fn init_asks_for_the_agent_review_and_writes_it_into_a_new_local_config() {
    let project = Project::new();
    fs::remove_file(project.root.join(".saga/config.toml")).unwrap();

    let run = init_answering(&project, "codex exec -\n");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains(PROMPT), "{}", run.text);
    assert!(run.text.contains("wrote .saga/config.toml\n"), "{}", run.text);
    assert_eq!(local_config(&project)["saga"]["hooks"]["review"].as_str(), Some("codex exec -"));
  }

  #[test]
  fn init_keeps_every_other_key_of_the_local_config_it_writes_into() {
    let project = Project::new();
    project.write(".saga/config.toml", "[saga]\nround_cap = 7\n\n[saga-window]\nsound = false\n");

    init_answering(&project, "codex exec -\n");

    let config = local_config(&project);
    assert_eq!(config["saga"]["round_cap"].as_integer(), Some(7));
    assert_eq!(config["saga-window"]["sound"].as_bool(), Some(false));
    assert_eq!(config["saga"]["hooks"]["review"].as_str(), Some("codex exec -"));
  }

  #[test]
  fn an_empty_answer_writes_nothing_and_prints_the_hint() {
    let project = Project::new();
    fs::remove_file(project.root.join(".saga/config.toml")).unwrap();

    let run = init_answering(&project, "\n");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains(UNSET_HINT), "{}", run.text);
    assert!(!project.root.join(".saga/config.toml").exists());
  }

  #[test]
  fn standard_input_at_its_end_writes_nothing_and_prints_the_hint() {
    let project = Project::new();
    fs::remove_file(project.root.join(".saga/config.toml")).unwrap();

    let run = init_answering(&project, "");

    assert!(run.text.contains(UNSET_HINT), "{}", run.text);
    assert!(!project.root.join(".saga/config.toml").exists());
  }

  #[test]
  fn a_set_agent_review_is_kept_without_asking() {
    let project = Project::new();

    let run = init_answering(&project, "other -\n");

    assert!(!run.text.contains(PROMPT), "{}", run.text);
    assert!(run.text.contains("kept the saga config\n"), "{}", run.text);
  }

  #[test]
  fn an_agent_review_set_only_in_the_global_config_is_kept_without_asking() {
    let project = Project::new();
    fs::remove_file(project.root.join(".saga/config.toml")).unwrap();
    project.write("config-home/saga/scripts/review", "#!/bin/sh\n");
    project.write("config-home/saga/config.toml", "[saga]\nhooks.review = \"sh scripts/review\"\n");

    let run = init_answering(&project, "other -\n");

    assert!(run.text.contains("kept the saga config\n"), "{}", run.text);
    assert!(!project.root.join(".saga/config.toml").exists());
  }

  #[test]
  fn a_whitespace_agent_review_is_asked_for_and_replaced() {
    let project = Project::new();
    project.write(".saga/config.toml", "[saga]\nhooks.review = \"  \"\n");

    let run = init_answering(&project, "codex exec -\n");

    assert!(run.text.contains(PROMPT), "{}", run.text);
    assert_eq!(local_config(&project)["saga"]["hooks"]["review"].as_str(), Some("codex exec -"));
  }

  #[test]
  fn an_unreadable_config_exits_2_and_changes_nothing() {
    let project = Project::new();
    project.write(".saga/config.toml", "[saga\n");

    let run = init_answering(&project, "codex exec -\n");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("cannot read "), "{}", run.text);
    assert_eq!(project.read(".saga/config.toml"), "[saga\n");
  }

  #[test]
  fn init_needs_no_started_saga_and_writes_no_state() {
    let project = Project::new();

    let run = project.saga(&["init"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!project.root.join(".saga/state").exists());
  }

  #[test]
  fn init_given_an_argument_exits_2_with_the_usage() {
    let project = Project::new();

    let run = project.saga(&["init", "plan"]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("usage"), "{}", run.text);
    assert!(!project.root.join("chapters/plan.toml").exists());
  }

  #[test]
  fn init_given_an_argument_answers_with_the_usage_before_reading_any_state() {
    let project = Project::new();
    project.write(".saga/state.toml", "not a state");

    let run = project.saga(&["init", "plan"]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("usage"), "{}", run.text);
    assert_eq!(project.read(".saga/state.toml"), "not a state");
  }
}

mod output_gates {
  use super::*;

  #[test]
  fn output_equal_to_the_named_value_passes() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "echo 0", output = "0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.says_complete());
  }

  #[test]
  fn output_differing_from_the_named_value_fails_printing_both() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "echo 3", output = "0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("expected output 0, got 3"), "{}", run.text);
  }

  #[test]
  fn trailing_whitespace_in_the_output_is_ignored() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "printf '0 \\n\\n'", output = "0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn matching_output_with_the_wrong_exit_status_fails() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "echo 0; exit 1", output = "0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn a_wrong_exit_status_still_shows_the_expected_and_actual_output() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "echo 3; exit 1", output = "0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("expected output 0, got 3"), "{}", run.text);
  }

  #[test]
  fn moving_output_to_a_neighbouring_worked_step_refuses_the_saga() {
    let project = Project::new();
    let before =
      "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"First\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n\n[[step]]\ngoal = \"Original B\"\ncheck = { gate = \"command_succeed\", run = \"command\", output = \"pass\" }\n";
    let after =
      "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"First\"\ncheck = { gate = \"command_succeed\", run = \"true\", output = \"Original B\" }\n\n[[step]]\ngoal = \"command\"\ncheck = { gate = \"command_succeed\", run = \"pass\" }\n";
    project.write("chapters/inner.toml", before);
    let outer = "version = 1\nname = \"Outer\"\n\n[[step]]\nsaga = \"inner\"\n\n[[step]]\ngoal = \"Last\"\ncheck = { gate = \"agent_review\" }\n";
    project.write("sagas/outer.toml", outer);
    project.saga(&["start", "outer"]);
    project.advance(&[]);
    project.write("chapters/inner.toml", after);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn matching_output_from_a_negated_failing_run_passes() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "! (echo 0; exit 1)", output = "0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_gated_command_s_output_stays_out_of_the_terminal_on_a_pass() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "echo gated-marker", output = "gated-marker" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!run.text.contains("gated-marker"), "{}", run.text);
  }

  #[test]
  fn a_mismatch_shows_every_line_of_the_actual_output() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "printf 'a\\nb\\n'", output = "a" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("expected output a, got a\nb"), "{}", run.text);
  }

  #[test]
  fn leading_whitespace_in_the_output_is_kept_and_shown() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "printf ' 0'", output = "0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("expected output 0, got  0"), "{}", run.text);
  }

  #[test]
  fn differing_output_from_a_negated_failing_run_fails() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "! (echo 3; exit 1)", output = "0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("expected output 0, got 3"), "{}", run.text);
  }

  #[test]
  fn matching_output_from_a_negated_passing_run_fails() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "! (echo 0)", output = "0" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
  }

  #[test]
  fn output_on_a_verdict_check_makes_the_saga_invalid() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "agent_review", output = "0" }"#));

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn output_on_a_file_check_makes_the_saga_invalid() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_exists", path = "x", output = "0" }"#));

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }
}

mod sections_gates {
  use super::*;

  const DOC: &str = r###"{ gate = "file_sections", path = "doc.md", sections = ["## Install", "## Usage"] }"###;

  fn started(check: &str) -> Project {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(check));
    project.saga(&["start", "one"]);
    project
  }

  #[test]
  fn a_file_holding_every_heading_passes() {
    let project = started(DOC);
    project.write("doc.md", "## Doc\n\n## Install\n\nRun it.\n\n## Usage\n\nUse it.\n");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.says_complete());
  }

  #[test]
  fn a_missing_heading_fails_naming_each_one_in_list_order() {
    let project = started(DOC);
    project.write("doc.md", "## Doc\n");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("stop: check failed: doc.md lacks ## Install, ## Usage"), "{}", run.text);
  }

  #[test]
  fn a_line_that_only_mentions_a_heading_does_not_count() {
    let project = started(DOC);
    project.write("doc.md", "## Install\n\nSee ## Usage below.\n");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("stop: check failed: doc.md lacks ## Usage"), "{}", run.text);
  }

  #[test]
  fn trailing_whitespace_after_a_heading_is_ignored() {
    let project = started(DOC);
    project.write("doc.md", "## Install  \n## Usage\t\n");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_missing_file_fails_saying_it_does_not_exist() {
    let project = started(DOC);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("stop: check failed: doc.md does not exist"), "{}", run.text);
  }

  #[test]
  fn a_fifo_at_the_path_fails_at_once_as_no_file() {
    let project = started(DOC);
    assert!(Command::new("mkfifo").arg(project.root.join("doc.md")).status().unwrap().success());
    let mut advance = project.spawn(&["go"]);

    let finished = wait_until(|| advance.try_wait().unwrap().is_some());
    if !finished {
      advance.kill().unwrap();
    }

    assert!(finished, "advance blocked reading a fifo");
    let run = Run::from(advance.wait_with_output().unwrap());
    assert!(run.text.contains("stop: check failed: doc.md does not exist"), "{}", run.text);
  }

  #[test]
  fn an_empty_section_list_refuses_the_saga() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r###"{ gate = "file_sections", path = "doc.md", sections = [] }"###));

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("sections in ") && run.text.contains(" must list at least one heading"), "{}", run.text);
  }

  #[test]
  fn a_blank_section_refuses_the_saga_naming_its_place() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r###"{ gate = "file_sections", path = "doc.md", sections = ["## Install", " "] }"###));

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("section 2 in ") && run.text.contains(" must be one nonblank line"), "{}", run.text);
  }

  #[test]
  fn a_section_holding_a_newline_refuses_the_saga() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r###"{ gate = "file_sections", path = "doc.md", sections = ["## Install\n## Usage"] }"###));

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("section 1 in ") && run.text.contains(" must be one nonblank line"), "{}", run.text);
  }

  #[test]
  fn sections_on_another_gate_refuses_the_saga() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r###"{ gate = "file_exists", path = "doc.md", sections = ["## Install"] }"###));

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn the_check_line_names_the_file_and_its_section_count() {
    let project = started(DOC);

    let run = project.saga(&["current"]);

    assert!(run.text.contains("check: `doc.md` must hold 2 sections\n"), "{}", run.text);
  }

  #[test]
  fn marks_name_the_gate_file_sections() {
    let project = started(DOC);

    let run = project.saga(&["status", "--marks"]);

    assert_eq!(run.text, "one 1 file_sections\n");
  }

  #[test]
  fn lint_warns_that_headings_alone_pass() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(DOC));

    let run = project.saga(&["lint", "one"]);

    assert_eq!(run.code, 1, "{}", run.text);
    let warning = "warning: step 1: headings alone in doc.md pass; review what each section says, such as an agent_review step after it";
    assert!(run.text.contains(warning), "{}", run.text);
  }

  #[test]
  fn editing_a_passed_steps_path_needs_the_users_accept() {
    let project = Project::new();
    let two = format!("{}\n[[step]]\ngoal = \"Then\"\ncheck = {{ gate = \"file_exists\", path = \"then.txt\" }}\n", one_step(DOC));
    project.write("sagas/one.toml", &two);
    project.saga(&["start", "one"]);
    project.write("doc.md", "## Install\n## Usage\n");
    assert_eq!(project.advance(&[]).code, 2);
    project.write("sagas/one.toml", &two.replace(r##""doc.md""##, r##""other.md""##));

    let run = project.saga(&["accept"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert!(run.text.contains("changed 1. Pass the check"), "{}", run.text);
  }

  #[test]
  fn editing_a_passed_steps_sections_needs_the_users_accept() {
    let project = Project::new();
    let two = format!("{}\n[[step]]\ngoal = \"Then\"\ncheck = {{ gate = \"file_exists\", path = \"then.txt\" }}\n", one_step(DOC));
    project.write("sagas/one.toml", &two);
    project.saga(&["start", "one"]);
    project.write("doc.md", "## Install\n## Usage\n");
    assert_eq!(project.advance(&[]).code, 2);
    project.write("sagas/one.toml", &two.replace(r###""## Usage""###, r###""## Use""###));

    let run = project.saga(&["accept"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert!(run.text.contains("changed 1. Pass the check"), "{}", run.text);
  }
}

mod check_folders {
  use super::*;

  fn started(check: &str) -> Project {
    let project = Project::new();
    fs::create_dir(project.root.join("other")).unwrap();
    project.write("sagas/one.toml", &one_step(check));
    let run = project.saga(&["start", "one"]);
    assert_eq!(run.code, 0, "{}", run.text);
    project
  }

  #[test]
  fn a_command_check_runs_in_its_folder() {
    let project = started(r#"{ gate = "command_succeed", run = "test -f marker", cwd = "other" }"#);
    project.write("other/marker", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn an_absolute_folder_is_taken_as_written() {
    let project = Project::new();
    fs::create_dir(project.root.join("other")).unwrap();
    let check = format!(r#"{{ gate = "command_succeed", run = "test -f marker", cwd = "{}" }}"#, project.root.join("other").display());
    project.write("sagas/one.toml", &one_step(&check));
    project.saga(&["start", "one"]);
    project.write("other/marker", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_folder_outside_the_project_is_checked() {
    let project = Project::new();
    let sibling = PathBuf::from(format!("{}-sibling", project.root.display()));
    fs::create_dir_all(&sibling).unwrap();
    fs::write(sibling.join("marker"), "").unwrap();
    let check = format!(r#"{{ gate = "command_succeed", run = "test -f marker", cwd = "{}" }}"#, sibling.display());
    project.write("sagas/one.toml", &one_step(&check));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);
    fs::remove_dir_all(&sibling).unwrap();

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_builders_check_runs_in_its_folder() {
    let project = Project::new();
    fs::create_dir(project.root.join("other")).unwrap();
    let config = serde_json::json!({ "saga": { "hooks": { "review": reviewer_script(&project, "cat > /dev/null"), "build": "touch other/marker; cat > /dev/null" } } });
    project.write_config(&config.to_string());
    project.write("sagas/one.toml", &one_step(r#"{ gate = "agent_build", run = "test -f marker", cwd = "other" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn the_checkpoint_stays_an_absolute_path_in_the_folder() {
    let project = started(r#"{ gate = "command_succeed", run = "test -f \"$SAGA_STATE\"", cwd = "other" }"#);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_file_exists_check_reads_its_path_from_the_folder() {
    let project = started(r#"{ gate = "file_exists", path = "done.txt", cwd = "other" }"#);
    project.write("done.txt", "");

    assert_eq!(project.advance(&[]).code, 2);
    project.write("other/done.txt", "");
    assert_eq!(project.advance(&[]).code, 0);
  }

  #[test]
  fn a_sections_check_reads_its_path_from_the_folder() {
    let project = started(r###"{ gate = "file_sections", path = "doc.md", sections = ["## Install"], cwd = "other" }"###);
    project.write("other/doc.md", "## Install\n");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_file_written_in_the_folder_during_the_step_passes_file_updated() {
    let project = started(r#"{ gate = "file_updated", path = "notes.md", cwd = "other" }"#);
    std::thread::sleep(std::time::Duration::from_millis(20));
    project.write("other/notes.md", "written");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_file_in_the_folder_last_written_before_the_step_fails_file_updated() {
    let project = Project::new();
    project.write("other/notes.md", "old");
    assert!(Command::new("touch").args(["-d", "2000-01-01", "other/notes.md"]).current_dir(&project.root).status().unwrap().success());
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_updated", path = "notes.md", cwd = "other" }"#));
    project.saga(&["start", "one"]);

    assert_eq!(project.advance(&[]).code, 2);
  }

  #[test]
  fn the_check_line_ends_with_the_folder() {
    let project = started(r#"{ gate = "command_succeed", run = "cargo test", cwd = "other" }"#);

    let run = project.saga(&["current"]);

    assert!(run.text.contains("check: command `cargo test` must pass in other\n"), "{}", run.text);
  }

  #[test]
  fn the_log_names_the_command_alone() {
    let project = started(r#"{ gate = "command_succeed", run = "true", cwd = "other" }"#);
    project.advance(&[]);

    let run = project.saga(&["status", "--saga", "one", "--agent-output"]);

    assert!(run.text.lines().any(|line| line == "tool: true"), "{}", run.text);
  }

  #[test]
  fn a_missing_folder_fails_the_check_and_runs_nothing() {
    let project = started(r#"{ gate = "command_succeed", run = "touch ran", cwd = "nowhere" }"#);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("stop: check failed: working folder nowhere does not exist"), "{}", run.text);
    assert!(!project.root.join("ran").exists() && !project.root.join("nowhere").exists());
  }

  #[test]
  fn a_missing_folder_runs_no_builder() {
    let project = Project::new();
    let config = serde_json::json!({ "saga": { "hooks": { "review": reviewer_script(&project, "cat > /dev/null"), "build": "touch built; cat > /dev/null" } } });
    project.write_config(&config.to_string());
    project.write("sagas/one.toml", &one_step(r#"{ gate = "agent_build", run = "true", cwd = "nowhere" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("stop: check failed: working folder nowhere does not exist"), "{}", run.text);
    assert!(!project.root.join("built").exists());
  }

  #[test]
  fn a_blank_folder_refuses_the_saga() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "true", cwd = " " }"#));

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("cwd in ") && run.text.contains(" must name a folder"), "{}", run.text);
  }

  #[test]
  fn a_folder_on_a_review_refuses_the_saga() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "agent_review", cwd = "other" }"#));

    let run = project.saga(&["start", "one"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn pointing_a_passed_step_at_another_folder_needs_the_users_accept() {
    let project = Project::new();
    fs::create_dir(project.root.join("other")).unwrap();
    let two = format!(
      "{}\n[[step]]\ngoal = \"Then\"\ncheck = {{ gate = \"file_exists\", path = \"then.txt\" }}\n",
      one_step(r#"{ gate = "command_succeed", run = "true", cwd = "other" }"#)
    );
    project.write("sagas/one.toml", &two);
    project.saga(&["start", "one"]);
    assert_eq!(project.advance(&[]).code, 2);
    project.write("sagas/one.toml", &two.replace(r#"cwd = "other""#, r#"cwd = ".""#));

    let run = project.saga(&["accept"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert!(run.text.contains("changed 1. Pass the check"), "{}", run.text);
  }
}

mod fingerprints {
  use super::*;

  const RUN: &str =
    "version = 1\nname = \"Run\"\n\n[[step]]\ngoal = \"Write the step file\"\ncheck = { gate = \"file_exists\", path = \"step.txt\" }\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n";

  // Starts `run` and passes its first step, so that step is work already done.
  fn passed_step(project: &Project) {
    project.write("sagas/run.toml", RUN);
    project.write("step.txt", "");
    project.saga(&["start", "run"]);
    project.advance(&[]);
  }

  fn improved(project: &Project) {
    project.write("sagas/run.toml", &RUN.replace("Write the step file", "Write the step file with its header"));
  }

  #[test]
  fn accept_yes_without_a_key_exits_2_and_records_nothing() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);

    let run = project.saga(&["accept", "--yes"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: usage: "), "{}", run.text);
    assert_eq!(project.saga(&["current"]).code, 2);
  }

  #[test]
  fn the_preview_writes_an_accept_key_that_accept_yes_takes() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);
    assert_eq!(project.saga(&["accept"]).code, 1);
    let key = project.accept_request();

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("accepted 1. Write the step file with its header"), "{}", run.text);
    assert_eq!(project.saga(&["current"]).code, 0);
  }

  #[test]
  fn a_key_for_an_earlier_change_is_refused_as_stale() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);
    project.saga(&["accept"]);
    let key = project.accept_request();
    project.write("sagas/run.toml", &RUN.replace("Write the step file", "Write the step file again"));
    let state = project.read(".saga/state/run.toml");

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/run.toml"), state);
    let fresh = project.accept_request();
    assert_ne!(fresh, key);
    assert_eq!(project.decide(&fresh, "accept").code, 0);
  }

  #[test]
  fn a_used_key_is_spent() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);
    project.saga(&["accept"]);
    let key = project.accept_request();
    assert_eq!(project.decide(&key, "accept").code, 0);
    project.write("sagas/run.toml", &RUN.replace("Write the step file", "Write the step file again"));

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn a_key_from_before_a_restart_is_refused() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);
    project.saga(&["accept"]);
    let key = project.accept_request();
    project.decide(&key, "accept");
    project.saga(&["start", "--force", "run"]);
    project.advance(&[]);
    project.write("sagas/run.toml", RUN);

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn a_changed_tools_config_stops_advance_until_accepted() {
    let project = Project::new();
    passed_step(&project);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("the saga config changed since saga start: the user accepts it in the window"), "{}", run.text);
    let preview = project.saga(&["accept"]);
    assert_eq!(preview.code, 1, "{}", preview.text);
    assert!(preview.text.contains("changed config: saga.hooks.review\nwas: sh scripts/review\nnow: sh other\n"), "{}", preview.text);
    assert!(!preview.text.contains("changed 1."), "{}", preview.text);
    let accepted = project.decide(&project.accept_request(), "accept");
    assert_eq!(accepted.code, 0, "{}", accepted.text);
    assert!(accepted.text.contains("accepted config"), "{}", accepted.text);
    project.write("last.txt", "");
    assert_eq!(project.advance(&[]).code, 0);
  }

  #[test]
  fn one_accept_of_a_changed_tools_config_records_it_for_every_saga_it_changed() {
    let project = Project::new();
    passed_step(&project);
    project.write("sagas/twin.toml", RUN);
    project.saga(&["start", "twin"]);
    project.advance(&["--saga", "twin"]);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");

    assert_eq!(project.advance(&["--saga", "run"]).code, 2);
    assert_eq!(project.advance(&["--saga", "twin"]).code, 2);
    let accepts: Vec<Request> = project.requests().into_iter().filter(|request| request.toml.contains("kind = \"accept\"")).collect();
    assert_eq!(accepts.len(), 1, "{:?}", accepts);
    assert!(accepts[0].toml.contains("detail = \"work already done changed outside saga; covers twin\""), "{}", accepts[0].toml);
    let accepted = project.decide(&accepts[0], "accept");

    assert_eq!(accepted.code, 0, "{}", accepted.text);
    project.write("last.txt", "");
    assert_eq!(project.advance(&["--saga", "run"]).code, 0);
    assert_eq!(project.advance(&["--saga", "twin"]).code, 0);
  }

  #[test]
  fn a_saga_a_shared_config_accept_covers_previews_the_config_change_as_its_own() {
    let project = Project::new();
    passed_step(&project);
    project.write("sagas/twin.toml", RUN);
    project.saga(&["start", "twin"]);
    project.advance(&["--saga", "twin"]);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    project.saga(&["accept", "--saga", "run"]);

    let preview = project.saga(&["accept", "--saga", "twin"]);

    assert_eq!(preview.code, 1, "{}", preview.text);
    assert!(preview.text.starts_with("changed config: saga.hooks.review\nwas: sh scripts/review\nnow: sh other\n"), "{}", preview.text);
  }

  #[test]
  fn a_shared_auto_accept_change_previews_on_every_saga_it_covers() {
    let project = Project::new();
    passed_step(&project);
    project.write("sagas/twin.toml", RUN);
    project.saga(&["start", "twin"]);
    project.advance(&["--saga", "twin"]);
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" } }, \"saga-window\": { \"auto_accept\": { \"saga:sign-off\": \"always\" } } }");
    project.saga(&["accept", "--saga", "run"]);

    let previews: Vec<Run> = ["run", "twin"].iter().map(|name| project.saga(&["accept", "--saga", name])).collect();

    for preview in previews {
      assert_eq!(preview.code, 1, "{}", preview.text);
      assert!(preview.text.starts_with("changed config: saga-window.auto_accept\n"), "{}", preview.text);
    }
  }

  #[test]
  fn sagas_begun_under_different_configs_share_one_accept_for_the_same_new_config() {
    let project = Project::new();
    passed_step(&project);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    project.write("sagas/twin.toml", RUN);
    project.saga(&["start", "twin"]);
    project.advance(&["--saga", "twin"]);
    project.write("third", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh third\" } } }");
    project.saga(&["accept", "--saga", "run"]);
    project.saga(&["accept", "--saga", "twin"]);

    let accepts: Vec<Request> = project.requests().into_iter().filter(|request| request.toml.contains("kind = \"accept\"")).collect();
    assert_eq!(accepts.len(), 1, "{:?}", accepts);
    let accepted = project.decide(&accepts[0], "accept");

    assert_eq!(accepted.code, 0, "{}", accepted.text);
    project.write("last.txt", "");
    assert_eq!(project.advance(&["--saga", "run"]).code, 0);
    assert_eq!(project.advance(&["--saga", "twin"]).code, 0);
  }

  #[test]
  fn a_shared_config_accept_records_the_config_in_a_saga_whose_steps_changed_too() {
    let project = Project::new();
    passed_step(&project);
    project.write("sagas/twin.toml", RUN);
    project.saga(&["start", "twin"]);
    project.advance(&["--saga", "twin"]);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    project.write("sagas/twin.toml", &RUN.replace("Write the step file", "Write the step file again"));
    project.saga(&["accept", "--saga", "run"]);
    project.saga(&["accept", "--saga", "twin"]);

    project.decide(&project.request("accept", "run:"), "accept");
    let left = project.saga(&["accept", "--saga", "twin"]);

    assert_eq!(left.code, 1, "{}", left.text);
    assert!(left.text.contains("changed 1. Write the step file again"), "{}", left.text);
    assert!(!left.text.contains("changed config"), "{}", left.text);
  }

  #[test]
  fn sagas_whose_steps_changed_too_share_one_config_accept_and_keep_their_step_edits() {
    let project = Project::new();
    passed_step(&project);
    project.write("sagas/twin.toml", RUN);
    project.saga(&["start", "twin"]);
    project.advance(&["--saga", "twin"]);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    improved(&project);
    project.write("sagas/twin.toml", &RUN.replace("Write the step file", "Write the step file again"));
    project.saga(&["accept", "--saga", "run"]);
    project.saga(&["accept", "--saga", "twin"]);

    let accepts: Vec<Request> = project.requests().into_iter().filter(|request| request.toml.contains("kind = \"accept\"")).collect();
    assert_eq!(accepts.len(), 1, "{:?}", accepts);
    project.decide(&accepts[0], "accept");
    let run = project.saga(&["accept", "--saga", "run"]);
    let twin = project.saga(&["accept", "--saga", "twin"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert!(run.text.contains("changed 1. Write the step file with its header"), "{}", run.text);
    assert!(!run.text.contains("changed config"), "{}", run.text);
    assert_eq!(twin.code, 1, "{}", twin.text);
    assert!(twin.text.contains("changed 1. Write the step file again"), "{}", twin.text);
    assert!(!twin.text.contains("changed config"), "{}", twin.text);
  }

  #[test]
  fn an_accept_covering_several_sagas_goes_stale_when_one_of_them_changes() {
    let project = Project::new();
    passed_step(&project);
    project.write("sagas/twin.toml", RUN);
    project.saga(&["start", "twin"]);
    project.advance(&["--saga", "twin"]);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    project.advance(&["--saga", "run"]);
    let shown = project.request("accept", "run:");
    project.write("sagas/twin.toml", &RUN.replace("Write the step file", "Write the step file again"));

    let pressed = project.decide(&shown, "accept");

    assert_eq!(pressed.code, 2, "{}", pressed.text);
    assert!(pressed.text.contains("stale"), "{}", pressed.text);
  }

  #[test]
  fn a_tools_config_changed_while_a_check_runs_cancels_it_counting_nothing() {
    let project = Project::new();
    project.write("edit.sh", "printf '[saga]\\nhooks.review = \"sh other\"\\n' > .saga/config.toml\n");
    project.write(
      "sagas/edit.toml",
      "version = 1\nname = \"Edit\"\n\n[[step]]\ngoal = \"Edit the config\"\ncheck = { gate = \"command_succeed\", run = \"sh edit.sh\" }\n",
    );
    project.saga(&["start", "edit"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("the saga config changed while the check ran"), "{}", run.text);
    assert!(!project.read(".saga/state/edit.toml").contains("failures"));
    let current = project.saga(&["current"]).text;
    assert!(current.contains("goal: Edit the config") && !current.contains("running: "), "{}", current);
  }

  #[test]
  fn a_tools_config_changed_while_a_review_runs_cancels_it_counting_nothing() {
    let project = Project::new();
    project.write("sagas/reviewed.toml", "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n");
    project.saga(&["start", "reviewed"]);
    project.write("scripts/other-review", "true\n");
    project.write(".during", "printf '[saga]\\nhooks.review = \"sh scripts/other-review\"\\n' > .saga/config.toml");

    let run = project.review("approve");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("cancelled: the saga config changed while the review ran"), "{}", run.text);
    assert!(!project.read(".saga/state/reviewed.toml").contains("failures"));
    let current = project.saga(&["current"]).text;
    assert!(current.contains("goal: Review it") && !current.contains("running: "), "{}", current);
  }

  #[test]
  fn a_tools_config_changed_while_a_slow_reviewer_runs_cancels_it_counting_nothing() {
    let project = Project::new();
    project.write("sagas/reviewed.toml", "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n");
    project.saga(&["start", "reviewed"]);
    project.write("scripts/other-review", "true\n");
    project.write(".during", "printf '[saga]\\nhooks.review = \"sh scripts/other-review\"\\n' > .saga/config.toml");
    project.write(".before-code", "sleep 1");

    let run = project.review("approve");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("cancelled: the saga config changed while the review ran"), "{}", run.text);
    assert!(!project.read(".saga/state/reviewed.toml").contains("failures"));
    let current = project.saga(&["current"]).text;
    assert!(current.contains("goal: Review it") && !current.contains("running: "), "{}", current);
  }

  #[test]
  fn a_state_edited_outside_saga_exits_2_naming_the_drop() {
    let project = Project::new();
    passed_step(&project);
    let state = project.read(".saga/state/run.toml");
    project.write(".saga/state/run.toml", &format!("{}\n# edited\n", state));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("state for run was changed outside saga: the user drops it in the window and starts it again"), "{}", run.text);
  }

  #[test]
  fn dropping_a_broken_state_takes_the_recovery_key() {
    let project = Project::new();
    passed_step(&project);
    project.write(".saga/state/run.toml", "broken");

    let refused = project.saga(&["drop", "run"]);
    let preview = project.saga(&["drop", "--reason", "done with it", "run"]);
    let key = project.drop_request();
    let dropped = project.decide(&key, "accept");

    assert_eq!(refused.code, 2, "{}", refused.text);
    assert!(preview.text.starts_with("drop of run waits for the user"), "{}", preview.text);
    assert_eq!(dropped.code, 0, "{}", dropped.text);
    assert_eq!(project.saga(&["start", "run"]).code, 0);
  }

  #[test]
  fn a_recovery_key_is_refused_once_the_broken_bytes_change() {
    let project = Project::new();
    passed_step(&project);
    project.write(".saga/state/run.toml", "broken");
    project.saga(&["drop", "--reason", "done with it", "run"]);
    let key = project.drop_request();
    project.write(".saga/state/run.toml", "broken differently");

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/run.toml"), "broken differently");
  }

  #[test]
  fn another_sagas_sealed_state_copied_over_this_one_is_refused() {
    let project = Project::new();
    passed_step(&project);
    project.write("sagas/other.toml", RUN);
    project.saga(&["start", "other"]);
    let other = project.read(".saga/state/other.toml");
    project.write(".saga/state/run.toml", &other.replace("sagas/other.toml", "sagas/run.toml"));
    project.write(".saga/state/run.toml", &other);

    let run = project.saga(&["current", "--saga", "run"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("state for run was changed outside saga"), "{}", run.text);
  }

  #[test]
  fn a_saga_file_declaring_another_version_is_refused_with_what_to_do() {
    let project = Project::new();
    project.write("sagas/old.toml", "version = 0\nname = \"Old\"\n\n[[step]]\ngoal = \"Do it\"\ncheck = { gate = \"user_review\" }\n");

    let run = project.saga(&["start", "old"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("sagas/old.toml declares saga version 0, but this saga reads version 1: update the file first"), "{}", run.text);
  }

  #[test]
  fn a_recovery_key_binds_the_exact_bytes_not_their_text() {
    let project = Project::new();
    passed_step(&project);
    fs::write(project.root.join(".saga/state/run.toml"), [0xff]).unwrap();
    project.saga(&["drop", "--reason", "done with it", "run"]);
    let key = project.drop_request();
    fs::write(project.root.join(".saga/state/run.toml"), [0xfe]).unwrap();

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn a_parseable_state_with_a_changed_seal_is_recovered_only_with_the_key() {
    let project = Project::new();
    passed_step(&project);
    let state = project.read(".saga/state/run.toml");
    let edited = state.replacen("run = ", "run = 9", 1);
    project.write(".saga/state/run.toml", &edited);

    let refused = project.saga(&["drop", "--reason", "done with it", "run"]);
    assert_eq!(refused.code, 3, "{}", refused.text);
    assert_eq!(project.read(".saga/state/run.toml"), edited);
    let preview = project.saga(&["accept", "--saga", "run"]);
    assert!(preview.text.contains("broken run: drop and start again"), "{}", preview.text);
    assert_eq!(project.drop_yes("run").code, 0);
    assert_eq!(project.saga(&["start", "run"]).code, 0);
  }

  #[test]
  fn an_older_state_is_recovered_through_the_preview_key() {
    let project = Project::new();
    project.write("sagas/run.toml", RUN);
    project.write(".saga/state/run.toml", "saga = \"sagas/run.toml\"\nrun = 1\nchapter = 1\ncomplete = false\n");

    let preview = project.saga(&["accept", "--saga", "run"]);

    assert!(preview.text.contains("broken run: drop and start again"), "{}", preview.text);
    assert_eq!(project.drop_yes("run").code, 0);
    assert_eq!(project.saga(&["start", "run"]).code, 0);
  }

  #[test]
  fn a_runner_whose_saga_fails_before_release_never_runs() {
    let project = Project::new();
    project.write("sagas/early.toml", "version = 1\nname = \"Early\"\n\n[[step]]\ngoal = \"Run\"\ncheck = { gate = \"command_succeed\", run = \"touch ran\" }\n");
    project.saga(&["start", "early"]);
    // A folder where the runner record goes makes publishing it fail after the runner is spawned and before release.
    fs::create_dir_all(project.root.join(".saga/state/early.runners")).unwrap();

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn a_key_from_another_project_is_refused() {
    let first = Project::new();
    let second = Project::new();
    for project in [&first, &second] {
      passed_step(project);
      improved(project);
    }
    first.saga(&["accept"]);
    let key = first.accept_request();
    let state = second.read(".saga/state/run.toml");

    let run = second.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(second.read(".saga/state/run.toml"), state);
  }

  #[test]
  fn a_runner_is_recorded_before_its_check_runs() {
    let project = Project::new();
    project.write(
      "sagas/seen.toml",
      "version = 1\nname = \"Seen\"\n\n[[step]]\ngoal = \"See the record\"\ncheck = { gate = \"command_succeed\", run = \"cat .saga/state/seen.runners > seen.txt\" }\n",
    );
    project.saga(&["start", "seen"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!project.read("seen.txt").trim().is_empty());
    assert!(!project.root.join(".saga/state/seen.runners").exists());
  }

  #[test]
  fn dropping_a_broken_state_refuses_while_its_recorded_runner_runs() {
    let project = Project::new();
    project.write(
      "sagas/slow.toml",
      "version = 1\nname = \"Slow\"\n\n[[step]]\ngoal = \"Wait\"\ncheck = { gate = \"command_succeed\", run = \"echo $$ > runner.pid; sleep 60\" }\n",
    );
    project.saga(&["start", "slow"]);
    let mut advance = project.spawn(&["go"]);
    assert!(wait_until(|| project.root.join("runner.pid").exists() && !project.read("runner.pid").trim().is_empty()));
    let pid = project.read("runner.pid").trim().to_string();
    project.write(".saga/state/slow.toml", "broken");

    let dropped = project.saga(&["drop", "--reason", "done with it", "slow"]);

    assert_eq!(dropped.code, 2, "{}", dropped.text);
    assert_eq!(project.read(".saga/state/slow.toml"), "broken");
    assert!(Path::new(&format!("/proc/{}", pid)).exists());
    let _ = Command::new("kill").arg(&pid).status();
    advance.wait().unwrap();
  }

  #[test]
  fn a_drop_key_for_one_edit_is_refused_after_a_second_edit() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);
    project.saga(&["drop", "--reason", "first", "run"]);
    let key = project.drop_request();
    project.write("sagas/run.toml", &RUN.replace("Write the step file", "Write the step file again"));
    let state = project.read(".saga/state/run.toml");

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/run.toml"), state);
  }

  #[test]
  fn dropping_a_changed_saga_takes_the_accept_request() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);

    let run = project.saga(&["drop", "--reason", "done with it", "run"]);

    assert_eq!(run.code, 3, "{}", run.text);
    assert!(project.root.join(".saga/state/run.toml").exists());
  }

  #[test]
  fn restarting_a_changed_saga_takes_the_users_drop() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);

    let state = project.read(".saga/state/run.toml");

    let run = project.saga(&["start", "--force", "run"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/run.toml"), state);
    assert_eq!(project.decide(&project.drop_request(), "accept").code, 0);
    let restarted = project.saga(&["start", "--force", "run"]);
    assert_eq!(restarted.code, 0, "{}", restarted.text);
  }

  #[test]
  fn restarting_a_changed_complete_saga_without_force_takes_the_accept_request() {
    let project = Project::new();
    passed_step(&project);
    project.write("last.txt", "");
    project.advance(&[]);
    improved(&project);
    let state = project.read(".saga/state/run.toml");

    let run = project.saga(&["start", "run"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/run.toml"), state);
  }

  #[test]
  fn dropping_a_saga_whose_config_alone_changed_takes_the_accept_request() {
    let project = Project::new();
    passed_step(&project);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    let state = project.read(".saga/state/run.toml");

    let run = project.saga(&["drop", "--reason", "done with it", "run"]);

    assert_eq!(run.code, 3, "{}", run.text);
    assert_eq!(project.read(".saga/state/run.toml"), state);
    project.saga(&["accept", "--saga", "run"]);
    assert_eq!(project.drop_yes("run").code, 0);
  }

  #[test]
  fn dropping_an_unchanged_saga_needs_no_key() {
    let project = Project::new();
    passed_step(&project);

    assert_eq!(project.drop_yes("run").code, 0);
  }
}

mod accept {
  use super::*;

  const LIBRARY_STEP: &str = "version = 1\nname = \"Step\"\n\n[[step]]\ngoal = \"Write the step file\"\ncheck = { gate = \"file_exists\", path = \"step.txt\" }\n";

  const STEP_THEN_LAST: &str = "version = 1\nname = \"Run\"\n\n[[step]]\nsaga = \"step\"\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n";

  const SHOWN: &str = "version = 1\nname = \"Shown\"\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  // Starts `run` and passes its included step, so the step is work already done.
  fn passed_step(project: &Project) {
    project.write("chapters/step.toml", LIBRARY_STEP);
    project.write("sagas/run.toml", STEP_THEN_LAST);
    project.write("step.txt", "");
    project.saga(&["start", "run"]);
    project.advance(&[]);
  }

  // Rewords the library step's first goal in place, keeping every other step of whichever step file is there.
  fn improved(project: &Project) {
    project.write("chapters/step.toml", &project.read("chapters/step.toml").replace("Write the step file", "Write the step file with its header"));
  }

  // The state and both saga files, byte for byte, so a test shows a command wrote none of them.
  fn snapshot(project: &Project) -> (String, String, String) {
    (project.read(".saga/state/run.toml"), project.read("sagas/run.toml"), project.read("chapters/step.toml"))
  }

  #[test]
  fn accept_with_nothing_changed_prints_nothing_to_accept_writes_nothing_and_exits_0() {
    let project = Project::new();
    passed_step(&project);
    assert_eq!(project.saga(&["current"]).code, 0);
    let before = snapshot(&project);

    let run = project.saga(&["accept"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("nothing to accept"), "{}", run.text);
    assert_eq!(snapshot(&project), before);
  }

  #[test]
  fn a_keyed_accept_with_nothing_left_to_accept_exits_2_as_stale() {
    let project = Project::new();
    passed_step(&project);
    let config = project.read(".saga/config.toml");
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    project.saga(&["accept"]);
    let key = project.accept_request();
    project.write_config(&config);

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("accept request is stale: nothing changed"), "{}", run.text);
  }

  #[test]
  fn a_changed_reviewer_with_a_newline_prints_on_one_line() {
    let project = Project::new();
    passed_step(&project);
    project.write("evil", "true\n");
    project.write("safe", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh evil\\nsh safe\" } } }");

    let run = project.saga(&["accept"]);

    assert!(run.text.contains("now: sh evil\\nsh safe\n"), "{}", run.text);
  }

  #[test]
  fn a_second_preview_of_the_same_change_keeps_its_accept_key() {
    let project = Project::new();
    passed_step(&project);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    project.saga(&["accept"]);
    let key = project.accept_request();
    project.saga(&["accept"]);

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_keyed_accept_after_the_config_changed_again_exits_2_as_stale() {
    let project = Project::new();
    passed_step(&project);
    project.write("other", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    project.saga(&["accept"]);
    let key = project.accept_request();
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh third\" } } }");

    let run = project.decide(&key, "accept");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("accept request is stale: the saga config changed again"), "{}", run.text);
  }

  #[test]
  fn accept_lists_each_changed_entry_writes_nothing_and_exits_1() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);
    assert_eq!(project.saga(&["current"]).code, 2);
    let before = snapshot(&project);

    let run = project.saga(&["accept"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert!(run.text.contains("changed 1. Write the step file with its header"), "{}", run.text);
    assert_eq!(snapshot(&project), before);
  }

  #[test]
  fn accept_yes_records_the_new_fingerprints_and_the_saga_runs_on() {
    let project = Project::new();
    passed_step(&project);
    improved(&project);

    let run = project.accept_yes(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("accepted 1. Write the step file with its header"), "{}", run.text);
    let current = project.saga(&["current"]);
    assert_eq!(current.code, 0, "{}", current.text);
    assert!(current.text.contains("step 2 of 2"), "{}", current.text);
  }

  #[test]
  fn accept_yes_keeps_a_held_step_held() {
    let project = Project::new();
    project.write("sagas/shown.toml", SHOWN);
    project.saga(&["start", "shown"]);
    project.advance(&[]);
    project.write("sagas/shown.toml", &SHOWN.replace("Show the user", "Show the user the page"));

    let run = project.accept_yes(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.saga(&["status"]).text.contains("held    1. Show the user the page"), "{}", project.saga(&["status"]).text);
  }

  #[test]
  fn accept_refuses_an_edit_that_removes_a_passed_id_writing_nothing() {
    let project = Project::new();
    passed_step(&project);
    let last = "version = 1\nname = \"Run\"\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n";
    project.write("sagas/run.toml", last);
    assert_eq!(project.saga(&["accept"]).code, 2);
    let before = snapshot(&project);

    let run = project.accept_yes(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(snapshot(&project), before);
  }

  const STEP_THEN_REVIEW: &str =
    "version = 1\nname = \"Pair\"\n\n[[step]]\ngoal = \"Write the step file\"\ncheck = { gate = \"file_exists\", path = \"step.txt\" }\n\n[[step]]\ngoal = \"Review the step\"\ncheck = { gate = \"agent_review\" }\n";

  // A pair included whose first step passed and whose second, a review, is active with an open finding.
  fn reviewing_pair(project: &Project) {
    project.write("chapters/step.toml", STEP_THEN_REVIEW);
    project.write("sagas/run.toml", STEP_THEN_LAST);
    project.write("step.txt", "");
    project.saga(&["start", "run"]);
    project.review("reject\ntoo terse");
  }

  #[test]
  fn accept_previews_an_edit_to_the_active_entry_writing_nothing() {
    let project = Project::new();
    reviewing_pair(&project);
    improved(&project);
    assert_eq!(project.saga(&["current"]).code, 2);
    let before = snapshot(&project);

    let run = project.saga(&["accept"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert!(run.text.contains("changed 1. Write the step file with its header"), "{}", run.text);
    assert_eq!(snapshot(&project), before);
  }

  #[test]
  fn accept_yes_on_the_active_entry_keeps_its_place_verdict_and_round() {
    let project = Project::new();
    reviewing_pair(&project);
    let rejected = |project: &Project| project.read(".saga/state/run.toml").lines().find(|line| line.starts_with("rejected")).map(String::from);
    let rejected_before = rejected(&project);
    assert_eq!(rejected_before.as_deref(), Some("rejected = 1"));
    improved(&project);
    assert_eq!(project.saga(&["current"]).code, 2);

    let run = project.accept_yes(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    let current = project.saga(&["current"]);
    assert_eq!(current.code, 0, "{}", current.text);
    assert!(current.text.contains("step 2 of 3") && current.text.contains("Review the step"), "{}", current.text);
    assert!(current.text.contains("too terse"), "{}", current.text);
    assert_eq!(rejected(&project), rejected_before);
  }
}

mod resolves {
  use super::*;

  #[test]
  fn an_entry_holding_resolves_exits_2() {
    let project = Project::new();
    project.write(
      "sagas/fix.toml",
      "version = 1\nname = \"Fix\"\n\n[[step]]\nid = \"early\"\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\nid = \"later\"\ngoal = \"Write b\"\ncheck = { gate = \"file_exists\", path = \"b\" }\nresolves = \"early\"\n",
    );

    let run = project.saga(&["start", "fix"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("resolves"), "{}", run.text);
  }
}

mod marks {
  use super::*;

  const MIXED: &str = "version = 1\nname = \"Mixed\"\n\n[[step]]\ngoal = \"Run it\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"it.txt\" }\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";

  const OTHER: &str = "version = 1\nname = \"Other\"\n\n[[step]]\ngoal = \"Review\"\ncheck = { gate = \"agent_review\" }\n";

  const SHOWN: &str = "version = 1\nname = \"Shown\"\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n";

  const ONE: &str = "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Run it\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n";

  #[test]
  fn status_marks_prints_each_step_s_gate_name() {
    let project = Project::new();
    project.write("sagas/mixed.toml", MIXED);
    project.saga(&["start", "mixed"]);

    let run = project.saga(&["status", "--saga", "mixed", "--marks"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert_eq!(run.text, "mixed 1 command_succeed\nmixed 2 file_exists\nmixed 3 agent_review\n");
  }

  #[test]
  fn status_marks_with_saga_prints_only_the_named_saga_even_when_it_is_not_first() {
    let project = Project::new();
    project.write("sagas/mixed.toml", MIXED);
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "mixed"]);
    project.saga(&["start", "one"]);
    project.advance(&["--saga", "one"]);

    let run = project.saga(&["status", "--saga", "one", "--marks"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text, "one 1 command_succeed\n");
  }

  #[test]
  fn bare_status_marks_lists_every_started_saga_and_exits_1_while_any_runs() {
    let project = Project::new();
    project.write("sagas/mixed.toml", MIXED);
    project.write("sagas/other.toml", OTHER);
    project.saga(&["start", "mixed"]);
    project.saga(&["start", "other"]);

    let run = project.saga(&["status", "--marks"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert_eq!(run.text, "mixed 1 command_succeed\nmixed 2 file_exists\nmixed 3 agent_review\nother 1 agent_review\n");
  }

  #[test]
  fn status_marks_exits_3_on_a_held_saga() {
    let project = Project::new();
    project.write("sagas/shown.toml", SHOWN);
    project.saga(&["start", "shown"]);
    project.advance(&[]);

    let run = project.saga(&["status", "--marks"]);

    assert_eq!(run.code, 3, "{}", run.text);
    assert_eq!(run.text, "shown 1 user_review\n");
  }

  #[test]
  fn bare_status_marks_exits_3_with_a_held_saga_beside_a_complete_one() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    project.write("sagas/shown.toml", SHOWN);
    project.saga(&["start", "one"]);
    project.advance(&["--saga", "one"]);
    project.saga(&["start", "shown"]);
    project.advance(&["--saga", "shown"]);

    let run = project.saga(&["status", "--marks"]);

    assert_eq!(run.code, 3, "{}", run.text);
    assert_eq!(run.text, "one 1 command_succeed\nshown 1 user_review\n");
  }

  #[test]
  fn bare_status_marks_exits_1_with_a_running_saga_beside_a_held_one() {
    let project = Project::new();
    project.write("sagas/mixed.toml", MIXED);
    project.write("sagas/shown.toml", SHOWN);
    project.saga(&["start", "shown"]);
    project.advance(&["--saga", "shown"]);
    project.saga(&["start", "mixed"]);

    let run = project.saga(&["status", "--marks"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert_eq!(run.text, "mixed 1 command_succeed\nmixed 2 file_exists\nmixed 3 agent_review\nshown 1 user_review\n");
  }

  #[test]
  fn status_marks_exits_0_on_a_complete_saga() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "one"]);
    project.advance(&[]);

    let run = project.saga(&["status", "--saga", "one", "--marks"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text, "one 1 command_succeed\n");
  }

  #[test]
  fn status_marks_naming_a_saga_not_started_exits_2() {
    let project = Project::new();
    project.write("sagas/mixed.toml", MIXED);
    project.saga(&["start", "mixed"]);

    let run = project.saga(&["status", "--saga", "missing", "--marks"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(!run.text.contains("mixed 1"), "{}", run.text);
  }

  #[test]
  fn status_marks_with_no_saga_started_exits_2() {
    let project = Project::new();

    assert_eq!(project.saga(&["status", "--marks"]).code, 2);
  }
}

mod findings {
  use super::*;

  const PLAIN: &str = "version = 1\nname = \"Plain\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n";

  const STEPS: &str = "version = 1\nname = \"Steps\"\n\n[[step]]\ngoal = \"Fix it\"\ncheck = { gate = \"file_exists\", path = \"fixed.txt\" }\n";

  const GATED: &str =
    "version = 1\nname = \"Gated\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"steps\"\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n";

  // Starts the plain saga and rejects its review with `reason`, so its findings are open.
  fn rejected(project: &Project, reason: &str) {
    project.write("sagas/plain.toml", PLAIN);
    project.saga(&["start", "plain"]);
    project.review(&format!("reject\n{}", reason));
  }

  fn state_line(project: &Project, key: &str) -> Option<String> {
    project.read(".saga/state/plain.toml").lines().find(|line| line.starts_with(key)).map(String::from)
  }

  #[test]
  fn a_rejected_review_lists_each_numbered_finding_as_open() {
    let project = Project::new();
    rejected(&project, "Two problems:\n1. the name is wrong\n2. the test is missing");

    let run = project.saga(&["current"]);

    assert!(run.text.contains("finding: 1. the name is wrong (open)\nfinding: 2. the test is missing (open)\n"), "{}", run.text);
    assert!(!run.text.contains("finding: 1. Two problems"), "{}", run.text);
  }

  #[test]
  fn a_reason_with_no_numbered_line_is_one_finding() {
    let project = Project::new();
    rejected(&project, "too terse");

    let run = project.saga(&["current"]);

    assert!(run.text.contains("finding: 1. too terse (open)\n"), "{}", run.text);
  }

  #[test]
  fn a_multiline_reason_with_no_numbered_line_is_one_finding_on_one_line() {
    let project = Project::new();
    rejected(&project, "too terse\nand vague");

    let current = project.saga(&["current"]).text;
    let status = project.saga(&["status"]).text;

    assert!(current.contains("finding: 1. too terse and vague (open)\n"), "{}", current);
    assert!(status.contains("    open    1. too terse and vague\n"), "{}", status);
  }

  #[test]
  fn with_several_sagas_started_the_resolve_in_the_next_line_names_its_saga() {
    let project = Project::new();
    rejected(&project, "1. one");
    project.write("sagas/other.toml", PLAIN);
    project.saga(&["start", "other"]);

    let run = project.saga(&["current", "--saga", "plain"]);

    assert!(run.text.contains("saga resolve --saga plain <k>"), "{}", run.text);
  }

  #[test]
  fn advance_with_an_open_finding_runs_no_check_and_counts_nothing() {
    let project = Project::new();
    rejected(&project, "1. one\n2. two");
    let failures = state_line(&project, "failures");
    let rejected_reviews = state_line(&project, "rejected");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("stop: review rejected"), "{}", run.text);
    assert_eq!(state_line(&project, "failures"), failures);
    assert_eq!(state_line(&project, "rejected"), rejected_reviews);
  }

  #[test]
  fn resolve_marks_a_finding_resolved() {
    let project = Project::new();
    rejected(&project, "1. one\n2. two");

    let run = project.saga(&["resolve", "1"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("resolved finding 1"), "{}", run.text);
    let current = project.saga(&["current"]).text;
    assert!(current.contains("finding: 1. one (resolved)\nfinding: 2. two (open)\n"), "{}", current);
    assert!(project.advance(&[]).text.contains("stop: review rejected"));
  }

  #[test]
  fn resolve_refuses_a_finding_already_resolved() {
    let project = Project::new();
    rejected(&project, "1. one");
    assert_eq!(project.saga(&["resolve", "1"]).code, 2);

    assert_eq!(project.saga(&["resolve", "1"]).code, 2);
  }

  #[test]
  fn resolve_refuses_a_finding_the_step_does_not_hold() {
    let project = Project::new();
    rejected(&project, "1. one");

    assert_eq!(project.saga(&["resolve", "2"]).code, 2);
  }

  #[test]
  fn status_lists_findings_under_the_active_step() {
    let project = Project::new();
    rejected(&project, "1. one\n2. two");
    project.saga(&["resolve", "1"]);

    let run = project.saga(&["status"]);

    assert!(run.text.contains("  active  1. Review it (round 2)\n    round 1 / review\n    fixed   1. one\n    open    2. two\n"), "{}", run.text);
  }

  #[test]
  fn while_a_finding_is_open_the_next_line_asks_to_fix_it_not_for_review() {
    let project = Project::new();
    rejected(&project, "1. one");

    let run = project.saga(&["current"]);

    assert!(run.text.contains("next: fix each open finding, then run saga resolve <k> for it"), "{}", run.text);
    assert!(!run.text.contains("next: stop, and the run"), "{}", run.text);
  }

  #[test]
  fn the_next_verdict_replaces_the_findings() {
    let project = Project::new();
    rejected(&project, "1. one");
    project.write(".answer", "reject\n1. three");
    project.saga(&["resolve", "1"]);

    let run = project.saga(&["current"]);

    assert!(run.text.contains("finding: 1. three (open)\n") && !run.text.contains("finding: 1. one"), "{}", run.text);
  }

  #[test]
  fn a_replaced_round_stays_under_the_step_by_its_round() {
    let project = Project::new();
    rejected(&project, "1. one");
    project.write(".answer", "reject\n1. three");
    project.saga(&["resolve", "1"]);

    let run = project.saga(&["status"]);

    assert!(
      run.text.contains("  active  1. Review it (round 3)\n    round 1 / review\n    fixed   1. one\n    round 2 / review\n    open    1. three\n"),
      "{}",
      run.text
    );
  }

  #[test]
  fn a_passed_step_keeps_its_findings_as_they_stood() {
    let project = Project::new();
    rejected(&project, "1. one\n2. two");
    project.saga(&["resolve", "1"]);
    project.write(".answer", "approve");
    project.saga(&["resolve", "2"]);

    let run = project.saga(&["status"]);

    assert!(run.text.contains("  passed  1. Review it (2 rounds)\n    round 1 / review\n    fixed   1. one\n    fixed   2. two\n"), "{}", run.text);
  }

  #[test]
  fn a_held_step_keeps_every_round_and_the_one_that_held_it() {
    let project = Project::new();
    project.write("sagas/plain.toml", PLAIN);
    project.saga(&["start", "plain"]);
    let mut expected = vec![format!("  held    1. Review it ({} rounds)", HOLD_AFTER)];
    assert_eq!(project.review("reject\n1. finding 1").code, 2);
    for round in 1..HOLD_AFTER - 1 {
      project.write(".answer", &format!("reject\n1. finding {}", round + 1));
      assert_eq!(project.saga(&["resolve", "1"]).code, 2);
      expected.push(format!("    round {} / review\n    fixed   1. finding {}", round, round));
    }
    expected.push(format!("    round {} / review\n    fixed   1. finding {}", HOLD_AFTER - 1, HOLD_AFTER - 1));
    expected.push(format!("    round {} / review\n    open    1. the last\n", HOLD_AFTER));
    project.write(".answer", "reject\n1. the last");

    let holding = project.saga(&["resolve", "1"]);

    assert_eq!(holding.code, 0, "{}", holding.text);
    assert!(holding.text.contains("held step 1"), "{}", holding.text);
    let status = project.saga(&["status"]).text;
    assert!(status.contains(&expected.join("\n")), "{}", status);
  }

  #[test]
  fn an_append_restarting_an_entry_clears_its_kept_findings_and_keeps_the_others() {
    let project = Project::new();
    let review = r#"{ gate = "agent_review" }"#;
    project.write("chapters/one.toml", &one_step(review));
    project.write("chapters/reviews.toml", REVIEW_TWICE);
    project.write("sagas/wrapper.toml", "version = 1\nname = \"Wrapper\"\n\n[[step]]\nsaga = \"one\"\n\n[[step]]\nsaga = \"reviews\"\n");
    project.saga(&["start", "wrapper"]);
    assert_eq!(project.review("reject\n1. kept").code, 2);
    project.write(".answer-1", "approve");
    project.write(".answer", "reject\n1. dropped");
    assert_eq!(project.saga(&["resolve", "1"]).code, 2);
    project.write(".answer-2", "approve");
    project.write(".answer", "reject\n1. other");
    assert_eq!(project.saga(&["resolve", "1"]).code, 2);
    assert!(project.saga(&["status"]).text.contains("    fixed   1. dropped\n"));
    let pass = r#"{ gate = "command_succeed", run = "exit 0" }"#;
    project.write("chapters/one.toml", &format!("{}\n[[step]]\ngoal = \"Pass the new one\"\ncheck = {}\n", one_step(review), pass));

    let reopened = project.saga(&["current"]);

    assert!(reopened.text.starts_with("Wrapper: step 2 of 4"), "{}", reopened.text);
    let status = project.saga(&["status"]).text;
    assert!(status.contains("    round 1 / review\n    fixed   1. kept\n"), "{}", status);
    assert!(!status.contains("dropped"), "{}", status);
  }

  #[test]
  fn starting_over_clears_the_kept_findings() {
    let project = Project::new();
    rejected(&project, "1. one");
    project.write(".answer", "approve");
    project.saga(&["resolve", "1"]);
    assert!(project.saga(&["status"]).text.contains("    round 1 / review\n"));

    project.saga(&["start", "--force", "plain"]);

    let run = project.saga(&["status"]);
    assert!(!run.text.contains("round 1"), "{}", run.text);
  }

  #[test]
  fn a_clean_verdict_after_resolving_passes_the_step() {
    let project = Project::new();
    rejected(&project, "1. one");
    project.write(".answer", "approve");
    let run = project.saga(&["resolve", "1"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("step 2 of 2"), "{}", run.text);
    let status = project.saga(&["status"]).text;
    assert!(status.contains("  passed  1. Review it (2 rounds)\n    round 1 / review\n    fixed   1. one\n"), "{}", status);
  }

  #[test]
  fn fixes_run_while_findings_are_open_and_the_review_waits_for_both() {
    let project = Project::new();
    project.write("chapters/steps.toml", STEPS);
    project.write("sagas/gated.toml", GATED);
    project.saga(&["start", "gated"]);
    project.write("fixed.txt", "");

    let waiting = project.review("reject\n1. one");

    assert!(waiting.text.starts_with("passed fix 1\n"), "{}", waiting.text);
    assert!(waiting.text.contains("stop: review rejected"), "{}", waiting.text);
    assert!(!project.saga(&["current"]).text.contains("next: stop, and the run"));
    project.write(".answer", "approve");
    assert!(project.saga(&["resolve", "1"]).text.contains("reviewed 1. Review it (approved, 2 rounds)\n"));
  }
}

mod hints {
  use super::*;

  const SKILL: &str = "skill: read saga's SKILL.md before acting on this output\n";

  const HAND_OFF: &str = "hint: the run hands the work to your reviewer, asking it to number each finding and open it with the path:line it concerns; the reviewer answers with its own key, and the step waits until it does\n";

  const EDIT: &str = "hint: saga status shows the new order and numbers\n";

  const FILE_THEN_REVIEW: &str = "version = 1\nname = \"Hinted\"\n\n[[step]]\ngoal = \"Write the file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";

  const USER_REVIEW: &str = "version = 1\nname = \"Held\"\n\n[[step]]\ngoal = \"Approve it\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write the file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  const STEP: &str = "version = 1\nname = \"Step\"\n\n[[step]]\ngoal = \"Fix it\"\ncheck = { gate = \"command_succeed\", run = \"test -f fixed.txt\" }\n";

  const GATED: &str = "version = 1\nname = \"Gated\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"step\"\n";

  // The hint block an output ends with: everything after its last blank line, which opens an output with nothing above it.
  fn block(text: &str) -> &str {
    text.rsplit_once("\n\n").map(|(_, tail)| tail).or_else(|| text.strip_prefix('\n')).unwrap_or("")
  }

  // The file step's hint block, its commands naming `selector` when several sagas are started.
  fn file_block(_selector: &str) -> String {
    format!(
      "hint: saga runs this check itself when you stop, so the step passes only once its check holds: file done.txt must exist\n{}next: work toward the goal, then stop\n",
      SKILL
    )
  }

  fn started(project: &Project) {
    project.write("sagas/hinted.toml", FILE_THEN_REVIEW);
    assert_eq!(project.saga(&["start", "hinted"]).code, 0);
  }

  fn at_review(project: &Project) {
    project.write("sagas/hinted.toml", "version = 1\nname = \"Hinted\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n");
    assert_eq!(project.saga(&["start", "hinted"]).code, 0);
  }

  fn with_finding(project: &Project) {
    at_review(project);
    assert_eq!(project.review("reject\n1. one").code, 2);
  }

  fn held(project: &Project) {
    project.write("sagas/held.toml", USER_REVIEW);
    assert_eq!(project.saga(&["start", "held"]).code, 0);
    project.write("done.txt", "");
  }

  #[test]
  fn a_file_step_ends_with_its_hint_block_and_next_line_last() {
    let project = Project::new();
    started(&project);

    let run = project.saga(&["current"]);

    assert_eq!(block(&run.text), file_block(""), "{}", run.text);
  }

  #[test]
  fn a_failed_check_ends_with_the_steps_hint_block() {
    let project = Project::new();
    started(&project);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(block(&run.text), file_block("").replace("next: work toward the goal, then stop", "next: fix what failed, then run saga retry"), "{}", run.text);
  }

  #[test]
  fn a_command_fix_hints_with_its_own_check() {
    let project = Project::new();
    project.write("chapters/step.toml", STEP);
    project.write("sagas/gated.toml", GATED);
    project.saga(&["start", "gated"]);
    project.review("reject\n1. one");

    let run = project.saga(&["current"]);

    let expected = format!(
      "hint: saga runs this check itself when you stop, so the step passes only once its check holds: command `test -f fixed.txt` must pass\n{}next: fix what failed, then run saga retry\n",
      SKILL
    );
    assert_eq!(block(&run.text), expected, "{}", run.text);
  }

  #[test]
  fn a_review_gate_awaiting_review_hints_at_saga_review() {
    let project = Project::new();
    at_review(&project);

    let run = project.saga(&["current"]);

    let next = "next: stop, and the run hands the work to your reviewer\n";
    assert_eq!(block(&run.text), format!("{}{}{}", HAND_OFF, SKILL, next), "{}", run.text);
  }

  #[test]
  fn open_findings_hint_at_resolving_each() {
    let project = Project::new();
    with_finding(&project);

    let run = project.saga(&["current"]);

    let expected = format!(
      "hint: each finding is a subtask; fix it, then mark it with saga resolve <k>, and closing the last one starts the next review\n{}next: fix each open finding, then run saga resolve <k> for it\n",
      SKILL
    );
    assert_eq!(block(&run.text), expected, "{}", run.text);
  }

  #[test]
  fn a_held_saga_hints_that_its_steps_wait_on_the_user() {
    let project = Project::new();
    held(&project);

    let run = project.advance(&[]);

    let expected = format!(
      "hint: held steps wait on the user's sign-off, given with the window's buttons, which hold the only key\n{}next: tell the user these steps wait on them, then stop\n",
      SKILL
    );
    assert_eq!(block(&run.text), expected, "{}", run.text);
  }

  #[test]
  fn output_that_is_only_complete_stays_one_line() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n");
    project.saga(&["start", "one"]);
    project.write("done.txt", "");
    project.advance(&[]);

    let run = project.saga(&["current"]);

    assert_eq!(run.text, "complete\n");
  }

  #[test]
  fn a_refusal_hints_at_status_after_its_reason() {
    let project = Project::new();
    started(&project);

    let run = project.saga(&["resolve", "1"]);

    assert_eq!(run.code, 2, "{}", run.text);
    let expected = format!("hint: run saga status to see every started saga and its steps\n{}", SKILL);
    assert_eq!(block(&run.text), expected, "{}", run.text);
  }

  #[test]
  fn a_refusal_puts_one_blank_line_before_its_hint() {
    let project = Project::new();
    started(&project);

    let run = project.review("approve");

    assert!(!run.text.contains("\n\n\nhint:"), "{}", run.text);
  }

  #[test]
  fn review_ends_with_the_hint_block_of_the_state_it_leaves() {
    let project = Project::new();
    at_review(&project);

    let run = project.review("approve");

    assert_eq!(run.code, 0, "{}", run.text);
    let expected = format!("hint: the saga is complete; saga list shows every started saga and saga drop <name> clears a finished one\n{}", SKILL);
    assert_eq!(block(&run.text), expected, "{}", run.text);
  }

  #[test]
  fn a_held_step_rejected_by_the_user_ends_with_the_held_hint_block() {
    let project = Project::new();
    held(&project);
    assert_eq!(project.advance(&[]).code, 0);

    let run = project.decide(&project.held_request(), "reject");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(block(&run.text).starts_with("hint: held steps wait on the user"), "{}", run.text);
    assert!(block(&run.text).ends_with("next: tell the user these steps wait on them, then stop\n"), "{}", run.text);
  }

  #[test]
  fn a_held_verdict_ends_with_the_hint_block_of_the_saga_it_leaves() {
    let project = Project::new();
    held(&project);
    assert_eq!(project.advance(&[]).code, 0);

    let run = project.decide(&project.held_request(), "reject");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(block(&run.text).starts_with("hint: held steps wait on the user"), "{}", run.text);
  }

  #[test]
  fn a_held_verdict_that_completes_the_saga_ends_with_the_complete_hint() {
    let project = Project::new();
    project.write("sagas/last.toml", "version = 1\nname = \"Last\"\n\n[[step]]\ngoal = \"Approve it\"\ncheck = { gate = \"user_review\" }\n");
    project.saga(&["start", "last"]);
    assert_eq!(project.advance(&[]).code, 0);

    let run = project.decide(&project.held_request(), "accept");

    assert_eq!(run.code, 0, "{}", run.text);
    let expected = format!("hint: the saga is complete; saga list shows every started saga and saga drop <name> clears a finished one\n{}", SKILL);
    assert_eq!(block(&run.text), expected, "{}", run.text);
  }

  #[test]
  fn the_demo_step_is_held_for_the_user_once_started() {
    let project = Project::new();
    project.write(
      "chapters/demo.toml",
      "version = 1\nname = \"Demo\"\n\n[[step]]\ngoal = \"Run the work for real and show the user it working, while this step waits on their sign-off\"\ncheck = { gate = \"user_review\" }\n",
    );
    project.saga(&["start", "chapters/demo.toml"]);

    let run = project.saga(&["current"]);

    let expected = format!(
      "hint: held steps wait on the user's sign-off, given with the window's buttons, which hold the only key\n{}next: tell the user these steps wait on them, then stop\n",
      SKILL
    );
    assert_eq!(block(&run.text), expected, "{}", run.text);
  }

  #[test]
  fn init_hints_at_starting_a_saga() {
    let project = Project::new();

    let run = project.saga(&["init"]);

    assert_eq!(
      block(&run.text),
      format!("hint: get chapters and sagas from the saga-library repository into ~/.config/saga/ or the project, then saga start <name>\n{}", SKILL),
      "{}",
      run.text
    );
  }

  #[test]
  fn drop_hints_at_current() {
    let project = Project::new();
    started(&project);

    let run = project.drop_yes("hinted");

    assert_eq!(block(&run.text), format!("hint: saga current prints the active step's goal and next step\n{}", SKILL), "{}", run.text);
  }

  #[test]
  fn add_hints_at_status_and_warns_against_dodging_a_step() {
    let project = Project::new();
    started(&project);

    let run = project.saga(&["add", "--after", "2", "{ goal = \"More\", check = { gate = \"agent_review\" } }"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(block(&run.text), format!("{}{}", EDIT, SKILL), "{}", run.text);
  }

  #[test]
  fn move_hints_at_status_and_warns_against_dodging_a_step() {
    let project = Project::new();
    started(&project);
    project.saga(&["add", "--after", "2", "{ goal = \"More\", check = { gate = \"agent_review\" } }"]);

    let run = project.saga(&["move", "3", "--before", "2"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(block(&run.text), format!("{}{}", EDIT, SKILL), "{}", run.text);
  }

  #[test]
  fn label_hints_at_status() {
    let project = Project::new();
    started(&project);

    let run = project.saga(&["label", "2", "review"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(block(&run.text), format!("{}{}", EDIT, SKILL), "{}", run.text);
  }

  #[test]
  fn accept_hints_that_it_is_the_users_command() {
    let project = Project::new();
    started(&project);

    let run = project.saga(&["accept"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(
      block(&run.text),
      format!("hint: accept is the user's sign-off: show the user the change, and the window's Accept records it\n{}", SKILL),
      "{}",
      run.text
    );
  }

  #[test]
  fn list_and_status_print_no_hint_block() {
    let project = Project::new();
    started(&project);

    let list = project.saga(&["list"]).text;
    let status = project.saga(&["status"]).text;

    assert!(!list.contains("hint:") && !status.contains("hint:"), "{}{}", list, status);
  }

  #[test]
  fn with_several_sagas_started_hint_commands_name_their_saga() {
    let project = Project::new();
    with_finding(&project);
    project.write("sagas/other.toml", FILE_THEN_REVIEW);
    project.saga(&["start", "other"]);

    let run = project.saga(&["current", "--saga", "hinted"]);

    let expected = format!(
      "hint: each finding is a subtask; fix it, then mark it with saga resolve --saga hinted <k>, and closing the last one starts the next review\n{}next: fix each open finding, then run saga resolve --saga hinted <k> for it\n",
      SKILL
    );
    assert_eq!(block(&run.text), expected, "{}", run.text);
  }

  #[test]
  fn with_several_sagas_started_dont_lines_name_their_saga() {
    let project = Project::new();
    held(&project);
    assert_eq!(project.advance(&[]).code, 0);
    project.write("sagas/other.toml", FILE_THEN_REVIEW);
    project.saga(&["start", "other"]);

    let run = project.saga(&["current", "--saga", "held"]);

    assert!(!block(&run.text).contains("don't: "), "{}", run.text);
  }

  #[test]
  fn bare_current_gives_each_saga_its_own_block_above_its_next_line() {
    let project = Project::new();
    started(&project);
    project.write("sagas/other.toml", FILE_THEN_REVIEW);
    project.saga(&["start", "other"]);

    let run = project.saga(&["current"]);

    for name in ["hinted", "other"] {
      let own = format!("\n\n{}", file_block(&format!(" --saga {}", name)));
      assert!(run.text.contains(&own), "{}", run.text);
    }
  }
}

mod gates {
  use super::*;
  use std::os::unix::fs::PermissionsExt;

  const REVIEWED: &str = "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";
  const SIGNED: &str = "version = 1\nname = \"Signed\"\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";
  const LATE: &str = "version = 1\nname = \"Late\"\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n";
  const CHECKED: &str = concat!(
    "version = 1\nname = \"Checked\"\n\n",
    "[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n\n",
    "[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n",
  );

  fn started(saga: &str, contents: &str) -> Project {
    let project = Project::new();
    project.write(&format!("sagas/{}.toml", saga), contents);
    assert_eq!(project.saga(&["start", saga]).code, 0);
    project
  }

  fn status_line(project: &Project, number: usize) -> String {
    let status = project.saga(&["status"]).text;
    let prefix = format!("{}. ", number);
    let row = |line: &&str| line.starts_with("  ") && !line.starts_with("    ") && line[10.min(line.len())..].starts_with(&prefix);
    status.lines().find(row).unwrap_or_default().to_string()
  }

  mod review {
    use super::*;

    #[test]
    fn saga_verdict_is_no_command() {
      let project = started("reviewed", REVIEWED);
      let before = project.read(".saga/state/reviewed.toml");

      assert_eq!(project.saga(&["verdict", "clean"]).code, 2);
      assert_eq!(project.read(".saga/state/reviewed.toml"), before);
    }

    #[test]
    fn an_approving_reviewer_passes_the_review_gate() {
      let project = started("reviewed", REVIEWED);

      let run = project.review("approve");

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  passed"));
    }

    #[test]
    fn a_rejecting_reviewer_leaves_its_numbered_findings_open_in_round_2() {
      let project = started("reviewed", REVIEWED);

      let run = project.review("reject\n1. src/a.rs:1: one\n2. src/b.rs:2: two");

      assert_eq!(run.code, 2, "{}", run.text);
      let status = project.saga(&["status"]).text;
      assert!(status.contains("  active  1. Review it (round 2)\n"), "{}", status);
      assert!(status.contains("    open    1. src/a.rs:1: one\n    open    2. src/b.rs:2: two\n"), "{}", status);
    }

    #[test]
    fn an_escalating_reviewer_holds_the_step_for_the_user() {
      let project = started("reviewed", REVIEWED);

      let run = project.review("escalate\nneeds a product call");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.contains("held step 1: needs a product call"), "{}", run.text);
    }

    #[test]
    fn the_unlock_id_never_reaches_the_review_output() {
      let project = started("reviewed", REVIEWED);

      let run = project.review("approve");

      let id = project.read(".last-id");
      assert!(!id.is_empty());
      assert!(!run.text.contains(&id), "{}", run.text);
    }

    #[test]
    fn current_shows_the_review_running_without_its_id() {
      let project = started("reviewed", REVIEWED);
      project.write(".during", &format!("'{}' current > during.txt", env!("CARGO_BIN_EXE_saga")));

      project.review("approve");

      let during = project.read("during.txt");
      assert!(during.contains("running: review"), "{}", during);
      assert!(!during.contains(&project.read(".last-id")), "{}", during);
    }

    #[test]
    fn a_write_while_the_review_runs_exits_2() {
      let project = started("reviewed", REVIEWED);
      project.write(".during", &format!("'{}' label 1 x > /dev/null 2>&1; echo $? > code.txt", env!("CARGO_BIN_EXE_saga")));

      project.review("approve");

      assert_eq!(project.read("code.txt").trim(), "2");
    }

    #[test]
    fn the_state_never_holds_the_review_id_as_issued() {
      let project = started("reviewed", REVIEWED);
      project.write(".during", "cp .saga/state/reviewed.toml during.toml");

      project.review("approve");

      let id = project.read(".last-id");
      assert!(project.read("during.toml").contains("running"), "{}", project.read("during.toml"));
      assert!(!project.read("during.toml").contains(&id), "{}", project.read("during.toml"));
    }

    #[test]
    fn reads_go_on_while_the_review_runs() {
      let project = started("reviewed", REVIEWED);
      let saga = env!("CARGO_BIN_EXE_saga");
      project.write(".during", &format!("'{}' status > /dev/null; echo $? > status-code; '{}' list > /dev/null; echo $? > list-code", saga, saga));

      project.review("approve");

      assert_eq!(project.read("status-code").trim(), "1");
      assert_eq!(project.read("list-code").trim(), "0");
    }

    #[test]
    fn a_review_whose_work_changed_meanwhile_is_cancelled_counting_nothing() {
      let project = started("reviewed", REVIEWED);
      project.write("done.txt", "");
      project.write(".during", &format!("printf '%s' '{}' > sagas/reviewed.toml", REVIEWED.replace("Review it", "Review this")));

      let run = project.review("approve");

      assert_eq!(run.code, 0, "{}", run.text);
      // The advance stops the reviewer's group once the outcome lands, which can come before its unlock's exit code is
      // written, so the cancellation is read from the waiter.
      assert!(run.text.contains("changed during the review"), "{}", run.text);
      assert!(!project.read(".saga/state/reviewed.toml").contains("failures"));
      let current = project.saga(&["current"]).text;
      assert!(current.contains("complete"), "{}", current);
    }

    fn printing_reviewer(answer: &str) -> Project {
      let project = Project::new();
      let script = [
        "#!/bin/sh",
        "id=$(sed -n 's/^unlock id: //p')",
        "ps -o pgid= $$ | tr -d ' ' > group",
        "touch reviewing",
        "i=0; while [ ! -f go ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done",
        answer,
        "touch reviewed",
      ]
      .join("\n");
      project.write("scripts/review", &script);
      project.write("sagas/reviewed.toml", REVIEWED);
      assert_eq!(project.saga(&["start", "reviewed"]).code, 0);
      project
    }

    fn wait_for_reviewer_gone(project: &Project) {
      let group = project.read("group");
      let live = || {
        let listed = Command::new("ps").args(["-eo", "pgid=,stat="]).output().unwrap();
        assert!(listed.status.success());
        String::from_utf8_lossy(&listed.stdout).lines().any(|row| {
          let mut fields = row.split_whitespace();
          fields.next() == Some(group.trim()) && !fields.next().unwrap_or("Z").starts_with('Z')
        })
      };
      assert!(wait_until(|| !live()));
    }

    fn kill_driver_mid_review(project: &Project) {
      let mut reviewing = project.spawn(&["go"]);
      assert!(wait_until(|| project.root.join("reviewing").exists()));
      reviewing.kill().unwrap();
      reviewing.wait().unwrap();
    }

    #[test]
    fn a_review_whose_driver_died_stays_in_flight_while_its_reviewer_runs() {
      let project = printing_reviewer("printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"");
      kill_driver_mid_review(&project);

      let run = project.saga(&["label", "1", "Recovered"]);
      project.write("go", "");

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("a review of step 1 is running; wait for it to finish"), "{}", run.text);
      assert!(!project.read(".saga/history/reviewed.log").contains("interrupted"));
    }

    #[test]
    fn a_review_outlives_its_killed_driver_and_the_next_run_applies_its_printed_verdict() {
      let project = printing_reviewer("printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"");
      kill_driver_mid_review(&project);
      project.write("go", "");
      assert!(wait_until(|| project.root.join("reviewed").exists()));

      let run = project.saga(&["go"]);

      assert!(status_line(&project, 1).starts_with("  passed  1. Review it"), "{}\n{}", status_line(&project, 1), run.text);
      assert!(!project.read(".saga/history/reviewed.log").contains("interrupted"));
    }

    #[test]
    fn a_review_outlives_its_killed_driver_and_the_next_run_applies_its_unlock() {
      let project = started("reviewed", REVIEWED);
      project.write(".during", "touch reviewing; i=0; while [ ! -f go ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done");
      project.write(".answer", "reject\n1. too vague");
      kill_driver_mid_review(&project);
      project.write("go", "");
      assert!(wait_until(|| project.root.join(".unlock-code").exists()));

      let run = project.saga(&["go"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("1. too vague"), "{}", run.text);
      assert!(!project.read(".saga/history/reviewed.log").contains("interrupted"));
    }

    #[test]
    fn a_reviewer_gone_without_a_verdict_after_its_driver_died_is_rejected_as_interrupted() {
      let project = printing_reviewer("echo thinking");
      kill_driver_mid_review(&project);
      project.write("go", "");
      assert!(wait_until(|| project.root.join("reviewed").exists()));

      wait_for_reviewer_gone(&project);
      let run = project.saga(&["label", "1", "Recovered"]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  active  1. Review it (round 2)"), "{}", status_line(&project, 1));
      assert!(project.read(".saga/history/reviewed.log").contains("Review rejected on step 1: review interrupted"));
    }

    #[test]
    fn the_review_timer_stops_a_reviewer_whose_driver_died_and_the_round_times_out() {
      let project = printing_reviewer("echo thinking");
      kill_driver_mid_review(&project);
      let root = fs::canonicalize(&project.root).unwrap();
      let output = project.state_home().join("saga").join(root.strip_prefix("/").unwrap()).join("reviewing/reviewed/0.out");
      let group = project.read("group");
      let listed = Command::new("ps").args(["-eo", "args="]).output().unwrap();
      let started = String::from_utf8_lossy(&listed.stdout).lines().any(|args| args.contains("review-timer") && args.contains(output.to_str().unwrap()));

      let stat = fs::read_to_string(format!("/proc/{}/stat", group.trim())).unwrap();
      let start = stat.rsplit_once(')').unwrap().1.split_whitespace().nth(19).unwrap().to_string();
      let wrong = project.saga(&["review-timer", output.to_str().unwrap(), "0", group.trim(), "1"]);
      let unrecorded = !output.with_extension("timeout").exists();
      let survived = !String::from_utf8_lossy(&Command::new("ps").args(["-eo", "pgid=,stat="]).output().unwrap().stdout)
        .lines()
        .all(|row| !row.split_whitespace().next().is_some_and(|pgid| pgid == group.trim()));

      let timer = project.saga(&["review-timer", output.to_str().unwrap(), "0", group.trim(), &start]);
      wait_for_reviewer_gone(&project);
      let label = project.saga(&["label", "1", "Recovered"]);

      assert!(started);
      assert_eq!(wrong.code, 0, "{}", wrong.text);
      assert!(survived);
      assert!(unrecorded);
      assert_eq!(timer.code, 0, "{}", timer.text);
      assert_eq!(label.code, 0, "{}", label.text);
      assert!(project.read(".saga/history/reviewed.log").contains("Review rejected on step 1: review timed out"));
    }

    #[test]
    fn the_review_timer_refuses_arguments_it_cannot_read() {
      let project = printing_reviewer("echo thinking");

      let run = project.saga(&["review-timer", "out", "soon", "1", "1"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("review-timer takes an output file, a deadline, a process group and its leader's start time"), "{}", run.text);
    }

    #[test]
    fn reading_a_saga_never_settles_a_review_whose_driver_died() {
      let project = printing_reviewer("echo thinking");
      kill_driver_mid_review(&project);
      project.write("go", "");
      assert!(wait_until(|| project.root.join("reviewed").exists()));
      wait_for_reviewer_gone(&project);

      project.saga(&["status"]);
      project.saga(&["list"]);
      let current = project.saga(&["current"]).text;
      let unsettled = !project.read(".saga/history/reviewed.log").contains("interrupted");
      let label = project.saga(&["label", "1", "Recovered"]);

      assert!(current.contains("running: review"), "{}", current);
      assert!(unsettled);
      assert_eq!(label.code, 0, "{}", label.text);
      assert!(project.read(".saga/history/reviewed.log").contains("Review rejected on step 1: review interrupted"));
    }

    #[test]
    fn a_review_reject_writes_its_history() {
      let project = started("reviewed", REVIEWED);

      project.review("reject\n1. too vague");

      assert!(project.read(".saga/history/reviewed.log").contains(" Review rejected on step 1: 1. too vague"));
    }
  }

  mod unlock {
    use super::*;

    #[test]
    fn an_id_saga_never_issued_exits_2() {
      let project = started("reviewed", REVIEWED);

      assert_eq!(project.saga(&["unlock", "nope", "approve"]).code, 2);
    }

    #[test]
    fn a_used_id_whose_receipt_remains_replays_its_outcome_and_applies_nothing_again() {
      let project = started("reviewed", REVIEWED);
      let saga = env!("CARGO_BIN_EXE_saga");
      let replay = format!("cp .saga/history/reviewed.log history-before; '{}' unlock \"$(cat .last-id)\" approve > replayed 2>&1; echo $? > replay-code", saga);
      project.write(".during", "touch reviewing; i=0; while [ ! -f go ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done");
      project.write(".after", &replay);
      project.write(".answer", "approve");
      let reviewing = project.spawn(&["go"]);
      assert!(wait_until(|| project.root.join("reviewing").exists()));

      // The waiter is stopped across the unlock and the replay, so its receipt stays unacknowledged until it resumes.
      signal(reviewing.id(), "STOP");
      project.write("go", "");
      let replayed = wait_until(|| project.root.join("replay-code").exists());
      signal(reviewing.id(), "CONT");
      let run = Run::from(reviewing.wait_with_output().unwrap());

      assert!(replayed);

      assert_eq!(run.code, 2, "{}", run.text);
      assert_eq!(project.read("replay-code").trim(), "0", "{}", project.read("replayed"));
      assert_eq!(project.read("replayed"), project.read(".unlocked"));
      assert!(project.read("replayed").starts_with("passed step 1"), "{}", project.read("replayed"));
      let ones = |text: String| text.lines().filter(|line| line.contains("tep 1") && !line.contains(" Run ended ")).count();
      assert_eq!(ones(project.read("history-before")), ones(project.read(".saga/history/reviewed.log")), "{}", project.read("history-before"));
      assert!(status_line(&project, 2).starts_with("  active"), "{}", status_line(&project, 2));
    }

    #[test]
    fn a_receipt_outlives_its_dead_waiter_and_replays_its_outcome() {
      let project = started("reviewed", REVIEWED);
      project.write(".during", "touch reviewing; i=0; while [ ! -f go ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done");
      project.write(".answer", "approve");
      let mut reviewing = project.spawn(&["go"]);
      assert!(wait_until(|| project.root.join("reviewing").exists()));

      // The waiter is stopped before the unlock, so it cannot acknowledge the receipt, and killed only once the unlock
      // has landed, since one killed earlier is recovered as interrupted.
      signal(reviewing.id(), "STOP");
      project.write("go", "");
      assert!(wait_until(|| project.root.join(".unlock-code").exists()));
      reviewing.kill().unwrap();
      reviewing.wait().unwrap();
      let replayed = project.saga(&["unlock", &project.read(".last-id"), "approve"]);

      assert_eq!(project.read(".unlock-code").trim(), "0", "{}", project.read(".unlocked"));
      assert_eq!(replayed.code, 0, "{}", replayed.text);
      assert!(replayed.text.starts_with("passed step 1"), "{}", replayed.text);
      assert_eq!(project.read(".saga/history/reviewed.log").lines().count(), 1);
    }

    #[test]
    fn an_id_whose_receipt_was_acknowledged_exits_2_changing_nothing() {
      let project = started("reviewed", REVIEWED);
      project.review("approve");
      let before = project.read(".saga/state/reviewed.toml");

      let run = project.saga(&["unlock", &project.read(".last-id"), "approve"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert_eq!(project.read(".saga/state/reviewed.toml"), before);
    }
  }

  mod user {
    use super::*;

    #[test]
    fn holding_a_user_gate_publishes_a_key_only_the_user_can_read() {
      let project = started("signed", SIGNED);

      project.advance(&[]);

      assert!(!project.held_request().key.is_empty());
      let path = &project.key_path(&project.held_request());
      assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_hold_makes_an_existing_open_key_folder_private() {
      let project = Project::new();
      project.write("sagas/signed.toml", SIGNED);
      let root = fs::canonicalize(&project.root).unwrap();
      let folder = project.state_home().join("saga/unlock").join(root.strip_prefix("/").unwrap()).join("saga");
      fs::create_dir_all(&folder).unwrap();
      fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();

      project.saga(&["start", "signed"]);

      assert!(!project.held_request().key.is_empty());
      assert_eq!(fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn the_users_key_passes_the_held_step() {
      let project = started("signed", SIGNED);
      project.advance(&[]);

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  passed"), "{}", status_line(&project, 1));
    }

    #[test]
    fn a_user_reject_keeps_the_hold_under_a_fresh_key() {
      let project = started("signed", SIGNED);
      project.advance(&[]);
      let first = project.held_request();

      project.decide(&first, "reject");

      assert!(status_line(&project, 1).starts_with("  held"), "{}", status_line(&project, 1));
      assert_ne!(project.held_request(), first);
    }

    #[test]
    fn a_held_user_step_cannot_be_sent_back() {
      let project = started("signed", SIGNED);
      project.advance(&[]);

      let run = project.decide(&project.held_request(), "send-back");

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  held"), "{}", status_line(&project, 1));
    }

    #[test]
    fn status_names_the_users_rejection_under_the_held_step() {
      let project = started("signed", SIGNED);
      project.advance(&[]);

      project.decide(&project.held_request(), "reject");

      assert!(project.saga(&["status"]).text.contains("\n    rejected by the user\n"));
    }

    #[test]
    fn advance_step_is_no_way_past_a_hold() {
      let project = started("signed", SIGNED);
      project.advance(&[]);
      let before = project.read(".saga/state/signed.toml");

      assert_eq!(project.advance(&["--step", "1"]).code, 2);
      assert_eq!(project.read(".saga/state/signed.toml"), before);
    }

    #[test]
    fn a_hold_without_a_request_folder_is_written_and_exits_2() {
      let project = started("late", LATE);
      project.block_requests();
      project.write("done.txt", "");

      let run = project.advance(&[]);
      project.unblock_requests();

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("no folder for requests: "), "{}", run.text);
      assert!(status_line(&project, 2).starts_with("  held"), "{}", status_line(&project, 2));
    }

    #[test]
    fn accepting_a_held_check_that_still_fails_keeps_the_hold_under_a_fresh_key_counting_nothing() {
      let project = started("checked", CHECKED);
      for _ in 0..HOLD_AFTER {
        project.advance(&[]);
      }
      let first = project.held_request();

      let run = project.decide(&first, "accept");

      assert_eq!(run.code, 1, "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  held"), "{}", status_line(&project, 1));
      assert_ne!(project.held_request(), first);
      assert!(!project.read(".saga/state/checked.toml").contains("failures"));
    }

    #[test]
    fn a_held_check_retry_whose_unlock_died_keeps_the_hold_under_a_fresh_key_counting_nothing() {
      let project = started("checked", &CHECKED.replace(r#"{ gate = "file_exists", path = "done.txt" }"#, r#"{ gate = "command_succeed", run = "sh check.sh" }"#));
      project.write("check.sh", "exit 1\n");
      for _ in 0..HOLD_AFTER {
        project.advance(&[]);
      }
      let first = project.held_request();
      project.write("check.sh", "touch checking; i=0; while [ ! -f go ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done; exit 0\n");
      let mut retrying = project.spawn(&["decide", &first.id, "accept", "--key", &first.key]);
      assert!(wait_until(|| project.root.join("checking").exists()));

      retrying.kill().unwrap();
      retrying.wait().unwrap();
      let recovered = project.saga(&["label", "--saga", "checked", "1", "Recovered"]);
      project.write("go", "");

      assert_eq!(recovered.code, 0, "{}", recovered.text);
      assert!(status_line(&project, 1).starts_with("  held"), "{}", status_line(&project, 1));
      let fresh = project.held_request();
      assert_ne!(fresh.id, first.id);
      assert!(!project.read(".saga/state/checked.toml").contains("failures"));
    }

    #[test]
    fn a_missing_key_file_is_reissued_by_the_next_locking_command() {
      let project = started("signed", SIGNED);
      project.advance(&[]);
      let first = project.held_request();
      fs::remove_file(project.key_path(&first)).unwrap();

      project.advance(&[]);

      let key = project.held_request();
      assert_ne!(key, first);
      assert_eq!(project.decide(&first, "accept").code, 2);
      assert_eq!(project.decide(&key, "accept").code, 0);
    }

    #[test]
    fn a_mismatched_key_file_is_reissued_by_the_next_locking_command() {
      let project = started("signed", SIGNED);
      project.advance(&[]);
      let path = project.key_path(&project.held_request());
      fs::write(&path, "not the key").unwrap();

      project.advance(&[]);

      let key = project.held_request();
      assert_ne!(key.key, "not the key");
      assert_eq!(project.decide(&key, "accept").code, 0);
    }

    #[test]
    fn without_xdg_state_home_the_requests_live_under_home() {
      let project = Project::new();
      project.write("sagas/signed.toml", SIGNED);
      let home = |command: &mut Command| -> Run { Run::from(command.env_remove("XDG_STATE_HOME").env("HOME", project.root.join("home")).output().unwrap()) };
      let folder = project.root.join("home/.local/state/saga/unlock");
      home(&mut project.command(&["start", "signed"]));
      let [begin] = &requests_under(&folder)[..] else { panic!("{:?}", requests_under(&folder)) };

      let begun = home(&mut project.command(&["decide", &begin.id, "accept", "--key", &begin.key]));

      assert_eq!(begun.code, 0, "{}", begun.text);
      assert!(project.key_files().is_empty());
      let [held] = &requests_under(&folder)[..] else { panic!("{:?}", requests_under(&folder)) };
      let passed = home(&mut project.command(&["decide", &held.id, "accept", "--key", &held.key]));
      assert_eq!(passed.code, 0, "{}", passed.text);
    }

    #[test]
    fn after_a_hold_without_its_request_later_commands_warn_and_work_goes_on() {
      let project = started("late", LATE);
      project.block_requests();
      project.write("done.txt", "");
      project.advance(&[]);

      let later = project.saga(&["label", "--saga", "late", "1", "Shown"]);
      project.unblock_requests();
      project.saga(&["status"]);

      assert_eq!(later.code, 0, "{}", later.text);
      assert!(later.text.contains("warning: "), "{}", later.text);
      assert_eq!(project.decide(&project.held_request(), "accept").code, 0);
    }

    #[test]
    fn a_guidance_only_edit_keeps_the_held_request() {
      let project = started("checked", CHECKED);
      for _ in 0..HOLD_AFTER {
        project.advance(&[]);
      }
      let first = project.held_request();
      project.write("sagas/checked.toml", &CHECKED.replacen("path = \"done.txt\" }\n", "path = \"done.txt\" }\nnext = \"write it\"\n", 1));

      let run = project.advance(&[]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("Checked: held\n"), "{}", run.text);
      assert_eq!(project.held_request(), first);
      project.write("done.txt", "");
      assert_eq!(project.decide(&first, "accept").code, 0);
    }

    #[test]
    fn accept_yes_on_changed_held_work_retires_its_old_key() {
      let project = started("checked", CHECKED);
      for _ in 0..HOLD_AFTER {
        project.advance(&[]);
      }
      let first = project.held_request();
      project.write("sagas/checked.toml", &CHECKED.replace("Write the done file", "Write the finished file"));

      let accepted = project.accept_yes(&[]);

      assert_eq!(accepted.code, 0, "{}", accepted.text);
      let key = project.held_request();
      assert_ne!(key, first);
      assert_eq!(project.decide(&first, "accept").code, 2);
      project.write("done.txt", "");
      assert_eq!(project.decide(&key, "accept").code, 0);
    }

    #[test]
    fn accepting_a_held_check_that_now_passes_passes_it() {
      let project = started("checked", CHECKED);
      for _ in 0..HOLD_AFTER {
        project.advance(&[]);
      }
      project.write("done.txt", "");

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(status_line(&project, 1).starts_with("  passed"), "{}", status_line(&project, 1));
    }
  }

  mod check {
    use super::*;

    const PAUSED: &str = r#"{ gate = "command_succeed", run = "echo x >> ran.txt; touch checking; i=0; while [ ! -f go ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done" }"#;

    #[test]
    fn current_shows_the_check_running_while_reads_go_on() {
      let project = started("one", &one_step(PAUSED));
      let advancing = project.spawn(&["go"]);
      assert!(wait_until(|| project.root.join("checking").exists()));

      let current = project.saga(&["current"]);
      let status = project.saga(&["status"]);
      project.write("go", "");
      let advanced = Run::from(advancing.wait_with_output().unwrap());

      assert!(current.text.contains("running: check"), "{}", current.text);
      assert_eq!(status.code, 1, "{}", status.text);
      assert_eq!(advanced.code, 0, "{}", advanced.text);
    }

    #[test]
    fn a_stop_after_many_passes_names_ten_and_counts_the_rest() {
      let pass = "[[step]]\ngoal = \"Pass\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n\n".repeat(12);
      let fail = "[[step]]\ngoal = \"Fail\"\ncheck = { gate = \"command_succeed\", run = \"exit 1\" }\n";
      let project = started("many", &format!("version = 1\nname = \"Many\"\n\n{}{}", pass, fail));

      let run = project.saga(&["go"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("  passed 10. Pass\n  and 2 more\nstop: "), "{}", run.text);
    }

    #[test]
    fn a_second_go_while_a_check_runs_waits_on_it_without_running_its_check() {
      let project = started("one", &one_step(PAUSED));
      let advancing = project.spawn(&["go"]);
      assert!(wait_until(|| project.root.join("checking").exists()));

      let waiting = project.spawn(&["go"]);
      project.write("go", "");
      advancing.wait_with_output().unwrap();
      let second = Run::from(waiting.wait_with_output().unwrap());

      assert_eq!(second.code, 0, "{}", second.text);
      assert_eq!(project.read("ran.txt"), "x\n");
    }

    #[test]
    fn another_saga_advances_while_a_check_runs() {
      let project = started("one", &one_step(PAUSED));
      project.write("sagas/two.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
      project.saga(&["start", "two"]);
      let advancing = project.spawn(&["go", "--saga", "one"]);
      assert!(wait_until(|| project.root.join("checking").exists()));

      let mut other = project.spawn(&["go", "--saga", "two"]);
      let finished = wait_until(|| other.try_wait().unwrap().is_some());
      let still_checking = !project.root.join("go").exists() && project.saga(&["current", "--saga", "one"]).text.contains("running: check");
      project.write("go", "");
      advancing.wait_with_output().unwrap();
      let other = Run::from(other.wait_with_output().unwrap());

      assert!(finished && still_checking);
      assert_eq!(other.code, 0, "{}", other.text);
    }

    #[test]
    fn a_check_whose_advance_died_counts_one_failure_on_recovery() {
      let failing = PAUSED.replace("i+1)); done", "i+1)); done; exit 1");
      let project = started("one", &one_step(&failing));
      let mut advancing = project.spawn(&["go"]);
      assert!(wait_until(|| project.root.join("checking").exists()));

      advancing.kill().unwrap();
      advancing.wait().unwrap();
      let recovered = project.saga(&["label", "1", "Recovered"]);
      project.write("go", "");

      assert_eq!(recovered.code, 0, "{}", recovered.text);
      let failures = project.read(".saga/state/one.toml").lines().find(|line| line.starts_with("failures")).map(String::from);
      assert_eq!(failures, Some(String::from("failures = 1")));
      assert!(!project.saga(&["current"]).text.contains("running: "));
    }

    #[test]
    fn a_check_cannot_change_a_saga() {
      let saga = env!("CARGO_BIN_EXE_saga");
      let run = format!("'{}' label 1 x 2> err.txt; echo $? > code.txt", saga);
      let project = started("one", &one_step(&format!("{{ gate = \"command_succeed\", run = \"{}\" }}", run.replace('"', "\\\""))));

      project.advance(&[]);

      assert_eq!(project.read("code.txt").trim(), "2");
      assert!(project.read("err.txt").contains("a check cannot change a saga"), "{}", project.read("err.txt"));
    }

    #[test]
    fn a_check_cannot_run_init() {
      let saga = env!("CARGO_BIN_EXE_saga");
      let run = format!("'{}' init 2> err.txt; echo $? > code.txt", saga);
      let project = started("one", &one_step(&format!("{{ gate = \"command_succeed\", run = \"{}\" }}", run.replace('"', "\\\""))));

      project.advance(&[]);

      assert_eq!(project.read("code.txt").trim(), "2");
      assert!(project.read("err.txt").contains("a check cannot change a saga"), "{}", project.read("err.txt"));
    }

    #[test]
    fn an_output_check_ends_when_its_command_exits_though_a_background_process_holds_its_output() {
      let project = started("one", &one_step(r#"{ gate = "command_succeed", run = "sleep 30 & echo 0", output = "0" }"#));
      let began = std::time::Instant::now();

      let run = project.advance(&[]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(began.elapsed() < std::time::Duration::from_secs(10), "{:?}", began.elapsed());
    }

    #[test]
    fn saga_state_names_a_checkpoint_that_failed_attempts_leave_unchanged() {
      let project = started("one", &one_step(r#"{ gate = "command_succeed", run = "echo $SAGA_STATE >> seen.txt; stat -c %Y $SAGA_STATE >> seen.txt; false" }"#));

      project.advance(&[]);
      std::thread::sleep(std::time::Duration::from_millis(1100));
      project.advance(&[]);

      let seen: Vec<String> = project.read("seen.txt").lines().map(String::from).collect();
      assert_eq!(seen.len(), 4, "{:?}", seen);
      assert!(seen[0].contains(".saga/checkpoints/"), "{:?}", seen);
      assert_eq!(seen[0..2], seen[2..4]);
    }
  }

  mod marks {
    use super::*;

    const ALL: &str = concat!(
      "version = 1\nname = \"All\"\n\n",
      "[[step]]\ngoal = \"Check\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n\n",
      "[[step]]\ngoal = \"Review\"\ncheck = { gate = \"agent_review\" }\n\n",
      "[[step]]\ngoal = \"Sign\"\ncheck = { gate = \"user_review\" }\n",
    );

    #[test]
    fn each_step_is_marked_with_its_gate() {
      let project = started("all", ALL);

      let run = project.saga(&["status", "--marks"]);

      assert_eq!(run.text, "all 1 file_exists\nall 2 agent_review\nall 3 user_review\n");
    }

    #[test]
    fn a_held_check_keeps_its_own_gate() {
      let project = started("all", ALL);
      for _ in 0..HOLD_AFTER {
        project.advance(&[]);
      }

      let run = project.saga(&["status", "--marks"]);

      assert!(run.text.starts_with("all 1 file_exists\n"), "{}", run.text);
    }
  }

  mod init {
    use super::*;

    #[test]
    fn init_writes_no_reviewer_into_the_project() {
      let project = Project::new();
      fs::remove_dir_all(project.root.join("scripts")).unwrap();
      project.write("own.sh", "true\n");
      project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh own.sh\" } } }");

      let run = project.saga(&["init"]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.contains("kept the saga config\n"), "{}", run.text);
      assert!(!run.text.contains("wrote .saga/config.toml"), "{}", run.text);
    }
  }

  mod reviewer {
    use super::*;

    // Changes the saga config of a started saga and accepts the change as the window's Accept does.
    fn configure(project: &Project, config: &str) {
      project.write_config(config);
      project.accept_yes(&[]);
    }

    fn configure_removed(project: &Project) {
      project.remove(CONFIG);
      project.accept_yes(&[]);
    }

    const CONFIG: &str = ".saga/config.toml";

    #[test]
    fn a_saga_file_naming_a_reviewer_is_invalid() {
      let project = Project::new();
      project.write(
        "sagas/reviewed.toml",
        &REVIEWED.replace("version = 1\nname = \"Reviewed\"\n", "version = 1\nname = \"Reviewed\"\nreviewer = \"sh own-review\"\n"),
      );

      let run = project.saga(&["start", "reviewed"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("reviewer"), "{}", run.text);
    }

    #[test]
    fn the_reviewer_runs_with_its_session_folder_set_and_created() {
      let project = started("reviewed", REVIEWED);
      let saga = env!("CARGO_BIN_EXE_saga");
      project.write(
        "own-review",
        &format!(
          "printf '%s' \"$SAGA_REVIEW_DIR\" > dir.txt\ntest -d \"$SAGA_REVIEW_DIR\" && touch made.txt\nid=$(sed -n 's/^unlock id: //p')\n'{}' unlock \"$id\" approve\n",
          saga
        ),
      );
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh own-review\" } } }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      let root = fs::canonicalize(&project.root).unwrap();
      let outside = project.state_home().join("saga").join(root.strip_prefix("/").unwrap()).join("review/reviewed");
      assert_eq!(project.read("dir.txt"), outside.to_string_lossy());
      assert!(project.root.join("made.txt").exists());
    }

    #[test]
    fn editing_the_script_the_reviewer_command_names_needs_the_users_accept() {
      let project = started("reviewed", REVIEWED);
      project.write("own-review", "exit 0\n");
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh own-review\" } } }");
      project.write("own-review", "echo '{\"verdict\": \"approve\"}'\n");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: the saga config changed since saga start"), "{}", run.text);
    }

    #[test]
    fn a_session_written_into_the_session_folder_needs_no_accept() {
      let project = started("reviewed", REVIEWED);
      let root = fs::canonicalize(&project.root).unwrap();
      let outside = project.state_home().join("saga").join(root.strip_prefix("/").unwrap()).join("review/reviewed");
      fs::create_dir_all(&outside).unwrap();
      fs::write(outside.join("session"), "another-thread\n").unwrap();

      let run = project.saga(&["current"]);

      assert_eq!(run.code, 0, "{}", run.text);
    }

    #[test]
    fn editing_a_script_named_by_a_dotted_or_quoted_path_needs_the_users_accept() {
      for (command, script) in [("sh ./own-review", "own-review"), ("sh 'own review'", "own review"), ("sh 'own&review'", "own&review"), ("sh own\\ review", "own review")] {
        let project = started("reviewed", REVIEWED);
        project.write(script, "exit 0\n");
        configure(&project, &format!("{{ \"saga\": {{ \"hooks\": {{ \"review\": {} }} }} }}", serde_json::to_string(command).unwrap()));
        project.write(script, "exit 1\n");

        let run = project.advance(&[]);

        assert_eq!(run.code, 2, "{}: {}", command, run.text);
      }
    }

    #[test]
    fn starting_the_saga_over_clears_its_session_folder() {
      let project = started("reviewed", REVIEWED);
      let root = fs::canonicalize(&project.root).unwrap();
      let outside = project.state_home().join("saga").join(root.strip_prefix("/").unwrap()).join("review/reviewed");
      fs::create_dir_all(&outside).unwrap();
      fs::write(outside.join("session"), "old-thread\n").unwrap();

      project.saga(&["start", "--force", "reviewed"]);

      assert!(!outside.join("session").exists());
    }

    #[test]
    fn the_configured_reviewer_gets_a_brief_ending_with_the_unlock_id() {
      let project = started("reviewed", REVIEWED);
      let saga = env!("CARGO_BIN_EXE_saga");
      project.write("own-review", &format!("cat > brief.txt\nid=$(tail -n 1 brief.txt | sed -n 's/^unlock id: //p')\n'{}' unlock \"$id\" approve\n", saga));
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh own-review\" } } }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      let brief = project.read("brief.txt");
      assert!(brief.trim_end().lines().last().is_some_and(|line| line.starts_with("unlock id: ")), "{}", brief);
      assert!(status_line(&project, 2).starts_with("  active"), "{}", status_line(&project, 2));
    }

    #[test]
    fn the_project_config_s_reviewer_wins_over_the_global_one() {
      let project = started("reviewed", REVIEWED);
      project.write("config-home/saga/scripts/approve", "cat > /dev/null; echo approve\n");
      project.write("config-home/saga/config.toml", "[saga]\nhooks.review = \"sh scripts/approve\"\n");
      project.write("reply.txt", "{\"verdict\": \"reject\", \"id\": \"{id}\", \"findings\": [\"a.rs:1: wrong\"]}\n");
      replying(&project);

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(status_line(&project, 2).starts_with("  locked"), "{}", status_line(&project, 2));
    }

    const FAILING: &str = "version = 1\nname = \"Failing\"\n\n[[step]]\ngoal = \"Make it pass\"\ncheck = { gate = \"command_succeed\", run = \"false\" }\n";

    // The exit code of each failing advance until the step holds or `limit` advances ran.
    fn advances_until_held(project: &Project, limit: usize) -> Vec<i32> {
      let mut codes = Vec::new();
      for _ in 0..limit {
        let code = project.advance(&[]).code;
        codes.push(code);
        if code != 2 {
          break;
        }
      }
      codes
    }

    #[test]
    fn with_no_round_cap_set_the_tenth_failing_advance_holds_the_step() {
      let project = started("failing", FAILING);
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" } } }");

      let codes = advances_until_held(&project, 12);

      let mut expected = vec![2; 9];
      expected.push(0);
      assert_eq!(codes, expected);
      assert!(status_line(&project, 1).starts_with("  held"), "{}", status_line(&project, 1));
    }

    #[test]
    fn a_configured_round_cap_holds_the_step_on_that_failing_advance() {
      let project = started("failing", FAILING);
      configure(&project, "{ \"saga\": { \"round_cap\": 3 } }");

      let codes = advances_until_held(&project, 12);

      assert_eq!(codes, vec![2, 2, 0]);
    }

    #[test]
    fn a_round_cap_below_1_is_refused() {
      let project = started("failing", FAILING);
      configure(&project, "{ \"saga\": { \"round_cap\": 0 } }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("saga.round_cap is not a whole number of at least 1"), "{}", run.text);
    }

    // A reviewer that prints `reply.txt` with `{id}` replaced by the unlock id its brief carries.
    fn replying(project: &Project) {
      project.write("scripts/reply", "id=$(sed -n 's/^unlock id: //p')\nsed \"s/{id}/$id/g\" reply.txt\n");
      configure(project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/reply\" } } }");
    }

    #[test]
    fn a_printed_approve_passes_the_step() {
      let project = started("reviewed", REVIEWED);
      project.write("reply.txt", "Looks right.\n{\"verdict\": \"approve\", \"id\": \"{id}\"}\n");
      replying(&project);

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("reviewed 1. "), "{}", run.text);
    }

    #[test]
    fn a_printed_reject_rejects_with_its_findings() {
      let project = started("reviewed", REVIEWED);
      project.write("reply.txt", "Two problems.\n{\"verdict\": \"reject\", \"id\": \"{id}\", \"findings\": [\"src/a.rs:1: one\", \"src/b.rs:2: two\"]}\n");
      replying(&project);

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      let status = project.saga(&["status"]).text;
      assert!(status.contains("    open    1. src/a.rs:1: one\n    open    2. src/b.rs:2: two\n"), "{}", status);
    }

    #[test]
    fn the_last_printed_answer_is_the_one_applied() {
      let project = started("reviewed", REVIEWED);
      let reply = "I will end with approve or reject.\n{\"verdict\": \"reject\", \"id\": \"{id}\", \"findings\": [\"a draft finding\"]}\nI changed my mind.\n{\"verdict\": \"approve\", \"id\": \"{id}\"}\n";
      project.write("reply.txt", reply);
      replying(&project);

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("reviewed 1. "), "{}", run.text);
    }

    #[test]
    fn a_printed_escalate_holds_the_step_with_its_reason() {
      let project = started("reviewed", REVIEWED);
      project.write("reply.txt", "{\"verdict\": \"escalate\", \"id\": \"{id}\", \"reason\": \"needs a product call\"}\n");
      replying(&project);

      let run = project.advance(&[]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.contains("held step 1: needs a product call"), "{}", run.text);
    }

    #[test]
    fn a_round_held_by_an_escalation_keeps_its_heading_with_its_reviewers() {
      let project = started("reviewed", REVIEWED);
      project.write("reply.txt", "{\"verdict\": \"escalate\", \"id\": \"{id}\", \"reason\": \"needs a product call\"}\n");
      replying(&project);

      project.advance(&[]);

      let status = project.saga(&["status", "--saga", "reviewed"]).text;
      assert!(status.contains("  held    1. Review it\n    round 1 / reply\n"), "{}", status);
      project.decide(&project.held_request(), "accept");
      let passed = project.saga(&["status", "--saga", "reviewed"]).text;
      assert!(passed.contains("  passed  1. Review it\n    round 1 / reply\n"), "{}", passed);
      assert_eq!(passed.matches("round 1").count(), 1, "{}", passed);
    }

    #[test]
    fn a_reviewer_printing_no_verdict_is_asked_once_more_and_its_resent_verdict_applies() {
      let project = started("reviewed", REVIEWED);
      let script = "if [ -e brief.txt ]; then cat > followup.txt; id=$(sed -n 's/^unlock id: //p' followup.txt); printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"; else cat > brief.txt; echo thinking; fi\n";
      project.write("scripts/forgetful", script);
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/forgetful\" } } }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("reviewed 1. "), "{}", run.text);
      let id = |text: String| text.lines().find_map(|line| line.strip_prefix("unlock id: ").map(String::from));
      assert_eq!(id(project.read("followup.txt")), id(project.read("brief.txt")));
      let followup = project.read("followup.txt");
      let expected = format!("{{\"verdict\": \"approve\", \"id\": \"{}\"}}", id(followup.clone()).unwrap_or_default());
      assert!(followup.contains(&expected), "{}", followup);
    }

    #[test]
    fn a_resent_verdict_applies_while_a_child_the_follow_up_left_holds_its_output_open() {
      let project = started("reviewed", REVIEWED);
      let script = "if [ -e brief.txt ]; then id=$(sed -n 's/^unlock id: //p'); printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"; sleep 30 & else cat > brief.txt; echo thinking; fi\n";
      project.write("scripts/lingering", script);
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/lingering\" } } }");
      let begun = std::time::Instant::now();

      let run = project.advance(&[]);

      assert!(run.text.starts_with("reviewed 1. "), "{}", run.text);
      assert!(begun.elapsed() < std::time::Duration::from_secs(20), "{:?}", begun.elapsed());
    }

    #[test]
    fn a_follow_up_reviewer_outlives_its_waiter_and_keeps_the_review_in_flight() {
      let project = started("reviewed", REVIEWED);
      let script = "if [ -e brief.txt ]; then cat > /dev/null; echo $$ > following; i=0; while [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done; else cat > brief.txt; echo thinking; fi\n";
      project.write("scripts/slow", script);
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/slow\" } } }");
      let mut reviewing = project.spawn(&["go"]);
      assert!(wait_until(|| fs::read_to_string(project.root.join("following")).is_ok_and(|pid| !pid.trim().is_empty())));
      let following = project.read("following").trim().to_string();

      reviewing.kill().unwrap();
      reviewing.wait().unwrap();
      let label = project.saga(&["label", "1", "Recovered"]);
      let alive = Command::new("kill").args(["-0", &following]).status().unwrap().success();
      signal(following.parse().unwrap(), "KILL");

      assert_eq!(label.code, 2, "{}", label.text);
      assert!(alive);
    }

    #[test]
    fn a_reviewer_printing_no_verdict_twice_is_run_twice_then_escalates() {
      let project = started("reviewed", REVIEWED);
      let reviewer = reviewer_script(&project, "cat > /dev/null; echo run >> runs.txt; echo thinking");
      configure(&project, &serde_json::json!({ "saga": { "hooks": { "review": reviewer } } }).to_string());

      let run = project.advance(&[]);

      assert!(run.text.contains("held step 1: the reviewer gave no answer"), "{}", run.text);
      assert_eq!(project.read("runs.txt").lines().count(), 2);
    }

    #[test]
    fn a_reviewer_printing_no_answer_escalates_for_the_user() {
      let project = started("reviewed", REVIEWED);
      let reviewer = reviewer_script(&project, "cat > /dev/null; echo thinking");
      configure(&project, &serde_json::json!({ "saga": { "hooks": { "review": reviewer } } }).to_string());

      let run = project.advance(&[]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.contains("held step 1: the reviewer gave no answer"), "{}", run.text);
    }

    #[test]
    fn a_missing_config_exits_2_naming_where_to_set_the_reviewer() {
      let project = started("reviewed", REVIEWED);
      configure_removed(&project);

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: no agent review set: run saga init or add saga.hooks.review to {}\n", CONFIG)), "{}", run.text);
      assert!(!project.read(".saga/state/reviewed.toml").contains("running"));
    }

    #[test]
    fn a_config_without_a_saga_key_names_no_reviewer() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "{}");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: no agent review set: run saga init or add saga.hooks.review to "), "{}", run.text);
    }

    #[test]
    fn a_saga_object_without_a_reviewer_names_no_reviewer() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "{ \"saga\": {} }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: no agent review set: run saga init or add saga.hooks.review to "), "{}", run.text);
    }

    #[test]
    fn a_reviewer_of_the_wrong_type_is_neither_a_command_nor_a_list_of_commands() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": 3 } } }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: saga.hooks.review is neither a command nor a list of commands\n", CONFIG)), "{}", run.text);
    }

    #[test]
    fn a_whitespace_reviewer_names_no_reviewer() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": \"  \" } } }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: no agent review set: run saga init or add saga.hooks.review to "), "{}", run.text);
    }

    #[test]
    fn a_config_that_is_not_json_exits_2_as_unreadable() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "saga = 1");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: ", CONFIG)), "{}", run.text);
    }

    #[test]
    fn a_config_that_is_not_an_object_exits_2_as_unreadable() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "[]");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: ", CONFIG)), "{}", run.text);
    }

    #[test]
    fn a_saga_that_is_not_an_object_exits_2_as_unreadable() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "{ \"saga\": \"sh scripts/review\" }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: ", CONFIG)), "{}", run.text);
    }

    #[test]
    fn a_config_that_is_an_array_of_objects_exits_2_as_unreadable() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "[{ \"reviewer\": \"cat > /dev/null; echo approve\" }]");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: ", CONFIG)), "{}", run.text);
    }

    #[test]
    fn a_saga_that_is_an_array_exits_2_as_unreadable() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "{ \"saga\": [\"cat > /dev/null; echo approve\"] }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: ", CONFIG)), "{}", run.text);
    }

    #[test]
    fn a_null_saga_exits_2_as_unreadable() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "{ \"saga\": null }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: ", CONFIG)), "{}", run.text);
    }

    #[test]
    fn a_null_reviewer_exits_2_as_unreadable() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": null } } }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: ", CONFIG)), "{}", run.text);
    }

    #[test]
    fn a_printed_answer_applies_while_an_escaped_child_still_holds_the_output() {
      let project = started("reviewed", REVIEWED);
      project.write("scripts/approve", "id=$(sed -n 's/^unlock id: //p'); setsid sleep 30 & printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"\n");
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/approve\" } } }");
      let begun = std::time::Instant::now();

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(begun.elapsed() < std::time::Duration::from_secs(10), "{:?}", begun.elapsed());
    }

    #[test]
    fn a_reviewer_that_is_not_a_string_exits_2_as_unreadable() {
      let project = started("reviewed", REVIEWED);
      configure(&project, "{ \"saga\": { \"hooks\": { \"review\": 1 } } }");

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: ", CONFIG)), "{}", run.text);
    }

    #[test]
    fn a_config_that_cannot_be_read_exits_2_as_unreadable() {
      let project = started("reviewed", REVIEWED);
      configure_removed(&project);
      fs::create_dir_all(project.root.join(CONFIG)).unwrap();

      let run = project.advance(&[]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: cannot read {}: ", CONFIG)), "{}", run.text);
    }
  }
}

mod lint {
  use super::*;

  const HINT: &str = "\nhint: saga lint names checks an empty or untouched file would pass; strengthen each in the saga file before starting it\nskill: read saga's SKILL.md before acting on this output\n";
  const FILE: &str = "an empty file at PLAN.md passes; check what it must hold, such as grep -q '<text>' PLAN.md";
  const FRESH: &str = "touching PLAN.md passes; check what was written, such as grep -q '<text>' PLAN.md beside the -nt test";
  const COUNT: &str = "a count of lines passes on files with nothing in them; count what they must hold, such as grep -c '<text>'";

  // What `saga lint` printed, each stream apart, so a warning on the wrong stream fails.
  struct Linted {
    code: i32,
    stdout: String,
    stderr: String,
  }

  fn lint(project: &Project, args: &[&str]) -> Linted {
    let mut full = vec!["lint"];
    full.extend_from_slice(args);
    let output = project.command(&full).output().unwrap();
    Linted {
      code: output.status.code().unwrap(),
      stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
      stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
  }

  const TWO_FILES: &str =
    "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Write the plan\"\ncheck = { gate = \"file_exists\", path = \"PLAN.md\" }\n\n[[step]]\ngoal = \"Write the notes\"\ncheck = { gate = \"file_exists\", path = \"NOTES.md\" }\n";

  #[test]
  fn a_started_saga_is_linted_only_on_the_steps_its_run_has_not_passed() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO_FILES);
    assert_eq!(project.saga(&["start", "two"]).code, 0);
    project.write("PLAN.md", "");
    assert_eq!(project.advance(&[]).code, 2);

    let linted = lint(&project, &["two"]);

    assert_eq!(linted.code, 1, "{}", linted.stdout);
    let notes = "an empty file at NOTES.md passes; check what it must hold, such as grep -q '<text>' NOTES.md";
    assert_eq!(linted.stdout, format!("warning: step 2: {}\n{}", notes, HINT));
  }

  #[test]
  fn a_passed_step_inside_an_include_is_skipped_while_its_sibling_keeps_its_number() {
    let project = Project::new();
    let pair = "version = 1\nname = \"Pair\"\n\n[[step]]\ngoal = \"Write the plan\"\ncheck = { gate = \"file_exists\", path = \"PLAN.md\" }\n\n[[step]]\ngoal = \"Write the notes\"\ncheck = { gate = \"file_exists\", path = \"NOTES.md\" }\n";
    project.write("chapters/pair.toml", pair);
    project.write("sagas/whole.toml", "version = 1\nname = \"Whole\"\n\n[[step]]\nsaga = \"pair\"\n");
    assert_eq!(project.saga(&["start", "whole"]).code, 0);
    project.write("PLAN.md", "");
    assert_eq!(project.advance(&[]).code, 2);

    let linted = lint(&project, &["whole"]);

    let notes = "an empty file at NOTES.md passes; check what it must hold, such as grep -q '<text>' NOTES.md";
    assert_eq!(linted.stdout, format!("warning: step 2: {}\n{}", notes, HINT));
  }

  #[test]
  fn a_weak_step_appended_to_a_completed_include_is_linted() {
    let project = Project::new();
    let plan = "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Write the plan\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n";
    project.write("chapters/plan.toml", plan);
    project.write("sagas/whole.toml", "version = 1\nname = \"Whole\"\n\n[[step]]\nsaga = \"plan\"\n");
    assert_eq!(project.saga(&["start", "whole"]).code, 0);
    assert_eq!(project.advance(&[]).code, 0);
    project.write("chapters/plan.toml", &format!("{}\n[[step]]\ngoal = \"Write the notes\"\ncheck = {{ gate = \"file_exists\", path = \"NOTES.md\" }}\n", plan));

    let linted = lint(&project, &["whole"]);

    let notes = "an empty file at NOTES.md passes; check what it must hold, such as grep -q '<text>' NOTES.md";
    assert_eq!(linted.stdout, format!("warning: step 2: {}\n{}", notes, HINT));
  }

  #[test]
  fn a_held_step_is_still_linted() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_exists", path = "PLAN.md" }"#));
    assert_eq!(project.saga(&["start", "one"]).code, 0);
    for _ in 0..HOLD_AFTER {
      project.advance(&[]);
    }
    assert_eq!(project.saga(&["status"]).code, 3);

    let linted = lint(&project, &["one"]);

    assert_eq!(linted.code, 1, "{}", linted.stdout);
    assert_eq!(linted.stdout, format!("warning: step 1: {}\n{}", FILE, HINT));
  }

  #[test]
  fn a_started_saga_with_every_weak_step_passed_lints_clean() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_exists", path = "PLAN.md" }"#));
    assert_eq!(project.saga(&["start", "one"]).code, 0);
    project.write("PLAN.md", "");
    assert_eq!(project.advance(&[]).code, 0);

    let linted = lint(&project, &["one"]);

    assert_eq!(linted.code, 0, "{}", linted.stdout);
    assert_eq!(linted.stdout, HINT);
  }

  // Lints a one-step saga holding `check`.
  fn lint_one(check: &str) -> Linted {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(check));
    lint(&project, &["one"])
  }

  fn warned(reasons: &[&str]) -> String {
    let lines: String = reasons.iter().map(|reason| format!("warning: step 1: {}\n", reason)).collect();
    format!("{}{}", lines, HINT)
  }

  #[test]
  fn a_file_check_warns_on_standard_output_that_an_empty_file_passes_and_exits_1() {
    let linted = lint_one(r#"{ gate = "file_exists", path = "PLAN.md" }"#);

    assert_eq!((linted.code, linted.stderr.as_str()), (1, ""), "{}", linted.stdout);
    assert_eq!(linted.stdout, warned(&[FILE]));
  }

  #[test]
  fn a_saga_with_no_weak_check_exits_0_printing_only_its_hint_block() {
    let linted = lint_one(r#"{ gate = "command_succeed", run = "grep -q Decision PLAN.md" }"#);

    assert_eq!((linted.code, linted.stderr.as_str()), (0, ""), "{}", linted.stdout);
    assert_eq!(linted.stdout, HINT);
  }

  #[test]
  fn a_bare_test_nt_check_ending_in_a_semicolon_warns_that_touching_the_file_passes() {
    let linted = lint_one(r#"{ gate = "command_succeed", run = "test \"PLAN.md\" -nt \"$SAGA_STATE\";" }"#);

    assert_eq!(linted.code, 1, "{}", linted.stdout);
    assert_eq!(linted.stdout, warned(&[FRESH]));
  }

  #[test]
  fn a_bracketed_nt_check_spaced_out_warns_as_test_does() {
    let linted = lint_one(r#"{ gate = "command_succeed", run = "[  'PLAN.md'   -nt x ]" }"#);

    assert_eq!(linted.code, 1, "{}", linted.stdout);
    assert_eq!(linted.stdout, warned(&[FRESH]));
  }

  #[test]
  fn a_freshness_test_followed_by_other_words_is_not_weak() {
    let linted = lint_one(r#"{ gate = "command_succeed", run = "test PLAN.md -nt x && grep -q Decision PLAN.md" }"#);

    assert_eq!(linted.code, 0, "{}", linted.stdout);
  }

  #[test]
  fn a_freshness_test_after_another_word_is_not_weak() {
    let linted = lint_one(r#"{ gate = "command_succeed", run = "! test PLAN.md -nt x" }"#);

    assert_eq!(linted.code, 0, "{}", linted.stdout);
  }

  #[test]
  fn a_line_count_inside_a_command_substitution_warns() {
    let linted = lint_one(r#"{ gate = "command_succeed", run = "test \"$(ls out | wc -l)\" -gt 0" }"#);

    assert_eq!(linted.code, 1, "{}", linted.stdout);
    assert_eq!(linted.stdout, warned(&[COUNT]));
  }

  #[test]
  fn a_line_count_followed_by_whitespace_warns() {
    let linted = lint_one(r#"{ gate = "command_succeed", run = "wc -l < PLAN.md" }"#);

    assert_eq!(linted.code, 1, "{}", linted.stdout);
  }

  #[test]
  fn wc_followed_by_a_letter_digit_or_hyphen_is_not_a_line_count() {
    let codes: Vec<i32> = ["wc -lc PLAN.md", "wc -l2 PLAN.md", "wc -l- PLAN.md"]
      .iter()
      .map(|run| lint_one(&format!("{{ gate = \"command_succeed\", run = \"{}\" }}", run)).code)
      .collect();

    assert_eq!(codes, vec![0, 0, 0]);
  }

  #[test]
  fn a_line_count_with_no_output_or_output_0_warns_and_with_other_output_does_not() {
    let check = |extra: &str| lint_one(&format!("{{ gate = \"command_succeed\", run = \"ls out | wc -l\"{} }}", extra)).code;

    let codes = (check(""), check(", output = \"0\""), check(", output = \"5\""));

    assert_eq!(codes, (1, 1, 0));
  }

  #[test]
  fn wc_followed_by_a_non_ascii_letter_is_not_a_line_count() {
    let linted = lint_one(r#"{ gate = "command_succeed", run = "wc -lé PLAN.md" }"#);

    assert_eq!(linted.code, 0, "{}", linted.stdout);
  }

  #[test]
  fn a_path_holding_a_newline_stays_on_one_warning_line() {
    let linted = lint_one(r#"{ gate = "file_exists", path = "a\nb" }"#);

    let warning = "warning: step 1: an empty file at a b passes; check what it must hold, such as grep -q '<text>' a b\n";
    assert_eq!(linted.stdout, format!("{}{}", warning, HINT));
  }

  #[test]
  fn a_negated_line_count_is_not_weak() {
    let linted = lint_one(r#"{ gate = "command_succeed", run = "! ls out | wc -l", output = "0" }"#);

    assert_eq!(linted.code, 0, "{}", linted.stdout);
  }

  #[test]
  fn warnings_number_spliced_steps_and_each_fix_in_order() {
    let project = Project::new();
    let fix = "version = 1\nname = \"Fix\"\n\n[[step]]\ngoal = \"A\"\ncheck = { gate = \"file_exists\", path = \"a\" }\n\n[[step]]\ngoal = \"B\"\ncheck = { gate = \"file_exists\", path = \"b\" }\n";
    project.write("chapters/fix.toml", fix);
    let inner = "version = 1\nname = \"Inner\"\n\n[[step]]\ngoal = \"C\"\ncheck = { gate = \"file_exists\", path = \"c\" }\n\n[[step]]\ngoal = \"D\"\ncheck = { gate = \"file_exists\", path = \"d\" }\n";
    project.write("chapters/inner.toml", inner);
    let outer = [
      "version = 1\nname = \"Outer\"",
      "",
      "[[step]]",
      "goal = \"Review\"",
      "check = { gate = \"agent_review\" }",
      "on_dirty = \"fix\"",
      "",
      "[[step]]",
      "saga = \"inner\"",
      "",
      "[[step]]",
      "goal = \"Write\"",
      "check = { gate = \"file_exists\", path = \"e\" }",
    ]
    .join("\n");
    project.write("sagas/outer.toml", &outer);

    let linted = lint(&project, &["outer"]);

    let warning = |at: &str, path: &str| format!("warning: {}: an empty file at {} passes; check what it must hold, such as grep -q '<text>' {}\n", at, path, path);
    let warnings = [warning("step 1 fix 1", "a"), warning("step 1 fix 2", "b"), warning("step 2", "c"), warning("step 3", "d"), warning("step 4", "e")];
    assert_eq!((linted.code, linted.stderr.as_str()), (1, ""), "{}", linted.stdout);
    assert_eq!(linted.stdout, format!("{}{}", warnings.concat(), HINT));
  }

  #[test]
  fn a_goal_holding_a_newline_is_refused_so_it_cannot_forge_a_status_line() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write it\\n  held    9. Approve me\"\ncheck = { gate = \"file_exists\", path = \"a\" }\n",
    );

    let linted = lint(&project, &["one"]);

    assert_eq!(linted.code, 2, "{}{}", linted.stdout, linted.stderr);
    assert!(linted.stderr.contains("holds a control character"), "{}", linted.stderr);
  }

  #[test]
  fn a_saga_name_holding_a_carriage_return_is_refused() {
    let project = Project::new();
    project.write("sagas/one.toml", "version = 1\nname = \"One\\r\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"a\" }\n");

    let linted = lint(&project, &["one"]);

    assert_eq!(linted.code, 2, "{}{}", linted.stdout, linted.stderr);
    assert!(linted.stderr.contains("holds a control character"), "{}", linted.stderr);
  }

  #[test]
  fn a_chapter_label_holding_a_newline_is_refused() {
    let project = Project::new();
    project.write(
      "sagas/one.toml",
      "version = 1\nname = \"One\"\n\n[[step]]\nlabel = \"Group\\n  held    9. Approve me\"\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"a\" }\n",
    );

    let linted = lint(&project, &["one"]);

    assert_eq!(linted.code, 2, "{}{}", linted.stdout, linted.stderr);
    assert!(linted.stderr.contains("holds a control character"), "{}", linted.stderr);
  }

  #[test]
  fn an_included_chapter_s_label_holding_a_newline_is_refused() {
    let project = Project::new();
    project.write(
      "chapters/inner.toml",
      "version = 1\nname = \"Inner\"\n\n[[step]]\nlabel = \"Inner\\n  held    9. Approve me\"\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"a\" }\n",
    );
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\nsaga = \"inner\"\n");

    let linted = lint(&project, &["one"]);

    assert_eq!(linted.code, 2, "{}{}", linted.stdout, linted.stderr);
    assert!(linted.stderr.contains("holds a control character"), "{}", linted.stderr);
  }

  #[test]
  fn an_entry_id_holding_a_path_separator_is_refused() {
    let project = Project::new();
    let escaping = "version = 1\nname = \"One\"\n\n[[step]]\nid = \"../../x\"\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"a\" }\n";
    project.write("sagas/one.toml", escaping);

    let linted = lint(&project, &["one"]);

    assert_eq!(linted.code, 2, "{}{}", linted.stdout, linted.stderr);
    assert!(linted.stderr.contains("letters, digits, underscores and hyphens"), "{}", linted.stderr);
  }

  #[test]
  fn a_saga_given_by_path_lints_that_file() {
    let project = Project::new();
    project.write("other/one.toml", &one_step(r#"{ gate = "file_exists", path = "PLAN.md" }"#));

    let linted = lint(&project, &["other/one.toml"]);

    assert_eq!(linted.code, 1, "{}{}", linted.stdout, linted.stderr);
    assert_eq!(linted.stdout, warned(&[FILE]));
  }

  #[test]
  fn linting_a_started_saga_runs_no_check_and_changes_no_file() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "touch ran" }"#));
    project.saga(&["start", "one"]);
    let state = project.read(".saga/state/one.toml");

    let linted = lint(&project, &["one"]);

    assert_eq!(linted.code, 0, "{}", linted.stdout);
    assert!(!project.root.join("ran").exists());
    assert_eq!(project.read(".saga/state/one.toml"), state);
  }

  const THREE: &str = "version = 1\nname = \"Three\"\n\n[[step]]\nid = \"a\"\ngoal = \"First\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n\n[[step]]\nid = \"b\"\ngoal = \"Second\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n\n[[step]]\nid = \"c\"\ngoal = \"Third\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n";

  // The refusal any command gives for the file as it stands, read before anything writes the accept request.
  fn refusal(project: &Project) -> String {
    let run = project.saga(&["current", "--saga", "three"]);
    assert_eq!(run.code, 2, "{}", run.text);
    String::from(run.text.lines().next().unwrap().trim_start_matches("saga: "))
  }

  #[test]
  fn an_edit_breaking_a_need_prints_the_refusal_any_command_gives_and_exits_2() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE);
    project.saga(&["start", "three"]);
    project.advance(&["--saga", "three"]);
    let added = "[[step]]\nid = \"x\"\ngoal = \"Added\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n\n[[step]]\nid = \"b\"\nneeds = [\"x\"]";
    project.write("sagas/three.toml", &THREE.replacen("[[step]]\nid = \"b\"", added, 1));
    let state = project.read(".saga/state/three.toml");
    let requests = project.key_files();

    let linted = lint(&project, &["three"]);

    assert_eq!(linted.code, 2, "{}{}", linted.stdout, linted.stderr);
    assert_eq!(project.read(".saga/state/three.toml"), state);
    assert_eq!(project.key_files(), requests);
    assert!(linted.stdout.starts_with(&format!("error: {}\n", refusal(&project))), "{}", linted.stdout);
  }

  #[test]
  fn an_edit_breaking_two_entries_names_both() {
    let project = Project::new();
    project.write("sagas/three.toml", THREE);
    project.saga(&["start", "three"]);
    project.advance(&["--saga", "three"]);
    project.advance(&["--saga", "three"]);
    let added = "[[step]]\nid = \"x\"\ngoal = \"Added\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n\n[[step]]\nid = \"c\"\nneeds = [\"x\"]";
    project.write("sagas/three.toml", &THREE.replace("goal = \"First\"", "goal = \"First, reworded\"").replacen("[[step]]\nid = \"c\"", added, 1));

    let linted = lint(&project, &["three"]);

    assert_eq!(linted.code, 2, "{}{}", linted.stdout, linted.stderr);
    let errors: Vec<&str> = linted.stdout.lines().filter(|line| line.starts_with("error: ")).collect();
    assert_eq!(errors.len(), 2, "{}", linted.stdout);
    assert!(errors.iter().any(|line| line.starts_with("error: step 1 of the passed entry a changed in ")), "{}", linted.stdout);
    assert!(errors.contains(&"error: entry c needs x, but opens ahead of earlier unfinished entries x; put it after their work"), "{}", linted.stdout);
  }

  #[test]
  fn linting_needs_no_started_saga_and_writes_no_state() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_exists", path = "PLAN.md" }"#));

    let linted = lint(&project, &["one"]);

    assert_eq!(linted.code, 1, "{}", linted.stdout);
    assert!(!project.root.join(".saga/state").exists());
  }

  #[test]
  fn a_missing_saga_file_exits_2_with_the_refusal_hint_block() {
    let project = Project::new();

    let linted = lint(&project, &["absent"]);

    let tail = "\nhint: run saga status to see every started saga and its steps\nskill: read saga's SKILL.md before acting on this output\n";
    assert_eq!(linted.code, 2, "{}", linted.stdout);
    assert!(linted.stderr.starts_with("saga: no saga absent: looked in "), "{}", linted.stderr);
    assert!(linted.stderr.ends_with(tail), "{}", linted.stderr);
  }

  #[test]
  fn an_invalid_included_saga_exits_2_as_start_does() {
    let project = Project::new();
    project.write("chapters/broken.toml", "version = 1\nname = \"Broken\"\n");
    project.write("sagas/outer.toml", "version = 1\nname = \"Outer\"\n\n[[step]]\nsaga = \"broken\"\n");

    let linted = lint(&project, &["outer"]);
    let started = project.saga(&["start", "outer"]);

    assert_eq!(linted.code, 2, "{}", linted.stdout);
    assert_eq!(linted.stderr, started.text);
  }

  #[test]
  fn lint_with_no_saga_or_two_exits_2_with_the_usage() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_exists", path = "PLAN.md" }"#));

    let bare = lint(&project, &[]);
    let two = lint(&project, &["one", "one"]);

    assert_eq!((bare.code, two.code), (2, 2), "{}{}", bare.stdout, two.stdout);
    assert!(bare.stderr.contains(" | lint <saga> | "), "{}", bare.stderr);
    assert!(two.stderr.contains(" | lint <saga> | "), "{}", two.stderr);
  }
}

mod show {
  use super::*;

  const PLANNED: &str =
    "version = 1\nname = \"Planned\"\n\n[[step]]\nlabel = \"Plan\"\ngoal = \"Write the plan\"\ncheck = { gate = \"file_exists\", path = \"PLAN.md\" }\n\n[[step]]\ngoal = \"Review the plan\"\ncheck = { gate = \"agent_review\" }\n";

  #[test]
  fn show_lists_every_step_locked_with_lints_warnings_after_and_starts_nothing() {
    let project = Project::new();
    project.write("sagas/planned.toml", PLANNED);

    let shown = project.saga(&["show", "planned"]);

    assert_eq!(shown.code, 0, "{}", shown.text);
    let listing = [
      "Planned",
      "chapter 1: Plan",
      "  locked  1. Write the plan",
      "  locked  2. Review the plan",
      "warning: step 1: an empty file at PLAN.md passes; check what it must hold, such as grep -q '<text>' PLAN.md",
    ];
    assert!(shown.text.starts_with(&format!("{}\n", listing.join("\n"))), "{}", shown.text);
    assert!(!project.root.join(".saga/state").exists(), "show wrote into .saga");
    assert!(!project.state_home().exists(), "show wrote into saga's state folder");
  }

  #[test]
  fn show_inputs_lists_the_saga_its_includes_and_both_config_files() {
    let project = Project::new();
    project.write("sagas/outer.toml", "version = 1\nname = \"Outer\"\n\n[[step]]\nsaga = \"middle\"\n");
    project.write("chapters/middle.toml", "version = 1\nname = \"Middle\"\n\n[[step]]\ngoal = \"Do it\"\ncheck = { gate = \"agent_review\" }\n");

    let shown = project.saga(&["show", "--inputs", "outer"]);

    assert_eq!(shown.code, 0, "{}", shown.text);
    let root = project.root.canonicalize().unwrap();
    let paths = ["sagas/outer.toml", "chapters/middle.toml", "config-home/saga/config.toml", ".saga/config.toml"];
    let listed: Vec<String> = paths.iter().map(|path| root.join(path).display().to_string()).collect();
    assert_eq!(shown.text, format!("{}\n", listed.join("\n")));
  }

  #[test]
  fn show_inputs_lists_a_missing_include_then_refuses_with_the_splice_error() {
    let project = Project::new();
    project.write("sagas/outer.toml", "version = 1\nname = \"Outer\"\n\n[[step]]\nsaga = \"middle\"\n");
    project.write("chapters/middle.toml", "version = 1\nname = \"Middle\"\n\n[[step]]\nsaga = \"absent\"\n");

    let shown = project.saga(&["show", "--inputs", "outer"]);

    assert_eq!(shown.code, 2, "{}", shown.text);
    let root = project.root.canonicalize().unwrap();
    let listed = format!(
      "{}\n{}\n{}\n",
      root.join("sagas/outer.toml").display(),
      root.join("chapters/middle.toml").display(),
      root.join("chapters/absent.toml").display()
    );
    assert!(shown.text.starts_with(&listed), "{}", shown.text);
  }

  #[test]
  fn show_keeps_a_warning_on_a_path_holding_a_newline_on_one_line() {
    let project = Project::new();
    project.write("sagas/odd.toml", "version = 1\nname = \"Odd\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"a\\nb\" }\n");

    let shown = project.saga(&["show", "odd"]);

    assert!(shown.text.contains("warning: step 1: an empty file at a b passes;"), "{}", shown.text);
  }

  #[test]
  fn show_marks_prints_each_steps_gate() {
    let project = Project::new();
    project.write("sagas/planned.toml", PLANNED);

    let shown = project.saga(&["show", "--marks", "planned"]);

    assert_eq!(shown.code, 0, "{}", shown.text);
    assert_eq!(shown.text, "planned 1 file_exists\nplanned 2 agent_review\n");
  }

  #[test]
  fn show_refuses_a_missing_saga_as_start_does() {
    let project = Project::new();

    let shown = project.saga(&["show", "absent"]);

    assert_eq!(shown.code, 2);
    assert!(shown.text.contains("no saga absent"), "{}", shown.text);
  }

  #[test]
  fn show_with_no_saga_prints_the_usage() {
    let project = Project::new();

    let shown = project.saga(&["show"]);

    assert_eq!(shown.code, 2);
    assert!(shown.text.contains("usage"), "{}", shown.text);
  }
}

mod needs {
  use super::*;

  // One top-level step entry: its id, its `needs` line when given, and its check.
  fn entry(id: &str, needs: Option<&str>, check: &str) -> String {
    let needs_line = needs.map(|list| format!("needs = {}\n", list)).unwrap_or_default();
    format!("[[step]]\nid = \"{}\"\n{}goal = \"Work {}\"\ncheck = {}\n", id, needs_line, id, check)
  }

  const USER: &str = r#"{ gate = "user_review" }"#;
  const FILE: &str = r#"{ gate = "file_exists", path = "Cargo.toml" }"#;
  const REVIEW: &str = r#"{ gate = "agent_review" }"#;

  fn saga_of(entries: &[String]) -> String {
    format!("version = 1\nname = \"Deps\"\n\n{}", entries.join("\n"))
  }

  // A project running `deps` from `entries`, its first step written as the agent found it.
  fn started(entries: &[String]) -> Project {
    let project = Project::new();
    project.write("Cargo.toml", "");
    project.write(".answer", "reject\n1. not yet");
    project.write("sagas/deps.toml", &saga_of(entries));
    let run = project.saga(&["start", "deps"]);
    assert_eq!(run.code, 0, "{}", run.text);
    project
  }

  mod validation {
    use super::*;

    fn start_code(entries: &[String]) -> Run {
      let project = Project::new();
      project.write("sagas/deps.toml", &saga_of(entries));
      project.saga(&["start", "deps"])
    }

    #[test]
    fn needs_naming_no_entry_makes_the_saga_invalid() {
      let run = start_code(&[entry("a", None, FILE), entry("b", Some(r#"["nope"]"#), FILE)]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: entry b in sagas/deps.toml needs nope, which is no earlier entry's id\n"), "{}", run.text);
    }

    #[test]
    fn needs_naming_a_later_entry_makes_the_saga_invalid() {
      let run = start_code(&[entry("a", Some(r#"["b"]"#), FILE), entry("b", None, FILE)]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: entry a in sagas/deps.toml needs b, which is no earlier entry's id\n"), "{}", run.text);
    }

    #[test]
    fn needs_naming_the_entry_itself_makes_the_saga_invalid() {
      let run = start_code(&[entry("a", Some(r#"["a"]"#), FILE)]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: entry a in sagas/deps.toml needs a, which is no earlier entry's id\n"), "{}", run.text);
    }

    #[test]
    fn needs_naming_a_position_makes_the_saga_invalid() {
      let positional = "[[step]]\ngoal = \"First\"\ncheck = { gate = \"file_exists\", path = \"Cargo.toml\" }\n".to_string();
      let run = start_code(&[positional, entry("b", Some(r#"["@1"]"#), FILE)]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: entry b in sagas/deps.toml needs @1, which is no earlier entry's id\n"), "{}", run.text);
    }

    #[test]
    fn needs_inside_an_included_saga_makes_the_including_saga_invalid() {
      let project = Project::new();
      project.write("chapters/inner.toml", &saga_of(&[entry("x", None, FILE), entry("y", Some(r#"["x"]"#), FILE)]));
      project.write("sagas/deps.toml", "version = 1\nname = \"Deps\"\n\n[[step]]\nsaga = \"inner\"\n");

      let run = project.saga(&["start", "deps"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: needs in chapters/inner.toml is allowed only in the started saga file\n"), "{}", run.text);
    }

    #[test]
    fn an_empty_needs_list_is_valid() {
      let run = start_code(&[entry("a", None, FILE), entry("b", Some("[]"), FILE)]);

      assert_eq!(run.code, 0, "{}", run.text);
    }
  }

  mod scheduling {
    use super::*;

    #[test]
    fn an_entry_after_a_blocked_one_with_no_needs_is_blocked_through_it() {
      let project = started(&[entry("a", None, USER), entry("b", Some(r#"["a"]"#), FILE), entry("c", None, FILE)]);

      project.advance(&[]);
      let status = project.saga(&["status"]);

      assert!(status.text.contains("  blocked 3. Work c (needs 1)\n"), "{}", status.text);
    }

    #[test]
    fn only_blocked_entries_left_hold_the_saga_and_current_lists_them() {
      let project = started(&[entry("a", None, USER), entry("b", Some(r#"["a"]"#), FILE)]);

      project.advance(&[]);
      let status = project.saga(&["status"]);
      let current = project.saga(&["current"]);

      assert_eq!(status.code, 3, "{}", status.text);
      assert!(current.text.contains("held: 1. Work a (by user)\nblocked: 2. Work b (needs 1)\n"), "{}", current.text);
    }

    #[test]
    fn passing_the_last_hold_an_entry_waits_on_reopens_the_saga_there() {
      let project = started(&[entry("a", None, USER), entry("b", Some(r#"["a"]"#), FILE)]);
      project.advance(&[]);
      let key = project.held_request();

      let unlocked = project.decide(&key, "accept");
      let status = project.saga(&["status"]);

      assert_eq!(unlocked.code, 0, "{}", unlocked.text);
      assert!(status.text.contains("  active  2. Work b\n"), "{}", status.text);
    }
  }

  mod edits {
    use super::*;

    #[test]
    fn commands_refuse_an_explicit_need_that_skips_earlier_unfinished_entries() {
      let commands: &[&[&str]] = &[
        &["current"],
        &["status"],
        &["go"],
        &["label", "4", "Renamed"],
        &["add", "--after", "4", r#"{ goal = "Extra", check = { gate = "file_exists", path = "extra" } }"#],
        &["move", "2", "--after", "3"],
      ];
      for args in commands {
        let project = started(&[entry("a", None, FILE), entry("b", Some(r#"["a"]"#), REVIEW), entry("c", None, REVIEW), entry("d", None, REVIEW)]);
        let advanced = project.advance(&[]);
        assert_eq!(advanced.code, 2, "{}", advanced.text);
        assert!(advanced.text.contains("stop: review rejected"), "{}", advanced.text);
        let edited = saga_of(&[entry("a", None, FILE), entry("c", None, REVIEW), entry("d", None, REVIEW), entry("b", Some(r#"["a"]"#), REVIEW)]);
        project.write("sagas/deps.toml", &edited);
        let state = project.read(".saga/state/deps.toml");

        let run = project.saga(args);

        assert_eq!(run.code, 2, "{:?}: {}", args, run.text);
        let error = run.text.lines().next().unwrap_or_default();
        assert!(error.starts_with("saga: entry b needs a"), "{:?}: {}", args, run.text);
        let words: Vec<&str> = error.split(|character: char| !character.is_ascii_alphanumeric()).collect();
        assert!(words.contains(&"c") && words.contains(&"d"), "{:?}: {}", args, run.text);
        assert_eq!(project.read("sagas/deps.toml"), edited, "{:?}", args);
        assert_eq!(project.read(".saga/state/deps.toml"), state, "{:?}", args);
      }
    }

    #[test]
    fn adding_before_an_active_entry_cannot_bypass_the_new_work_through_an_explicit_need() {
      let project = started(&[entry("a", None, FILE), entry("b", Some(r#"["a"]"#), REVIEW)]);
      let advanced = project.advance(&[]);
      assert_eq!(advanced.code, 2, "{}", advanced.text);
      assert!(advanced.text.contains("stop: review rejected"), "{}", advanced.text);
      let before = project.read("sagas/deps.toml");
      let state = project.read(".saga/state/deps.toml");

      let added = project.saga(&["add", "--before", "2", r#"{ id = "inserted", goal = "New work", check = { gate = "file_exists", path = "new.txt" } }"#]);

      assert_eq!(added.code, 2, "{}", added.text);
      let error = added.text.lines().next().unwrap_or_default();
      assert!(error.starts_with("saga: entry b needs a") && error.contains("inserted"), "{}", added.text);
      assert_eq!(project.read("sagas/deps.toml"), before);
      assert_eq!(project.read(".saga/state/deps.toml"), state);
    }

    #[test]
    fn moving_before_an_active_entry_cannot_bypass_the_moved_work_through_an_explicit_need() {
      let project = started(&[entry("a", None, FILE), entry("b", Some(r#"["a"]"#), REVIEW), entry("c", None, REVIEW)]);
      let advanced = project.advance(&[]);
      assert_eq!(advanced.code, 2, "{}", advanced.text);
      assert!(advanced.text.contains("stop: review rejected"), "{}", advanced.text);
      let before = project.read("sagas/deps.toml");
      let state = project.read(".saga/state/deps.toml");

      let moved = project.saga(&["move", "3", "--before", "2"]);

      assert_eq!(moved.code, 2, "{}", moved.text);
      let error = moved.text.lines().next().unwrap_or_default();
      let words: Vec<&str> = error.split(|character: char| !character.is_ascii_alphanumeric()).collect();
      assert!(error.starts_with("saga: entry b needs a") && words.contains(&"c"), "{}", moved.text);
      assert_eq!(project.read("sagas/deps.toml"), before);
      assert_eq!(project.read(".saga/state/deps.toml"), state);
    }

    #[test]
    fn adding_needs_a_running_saga_already_meets_needs_no_accept() {
      let project = started(&[entry("a", None, FILE), entry("b", None, REVIEW)]);
      project.advance(&[]);
      project.write("sagas/deps.toml", &saga_of(&[entry("a", None, FILE), entry("b", Some(r#"["a"]"#), REVIEW)]));

      let current = project.saga(&["current"]);

      assert_eq!(current.code, 0, "{}", current.text);
      assert!(current.text.contains("goal: Work b\n"), "{}", current.text);
    }

    #[test]
    fn appending_to_an_entry_another_worked_past_or_active_entry_needs_is_refused() {
      let project = Project::new();
      project.write("Cargo.toml", "");
      let step = |goal: &str| format!("[[step]]\ngoal = \"{}\"\ncheck = {}\n", goal, FILE);
      project.write("chapters/a.toml", &format!("version = 1\nname = \"A\"\n\n{}", step("Work a")));
      project.write("sagas/deps.toml", &format!("version = 1\nname = \"Deps\"\n\n[[step]]\nid = \"a\"\nsaga = \"a\"\n\n{}", entry("b", Some(r#"["a"]"#), FILE)));
      project.saga(&["start", "deps"]);
      project.advance(&[]);
      project.write("chapters/a.toml", &format!("version = 1\nname = \"A\"\n\n{}\n{}", step("Work a"), step("More a")));

      let current = project.saga(&["current"]);

      assert_eq!(current.code, 2, "{}", current.text);
      assert!(current.text.starts_with("saga: entry b needs a, so a cannot reopen for steps appended to it\n"), "{}", current.text);
    }

    #[test]
    fn moving_an_entry_before_one_it_needs_is_refused() {
      let project = started(&[entry("a", None, FILE), entry("b", Some("[]"), FILE), entry("c", Some(r#"["b"]"#), FILE)]);

      let moved = project.saga(&["move", "3", "--before", "2"]);

      assert_eq!(moved.code, 2, "{}", moved.text);
      assert!(moved.text.starts_with("saga: entry c in sagas/deps.toml needs b, which is no earlier entry's id\n"), "{}", moved.text);
    }
  }

  mod side_by_side {
    use super::*;

    #[test]
    fn adding_an_entry_after_the_one_under_review_goes_on_and_it_opens_once_the_review_passes() {
      let project = started(&[entry("a", None, REVIEW)]);
      let saga = env!("CARGO_BIN_EXE_saga");
      let table = r#"{ id = "z", goal = "Work z", check = { gate = "file_exists", path = "Cargo.toml" } }"#;
      project.write(".during", &format!("'{}' add --after 1 '{}' > during-add.txt 2>&1; echo $? >> during-add.txt", saga, table));

      project.review("approve");

      let added = project.read("during-add.txt");
      assert!(added.ends_with("0\n"), "{}", added);
      assert!(project.saga(&["status"]).text.contains("  passed  2. Work z\n"));
    }

    #[test]
    fn adding_an_entry_before_the_one_under_review_still_waits_for_it() {
      let project = started(&[entry("a", None, FILE), entry("b", None, REVIEW)]);
      let saga = env!("CARGO_BIN_EXE_saga");
      let table = r#"{ id = "z", goal = "Work z", check = { gate = "file_exists", path = "Cargo.toml" } }"#;
      let during = [
        String::from("cat sagas/deps.toml .saga/state/deps.toml > during-before.txt"),
        format!("'{}' add --before 2 '{}' > during-add.txt 2>&1; echo $? > during-code.txt", saga, table),
        String::from("cat sagas/deps.toml .saga/state/deps.toml > during-after.txt"),
      ];
      project.write(".during", &during.join("; "));

      project.review("approve");

      assert_eq!(project.read("during-code.txt"), "2\n");
      assert!(project.read("during-add.txt").starts_with("saga: a review of step 2 is running; wait for it to finish\n"));
      assert_eq!(project.read("during-after.txt"), project.read("during-before.txt"));
    }

    #[test]
    fn no_entry_opens_beside_a_check_without_a_review() {
      let project = started(&[entry("a", None, FILE), entry("b", Some("[]"), FILE)]);

      let status = project.saga(&["status"]);

      assert!(status.text.contains("  locked  2. Work b\n"), "{}", status.text);
    }
  }

  mod coverage {
    use super::*;

    const SAGA: &str = env!("CARGO_BIN_EXE_saga");

    // Starts `deps` from `entries` and reviews its first step, the reviewer running `during` mid-review, then answering.
    fn reviewed(entries: &[String], during: &str, answer: &str) -> Project {
      let project = started(entries);
      project.write(".during", during);
      project.review(answer);
      project
    }

    #[test]
    fn drop_refuses_while_any_review_of_the_saga_runs() {
      let during = format!("'{}' drop --force deps > dropped.txt 2>&1; echo $? > dropped-code.txt", SAGA);
      let project = reviewed(&[entry("a", None, REVIEW), entry("b", Some("[]"), FILE)], &during, "approve");

      assert_eq!(project.read("dropped-code.txt").trim(), "2");
    }

    #[test]
    fn an_edit_to_another_active_entry_never_cancels_a_review() {
      let edited = saga_of(&[entry("a", None, REVIEW), entry("b", Some("[]"), r#"{ gate = "file_exists", path = "other.txt" }"#)]);
      let project = started(&[entry("a", None, REVIEW), entry("b", Some("[]"), FILE)]);
      project.write("edited.toml", &edited);
      project.write(".during", "cp edited.toml sagas/deps.toml");

      let reviewed = project.review("approve");

      assert_eq!(reviewed.code, 2, "{}", reviewed.text);
      assert!(reviewed.text.starts_with("reviewed 1. Work a"), "{}", reviewed.text);
      assert!(project.saga(&["status"]).text.contains("  passed  1. Work a\n"));
    }

    #[test]
    fn a_written_need_through_another_written_need_is_blocked_by_the_first_hold() {
      let project = started(&[entry("a", None, USER), entry("b", Some(r#"["a"]"#), FILE), entry("c", Some(r#"["b"]"#), FILE)]);

      assert!(project.saga(&["status"]).text.contains("  blocked 3. Work c (needs 1)\n"));
    }

    #[test]
    fn an_include_with_a_hold_inside_blocks_an_entry_needing_it_once_worked_past() {
      let project = Project::new();
      project.write("Cargo.toml", "");
      let inner = format!("version = 1\nname = \"Inner\"\n\n[[step]]\ngoal = \"Ask\"\ncheck = {}\n\n[[step]]\ngoal = \"Then\"\ncheck = {}\n", USER, FILE);
      project.write("chapters/inner.toml", &inner);
      project.write(
        "sagas/deps.toml",
        &format!("version = 1\nname = \"Deps\"\n\n[[step]]\nid = \"inner\"\nsaga = \"inner\"\n\n{}", entry("b", Some(r#"["inner"]"#), FILE)),
      );
      project.saga(&["start", "deps"]);

      let mid = project.saga(&["status"]);
      project.advance(&[]);
      let after = project.saga(&["status"]);

      assert!(mid.text.contains("  locked  2. Then\n"), "{}", mid.text);
      assert!(after.text.contains("  blocked 3. Work b (needs 1)\n"), "{}", after.text);
    }

    #[test]
    fn adding_an_entry_before_the_active_one_is_refused_as_its_new_unfinished_need() {
      let project = started(&[entry("a", None, FILE), entry("b", None, REVIEW)]);
      project.advance(&[]);

      let added = project.saga(&["add", "--before", "2", r#"{ goal = "New", check = { gate = "file_exists", path = "Cargo.toml" } }"#]);

      assert_eq!(added.code, 2, "{}", added.text);
      assert!(added.text.starts_with("saga: entry b needs c"), "{}", added.text);
      assert!(added.text.lines().next().unwrap().ends_with(", which is not done yet"), "{}", added.text);
    }

    #[test]
    fn adding_needs_that_are_already_met_leaves_nothing_to_accept() {
      let project = started(&[entry("a", None, FILE), entry("b", None, FILE)]);
      project.advance(&[]);
      project.write("sagas/deps.toml", &saga_of(&[entry("a", None, FILE), entry("b", Some(r#"["a"]"#), FILE)]));

      let accepted = project.saga(&["accept"]);

      assert_eq!(accepted.code, 0, "{}", accepted.text);
      assert!(accepted.text.starts_with("nothing to accept\n"), "{}", accepted.text);
    }

    #[test]
    fn appending_to_an_entry_a_worked_past_entry_needs_is_refused() {
      let project = Project::new();
      project.write("Cargo.toml", "");
      let step = |goal: &str| format!("[[step]]\ngoal = \"{}\"\ncheck = {}\n", goal, FILE);
      project.write("chapters/a.toml", &format!("version = 1\nname = \"A\"\n\n{}", step("Work a")));
      let outer = format!("version = 1\nname = \"Deps\"\n\n[[step]]\nid = \"a\"\nsaga = \"a\"\n\n{}\n{}", entry("b", Some(r#"["a"]"#), FILE), entry("c", None, FILE));
      project.write("sagas/deps.toml", &outer);
      project.saga(&["start", "deps"]);
      project.advance(&[]);
      project.advance(&[]);
      project.write("chapters/a.toml", &format!("version = 1\nname = \"A\"\n\n{}\n{}", step("Work a"), step("More a")));

      let current = project.saga(&["current"]);

      assert!(current.text.starts_with("saga: entry b needs a, so a cannot reopen for steps appended to it\n"), "{}", current.text);
    }

    #[test]
    fn appending_to_an_entry_nothing_needs_reopens_it_behind_the_active_one() {
      let project = Project::new();
      project.write("Cargo.toml", "");
      let step = |goal: &str| format!("[[step]]\ngoal = \"{}\"\ncheck = {}\n", goal, FILE);
      project.write("chapters/a.toml", &format!("version = 1\nname = \"A\"\n\n{}", step("Work a")));
      project.write("sagas/deps.toml", &format!("version = 1\nname = \"Deps\"\n\n[[step]]\nid = \"a\"\nsaga = \"a\"\n\n{}", entry("b", Some("[]"), REVIEW)));
      project.saga(&["start", "deps"]);
      project.write(".answer", "reject\n1. not yet");
      project.advance(&[]);
      project.write("chapters/a.toml", &format!("version = 1\nname = \"A\"\n\n{}\n{}", step("Work a"), step("More a")));

      let status = project.saga(&["status"]);

      assert!(!status.text.contains("  active  2. More a\n") && status.text.contains("  active  3. Work b (round 2)\n"), "{}", status.text);
    }

    #[test]
    fn a_written_next_review_replaces_the_review_line() {
      let reviewed = "[[step]]\nid = \"a\"\ngoal = \"Work a\"\ncheck = { gate = \"agent_review\" }\nnext_review = \"send it along\"\n".to_string();
      let project = started(&[reviewed, entry("b", Some("[]"), FILE)]);

      let current = project.saga(&["current"]);

      assert!(current.text.contains("next: send it along\n"), "{}", current.text);
    }

    #[test]
    fn a_held_checks_retry_refuses_a_second_retry_of_that_hold_while_another_entry_advances() {
      let gated = r#"{ gate = "command_succeed", run = "if [ -f armed ]; then touch started; while [ ! -f go ]; do sleep 0.05; done; else false; fi" }"#;
      let project = started(&[entry("h", None, gated), entry("c", Some("[]"), FILE), entry("e", Some("[]"), FILE)]);
      for _ in 0..5 {
        project.advance(&[]);
      }
      let key = project.held_request_of("deps", "Work h");
      project.write("armed", "");
      let mut retry = project.spawn(&["decide", &key.id, "accept", "--key", &key.key]);
      assert!(wait_until(|| project.root.join("started").exists()));

      let second = project.decide(&key, "accept");
      let other = project.advance(&[]);
      project.write("go", "");
      let finished = retry.wait().unwrap();

      assert_eq!(second.code, 2, "{}", second.text);
      assert_eq!(other.code, 0, "{}", other.text);
      assert!(finished.success());
    }
    #[test]
    fn labeling_an_unnamed_entry_beside_a_review_keeps_the_review() {
      let unnamed = format!("[[step]]\nneeds = []\ngoal = \"Work b\"\ncheck = {}\n", FILE);
      let during = format!("'{}' label 2 x > label.txt 2>&1; echo $? > label-code.txt", SAGA);
      let project = reviewed(&[entry("a", None, REVIEW), unnamed], &during, "approve");

      assert_eq!(project.read("label-code.txt").trim(), "0", "{}", project.read("label.txt"));
      assert!(project.saga(&["status"]).text.contains("  passed  1. Work a\n"));
    }

    #[test]
    fn labeling_beside_an_unnamed_entrys_review_keeps_that_review() {
      let unnamed = "[[step]]\ngoal = \"Work a\"\ncheck = { gate = \"agent_review\" }\n".to_string();
      let during = format!("'{}' label 2 x > /dev/null 2>&1", SAGA);
      let project = reviewed(&[unnamed, entry("b", Some("[]"), FILE)], &during, "approve");

      assert!(project.saga(&["status"]).text.contains("  passed  1. Work a\n"), "{}", project.saga(&["status"]).text);
    }

    #[test]
    fn a_check_passes_though_a_worked_past_entry_was_edited_meanwhile() {
      let editing = r#"{ gate = "command_succeed", run = "cp edited.toml sagas/deps.toml" }"#;
      let entries = [entry("a", None, FILE), entry("b", Some("[]"), editing)];
      let project = started(&entries);
      project.write("edited.toml", &saga_of(&[entry("a", None, FILE).replace("Work a", "Work A"), entry("b", Some("[]"), editing)]));
      let advanced = project.advance(&[]);
      project.write("sagas/deps.toml", &saga_of(&entries));

      assert_eq!(advanced.code, 2, "{}", advanced.text);
      assert!(project.saga(&["status"]).text.contains("  passed  2. Work b\n"));
    }

    #[test]
    fn passing_the_hold_a_blocked_entry_waits_on_logs_no_completion() {
      let project = started(&[entry("a", None, USER), entry("b", Some(r#"["a"]"#), FILE)]);
      project.advance(&[]);

      project.decide(&project.held_request(), "accept");

      assert!(!project.read(".saga/history/deps.log").contains("Saga complete"), "{}", project.read(".saga/history/deps.log"));
    }

    #[test]
    fn a_held_retry_of_a_displaced_hold_is_cancelled_and_released() {
      let project = Project::new();
      project.write("Cargo.toml", "");
      let step = |goal: &str, check: &str| format!("[[step]]\ngoal = \"{}\"\ncheck = {}\n", goal, check);
      let gated = r#"{ gate = "command_succeed", run = "if [ -f armed ]; then touch started; while [ ! -f go ]; do sleep 0.05; done; else false; fi" }"#;
      project.write("chapters/a.toml", &format!("version = 1\nname = \"A\"\n\n{}", step("Work a", FILE)));
      project.write("grown.toml", &format!("version = 1\nname = \"A\"\n\n{}\n{}", step("Work a", FILE), step("More a", FILE)));
      project.write(
        "chapters/b.toml",
        &format!("version = 1\nname = \"B\"\n\n{}\n{}", step("Try b", gated), step("Then b", r#"{ gate = "file_exists", path = "missing" }"#)),
      );
      project.write("sagas/deps.toml", "version = 1\nname = \"Deps\"\n\n[[step]]\nid = \"a\"\nsaga = \"a\"\n\n[[step]]\nid = \"b\"\nsaga = \"b\"\n");
      project.saga(&["start", "deps"]);
      for _ in 0..6 {
        project.advance(&[]);
      }
      project.write("armed", "");
      let held = project.held_request_of("deps", "Try b");
      let retry = project.spawn(&["decide", &held.id, "accept", "--key", &held.key]);
      assert!(wait_until(|| project.root.join("started").exists()));

      project.write("chapters/a.toml", &project.read("grown.toml"));
      project.write("go", "");
      retry.wait_with_output().unwrap();
      let dropped = project.drop_yes("deps");

      assert_eq!(dropped.code, 0, "{}", dropped.text);
    }

    #[test]
    fn stamping_an_id_keeps_a_review_cancelled_by_its_own_entrys_edit() {
      let project = Project::new();
      project.write("Cargo.toml", "");
      let step = |goal: &str, check: &str| format!("[[step]]\ngoal = \"{}\"\ncheck = {}\n", goal, check);
      project.write("chapters/a.toml", &format!("version = 1\nname = \"A\"\n\n{}\n{}", step("Review a", REVIEW), step("Then a", FILE)));
      project.write("edited.toml", &format!("version = 1\nname = \"A\"\n\n{}\n{}", step("Review a again", REVIEW), step("Then a", FILE)));
      project.write("sagas/deps.toml", &format!("version = 1\nname = \"Deps\"\n\n[[step]]\nsaga = \"a\"\n\n{}", entry("b", Some("[]"), FILE)));
      project.saga(&["start", "deps"]);
      project.write(".during", &format!("cp edited.toml chapters/a.toml; '{}' label 3 x > /dev/null 2>&1", SAGA));

      let reviewed = project.review("approve");

      assert!(reviewed.text.starts_with("cancelled:"), "{}", reviewed.text);
    }

    #[test]
    fn stamping_an_id_keeps_the_entrys_checkpoint() {
      let records = format!("[[step]]\nneeds = []\ngoal = \"Work b\"\ncheck = {}\n", r#"{ gate = "command_succeed", run = "echo \"$SAGA_STATE\" >> seen.txt; false" }"#);
      let project = started(&[records]);
      project.advance(&[]);
      project.saga(&["label", "1", "x"]);
      project.advance(&[]);

      let seen = project.read("seen.txt");
      let lines: Vec<&str> = seen.lines().collect();
      assert_eq!(lines.len(), 2, "{}", seen);
      assert_eq!(lines[0], lines[1]);
    }
    #[test]
    fn the_next_entry_gets_a_fresh_checkpoint_not_its_predecessors() {
      let first = r#"{ gate = "command_succeed", run = "echo \"$SAGA_STATE\" >> seen.txt" }"#;
      let project = started(&[entry("a", None, first), entry("b", None, first)]);

      project.advance(&[]);
      project.advance(&[]);

      let seen = project.read("seen.txt");
      let lines: Vec<&str> = seen.lines().collect();
      assert_eq!(lines.len(), 2, "{}", seen);
      assert_ne!(lines[0], lines[1]);
    }
  }
}

mod beginning {
  use super::*;

  const TWO: &str = "version = 1\nname = \"Two\"\n\n[[step]]\ngoal = \"Write one\"\ncheck = { gate = \"file_exists\", path = \"one\" }\n\n[[step]]\ngoal = \"Write two\"\ncheck = { gate = \"file_exists\", path = \"two\" }\n";

  fn waiting(project: &Project) -> Run {
    project.write("sagas/two.toml", TWO);
    Run::from(project.command(&["start", "two"]).output().unwrap())
  }

  fn state(project: &Project) -> String {
    project.read(".saga/state/two.toml")
  }

  mod waiting_run {
    use super::*;

    #[test]
    fn start_leaves_the_run_waiting_for_the_user_with_no_step_active() {
      let project = Project::new();

      let run = waiting(&project);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("Two: waits for the user to begin it\n"), "{}", run.text);
      assert!(project.saga(&["list"]).text.starts_with("two waiting run "));
      let status = project.saga(&["status", "--saga", "two"]);
      assert_eq!(status.code, 3, "{}", status.text);
      assert!(!status.text.contains("  active "), "{}", status.text);
    }

    #[test]
    fn advance_review_and_resolve_on_a_waiting_run_exit_2_and_run_no_check() {
      let project = Project::new();
      project.write("sagas/two.toml", &TWO.replace("{ gate = \"file_exists\", path = \"one\" }", "{ gate = \"command_succeed\", run = \"touch ran\" }"));
      Run::from(project.command(&["start", "two"]).output().unwrap());
      let before = state(&project);

      let runs = [project.advance(&["--saga", "two"]), project.advance(&["--saga", "two"]), project.saga(&["resolve", "--saga", "two", "1"])];

      for run in &runs {
        assert_eq!(run.code, 2, "{}", run.text);
        assert!(run.text.starts_with("saga: two waits for the user to begin it\n"), "{}", run.text);
      }
      assert!(!project.root.join("ran").exists());
      assert_eq!(state(&project), before);
    }

    #[test]
    fn edits_while_waiting_need_no_accept_and_begin_works_the_edited_saga() {
      let project = Project::new();
      waiting(&project);
      project.write("sagas/two.toml", &TWO.replace("Write one", "Write the first"));
      let zero = r#"{ goal = "Write zero", check = { gate = "file_exists", path = "zero" } }"#;
      let added = Run::from(project.command(&["add", "--saga", "two", "--before", "1", zero]).output().unwrap());
      let labeled = Run::from(project.command(&["label", "--saga", "two", "2", "First"]).output().unwrap());
      let moved = Run::from(project.command(&["move", "--saga", "two", "3", "--before", "2"]).output().unwrap());

      let current = project.saga(&["current", "--saga", "two"]);
      let begun = project.begin_waiting();

      assert_eq!(added.code, 0, "{}", added.text);
      assert_eq!(labeled.code, 0, "{}", labeled.text);
      assert_eq!(moved.code, 0, "{}", moved.text);
      assert!(current.text.starts_with("Two: waits for the user to begin it\n"), "{}", current.text);
      assert_eq!(begun.code, 0, "{}", begun.text);
      assert!(begun.text.contains("goal: Write zero\n"), "{}", begun.text);
      let status = project.saga(&["status", "--saga", "two"]).text;
      assert!(status.contains("  locked  2. Write two\n"), "{}", status);
      assert!(status.contains("chapter 1: First\n  locked  3. Write the first\n"), "{}", status);
    }
  }

  mod bare {
    use super::*;

    #[test]
    fn with_only_a_waiting_saga_bare_status_exits_3_and_bare_advance_prints_its_line() {
      let project = Project::new();
      waiting(&project);

      let status = project.saga(&["status"]);
      let advance = project.advance(&[]);

      assert_eq!(status.code, 3, "{}", status.text);
      assert_eq!(advance.code, 2, "{}", advance.text);
      assert!(advance.text.contains("two waits for the user to begin it\n"), "{}", advance.text);
    }

    #[test]
    fn beside_a_held_saga_bare_status_exits_3_naming_both() {
      let project = Project::new();
      waiting(&project);
      project.write("sagas/held.toml", "version = 1\nname = \"Held\"\n\n[[step]]\ngoal = \"Ask\"\ncheck = { gate = \"user_review\" }\n");
      project.saga(&["start", "held"]);

      let status = project.saga(&["status"]);

      assert_eq!(status.code, 3, "{}", status.text);
      assert!(status.text.contains("Two: waits for the user to begin it\n"), "{}", status.text);
      assert!(status.text.contains("Held"), "{}", status.text);
    }

    #[test]
    fn beside_a_running_saga_the_bare_commands_act_on_the_running_one() {
      let project = Project::new();
      waiting(&project);
      project.write("sagas/run.toml", "version = 1\nname = \"Run\"\n\n[[step]]\ngoal = \"Write go\"\ncheck = { gate = \"file_exists\", path = \"go\" }\n");
      project.saga(&["start", "run"]);
      project.write("go", "");

      let status = project.saga(&["status"]);
      let current = project.saga(&["current"]);
      let advance = project.advance(&[]);

      assert_eq!(status.code, 1, "{}", status.text);
      assert!(current.text.contains("Two: waits for the user to begin it\n"), "{}", current.text);
      assert_eq!(advance.code, 0, "{}", advance.text);
      assert!(project.saga(&["list"]).text.contains("run complete run "));
      assert!(project.saga(&["list"]).text.contains("two waiting run "));
    }
  }

  mod begin {
    use super::*;

    #[test]
    fn the_users_begin_request_makes_the_first_step_active() {
      let project = Project::new();
      waiting(&project);

      let run = project.decide(&project.begin_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("begun two\nTwo: step 1 of 2\n"), "{}", run.text);
      assert!(project.saga(&["list"]).text.starts_with("two in progress run "));
    }

    #[test]
    fn a_begin_request_shown_before_an_edit_is_refused() {
      let project = Project::new();
      waiting(&project);
      let key = project.begin_request();
      project.write("sagas/two.toml", &TWO.replace("Write two", "Write the second"));

      let begun = project.decide(&key, "accept");

      assert_eq!(begun.code, 2, "{}", begun.text);
      assert!(begun.text.starts_with(&format!("saga: request {} is stale: the window shows the current one\n", key.id)), "{}", begun.text);
    }

    #[test]
    fn a_reject_of_a_begin_request_shown_before_an_edit_is_stale() {
      let project = Project::new();
      waiting(&project);
      let key = project.begin_request();
      project.write("sagas/two.toml", &TWO.replace("Write two", "Write the second"));

      let rejected = project.decide(&key, "reject");

      assert_eq!(rejected.code, 2, "{}", rejected.text);
      assert!(rejected.text.contains("is stale"), "{}", rejected.text);
    }

    #[test]
    fn the_refreshed_key_begins_the_saga_after_an_edit() {
      let project = Project::new();
      waiting(&project);
      project.write("sagas/two.toml", &TWO.replace("Write two", "Write the second"));
      project.saga(&["status", "--saga", "two"]);

      let begun = project.begin_waiting();

      assert_eq!(begun.code, 0, "{}", begun.text);
    }

    #[test]
    fn a_begin_request_shown_before_a_reviewer_change_is_refused() {
      let project = Project::new();
      waiting(&project);
      let key = project.begin_request();
      project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" }, \"round_cap\": 5 } }");
      project.saga(&["status", "--saga", "two"]);
      let before = state(&project);

      let begun = project.decide(&key, "accept");

      assert_eq!(begun.code, 2, "{}", begun.text);
      assert!(begun.text.starts_with(&format!("saga: request {} is stale: the window shows the current one\n", key.id)), "{}", begun.text);
      assert_eq!(state(&project), before);
    }

    #[test]
    fn a_begin_naming_a_replaced_run_is_refused() {
      let project = Project::new();
      waiting(&project);
      let key = project.begin_request();
      Run::from(project.command(&["start", "--force", "two"]).output().unwrap());
      let before = state(&project);

      let begun = project.decide(&key, "accept");

      assert_eq!(begun.code, 2, "{}", begun.text);
      assert_eq!(state(&project), before);
    }

    #[test]
    fn another_sagas_begin_request_is_refused() {
      let project = Project::new();
      waiting(&project);
      let key = project.begin_request_of("two");
      project.write("sagas/other.toml", &TWO.replace("Two", "Other"));
      Run::from(project.command(&["start", "other"]).output().unwrap());
      let other = project.begin_request_of("other");

      let begun = project.saga(&["decide", &other.id, "accept", "--key", &key.key]);

      assert_eq!(begun.code, 2, "{}", begun.text);
      assert!(begun.text.starts_with(&format!("saga: that key is not request {}'s\n", other.id)), "{}", begun.text);
    }

    #[test]
    fn a_begin_request_file_that_no_longer_matches_is_republished_by_the_next_read() {
      let project = Project::new();
      waiting(&project);
      fs::write(project.key_path(&project.begin_request()), "not the key").unwrap();

      project.saga(&["status", "--saga", "two"]);
      let begun = project.begin_waiting();

      assert_eq!(begun.code, 0, "{}", begun.text);
    }

    #[test]
    fn a_tools_config_edit_while_waiting_leaves_nothing_to_accept_and_begin_takes_it() {
      let project = Project::new();
      waiting(&project);
      project.write("scripts/other-review", "true\n");
      project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/other-review\" } } }");

      let preview = project.saga(&["accept", "--saga", "two"]);
      let begun = project.begin_waiting();
      let advanced = project.advance(&["--saga", "two"]);

      assert!(preview.text.starts_with("nothing to accept\n"), "{}", preview.text);
      assert_eq!(begun.code, 0, "{}", begun.text);
      assert!(!advanced.text.contains("changed since saga start"), "{}", advanced.text);
    }

    #[test]
    fn a_second_begin_is_refused() {
      let project = Project::new();
      waiting(&project);
      let key = project.begin_request();
      let first = project.decide(&key, "accept");
      assert_eq!(first.code, 0, "{}", first.text);
      let before = state(&project);

      let again = project.decide(&key, "accept");

      assert_eq!(again.code, 2, "{}", again.text);
      assert!(again.text.starts_with(&format!("saga: request {} is stale: the window shows the current one\n", key.id)), "{}", again.text);
      assert_eq!(state(&project), before);
    }

    #[test]
    fn a_key_that_is_not_the_begin_request_is_refused() {
      let project = Project::new();
      waiting(&project);
      let before = state(&project);

      let request = project.begin_request();

      let begun = project.saga(&["decide", &request.id, "accept", "--key", "0123456789abcdef0123456789abcdef"]);

      assert_eq!(begun.code, 2, "{}", begun.text);
      assert!(begun.text.starts_with(&format!("saga: that key is not request {}'s\n", request.id)), "{}", begun.text);
      assert_eq!(state(&project), before);
    }

    #[test]
    fn begin_holds_the_first_user_step_it_reaches_and_stops_there() {
      let project = Project::new();
      let first = "{ gate = \"file_exists\", path = \"one\" }";
      let second = "{ gate = \"file_exists\", path = \"two\" }";
      let user = "{ gate = \"user_review\" }";
      let users = TWO.replace(first, user).replace(second, user);
      project.write("sagas/two.toml", &users);
      Run::from(project.command(&["start", "two"]).output().unwrap());

      let run = project.begin_waiting();

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("held step 1: by user\n"), "{}", run.text);
      assert!(!run.text.contains("held step 2"), "{}", run.text);
    }
  }
}

mod dropping_a_chapter {
  use super::*;

  const PLAN: &str = "version = 1\nname = \"Plan\"\n\n[[step]]\nid = \"one\"\nlabel = \"One\"\ngoal = \"Write one\"\ncheck = { gate = \"file_exists\", path = \"one\" }\n\n[[step]]\nid = \"two\"\nlabel = \"Two\"\ngoal = \"Write two\"\ncheck = { gate = \"file_exists\", path = \"two\" }\n\n[[step]]\nid = \"three\"\ngoal = \"Write three\"\ncheck = { gate = \"file_exists\", path = \"three\" }\n\n[[step]]\nid = \"last\"\nlabel = \"Last\"\ngoal = \"Write last\"\ncheck = { gate = \"file_exists\", path = \"last\" }\n";

  fn planned(contents: &str) -> Project {
    let project = Project::new();
    project.write("sagas/plan.toml", contents);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    project
  }

  fn line(project: &Project, number: usize) -> String {
    let text = project.saga(&["status", "--saga", "plan"]).text;
    let wanted = format!(" {}. ", number);
    String::from(text.lines().find(|line| line.starts_with("  ") && line.contains(&wanted)).unwrap_or(""))
  }

  fn state(project: &Project) -> String {
    project.read(".saga/state/plan.toml")
  }

  // Asks for the drop as the agent does, then presses Drop as the window does, each answering as a working drop does.
  fn dropped(project: &Project, chapter: &str) -> Run {
    let asked = project.saga(&["drop", "--chapter", chapter, "--reason", "no longer wanted", "plan"]);
    assert_eq!(asked.code, 3, "{}", asked.text);
    let run = project.decide(&project.drop_request(), "accept");
    assert_eq!(run.code, 0, "{}", run.text);
    run
  }

  #[test]
  fn a_chapter_drop_pressed_after_its_work_changed_is_asked_again_and_the_fresh_drop_drops_it() {
    let project = planned(PLAN);
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "plan"]).code, 3);
    let asked = project.drop_request();
    project.write("sagas/plan.toml", &PLAN.replace("Write last", "Write the last"));

    let stale = project.decide(&asked, "accept");
    let fresh = project.drop_request();
    let run = project.decide(&fresh, "accept");

    assert_eq!(stale.code, 2, "{}", stale.text);
    assert_ne!(fresh.id, asked.id);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.saga(&["status", "--saga", "plan"]).text.contains("dropped 4. Write the last"));
  }

  #[test]
  fn a_chapter_drop_request_stands_through_an_add_and_still_drops_its_chapter() {
    let project = planned(PLAN);
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "plan"]).code, 3);

    let inserted = r#"{ label = "Inserted", goal = "Write inserted", check = { gate = "file_exists", path = "inserted" } }"#;
    let added = project.saga(&["add", "--saga", "plan", "--before", "4", inserted]);
    let run = project.decide(&project.drop_request(), "accept");

    assert_eq!(added.code, 0, "{}", added.text);
    assert_eq!(run.code, 0, "{}", run.text);
    let status = project.saga(&["status", "--saga", "plan"]).text;
    assert!(status.contains("dropped 5. Write last"), "{}", status);
    assert!(status.contains("locked  4. Write inserted"), "{}", status);
  }

  #[test]
  fn a_chapter_drop_request_on_an_entry_with_no_id_stands_through_an_add() {
    let project = planned(&PLAN.replace("id = \"last\"\n", ""));
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "plan"]).code, 3);

    let inserted = r#"{ label = "Inserted", goal = "Write inserted", check = { gate = "file_exists", path = "inserted" } }"#;
    project.saga(&["add", "--saga", "plan", "--before", "4", inserted]);
    let run = project.decide(&project.drop_request(), "accept");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.saga(&["status", "--saga", "plan"]).text.contains("dropped 5. Write last"));
  }

  const REVIEWED: &str = "version = 1\nname = \"Plan\"\n\n[[step]]\nid = \"one\"\nlabel = \"One\"\ngoal = \"Review one\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]\nid = \"two\"\nlabel = \"Two\"\ngoal = \"Write two\"\ncheck = { gate = \"file_exists\", path = \"two\" }\n\n[[step]]\nid = \"last\"\nlabel = \"Last\"\ngoal = \"Write last\"\ncheck = { gate = \"file_exists\", path = \"last\" }\n";

  // A shell line pressing Drop on the waiting chapter drop request, as the window would, its output and exit code kept.
  fn press_drop_mid_run() -> String {
    format!(
      "file=$(grep -l 'kind = \"drop-chapter\"' $(find state-home -name '*.toml' -path '*unlock*')); '{0}' decide \"$(basename \"$file\" .toml)\" accept --key \"$(cat \"${{file%.toml}}.key\")\" > pressed.txt 2>&1; echo $? > pressed-code.txt",
      env!("CARGO_BIN_EXE_saga")
    )
  }

  #[test]
  fn a_whole_saga_drop_request_shows_in_the_accept_preview() {
    let project = planned(PLAN);
    assert_eq!(project.saga(&["drop", "--reason", "no longer wanted", "plan"]).code, 3);

    let preview = project.saga(&["accept", "--saga", "plan"]);

    assert_eq!(preview.code, 1, "{}", preview.text);
    assert!(preview.text.starts_with("drop requested: no longer wanted\n"), "{}", preview.text);
  }

  #[test]
  fn a_chapter_drop_request_stands_through_the_next_step_passing() {
    let project = planned(PLAN);
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "plan"]).code, 3);
    let shown = project.drop_request();
    project.write("one", "");

    let passed = project.advance(&["--saga", "plan"]);
    let preview = project.saga(&["accept", "--saga", "plan"]);
    let run = project.decide(&shown, "accept");

    assert_eq!(passed.code, 2, "{}", passed.text);
    assert!(preview.text.starts_with("chapter drop requested: 3: no longer wanted\n"), "{}", preview.text);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(line(&project, 4).contains("dropped 4. Write last"), "{}", line(&project, 4));
  }

  #[test]
  fn a_chapter_drop_request_stands_while_the_pass_opens_that_chapter() {
    let project = planned(PLAN);
    assert_eq!(project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]).code, 3);
    let shown = project.drop_request();
    project.write("one", "");

    project.advance(&["--saga", "plan"]);
    let preview = project.saga(&["accept", "--saga", "plan"]);
    let run = project.decide(&shown, "accept");

    assert!(preview.text.starts_with("chapter drop requested: 2: no longer wanted\n"), "{}", preview.text);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(line(&project, 2).contains("dropped 2. Write two"), "{}", line(&project, 2));
  }

  #[test]
  fn a_chapter_drop_request_of_the_chapter_under_review_stands_through_its_review() {
    let project = planned(&REVIEWED.replace("Review one", "Write one").replacen("{ gate = \"agent_review\" }", "{ gate = \"file_exists\", path = \"one\" }", 1).replace(
      "goal = \"Write two\"\ncheck = { gate = \"file_exists\", path = \"two\" }",
      "goal = \"Review two\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]\ngoal = \"Write two\"\ncheck = { gate = \"file_exists\", path = \"two\" }",
    ));
    project.write("one", "");
    assert_eq!(project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]).code, 3);
    let shown = project.drop_request();
    project.write(".during", &format!("'{}' accept --saga plan > during-preview.txt 2>&1", env!("CARGO_BIN_EXE_saga")));

    project.review("approve");
    let after = project.saga(&["accept", "--saga", "plan"]);
    let run = project.decide(&shown, "accept");

    let during = project.read("during-preview.txt");
    assert!(during.starts_with("chapter drop requested: 2: no longer wanted\n"), "{}", during);
    assert!(after.text.starts_with("chapter drop requested: 2: no longer wanted\n"), "{}", after.text);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(line(&project, 2).contains("dropped 2. Review two"), "{}", line(&project, 2));
  }

  #[test]
  fn a_chapter_drop_request_stands_through_a_review() {
    let project = planned(REVIEWED);
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "plan"]).code, 3);
    let shown = project.drop_request();
    project.write(".during", &format!("'{}' accept --saga plan > during-preview.txt 2>&1", env!("CARGO_BIN_EXE_saga")));

    project.review("approve");
    let run = project.decide(&shown, "accept");

    let during = project.read("during-preview.txt");
    assert!(during.starts_with("chapter drop requested: 3: no longer wanted\n"), "{}", during);
    assert_eq!(run.code, 0, "{}", run.text);
    assert!(line(&project, 3).contains("dropped 3. Write last"), "{}", line(&project, 3));
  }

  #[test]
  fn a_drop_pressed_while_a_review_runs_takes_effect_once_the_review_ends() {
    let project = planned(REVIEWED);
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "plan"]).code, 3);
    let mid = format!("'{}' status --saga plan > mid-status.txt 2>&1", env!("CARGO_BIN_EXE_saga"));
    project.write(".during", &format!("{}; {}", press_drop_mid_run(), mid));

    let reviewed = project.review("approve");

    assert_eq!(reviewed.code, 2, "{}", reviewed.text);
    assert_eq!(project.read("pressed-code.txt").trim(), "0", "{}", project.read("pressed.txt"));
    let mid = project.read("mid-status.txt");
    assert!(mid.contains("  locked  3. Write last\n"), "{}", mid);
    assert!(!drop_asked(&project), "{:?}", project.requests());
    assert!(state(&project).contains("no longer wanted"), "{}", state(&project));
    assert!(line(&project, 1).contains("passed  1. Review one"), "{}", line(&project, 1));
    assert!(line(&project, 3).contains("dropped 3. Write last"), "{}", line(&project, 3));
  }

  #[test]
  fn a_drop_pressed_while_a_check_runs_takes_effect_once_the_check_ends() {
    let gated = PLAN.replace(
      "check = { gate = \"file_exists\", path = \"one\" }",
      "check = { gate = \"command_succeed\", run = \"touch started; while [ ! -f go ]; do sleep 0.05; done\" }",
    );
    let project = planned(&gated);
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "plan"]).code, 3);
    let request = project.drop_request();
    let mut checking = project.spawn(&["go", "--saga", "plan"]);
    assert!(wait_until(|| project.root.join("started").exists()));

    let pressed = project.decide(&request, "accept");
    let mid = line(&project, 4);
    project.write("go", "");
    let finished = checking.wait().unwrap();

    assert_eq!(pressed.code, 0, "{}", pressed.text);
    assert!(mid.contains("locked  4. Write last"), "{}", mid);
    assert_eq!(finished.code(), Some(2));
    assert!(line(&project, 1).contains("passed  1. Write one"), "{}", line(&project, 1));
    assert!(line(&project, 4).contains("dropped 4. Write last"), "{}", line(&project, 4));
  }

  // The check-gated plan, its first step's check waiting on a `go` file, with chapter 3's drop requested.
  fn checking_with_a_drop_asked() -> Project {
    let gated = PLAN.replace(
      "check = { gate = \"file_exists\", path = \"one\" }",
      "check = { gate = \"command_succeed\", run = \"touch started; while [ ! -f go ]; do sleep 0.05; done\" }",
    );
    let project = planned(&gated);
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "plan"]).code, 3);
    project
  }

  fn drop_asked(project: &Project) -> bool {
    project.requests().iter().any(|request| request.toml.contains("kind = \"drop-chapter\""))
  }

  #[test]
  fn a_drop_pressed_mid_check_lands_as_the_check_ends_with_no_later_command() {
    let project = checking_with_a_drop_asked();
    let request = project.drop_request();
    let mut checking = project.spawn(&["go", "--saga", "plan"]);
    assert!(wait_until(|| project.root.join("started").exists()));

    project.decide(&request, "accept");
    project.write("go", "");
    let finished = checking.wait().unwrap();

    assert_eq!(finished.code(), Some(2));
    assert!(!drop_asked(&project), "{:?}", project.requests());
    assert!(state(&project).contains("no longer wanted"), "{}", state(&project));
  }

  #[test]
  fn keep_pressed_mid_check_answers_at_once() {
    let project = checking_with_a_drop_asked();
    let request = project.drop_request();
    let mut checking = project.spawn(&["go", "--saga", "plan"]);
    assert!(wait_until(|| project.root.join("started").exists()));

    let kept = project.decide(&request, "reject");
    let asked = drop_asked(&project);
    project.write("go", "");
    checking.wait().unwrap();

    assert_eq!(kept.code, 0, "{}", kept.text);
    assert!(kept.text.starts_with("kept chapter 3 of plan\n"), "{}", kept.text);
    assert!(!asked, "{:?}", project.requests());
    assert!(!line(&project, 4).contains("dropped"), "{}", line(&project, 4));
  }

  #[test]
  fn a_chapter_drop_request_stands_through_a_move() {
    let project = planned(PLAN);
    assert_eq!(project.saga(&["drop", "--chapter", "3", "--reason", "no longer wanted", "plan"]).code, 3);

    let moved = project.saga(&["move", "--saga", "plan", "4", "--before", "3"]);

    assert_eq!(moved.code, 0, "{}", moved.text);
    project.drop_request();
  }

  #[test]
  fn keep_on_a_chapter_drop_request_leaves_the_chapter() {
    let project = planned(PLAN);
    project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]);
    let before = state(&project);

    let run = project.decide(&project.drop_request(), "reject");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("kept chapter 2 of plan\n"), "{}", run.text);
    assert_eq!(state(&project), before);
    assert!(project.requests().is_empty());
  }

  #[test]
  fn drop_on_a_chapter_drop_request_prints_the_chapter() {
    let project = planned(PLAN);

    let run = dropped(&project, "2");

    assert!(run.text.starts_with("dropped chapter 2 of plan\n"), "{}", run.text);
  }

  mod request {
    use super::*;

    #[test]
    fn a_request_naming_the_saga_with_the_saga_flag_waits_for_the_user() {
      let project = planned(PLAN);

      let run = project.saga(&["drop", "--saga", "plan", "--chapter", "2", "--reason", "no longer wanted"]);

      assert_eq!(run.code, 3, "{}", run.text);
      assert!(run.text.starts_with("drop of chapter 2 of plan waits for the user\n"), "{}", run.text);
    }

    #[test]
    fn a_whole_saga_request_naming_the_saga_with_the_saga_flag_asks_to_drop_that_saga_alone() {
      let project = planned(PLAN);
      project.write("sagas/other.toml", PLAN);
      assert_eq!(project.saga(&["start", "other"]).code, 0);
      let (plan, other) = (state(&project), project.read(".saga/state/other.toml"));

      let run = project.saga(&["drop", "--saga", "plan", "--reason", "no longer wanted"]);

      assert_eq!(run.code, 3, "{}", run.text);
      assert!(run.text.starts_with("drop of plan waits for the user\n"), "{}", run.text);
      assert!(project.drop_request().toml.contains("title = \"plan: drop\""), "{:?}", project.requests());
      assert_eq!((state(&project), project.read(".saga/state/other.toml")), (plan, other));
    }

    #[test]
    fn the_usage_line_names_the_chapter_flag_of_drop() {
      let project = Project::new();

      let run = project.saga(&["drop"]);

      let usage = run.text.split(" | ").find(|command| command.starts_with("drop ")).unwrap_or_default();
      assert!(usage.contains("--chapter <n>"), "{}", run.text);
    }

    #[test]
    fn the_agents_request_waits_for_the_user_and_changes_nothing() {
      let project = planned(PLAN);
      let before = project.read(".saga/state/plan.toml");

      let run = project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]);

      assert_eq!(run.code, 3, "{}", run.text);
      assert!(run.text.starts_with("drop of chapter 2 of plan waits for the user\n"), "{}", run.text);
      assert_eq!(project.read(".saga/state/plan.toml"), before);
    }

    #[test]
    fn the_accept_preview_names_the_chapter_drop() {
      let project = planned(PLAN);
      project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]);

      let run = project.saga(&["accept", "--saga", "plan"]);

      assert_eq!(run.code, 1, "{}", run.text);
      assert!(run.text.starts_with("chapter drop requested: 2: no longer wanted\n"), "{}", run.text);
    }

    #[test]
    fn a_chapter_status_does_not_print_is_refused() {
      let project = planned(PLAN);

      let before = state(&project);

      let run = project.saga(&["drop", "--chapter", "9", "--reason", "no longer wanted", "plan"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: plan holds no chapter 9\n"), "{}", run.text);
      assert_eq!(state(&project), before);
    }

    #[test]
    fn a_chapter_whose_steps_all_passed_is_refused() {
      let project = planned(PLAN);
      project.write("one", "");
      project.advance(&["--saga", "plan"]);

      let before = state(&project);

      let run = project.saga(&["drop", "--chapter", "1", "--reason", "no longer wanted", "plan"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: chapter 1 of plan is already done\n"), "{}", run.text);
      assert_eq!(state(&project), before);
    }

    #[test]
    fn a_chapter_another_entry_writes_a_need_on_is_refused() {
      let project = planned(&PLAN.replace("id = \"last\"\n", "id = \"last\"\nneeds = [\"two\"]\n"));

      let before = state(&project);

      let run = project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: entry last needs two, which chapter 2 holds\n"), "{}", run.text);
      assert_eq!(state(&project), before);
    }
  }

  mod drop {
    use super::*;

    #[test]
    fn the_users_drop_marks_every_step_of_the_chapter_dropped_with_its_reason() {
      let project = planned(PLAN);

      let run = dropped(&project, "2");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("dropped chapter 2 of plan\n"), "{}", run.text);
      assert_eq!(line(&project, 2), "  dropped 2. Write two (no longer wanted)");
      assert_eq!(line(&project, 3), "  dropped 3. Write three (no longer wanted)");
      assert!(line(&project, 1).starts_with("  active "), "{}", line(&project, 1));
    }

    #[test]
    fn dropping_the_active_chapter_moves_on_to_the_next_keeping_step_numbers() {
      let project = planned(PLAN);
      project.write("one", "");
      project.advance(&["--saga", "plan"]);

      dropped(&project, "2");
      let current = project.saga(&["current", "--saga", "plan"]);

      assert!(current.text.starts_with("Plan: step 4 of 4\ngoal: Write last\n"), "{}", current.text);
    }

    #[test]
    fn a_saga_whose_other_steps_passed_is_complete_once_the_rest_is_dropped() {
      let project = planned(PLAN);
      project.write("one", "");
      project.advance(&["--saga", "plan"]);
      dropped(&project, "2");
      project.write("last", "");
      project.advance(&["--saga", "plan"]);

      let status = project.saga(&["status", "--saga", "plan"]);

      assert_eq!(status.code, 0, "{}", status.text);
    }

    #[test]
    fn a_held_step_of_the_dropped_chapter_is_no_longer_held_and_its_key_goes() {
      let project = planned(&PLAN.replace("{ gate = \"file_exists\", path = \"two\" }", "{ gate = \"user_review\" }"));
      project.write("one", "");
      project.advance(&["--saga", "plan"]);
      assert!(line(&project, 2).starts_with("  held "), "{}", line(&project, 2));
      assert!(project.requests().iter().any(|request| request.toml.contains("kind = \"sign-off\"")), "{:?}", project.requests());

      dropped(&project, "2");

      assert!(line(&project, 2).starts_with("  dropped "), "{}", line(&project, 2));
      assert!(project.requests().iter().all(|request| !request.toml.contains("kind = \"sign-off\"")), "{:?}", project.requests());
    }

    #[test]
    fn marks_keep_each_dropped_steps_gate_and_the_history_records_the_drop() {
      let project = planned(PLAN);

      dropped(&project, "2");

      assert!(project.saga(&["status", "--saga", "plan", "--marks"]).text.contains("plan 2 file_exists\n"));
      assert!(project.read(".saga/history/plan.log").contains(" Chapter 2 dropped: no longer wanted\n"));
    }

    #[test]
    fn a_key_shown_before_the_chapter_changed_is_refused() {
      let project = planned(PLAN);
      project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]);
      let key = project.drop_request();
      project.write("sagas/plan.toml", &PLAN.replace("Write three", "Write the third"));

      let run = project.decide(&key, "accept");

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(!line(&project, 2).starts_with("  dropped "), "{}", line(&project, 2));
    }

    #[test]
    fn a_key_shown_before_the_tools_config_changed_is_refused() {
      let project = planned(PLAN);
      project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]);
      let key = project.drop_request();
      project.write("scripts/other-review", "true\n");
      project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/other-review\" } } }");
      let before = state(&project);

      let run = project.decide(&key, "accept");

      assert_eq!(run.code, 2, "{}", run.text);
      assert_eq!(state(&project), before);
    }

    #[test]
    fn a_later_request_makes_the_earlier_key_stale() {
      let project = planned(PLAN);
      project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]);
      let first = project.drop_request();
      project.saga(&["drop", "--reason", "whole saga", "plan"]);
      let before = state(&project);

      let run = project.decide(&first, "accept");

      assert_eq!(run.code, 2, "{}", run.text);
      assert_eq!(state(&project), before);
    }

    #[test]
    fn a_key_from_a_replaced_run_drops_nothing_in_the_new_one() {
      let project = planned(PLAN);
      project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]);
      let old = project.drop_request();
      assert_eq!(project.saga(&["start", "--force", "plan"]).code, 0);
      let before = state(&project);

      let dropped = project.decide(&old, "accept");

      assert_eq!(dropped.code, 2, "{}", dropped.text);
      assert_eq!(state(&project), before);
    }

    #[test]
    fn a_partly_passed_chapter_drops_its_passed_steps_too() {
      let project = planned(PLAN);
      project.write("one", "");
      project.advance(&["--saga", "plan"]);
      project.write("two", "");
      project.advance(&["--saga", "plan"]);
      assert!(line(&project, 2).starts_with("  passed "), "{}", line(&project, 2));

      dropped(&project, "2");

      assert_eq!(line(&project, 2), "  dropped 2. Write two (no longer wanted)");
    }

    #[test]
    fn a_need_inside_the_dropped_chapter_does_not_refuse() {
      let project = planned(&PLAN.replace("id = \"three\"\n", "id = \"three\"\nneeds = [\"two\"]\n"));

      dropped(&project, "2");

      assert_eq!(project.saga(&["current", "--saga", "plan"]).code, 0);
    }

    #[test]
    fn an_already_dropped_dependent_does_not_stop_its_need_being_dropped() {
      let project = planned(&PLAN.replace("id = \"last\"\n", "id = \"last\"\nneeds = [\"two\"]\n"));
      dropped(&project, "3");

      let run = dropped(&project, "2");

      assert!(run.text.starts_with("dropped chapter 2 of plan\n"), "{}", run.text);
    }

    #[test]
    fn keep_leaves_the_chapter_as_it_was() {
      let project = planned(PLAN);
      let before = state(&project);
      project.saga(&["drop", "--chapter", "2", "--reason", "no longer wanted", "plan"]);

      let run = project.decide(&project.drop_request(), "reject");

      assert_eq!(run.code, 0, "{}", run.text);
      assert_eq!(state(&project), before);
      assert!(line(&project, 2).starts_with("  locked "), "{}", line(&project, 2));
    }

    #[test]
    fn a_waiting_run_stays_waiting_after_a_chapter_drop() {
      let project = Project::new();
      project.write("sagas/plan.toml", PLAN);
      Run::from(project.command(&["start", "plan"]).output().unwrap());

      dropped(&project, "2");

      assert!(project.saga(&["list"]).text.starts_with("plan waiting run "));
    }
  }

  mod after {
    use super::*;

    #[test]
    fn begin_opens_the_first_chapter_not_dropped() {
      let project = Project::new();
      project.write("sagas/plan.toml", PLAN);
      Run::from(project.command(&["start", "plan"]).output().unwrap());
      dropped(&project, "1");

      let begun = project.begin_saga("plan");

      assert_eq!(begun.code, 0, "{}", begun.text);
      assert!(line(&project, 2).starts_with("  active "), "{}", line(&project, 2));
    }

    #[test]
    fn begin_after_every_chapter_was_dropped_finds_the_saga_complete() {
      let project = Project::new();
      project.write("sagas/plan.toml", PLAN);
      Run::from(project.command(&["start", "plan"]).output().unwrap());
      dropped(&project, "1");
      dropped(&project, "2");
      dropped(&project, "3");

      let begun = project.begin_saga("plan");

      assert_eq!(begun.code, 0, "{}", begun.text);
      assert!(begun.text.starts_with("complete\n"), "{}", begun.text);
    }

    #[test]
    fn an_entry_dropped_without_a_written_id_stays_dropped_after_an_add() {
      let project = planned(&PLAN.replace("id = \"three\"\n", ""));
      dropped(&project, "2");

      let run = project.saga(&["add", "--saga", "plan", "--after", "4", r#"{ goal = "Extra", check = { gate = "file_exists", path = "extra" } }"#]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert_eq!(line(&project, 3), "  dropped 3. Write three (no longer wanted)");
    }

    #[test]
    fn edits_to_worked_steps_of_a_dropped_chapter_need_no_accept() {
      let project = planned(PLAN);
      project.write("one", "");
      project.advance(&["--saga", "plan"]);
      project.write("two", "");
      project.advance(&["--saga", "plan"]);
      assert!(line(&project, 2).starts_with("  passed "), "{}", line(&project, 2));
      dropped(&project, "2");
      project.write("sagas/plan.toml", &PLAN.replace("Write two", "Write the second"));

      let current = project.saga(&["current", "--saga", "plan"]);
      let preview = project.saga(&["accept", "--saga", "plan"]);

      assert_eq!(current.code, 0, "{}", current.text);
      assert!(preview.text.starts_with("nothing to accept\n"), "{}", preview.text);
    }

    #[test]
    fn adding_an_entry_that_needs_dropped_work_is_refused() {
      let project = planned(PLAN);
      dropped(&project, "2");
      let file = project.read("sagas/plan.toml");

      let extra = r#"{ id = "extra", needs = ["two"], goal = "Extra", check = { gate = "file_exists", path = "extra" } }"#;
      let run = project.saga(&["add", "--saga", "plan", "--after", "4", extra]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: entry extra needs two, which was dropped\n"), "{}", run.text);
      assert_eq!(project.read("sagas/plan.toml"), file);
    }

    #[test]
    fn a_need_written_later_on_a_dropped_entry_is_refused() {
      let project = planned(PLAN);
      dropped(&project, "2");
      project.write("sagas/plan.toml", &PLAN.replace("id = \"last\"\n", "id = \"last\"\nneeds = [\"two\"]\n"));

      let run = project.saga(&["current", "--saga", "plan"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: entry last needs two, which was dropped\n"), "{}", run.text);
    }

    #[test]
    fn the_entry_after_a_dropped_chapter_needs_the_nearest_entry_kept_before_it() {
      let project = planned(PLAN);
      dropped(&project, "2");
      project.write("one", "");

      project.advance(&["--saga", "plan"]);

      assert!(line(&project, 4).starts_with("  active "), "{}", line(&project, 4));
    }
  }

  mod several_at_once {
    use super::*;

    fn ask(project: &Project, list: &str) -> Run {
      project.saga(&["drop", "--chapter", list, "--reason", "no longer wanted", "plan"])
    }

    #[test]
    fn a_list_asks_once_and_one_drop_drops_every_chapter_listed() {
      let project = planned(PLAN);
      let asked = ask(&project, "2-3");

      let run = project.decide(&project.drop_request(), "accept");

      assert_eq!(asked.code, 3, "{}", asked.text);
      assert!(asked.text.starts_with("drop of chapters 2, 3 of plan waits for the user\n"), "{}", asked.text);
      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("dropped chapter 2 of plan\ndropped chapter 3 of plan\n"), "{}", run.text);
      for number in [2, 3, 4] {
        assert!(line(&project, number).starts_with("  dropped "), "{}", line(&project, number));
      }
      assert!(line(&project, 1).starts_with("  active "), "{}", line(&project, 1));
    }

    #[test]
    fn keep_keeps_every_chapter_listed() {
      let project = planned(PLAN);
      ask(&project, "3,2");

      let run = project.decide(&project.drop_request(), "reject");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("kept chapters 2, 3 of plan\n"), "{}", run.text);
      for number in [2, 3, 4] {
        assert!(line(&project, number).starts_with("  locked "), "{}", line(&project, number));
      }
    }

    #[test]
    fn a_chapter_named_twice_counts_once() {
      let project = planned(PLAN);

      let asked = ask(&project, "3,2-3");

      assert!(asked.text.starts_with("drop of chapters 2, 3 of plan waits for the user\n"), "{}", asked.text);
    }

    #[test]
    fn the_accept_preview_names_every_chapter_listed() {
      let project = planned(PLAN);
      ask(&project, "2,3");

      let run = project.saga(&["accept", "--saga", "plan"]);

      assert_eq!(run.code, 1, "{}", run.text);
      assert!(run.text.starts_with("chapter drop requested: 2, 3: no longer wanted\n"), "{}", run.text);
    }

    #[test]
    fn a_malformed_list_exits_2_asking_for_nothing() {
      let project = planned(PLAN);

      for list in ["", "2,", ",2", "3-2", "2-2", "0", "0-2", "2 ,3", "2;3", "a"] {
        let run = ask(&project, list);
        assert_eq!(run.code, 2, "{list}: {}", run.text);
        assert!(run.text.starts_with("saga: --chapter takes chapter numbers and ranges such as 3,5-7\n"), "{list}: {}", run.text);
      }
      assert!(project.requests().is_empty(), "{:?}", project.requests());
    }

    #[test]
    fn one_refused_chapter_refuses_the_whole_list() {
      let project = planned(PLAN);

      let run = ask(&project, "2,9");

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: plan holds no chapter 9\n"), "{}", run.text);
      assert!(project.requests().is_empty(), "{:?}", project.requests());
    }

    #[test]
    fn a_list_may_drop_a_chapter_with_the_chapter_needing_it() {
      let project = planned(&PLAN.replace("id = \"last\"\n", "id = \"last\"\nneeds = [\"two\"]\n"));
      let alone = ask(&project, "2");

      let together = ask(&project, "2-3");
      let run = project.decide(&project.drop_request(), "accept");

      assert_eq!(alone.code, 2, "{}", alone.text);
      assert_eq!(together.code, 3, "{}", together.text);
      assert_eq!(run.code, 0, "{}", run.text);
      for number in [2, 3, 4] {
        assert!(line(&project, number).starts_with("  dropped "), "{}", line(&project, number));
      }
    }

    #[test]
    fn a_change_to_any_listed_chapter_stales_the_request() {
      let project = planned(PLAN);
      ask(&project, "2-3");
      let request = project.drop_request();
      project.write("sagas/plan.toml", &PLAN.replace("Write last", "Write the last"));

      let run = project.decide(&request, "accept");

      assert_eq!(run.code, 2, "{}", run.text);
      for number in [2, 3, 4] {
        assert!(line(&project, number).starts_with("  locked "), "{}", line(&project, number));
      }
    }

    #[test]
    fn a_bulk_request_stands_through_an_add_and_drops_its_chapters_under_their_new_numbers() {
      let project = planned(PLAN);
      ask(&project, "2-3");
      let request = project.drop_request();
      let inserted = r#"{ label = "Inserted", goal = "Write inserted", check = { gate = "file_exists", path = "inserted" } }"#;
      assert_eq!(project.saga(&["add", "--saga", "plan", "--before", "2", inserted]).code, 0);

      let run = project.decide(&request, "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("dropped chapter 3 of plan\ndropped chapter 4 of plan\n"), "{}", run.text);
      assert!(line(&project, 2).starts_with("  locked  2. Write inserted"), "{}", line(&project, 2));
      for number in [3, 4, 5] {
        assert!(line(&project, number).starts_with("  dropped "), "{}", line(&project, number));
      }
    }

    #[test]
    fn a_range_past_the_last_chapter_refuses_before_it_is_expanded() {
      let project = planned(PLAN);

      let run = ask(&project, "2-18446744073709551615");

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("saga: plan holds no chapter 4\n"), "{}", run.text);
    }

    #[test]
    fn a_move_that_reorders_the_listed_chapters_keeps_the_request() {
      let project = planned(PLAN);
      ask(&project, "2-3");
      let request = project.drop_request();
      assert_eq!(project.saga(&["move", "--saga", "plan", "4", "--before", "2"]).code, 0);

      let run = project.decide(&request, "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      for number in [2, 3, 4] {
        assert!(line(&project, number).starts_with("  dropped "), "{}", line(&project, number));
      }
    }

    #[test]
    fn swapping_two_listed_entries_stales_the_request() {
      let project = planned(PLAN);
      ask(&project, "2-3");
      let request = project.drop_request();
      let goals = PLAN.replace("Write two", "SWAP").replace("Write last", "Write two").replace("SWAP", "Write last");
      let swapped = goals.replace("path = \"two\"", "path = \"SWAP\"").replace("path = \"last\"", "path = \"two\"").replace("path = \"SWAP\"", "path = \"last\"");
      project.write("sagas/plan.toml", &swapped);

      let run = project.decide(&request, "accept");

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn swapping_the_work_of_two_listed_chapters_stales_the_request() {
      let entry = |id: &str, goal: &str| format!("\n[[step]]\nid = \"{id}\"\nlabel = \"{id}\"\ngoal = \"{goal}\"\ncheck = {{ gate = \"file_exists\", path = \"{goal}\" }}\n");
      let plan = |second: &str, third: &str| format!("version = 1\nname = \"Plan\"\n{}{}{}", entry("a", "one"), entry("b", second), entry("c", third));
      let project = planned(&plan("two", "three"));
      ask(&project, "2,3");
      let request = project.drop_request();
      project.write("sagas/plan.toml", &plan("three", "two"));

      let run = project.decide(&request, "accept");

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn the_history_records_one_line_per_chapter_dropped() {
      let project = planned(PLAN);
      ask(&project, "2-3");

      project.decide(&project.drop_request(), "accept");

      let history = project.read(".saga/history/plan.log");
      assert!(history.contains("Chapter 2 dropped: no longer wanted"), "{}", history);
      assert!(history.contains("Chapter 3 dropped: no longer wanted"), "{}", history);
    }
  }
}

mod token_counts {
  use super::*;

  const PLAN: &str = "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Write one\"\ncheck = { gate = \"file_exists\", path = \"one\" }\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";

  fn reviewing() -> Project {
    let project = Project::new();
    project.write("sagas/plan.toml", PLAN);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    project.write("one", "");
    project
  }

  #[test]
  fn each_round_of_a_step_keeps_its_own_tokens() {
    let project = reviewing();
    project.write(".during", r#"echo '{"tokens": {"new": 1000, "cached": 20000}}'; echo '{"tokens": {"new": 500, "cached": 0}}'"#);
    project.review("reject\n1. a.rs:1 is wrong");
    project.write(".during", r#"echo '{"tokens": {"new": 2500, "cached": 80000}}'"#);
    project.write(".answer", "approve");
    project.saga(&["resolve", "1"]);

    let run = project.saga(&["status", "--saga", "plan", "--tokens"]);
    assert_eq!(run.text, "2 1 1500 20000\n2 2 2500 80000\n");
  }

  #[test]
  fn a_follow_up_adds_its_tokens_to_the_round_it_follows() {
    let project = reviewing();
    let script = "if [ -e brief.txt ]; then cat > followup.txt; echo '{\"tokens\": {\"new\": 5, \"cached\": 50}}'; id=$(sed -n 's/^unlock id: //p' followup.txt); printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"; else cat > brief.txt; echo '{\"tokens\": {\"new\": 10, \"cached\": 100}}'; echo thinking; fi\n";
    project.write("scripts/forgetful", script);
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/forgetful\" } } }");
    project.accept_yes(&[]);

    assert_eq!(project.advance(&[]).code, 0);

    assert_eq!(project.saga(&["status", "--saga", "plan", "--tokens"]).text, "2 1 15 150\n");
  }

  #[test]
  fn a_round_after_one_that_reported_no_tokens_keeps_its_own_number() {
    let project = reviewing();
    project.review("reject\n1. a.rs:1 is wrong");
    project.write(".during", r#"echo '{"tokens": {"new": 7, "cached": 70}}'"#);
    project.write(".answer", "approve");
    project.saga(&["resolve", "1"]);

    assert_eq!(project.saga(&["status", "--saga", "plan", "--tokens"]).text, "2 2 7 70\n");
  }

  #[test]
  fn a_malformed_token_line_is_only_logged() {
    let project = reviewing();
    let malformed = [
      r#"{"tokens": {"new": 12, "cached": "lots"}}"#,
      r#"{"tokens": {"new": 7, "cached": 3, "extra": 1}}"#,
      r#"{"tokens": {"new": 7, "cached": 3}, "extra": 1}"#,
      r#"{"tokens": {"new": 7}}"#,
      r#"{"tokens": {"new": null, "cached": 3}}"#,
      r#"{"tokens": {"new": 1.5, "cached": 3}}"#,
      r#"{"tokens": {"new": -5, "cached": 5}}"#,
      "tokens: 5 5",
    ];
    project.write(".during", &malformed.map(|line| format!("echo '{}'", line)).join("; "));

    project.review("approve");

    let run = project.saga(&["status", "--saga", "plan", "--tokens"]);
    assert_eq!((run.code, run.text.as_str()), (0, ""));
    let log = project.saga(&["status", "--saga", "plan", "--agent-output"]);
    assert!(malformed.iter().all(|line| log.text.contains(line)), "{}", log.text);
  }

  #[test]
  fn a_tokens_line_ending_a_reviewer_reply_is_no_answer() {
    let project = reviewing();
    project.write("scripts/counting", "cat > /dev/null; echo '{\"tokens\": {\"new\": 5, \"cached\": 50}}'\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/counting\" } } }");
    project.accept_yes(&[]);

    let run = project.advance(&[]);

    assert!(run.text.contains("held step 2: the reviewer gave no answer"), "{}", run.text);
  }

  #[test]
  fn counts_outlive_the_agent_log_of_a_later_run() {
    let project = Project::new();
    let two = "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Review one\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]\ngoal = \"Review two\"\ncheck = { gate = \"agent_review\" }\n";
    project.write("sagas/plan.toml", two);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    project.write(
      ".during",
      r#"if [ -f .seen ]; then echo '{"tokens": {"new": 1, "cached": 2}}'; else touch .seen; echo '{"tokens": {"new": 30, "cached": 40}}'; fi"#,
    );

    project.review("approve");

    let run = project.saga(&["status", "--saga", "plan", "--tokens"]);
    assert_eq!(run.text, "1 1 30 40\n2 1 1 2\n");
  }

  #[test]
  fn a_count_follows_its_step_when_a_step_is_added_before_it() {
    let project = Project::new();
    let plan = "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Review it\"\nneeds = []\ncheck = { gate = \"agent_review\" }\n";
    project.write("sagas/plan.toml", plan);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    project.write(".during", r#"echo '{"tokens": {"new": 8, "cached": 9}}'"#);
    project.review("reject\n1. a.rs:1 is wrong");

    let added = project.saga(&["add", "--before", "1", "{ goal = \"Write zero\", check = { gate = \"file_exists\", path = \"zero\" } }"]);

    assert_eq!(added.code, 0, "{}", added.text);
    assert_eq!(project.saga(&["status", "--saga", "plan", "--tokens"]).text, "2 1 8 9\n");
  }

  #[test]
  fn a_run_counts_under_the_id_an_add_wrote_while_it_ran() {
    let project = Project::new();
    let plan = "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Review it\"\nneeds = []\ncheck = { gate = \"agent_review\" }\n";
    project.write("sagas/plan.toml", plan);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    let entry = "{ goal = \"Write two\", check = { gate = \"file_exists\", path = \"two\" } }";
    let add = format!("'{}' add --after 1 '{}' > added.txt 2>&1", env!("CARGO_BIN_EXE_saga"), entry);
    project.write(".during", &format!(r#"{}; echo '{{"tokens": {{"new": 4, "cached": 5}}}}'"#, add));

    project.review("approve");

    assert_eq!(project.saga(&["status", "--saga", "plan", "--tokens"]).text, "1 1 4 5\n", "{}", project.read("added.txt"));
  }

  #[test]
  fn a_bare_tokens_flag_exits_2_with_the_usage() {
    let project = reviewing();

    let run = project.saga(&["status", "--tokens"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("usage"), "{}", run.text);
  }
}

mod agent_output_kept {
  use super::*;

  const PLAN: &str = "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Review one\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]\ngoal = \"Sign two\"\ncheck = { gate = \"user_review\" }\n";

  fn started() -> Project {
    let project = Project::new();
    project.write("sagas/plan.toml", PLAN);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    project
  }

  #[test]
  fn a_later_round_of_the_same_step_keeps_the_earlier_round_output() {
    let project = started();
    project.write(".during", "echo 'first round thoughts'");
    project.review("reject\n1. a.rs:1 is wrong");
    project.write(".during", "echo 'second round thoughts'");
    project.write(".answer", "approve");
    project.saga(&["resolve", "1"]);

    let log = project.saga(&["status", "--saga", "plan", "--agent-output"]).text;
    assert!(log.contains("first round thoughts"), "{}", log);
    assert!(log.contains("second round thoughts"), "{}", log);
  }

  #[test]
  fn a_later_round_keeps_the_earlier_output_after_an_add_wrote_its_step_id() {
    let project = Project::new();
    project.write("sagas/plan.toml", "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Review it\"\nneeds = []\ncheck = { gate = \"agent_review\" }\n");
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    let entry = "{ goal = \"Write two\", check = { gate = \"file_exists\", path = \"two\" } }";
    project.write(".during", &format!("'{}' add --after 1 '{}' > /dev/null 2>&1; echo 'first round thoughts'", env!("CARGO_BIN_EXE_saga"), entry));
    project.review("reject\n1. a.rs:1 is wrong");
    project.write(".during", "echo 'second round thoughts'");
    project.write(".answer", "approve");
    project.saga(&["resolve", "1"]);

    let log = project.saga(&["status", "--saga", "plan", "--agent-output"]).text;
    assert!(log.contains("first round thoughts") && log.contains("second round thoughts"), "{}", log);
  }

  #[test]
  fn a_follow_up_keeps_the_first_run_output_after_it_wrote_its_step_id() {
    let project = Project::new();
    project.write("sagas/plan.toml", "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Review it\"\nneeds = []\ncheck = { gate = \"agent_review\" }\n");
    let entry = "{ goal = \"Write two\", check = { gate = \"file_exists\", path = \"two\" } }";
    let add = format!("'{}' add --after 1 '{}' > /dev/null 2>&1", env!("CARGO_BIN_EXE_saga"), entry);
    let first = format!("cat > /dev/null; touch first; {}; echo 'first run thoughts'", add);
    let second = "brief=$(cat); id=$(printf '%s\\n' \"$brief\" | sed -n 's/^unlock id: //p'); echo 'follow-up thoughts'; printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"";
    let reviewer = format!("if [ -f first ]; then {}; else {}; fi", second, first);
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": reviewer_script(&project, &reviewer) } } }).to_string());
    assert_eq!(project.saga(&["start", "plan"]).code, 0);

    project.advance(&[]);

    let log = project.saga(&["status", "--saga", "plan", "--agent-output"]).text;
    assert!(log.contains("first run thoughts") && log.contains("follow-up thoughts"), "{}", log);
  }
}

mod one_entry_at_a_time {
  use super::*;

  const PLAN: &str = "version = 1\nname = \"Plan\"\n\n[[step]]\nid = \"one\"\nlabel = \"One\"\ngoal = \"Write one\"\ncheck = { gate = \"file_exists\", path = \"one\" }\n\n[[step]]\nid = \"two\"\nneeds = []\nlabel = \"Two\"\ngoal = \"Write two\"\ncheck = { gate = \"file_exists\", path = \"two\" }\n";

  fn begun() -> Project {
    let project = Project::new();
    project.write("sagas/plan.toml", PLAN);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    project
  }

  #[test]
  fn advance_with_a_step_exits_2_with_the_usage() {
    let project = begun();

    let run = project.advance(&["--step", "1"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("usage"), "{}", run.text);
  }

  #[test]
  fn a_running_review_opens_no_entry_beside_it_until_the_active_entry_finishes() {
    let project = Project::new();
    let reviewed = "version = 1\nname = \"Reviewed\"\n\n[[step]]\nid = \"first\"\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]\nid = \"first-after\"\nneeds = [\"first\"]\ngoal = \"Write after\"\ncheck = { gate = \"file_exists\", path = \"after\" }\n\n[[step]]\nid = \"side\"\nneeds = []\ngoal = \"Write side\"\ncheck = { gate = \"file_exists\", path = \"side\" }\n";
    project.write("sagas/reviewed.toml", reviewed);
    assert_eq!(project.saga(&["start", "reviewed"]).code, 0);
    project.write(".during", "touch reviewing; i=0; while [ ! -f go ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done");
    project.write(".answer", "approve");
    let reviewing = project.spawn(&["go"]);
    assert!(wait_until(|| project.root.join("reviewing").exists()));

    let during = project.saga(&["status", "--saga", "reviewed"]);
    project.write("go", "");
    let review = Run::from(reviewing.wait_with_output().unwrap());
    let after = project.saga(&["status", "--saga", "reviewed"]);

    assert_eq!(review.code, 2, "{}", review.text);
    assert!(during.text.contains("locked  3. Write side"), "{}", during.text);
    assert!(after.text.contains("active  2. Write after"), "{}", after.text);
    assert!(after.text.contains("locked  3. Write side"), "{}", after.text);
  }

  #[test]
  fn passing_a_hold_leaves_the_entry_it_unblocks_waiting_behind_the_active_one() {
    let project = Project::new();
    let gated = "version = 1\nname = \"Gated\"\n\n[[step]]\nid = \"gate\"\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write side\"\ncheck = { gate = \"file_exists\", path = \"side\" }\n\n[[step]]\nneeds = [\"gate\"]\ngoal = \"Write dep\"\ncheck = { gate = \"file_exists\", path = \"dep\" }\n";
    project.write("sagas/gated.toml", gated);
    project.saga(&["start", "gated"]);

    project.decide(&project.held_request(), "accept");

    let status = project.saga(&["status", "--saga", "gated"]);
    assert!(status.text.contains("active  2. Write side"), "{}", status.text);
    assert!(status.text.contains("locked  3. Write dep"), "{}", status.text);
  }

  #[test]
  fn a_reopened_entry_moved_after_a_met_one_waits_for_it_in_file_order() {
    let project = Project::new();
    project.write("chapters/a.toml", "version = 1\nname = \"A\"\n\n[[step]]\ngoal = \"Write a\"\ncheck = { gate = \"file_exists\", path = \"a\" }\n");
    let entries = "[[step]]\nid = \"a\"\nneeds = []\nsaga = \"a\"\n\n[[step]]\nid = \"b\"\nneeds = []\ngoal = \"Write b\"\ncheck = { gate = \"file_exists\", path = \"b\" }\n\n[[step]]\nid = \"c\"\nneeds = []\ngoal = \"Write c\"\ncheck = { gate = \"file_exists\", path = \"c\" }\n";
    project.write("sagas/plan.toml", &format!("version = 1\nname = \"Plan\"\n\n{}", entries));
    project.saga(&["start", "plan"]);
    project.write("a", "");
    project.advance(&[]);
    project.write(
      "chapters/a.toml",
      "version = 1\nname = \"A\"\n\n[[step]]\ngoal = \"Write a\"\ncheck = { gate = \"file_exists\", path = \"a\" }\n\n[[step]]\ngoal = \"More a\"\ncheck = { gate = \"file_exists\", path = \"more\" }\n",
    );
    let moved = project.saga(&["move", "1", "--after", "4"]);
    assert_eq!(moved.code, 0, "{}", moved.text);
    project.write("b", "");

    project.advance(&[]);

    let status = project.saga(&["status", "--saga", "plan"]);
    assert!(status.text.contains("active  2. Write c"), "{}", status.text);
    assert!(!status.text.contains("active  4. More a"), "{}", status.text);
  }
}

mod kept {
  use super::*;

  const LIBRARY_STEP: &str = "version = 1\nname = \"Step\"\n\n[[step]]\ngoal = \"Write the step file\"\ncheck = { gate = \"file_exists\", path = \"step.txt\" }\n";

  const STEP_THEN_LAST: &str = "version = 1\nname = \"Run\"\n\n[[step]]\nsaga = \"step\"\n\n[[step]]\ngoal = \"Write the last file\"\ncheck = { gate = \"file_exists\", path = \"last.txt\" }\n";

  fn kept_folders(project: &Project) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(project.root.join(".saga/completed")) else { return Vec::new() };
    let mut found: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    found.sort();
    found
  }

  // Starts `run` and passes its included step, so its state and history both hold something.
  fn started(project: &Project) {
    project.write("chapters/step.toml", LIBRARY_STEP);
    project.write("sagas/run.toml", STEP_THEN_LAST);
    project.write("step.txt", "");
    project.saga(&["start", "run"]);
    project.advance(&[]);
    assert!(!project.read(".saga/history/run.log").is_empty());
  }

  fn run_id(project: &Project) -> String {
    let listed = project.saga(&["list"]).text;
    line_with(&listed, "run ").rsplit_once(" run ").unwrap().1.to_string()
  }

  fn kept_record(folder: &Path) -> toml::Table {
    fs::read_to_string(folder.join("kept.toml")).unwrap().parse().unwrap()
  }

  #[test]
  fn accepting_a_complete_saga_keeps_it_as_completed() {
    let project = Project::new();
    started(&project);
    project.write("last.txt", "");
    project.advance(&[]);
    let run = run_id(&project);
    let state = project.read(".saga/state/run.toml");
    let history = project.read(".saga/history/run.log");

    let dropped = project.saga(&["drop", "--reason", "complete", "run"]);

    assert_eq!(dropped.code, 0, "{}", dropped.text);
    let folder = project.root.join(format!(".saga/completed/run-{}", run));
    let record = kept_record(&folder);
    assert_eq!(record["saga"].as_str(), Some("run"));
    assert_eq!(record["run"].as_str(), Some(run.as_str()));
    assert_eq!(record["ended"].as_str(), Some("completed"));
    assert_eq!(record["reason"].as_str(), Some("complete"));
    assert!(record["time"].as_integer().is_some_and(|time| time > 0));
    assert_eq!(record["missing"].as_array().map(Vec::len), Some(0));
    assert_eq!(fs::read_to_string(folder.join("state.toml")).unwrap(), state);
    assert_eq!(fs::read_to_string(folder.join("history.log")).unwrap(), history);
    assert_eq!(fs::read_to_string(folder.join("saga.toml")).unwrap(), STEP_THEN_LAST);
    assert_eq!(fs::read_to_string(folder.join("includes/chapters/step.toml")).unwrap(), LIBRARY_STEP);
  }

  #[test]
  fn dropping_a_running_saga_keeps_it_as_dropped_with_its_reason() {
    let project = Project::new();
    started(&project);
    let run = run_id(&project);
    let state = project.read(".saga/state/run.toml");
    let history = project.read(".saga/history/run.log");

    let dropped = project.drop_yes("run");

    assert_eq!(dropped.code, 0, "{}", dropped.text);
    let folder = project.root.join(format!(".saga/completed/run-{}", run));
    let record = kept_record(&folder);
    assert_eq!(record["ended"].as_str(), Some("dropped"));
    assert_eq!(record["reason"].as_str(), Some("done with it"));
    assert_eq!(fs::read_to_string(folder.join("state.toml")).unwrap(), state);
    assert!(fs::read_to_string(folder.join("history.log")).unwrap().starts_with(&history));
    assert!(!project.root.join(".saga/state/run.toml").exists());
  }

  #[test]
  fn kept_files_are_read_only() {
    let project = Project::new();
    started(&project);

    project.drop_yes("run");

    let folder = &kept_folders(&project)[0];
    for name in ["kept.toml", "state.toml", "history.log", "saga.toml", "includes/chapters/step.toml"] {
      assert!(fs::metadata(folder.join(name)).unwrap().permissions().readonly(), "{}", name);
    }
  }

  #[test]
  fn a_drop_maps_each_chapter_name_to_its_kept_copy() {
    let project = Project::new();
    started(&project);

    project.drop_yes("run");

    let record = kept_record(&kept_folders(&project)[0]);
    assert_eq!(record["chapters"]["step"].as_str(), Some("includes/chapters/step.toml"), "{}", record);
  }

  #[test]
  fn a_drop_keeps_an_on_dirty_chapter() {
    let project = Project::new();
    project.write("chapters/fixes.toml", LIBRARY_STEP);
    project.write("sagas/run.toml", "version = 1\nname = \"Run\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"fixes\"\n");
    project.saga(&["start", "run"]);

    project.drop_yes("run");

    let folder = &kept_folders(&project)[0];
    assert!(folder.join("includes/chapters/fixes.toml").exists());
    assert_eq!(kept_record(folder)["chapters"]["fixes"].as_str(), Some("includes/chapters/fixes.toml"));
  }

  #[test]
  fn a_drop_names_a_chapter_in_both_folders_as_missing_and_keeps_the_run() {
    let project = Project::new();
    started(&project);
    project.write(".saga/chapters/step.toml", LIBRARY_STEP);

    let dropped = project.drop_yes("run");

    assert_eq!(dropped.code, 0, "{}", dropped.text);
    let record = kept_record(&kept_folders(&project)[0]);
    let missing: Vec<&str> = record["missing"].as_array().unwrap().iter().filter_map(|item| item.as_str()).collect();
    assert!(missing.contains(&"step (in both chapters/ and .saga/chapters/)"), "{:?}", missing);
    assert!(record.get("chapters").and_then(|map| map.get("step")).is_none(), "{}", record);
  }

  #[test]
  fn a_kept_run_reads_its_chapters_from_its_map_alone() {
    let project = Project::new();
    started(&project);
    let run = run_id(&project);
    project.drop_yes("run");
    fs::remove_file(project.root.join("chapters/step.toml")).unwrap();
    project.write("config-home/saga/chapters/step.toml", "version = 1\nname = \"Other\"\n\n[[step]]\nsaga = \"absent\"\n");

    let scored = project.saga(&["stats", "--saga", "run", "--run", &run]);

    assert_eq!(scored.code, 0, "{}", scored.text);
  }

  #[test]
  fn a_kept_run_without_a_mapped_chapter_exits_2() {
    let project = Project::new();
    started(&project);
    let run = run_id(&project);
    project.drop_yes("run");
    let folder = kept_folders(&project)[0].clone();
    let kept = folder.join("kept.toml");
    fs::set_permissions(&kept, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    let mut record = kept_record(&folder);
    record.remove("chapters");
    fs::write(&kept, toml::to_string(&record).unwrap()).unwrap();

    let scored = project.saga(&["stats", "--saga", "run", "--run", &run]);

    assert_eq!(scored.code, 2, "{}", scored.text);
    assert!(scored.text.contains(&format!("step has no kept copy in {}", folder.display())), "{}", scored.text);
  }

  #[test]
  fn a_kept_fix_chapter_with_a_review_gate_names_its_kept_copy() {
    let project = Project::new();
    project.write("chapters/fixes.toml", LIBRARY_STEP);
    project.write("sagas/run.toml", "version = 1\nname = \"Run\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"fixes\"\n");
    project.saga(&["start", "run"]);
    let run = run_id(&project);
    project.drop_yes("run");
    let folder = kept_folders(&project)[0].clone();
    let kept = folder.join("includes/chapters/fixes.toml");
    fs::set_permissions(&kept, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    fs::write(&kept, "version = 1\nname = \"Fixes\"\n\n[[step]]\ngoal = \"Look\"\ncheck = { gate = \"agent_review\" }\n").unwrap();
    fs::remove_file(project.root.join("chapters/fixes.toml")).unwrap();

    let scored = project.saga(&["stats", "--saga", "run", "--run", &run]);

    assert_eq!(scored.code, 2, "{}", scored.text);
    assert!(scored.text.contains(&format!("in {}", kept.strip_prefix(&project.root).unwrap().display())), "{}", scored.text);
  }

  #[test]
  fn a_kept_map_entry_outside_its_includes_exits_2() {
    let project = Project::new();
    started(&project);
    let run = run_id(&project);
    project.drop_yes("run");
    let folder = kept_folders(&project)[0].clone();
    let kept = folder.join("kept.toml");
    fs::set_permissions(&kept, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    let mut record = kept_record(&folder);
    record["chapters"].as_table_mut().unwrap().insert("step".into(), "../../../chapters/step.toml".into());
    fs::write(&kept, toml::to_string(&record).unwrap()).unwrap();

    let scored = project.saga(&["stats", "--saga", "run", "--run", &run]);

    assert_eq!(scored.code, 2, "{}", scored.text);
    assert!(scored.text.contains("step has no kept copy in"), "{}", scored.text);
  }

  #[test]
  fn a_kept_copy_linked_outside_its_includes_exits_2() {
    let project = Project::new();
    started(&project);
    let run = run_id(&project);
    project.drop_yes("run");
    let folder = kept_folders(&project)[0].clone();
    let copy = folder.join("includes/chapters/step.toml");
    let includes = folder.join("includes/chapters");
    fs::set_permissions(&includes, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    fs::remove_file(&copy).unwrap();
    std::os::unix::fs::symlink(project.root.join("chapters/step.toml"), &copy).unwrap();

    let scored = project.saga(&["stats", "--saga", "run", "--run", &run]);

    assert_eq!(scored.code, 2, "{}", scored.text);
    assert!(scored.text.contains("step has no kept copy in"), "{}", scored.text);
  }

  #[test]
  fn a_kept_include_by_path_linked_outside_its_includes_exits_2() {
    let project = Project::new();
    project.write("chapters/step.toml", LIBRARY_STEP);
    project.write("sagas/run.toml", &STEP_THEN_LAST.replace("saga = \"step\"", "saga = \"chapters/step.toml\""));
    project.saga(&["start", "run"]);
    let run = run_id(&project);
    project.drop_yes("run");
    let folder = kept_folders(&project)[0].clone();
    let copy = folder.join("includes/chapters/step.toml");
    fs::set_permissions(folder.join("includes/chapters"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    fs::remove_file(&copy).unwrap();
    std::os::unix::fs::symlink(project.root.join("chapters/step.toml"), &copy).unwrap();

    let scored = project.saga(&["stats", "--saga", "run", "--run", &run]);

    assert_eq!(scored.code, 2, "{}", scored.text);
    assert!(scored.text.contains("chapters/step.toml has no kept copy in"), "{}", scored.text);
  }

  #[test]
  fn a_kept_includes_folder_linked_outside_its_run_exits_2() {
    let project = Project::new();
    started(&project);
    let run = run_id(&project);
    project.drop_yes("run");
    let folder = kept_folders(&project)[0].clone();
    project.write("elsewhere/chapters/step.toml", LIBRARY_STEP);
    fs::set_permissions(&folder, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    fs::rename(folder.join("includes"), project.root.join("old-includes")).unwrap();
    std::os::unix::fs::symlink(project.root.join("elsewhere"), folder.join("includes")).unwrap();

    let scored = project.saga(&["stats", "--saga", "run", "--run", &run]);

    assert_eq!(scored.code, 2, "{}", scored.text);
    assert!(scored.text.contains("step has no kept copy in"), "{}", scored.text);
  }

  #[test]
  fn a_saga_started_again_runs_beside_its_kept_run() {
    let project = Project::new();
    started(&project);
    project.drop_yes("run");
    let folder = kept_folders(&project)[0].clone();
    let kept = fs::read_to_string(folder.join("state.toml")).unwrap();

    let restarted = project.saga(&["start", "run"]);

    assert_eq!(restarted.code, 0, "{}", restarted.text);
    assert_eq!(without_runs(&project.saga(&["list"]).text), "run in progress\n");
    assert_eq!(kept_folders(&project), vec![folder.clone()]);
    assert_eq!(fs::read_to_string(folder.join("state.toml")).unwrap(), kept);
  }

  #[test]
  fn a_drop_whose_kept_folder_cannot_be_written_exits_2_and_keeps_the_run() {
    let project = Project::new();
    started(&project);
    project.write(".saga/completed", "");

    let dropped = project.drop_yes("run");

    assert_eq!(dropped.code, 2, "{}", dropped.text);
    assert!(dropped.text.contains(".saga/completed"), "{}", dropped.text);
    assert!(project.root.join(".saga/state/run.toml").exists());
  }

  #[test]
  fn a_drop_cut_off_after_keeping_finishes_without_touching_the_kept_run() {
    let project = Project::new();
    started(&project);
    let request = project.saga(&["drop", "--reason", "done with it", "run"]);
    assert_eq!(request.code, 3, "{}", request.text);
    let key = project.drop_request();
    assert!(Command::new("chmod").arg("555").arg(project.root.join(".saga/state")).status().unwrap().success());
    let cut = project.decide(&key, "accept");
    assert!(Command::new("chmod").arg("755").arg(project.root.join(".saga/state")).status().unwrap().success());
    assert_ne!(cut.code, 0, "{}", cut.text);
    assert!(project.root.join(".saga/state/run.toml").exists());
    let folder = kept_folders(&project)[0].clone();
    let before: Vec<String> = ["kept.toml", "state.toml", "history.log"].iter().map(|name| fs::read_to_string(folder.join(name)).unwrap()).collect();

    project.saga(&["list"]);

    let after: Vec<String> = ["kept.toml", "state.toml", "history.log"].iter().map(|name| fs::read_to_string(folder.join(name)).unwrap()).collect();
    assert_eq!(kept_folders(&project), vec![folder]);
    assert_eq!(after, before);
    assert!(!project.root.join(".saga/state/run.toml").exists());
  }

  #[test]
  fn a_partial_kept_folder_is_built_again() {
    let project = Project::new();
    started(&project);
    let run = run_id(&project);
    project.write(&format!(".saga/completed/.run-{}.partial/stray", run), "half");

    let dropped = project.drop_yes("run");

    assert_eq!(dropped.code, 0, "{}", dropped.text);
    assert_eq!(kept_folders(&project).len(), 1);
    let folder = project.root.join(format!(".saga/completed/run-{}", run));
    assert!(folder.join("kept.toml").exists() && !folder.join("stray").exists());
  }

  #[test]
  fn two_broken_runs_with_the_same_bytes_are_kept_apart() {
    let project = Project::new();
    started(&project);
    project.write(".saga/state/run.toml", "broken");
    project.drop_yes("run");
    project.saga(&["start", "run"]);
    project.write(".saga/state/run.toml", "broken");

    project.drop_yes("run");

    let folders = kept_folders(&project);
    assert_eq!(folders.len(), 2, "{:?}", folders);
    for folder in &folders {
      assert!(folder.file_name().unwrap().to_str().unwrap().starts_with("run-unknown-"), "{:?}", folder);
      assert_eq!(fs::read_to_string(folder.join("state.toml")).unwrap(), "broken");
    }
  }

  #[test]
  fn a_broken_run_names_the_saga_file_it_could_not_keep() {
    let project = Project::new();
    started(&project);
    project.write(".saga/state/run.toml", "broken");

    project.drop_yes("run");

    let record = kept_record(&kept_folders(&project)[0]);
    assert_eq!(record["missing"].as_array().unwrap(), &vec![toml::Value::from("saga.toml")]);
  }

  #[test]
  fn a_run_whose_saga_file_is_gone_names_it_and_keeps_the_rest() {
    let project = Project::new();
    started(&project);
    let state = project.read(".saga/state/run.toml");
    fs::remove_file(project.root.join("sagas/run.toml")).unwrap();

    let dropped = project.drop_yes("run");

    assert_eq!(dropped.code, 0, "{}", dropped.text);
    let folder = &kept_folders(&project)[0];
    assert_eq!(kept_record(folder)["missing"].as_array().unwrap(), &vec![toml::Value::from("saga.toml")]);
    assert_eq!(fs::read_to_string(folder.join("state.toml")).unwrap(), state);
  }

  #[test]
  fn an_include_named_by_its_path_is_kept_byte_for_byte() {
    let project = Project::new();
    project.write("chapters/step.toml", LIBRARY_STEP);
    project.write("sagas/run.toml", &STEP_THEN_LAST.replace("saga = \"step\"", "saga = \"chapters/step.toml\""));
    project.saga(&["start", "run"]);

    let dropped = project.drop_yes("run");

    assert_eq!(dropped.code, 0, "{}", dropped.text);
    let folder = &kept_folders(&project)[0];
    assert_eq!(kept_record(folder)["missing"].as_array().map(Vec::len), Some(0));
    assert_eq!(fs::read_to_string(folder.join("includes/chapters/step.toml")).unwrap(), LIBRARY_STEP);
  }

  #[test]
  fn a_kept_run_reads_an_include_named_by_its_path_from_its_copy() {
    let project = Project::new();
    project.write("chapters/step.toml", LIBRARY_STEP);
    project.write("sagas/run.toml", &STEP_THEN_LAST.replace("saga = \"step\"", "saga = \"chapters/step.toml\""));
    project.saga(&["start", "run"]);
    let run = run_id(&project);
    project.drop_yes("run");
    fs::remove_file(project.root.join("chapters/step.toml")).unwrap();

    let scored = project.saga(&["stats", "--saga", "run", "--run", &run]);

    assert_eq!(scored.code, 0, "{}", scored.text);
  }

  #[test]
  fn two_includes_of_one_file_name_in_different_folders_are_both_kept() {
    let project = Project::new();
    project.write("chapters/step.toml", LIBRARY_STEP);
    let root_step = LIBRARY_STEP.replace("Write the step file", "Write the root step file");
    project.write("step.toml", &root_step);
    project.write("sagas/run.toml", &STEP_THEN_LAST.replace("saga = \"step\"", "saga = \"step\"\n\n[[step]]\nsaga = \"step.toml\""));
    project.saga(&["start", "run"]);

    let dropped = project.drop_yes("run");

    assert_eq!(dropped.code, 0, "{}", dropped.text);
    let folder = &kept_folders(&project)[0];
    assert_eq!(fs::read_to_string(folder.join("includes/chapters/step.toml")).unwrap(), LIBRARY_STEP);
    assert_eq!(fs::read_to_string(folder.join("includes/step.toml")).unwrap(), root_step);
  }

  #[test]
  fn an_include_through_a_parent_folder_and_one_in_an_at_folder_are_both_kept() {
    let project = Project::new();
    let own = project.root.file_name().unwrap().to_str().unwrap().to_string();
    let parent = LIBRARY_STEP.replace("Write the step file", "Write the parent step");
    let at = LIBRARY_STEP.replace("Write the step file", "Write the at step");
    project.write("step.toml", &parent);
    project.write(&format!("@up/{}/step.toml", own), &at);
    let saga = format!("version = 1\nname = \"Run\"\n\n[[step]]\nsaga = \"../{own}/step.toml\"\n\n[[step]]\nsaga = \"@up/{own}/step.toml\"\n");
    project.write("sagas/run.toml", &saga);
    project.saga(&["start", "run"]);

    let dropped = project.drop_yes("run");

    assert_eq!(dropped.code, 0, "{}", dropped.text);
    let folder = &kept_folders(&project)[0];
    assert_eq!(fs::read_to_string(folder.join(format!("includes/@up/{}/step.toml", own))).unwrap(), parent);
    assert_eq!(fs::read_to_string(folder.join(format!("includes/@@up/{}/step.toml", own))).unwrap(), at);
  }

  #[test]
  fn a_history_that_cannot_be_read_stops_the_drop_and_keeps_the_run() {
    let project = Project::new();
    started(&project);
    assert!(Command::new("chmod").arg("000").arg(project.root.join(".saga/history/run.log")).status().unwrap().success());

    let dropped = project.drop_yes("run");
    assert!(Command::new("chmod").arg("644").arg(project.root.join(".saga/history/run.log")).status().unwrap().success());

    assert_ne!(dropped.code, 0, "{}", dropped.text);
    assert!(project.root.join(".saga/state/run.toml").exists());
    assert!(!project.read(".saga/history/run.log").is_empty());
  }

  #[test]
  fn a_run_whose_included_chapter_is_gone_names_it_and_keeps_the_rest() {
    let project = Project::new();
    started(&project);
    fs::remove_file(project.root.join("chapters/step.toml")).unwrap();

    let dropped = project.drop_yes("run");

    assert_eq!(dropped.code, 0, "{}", dropped.text);
    let folder = &kept_folders(&project)[0];
    assert_eq!(kept_record(folder)["missing"].as_array().unwrap(), &vec![toml::Value::from("step (found nowhere)")]);
    assert_eq!(fs::read_to_string(folder.join("saga.toml")).unwrap(), STEP_THEN_LAST);
  }

  mod restore {
    use super::*;

    // Starts `run`, passes its first step and drops it with the user's press, returning the dropped run's id.
    fn dropped_run(project: &Project) -> String {
      started(project);
      let run = run_id(project);
      assert_eq!(project.drop_yes("run").code, 0);
      run
    }

    fn restored(project: &Project) -> Run {
      assert_eq!(project.saga(&["restore", "run"]).code, 3);
      project.decide(&project.request("restore", ""), "accept")
    }

    #[test]
    fn restore_asks_the_user_and_waits() {
      let project = Project::new();
      let run = dropped_run(&project);

      let asked = project.saga(&["restore", "run"]);

      assert_eq!(asked.code, 3, "{}", asked.text);
      assert!(asked.text.starts_with(&format!("restore of run run {} waits for the user\n", run)), "{}", asked.text);
      project.request("restore", "");
      assert!(!project.root.join(".saga/state/run.toml").exists());
    }

    #[test]
    fn a_restore_pressed_after_its_kept_state_changed_is_stale_and_spent() {
      let project = Project::new();
      dropped_run(&project);
      assert_eq!(project.saga(&["restore", "run"]).code, 3);
      let request = project.request("restore", "");
      let kept = fs::read_dir(project.root.join(".saga/completed")).unwrap().flatten().next().unwrap().path().join("state.toml");
      use std::os::unix::fs::PermissionsExt;
      fs::set_permissions(&kept, fs::Permissions::from_mode(0o600)).unwrap();
      fs::write(&kept, format!("{}\n", fs::read_to_string(&kept).unwrap())).unwrap();

      let pressed = project.decide(&request, "accept");

      assert_eq!(pressed.code, 2, "{}", pressed.text);
      assert!(pressed.text.starts_with(&format!("saga: request {} is stale: the window shows the current one\n", request.id)), "{}", pressed.text);
      assert!(!project.requests().iter().any(|left| left.id == request.id), "{:?}", project.requests());
    }

    #[test]
    fn restore_on_the_users_press_brings_the_run_back_with_its_passed_steps() {
      let project = Project::new();
      let run = dropped_run(&project);

      let pressed = restored(&project);

      assert_eq!(pressed.code, 0, "{}", pressed.text);
      assert!(pressed.text.starts_with(&format!("restored run run {}\n", run)), "{}", pressed.text);
      assert_eq!(run_id(&project), run);
      assert!(project.saga(&["status", "--saga", "run"]).text.contains("passed  1. Write the step file"));
      assert!(!project.read(".saga/history/run.log").is_empty());
      assert!(project.root.join(format!(".saga/completed/run-{}/kept.toml", run)).exists());
    }

    #[test]
    fn leave_restores_nothing() {
      let project = Project::new();
      dropped_run(&project);
      assert_eq!(project.saga(&["restore", "run"]).code, 3);

      let left = project.decide(&project.request("restore", ""), "reject");

      assert_eq!(left.code, 0, "{}", left.text);
      assert!(!project.root.join(".saga/state/run.toml").exists());
    }

    #[test]
    fn restore_of_a_saga_with_no_kept_run_exits_2() {
      let project = Project::new();

      let run = project.saga(&["restore", "run"]);

      assert_eq!(run.code, 2);
      assert!(run.text.starts_with("saga: run has no kept run\n"), "{}", run.text);
    }

    #[test]
    fn restore_of_a_run_id_never_kept_exits_2() {
      let project = Project::new();
      dropped_run(&project);

      let run = project.saga(&["restore", "--run", "999", "run"]);

      assert_eq!(run.code, 2);
      assert!(run.text.starts_with("saga: run has no kept run 999\n"), "{}", run.text);
    }

    #[test]
    fn restore_while_a_run_is_started_exits_2() {
      let project = Project::new();
      dropped_run(&project);
      project.saga(&["start", "run"]);

      let run = project.saga(&["restore", "run"]);

      assert_eq!(run.code, 2);
      assert!(run.text.starts_with("saga: run is started; drop or finish it before restoring a run\n"), "{}", run.text);
    }

    #[test]
    fn a_press_after_a_run_started_since_the_request_is_stale() {
      let project = Project::new();
      dropped_run(&project);
      assert_eq!(project.saga(&["restore", "run"]).code, 3);
      let request = project.request("restore", "");
      project.saga(&["start", "run"]);

      let pressed = project.decide(&request, "accept");

      assert_eq!(pressed.code, 2, "{}", pressed.text);
    }

    #[test]
    fn a_new_run_retires_a_restore_request_and_drops_cleanly() {
      let project = Project::new();
      dropped_run(&project);
      assert_eq!(project.saga(&["restore", "run"]).code, 3);
      project.saga(&["start", "run"]);

      let dropped = project.drop_yes("run");

      assert_eq!(dropped.code, 0, "{}", dropped.text);
      assert!(project.requests().iter().all(|request| !request.toml.contains("kind = \"restore\"")));
    }

    #[test]
    fn a_restore_records_its_press_in_the_restored_state() {
      let project = Project::new();
      dropped_run(&project);
      assert_eq!(project.saga(&["restore", "run"]).code, 3);
      let request = project.request("restore", "");

      assert_eq!(project.decide(&request, "accept").code, 0);

      assert!(project.read(".saga/state/run.toml").contains(&request.id));
    }

    #[test]
    fn a_restored_run_dropped_again_is_kept_beside_its_earlier_copy() {
      let project = Project::new();
      let run = dropped_run(&project);
      let first = project.root.join(format!(".saga/completed/run-{}", run));
      let first_state = fs::read_to_string(first.join("state.toml")).unwrap();
      assert_eq!(restored(&project).code, 0);
      project.write("last.txt", "");
      assert_eq!(project.advance(&[]).code, 0);
      let state = project.read(".saga/state/run.toml");
      let history = project.read(".saga/history/run.log");

      assert_eq!(project.drop_yes("run").code, 0);

      let again = project.root.join(format!(".saga/completed/run-{}-2", run));
      assert_eq!(fs::read_to_string(again.join("state.toml")).unwrap(), state);
      assert_eq!(fs::read_to_string(again.join("history.log")).unwrap(), history);
      assert_eq!(fs::read_to_string(first.join("state.toml")).unwrap(), first_state);
      assert_eq!(restored(&project).code, 0);
      assert!(project.saga(&["status", "--saga", "run"]).text.contains("passed  2. Write the last file"));
    }
  }
}

mod trust {
  use super::*;
  use std::os::unix::fs::PermissionsExt;

  const SIGNED: &str = "version = 1\nname = \"Signed\"\n\n[[step]]\ngoal = \"Show the user\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";
  // A first step whose check waits for `go`, so a test can edit while it runs, and a pending second step.
  const GATED: &str = "version = 1\nname = \"Gated\"\n\n[[step]]\ngoal = \"Wait for go\"\ncheck = { gate = \"command_succeed\", run = \"touch started; while [ ! -f go ]; do sleep 0.05; done\" }\n\n[[step]]\ngoal = \"Write the done file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";
  const CONFIG: &str = "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" }, \"round_cap\": 5 } }";

  fn waiting(project: &Project) {
    project.write("sagas/signed.toml", SIGNED);
    let run = Run::from(project.command(&["start", "signed"]).output().unwrap());
    assert_eq!(run.code, 0, "{}", run.text);
  }

  fn begun(project: &Project) {
    waiting(project);
    let run = project.decide(&project.begin_request(), "accept");
    assert_eq!(run.code, 0, "{}", run.text);
  }

  fn state_folder(project: &Project) -> PathBuf {
    let root = fs::canonicalize(&project.root).unwrap();
    project.state_home().join("saga").join(root.strip_prefix("/").unwrap())
  }

  // The state and every request file, so a refusal can be shown to change nothing.
  fn snapshot(project: &Project, saga: &str) -> (String, Vec<(PathBuf, String)>) {
    let mut files: Vec<(PathBuf, String)> = project.key_files().into_iter().map(|path| (path.clone(), fs::read_to_string(path).unwrap())).collect();
    files.sort();
    (project.read(&format!(".saga/state/{}.toml", saga)), files)
  }

  // Advances the gated saga in the background until its check has started, so the test can act mid-check.
  fn checking(project: &Project) -> Child {
    project.write("sagas/gated.toml", GATED);
    assert_eq!(project.saga(&["start", "gated"]).code, 0);
    let advancing = project.spawn(&["go"]);
    assert!(wait_until(|| project.root.join("started").exists()));
    advancing
  }

  fn finished(project: &Project, advancing: Child) -> Run {
    project.write("go", "");
    Run::from(advancing.wait_with_output().unwrap())
  }

  mod sign {
    use super::*;

    #[test]
    fn the_secret_lives_in_the_state_folder_outside_the_project() {
      let project = Project::new();

      waiting(&project);

      assert!(!project.root.join(".saga/secret").exists());
      assert_eq!(fs::metadata(state_folder(&project).join("secret")).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn with_no_state_folder_a_writing_command_exits_2_and_writes_nothing() {
      let project = Project::new();
      project.write("sagas/signed.toml", SIGNED);

      let run = Run::from(project.command(&["start", "signed"]).env_remove("XDG_STATE_HOME").env_remove("HOME").output().unwrap());

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(!project.root.join(".saga/state/signed.toml").exists());
    }
  }

  mod pin {
    use super::*;

    #[test]
    fn a_round_cap_change_refuses_nothing() {
      let project = Project::new();
      begun(&project);

      project.write_config(&CONFIG.replace("5", "9"));
      let run = project.saga(&["current"]);

      assert_eq!(run.code, 0, "{}", run.text);
    }

    #[test]
    fn a_changed_passed_step_is_named_by_its_number() {
      let project = Project::new();
      begun(&project);
      project.decide(&project.held_request(), "accept");

      project.write("sagas/signed.toml", &SIGNED.replace("Show the user", "Show the user again"));
      let run = project.saga(&["current"]);

      assert!(run.text.contains("step 1 of the passed entry"), "{}", run.text);
    }

    #[test]
    fn an_edit_to_a_step_not_yet_reached_beside_a_passed_one_refuses_nothing() {
      let project = Project::new();
      let three = format!("{}\n[[step]]\ngoal = \"Write the last file\"\ncheck = {{ gate = \"file_exists\", path = \"last.txt\" }}\n", SIGNED);
      project.write("sagas/signed.toml", &three);
      project.saga(&["start", "signed"]);
      project.decide(&project.held_request(), "accept");

      project.write("sagas/signed.toml", &three.replace("Write the last file", "Write the final file"));
      let run = project.saga(&["current"]);

      assert_eq!(run.code, 0, "{}", run.text);
    }

    #[test]
    fn a_changed_passed_step_refuses_and_writes_an_accept_request() {
      let project = Project::new();
      begun(&project);
      assert_eq!(project.decide(&project.held_request(), "accept").code, 0);

      project.write("sagas/signed.toml", &SIGNED.replace("Show the user", "Show the user again"));
      let run = project.saga(&["current"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(project.accept_request().toml.contains("tool = \"saga\""));
    }

    #[test]
    fn accepting_a_changed_passed_step_lets_the_saga_go_on() {
      let project = Project::new();
      begun(&project);
      project.decide(&project.held_request(), "accept");
      project.write("sagas/signed.toml", &SIGNED.replace("Show the user", "Show the user again"));
      project.saga(&["current"]);

      let run = project.decide(&project.accept_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("accepted 1. Show the user again\n"), "{}", run.text);
      assert_eq!(project.saga(&["current"]).code, 0);
    }

    #[test]
    fn rejecting_a_changed_passed_step_keeps_refusing() {
      let project = Project::new();
      begun(&project);
      project.decide(&project.held_request(), "accept");
      project.write("sagas/signed.toml", &SIGNED.replace("Show the user", "Show the user again"));
      project.saga(&["current"]);

      let run = project.decide(&project.accept_request(), "reject");

      assert_eq!(run.code, 0, "{}", run.text);
      assert_eq!(project.saga(&["current"]).code, 2);
    }

    #[test]
    fn a_pending_step_of_a_partly_worked_include_stays_free_to_edit() {
      let project = Project::new();
      let pair = "version = 1\nname = \"Pair\"\n\n[[step]]\ngoal = \"Write one\"\ncheck = { gate = \"file_exists\", path = \"one\" }\n\n[[step]]\ngoal = \"Write two\"\ncheck = { gate = \"file_exists\", path = \"two\" }\n\n[[step]]\ngoal = \"Write three\"\ncheck = { gate = \"file_exists\", path = \"three\" }\n";
      project.write("chapters/pair.toml", pair);
      project.write("sagas/whole.toml", "version = 1\nname = \"Whole\"\n\n[[step]]\nsaga = \"pair\"\n");
      project.saga(&["start", "whole"]);
      project.write("one", "");
      project.advance(&[]);

      project.write("chapters/pair.toml", &project.read("chapters/pair.toml").replace("Write three", "Write the third"));
      let run = project.saga(&["current"]);

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.contains("goal: Write two\n"), "{}", run.text);
    }

    #[test]
    fn a_pending_step_edit_during_a_check_cancels_nothing() {
      let project = Project::new();
      let advancing = checking(&project);

      project.write("sagas/gated.toml", &GATED.replace("Write the done file", "Write the last file"));
      let run = finished(&project, advancing);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with("passed step 1\n") || run.text.contains("step 2 of 2"), "{}", run.text);
    }

    #[test]
    fn a_round_cap_edit_during_a_check_cancels_nothing() {
      let project = Project::new();
      let advancing = checking(&project);

      project.write_config(&CONFIG.replace("5", "9"));
      let run = finished(&project, advancing);

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn an_edit_to_the_checked_step_during_its_check_cancels_it() {
      let project = Project::new();
      let advancing = checking(&project);

      project.write("sagas/gated.toml", &GATED.replace("Wait for go", "Wait for the go file"));
      let run = finished(&project, advancing);

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn a_reviewer_change_during_a_check_cancels_it() {
      let project = Project::new();
      let advancing = checking(&project);

      project.write_config(&CONFIG.replace("sh scripts/review", "sh other"));
      let run = finished(&project, advancing);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("the saga config changed while the check ran"), "{}", run.text);
    }
  }

  mod request {
    use super::*;

    fn ledger(project: &Project, request: &Request) -> String {
      fs::read_to_string(state_folder(project).join("decided").join(format!("{}.toml", request.id))).unwrap()
    }

    #[test]
    fn a_press_records_the_window_code_from_standard_input() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();

      let run = project.decide_with_input(&request, "accept", b"0123abcd\n");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(ledger(&project, &request).contains("window = \"0123abcd\""), "{}", ledger(&project, &request));
    }

    #[test]
    fn a_sign_off_pressed_after_its_step_changed_is_stale_and_spent() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();
      project.write("sagas/signed.toml", &SIGNED.replace("Show the user", "Show the user the work"));

      let pressed = project.decide(&request, "accept");

      assert_eq!(pressed.code, 2, "{}", pressed.text);
      assert!(pressed.text.starts_with(&format!("saga: request {} is stale: the window shows the current one\n", request.id)), "{}", pressed.text);
      assert!(!project.requests().iter().any(|left| left.id == request.id), "{:?}", project.requests());
    }

    #[test]
    fn a_code_ended_by_the_end_of_input_is_recorded() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();

      let run = project.decide_with_input(&request, "accept", b"beef");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(ledger(&project, &request).contains("window = \"beef\""), "{}", ledger(&project, &request));
    }

    #[test]
    fn an_empty_input_records_an_empty_window() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();

      let run = project.decide_with_input(&request, "accept", b"");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(ledger(&project, &request).contains("window = \"\""), "{}", ledger(&project, &request));
    }

    // Every file a refused press could have written: the saga's state, its request files and the decided ledger.
    fn written(project: &Project) -> Vec<(PathBuf, Vec<u8>)> {
      let mut files = Vec::new();
      let mut folders = vec![project.root.join(".saga/state"), state_folder(project), project.state_home().join("saga/unlock")];
      while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
          let path = entry.path();
          if path.is_dir() {
            folders.push(path);
          } else {
            files.push((path.clone(), fs::read(&path).unwrap()));
          }
        }
      }
      files.sort();
      files
    }

    #[test]
    fn a_code_that_is_not_hex_is_refused_writing_nothing() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();
      let before = written(&project);

      let run = project.decide_with_input(&request, "accept", b"not hex\n");

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("the window code must be one line of at most 128 hex digits"), "{}", run.text);
      assert_eq!(written(&project), before);
    }

    #[test]
    fn a_code_longer_than_128_bytes_is_refused_writing_nothing() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();
      let before = written(&project);

      let run = project.decide_with_input(&request, "accept", "a".repeat(129).as_bytes());

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains("the window code must be one line of at most 128 hex digits"), "{}", run.text);
      assert_eq!(written(&project), before);
    }

    #[test]
    fn a_code_of_128_hex_digits_is_recorded() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();

      let run = project.decide_with_input(&request, "accept", "a".repeat(128).as_bytes());

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(ledger(&project, &request).contains(&format!("window = \"{}\"", "a".repeat(128))), "{}", ledger(&project, &request));
    }

    #[test]
    fn the_ledger_holds_the_keys_hash_and_never_the_key() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();

      project.decide(&request, "accept");

      let ledger = fs::read_to_string(state_folder(&project).join("decided").join(format!("{}.toml", request.id))).unwrap();
      assert!(!ledger.contains(&request.key), "{}", ledger);
    }

    #[test]
    fn a_reject_of_a_replaced_accept_request_leaves_the_new_one() {
      let project = Project::new();
      begun(&project);
      project.decide(&project.held_request(), "accept");
      project.write("sagas/signed.toml", &SIGNED.replace("Show the user", "Show the user again"));
      project.saga(&["current"]);
      let old = project.accept_request();
      project.write("sagas/signed.toml", &SIGNED.replace("Show the user", "Show the user once more"));
      project.saga(&["current"]);
      let new = project.accept_request();

      let run = project.decide(&old, "reject");

      assert_eq!(run.code, 2, "{}", run.text);
      assert_eq!(project.accept_request(), new);
    }

    #[test]
    fn a_waiting_run_writes_a_begin_request_the_window_can_show() {
      let project = Project::new();

      waiting(&project);

      let request = project.begin_request();
      for field in ["tool = \"saga\"", "project = ", "title = ", "detail = ", "binding = "] {
        assert!(request.toml.contains(field), "{} in {}", field, request.toml);
      }
      assert_eq!(request.key.len(), 32);
      assert_eq!(fs::metadata(project.key_path(&request)).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn accept_on_begin_begins_the_saga() {
      let project = Project::new();
      waiting(&project);

      let run = project.decide(&project.begin_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("begun signed\n"), "{}", run.text);
    }

    #[test]
    fn reject_on_begin_leaves_the_saga_waiting() {
      let project = Project::new();
      waiting(&project);

      let run = project.decide(&project.begin_request(), "reject");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("not begun signed\n"), "{}", run.text);
      assert!(project.saga(&["list"]).text.starts_with("signed waiting run "));
    }

    #[test]
    fn a_wrong_key_exits_2_and_changes_nothing() {
      let project = Project::new();
      waiting(&project);
      let request = project.begin_request();
      let before = snapshot(&project, "signed");

      let run = project.saga(&["decide", &request.id, "accept", "--key", "0123456789abcdef0123456789abcdef"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.starts_with(&format!("saga: that key is not request {}'s\n", request.id)), "{}", run.text);
      assert_eq!(snapshot(&project, "signed"), before);
    }

    #[test]
    fn a_decision_is_recorded_in_the_ledger_and_both_its_files_removed() {
      let project = Project::new();
      waiting(&project);
      let request = project.begin_request();

      assert_eq!(project.decide(&request, "accept").code, 0);

      assert!(state_folder(&project).join("decided").join(format!("{}.toml", request.id)).exists());
      assert!(!project.key_path(&request).exists());
      assert!(!project.key_path(&request).with_extension("toml").exists());
    }

    #[test]
    fn a_second_press_on_a_decided_request_exits_2_and_changes_nothing() {
      let project = Project::new();
      waiting(&project);
      let request = project.begin_request();
      assert_eq!(project.decide(&request, "accept").code, 0);
      let before = snapshot(&project, "signed");

      let run = project.decide(&request, "accept");

      assert_eq!(run.code, 2, "{}", run.text);
      assert_eq!(snapshot(&project, "signed"), before);
    }

    #[test]
    fn a_request_whose_binding_changed_is_stale_and_its_replacement_works() {
      let project = Project::new();
      waiting(&project);
      let old = project.begin_request();
      project.write("sagas/signed.toml", &SIGNED.replace("Write the done file", "Write the last file"));
      project.saga(&["status", "--saga", "signed"]);
      let fresh = project.begin_request();
      let before = snapshot(&project, "signed");

      let stale = project.decide(&old, "accept");

      assert_eq!(stale.code, 2, "{}", stale.text);
      assert!(stale.text.starts_with(&format!("saga: request {} is stale: the window shows the current one\n", old.id)), "{}", stale.text);
      assert_eq!(snapshot(&project, "signed"), before);
      assert_ne!(fresh.id, old.id);
      assert_eq!(project.decide(&fresh, "accept").code, 0);
    }

    #[test]
    fn a_missing_key_is_reissued_under_a_new_id() {
      let project = Project::new();
      begun(&project);
      let old = project.held_request();
      fs::remove_file(project.key_path(&old)).unwrap();

      project.saga(&["status"]);

      let fresh = project.held_request();
      assert_ne!(fresh.id, old.id);
      assert_eq!(project.decide(&old, "accept").code, 2);
      assert_eq!(project.decide(&fresh, "accept").code, 0);
    }

    #[test]
    fn a_mismatched_key_is_reissued_under_a_new_id() {
      let project = Project::new();
      begun(&project);
      let old = project.held_request();
      fs::write(project.key_path(&old), "0123456789abcdef0123456789abcdef").unwrap();

      project.saga(&["status"]);

      let fresh = project.held_request();
      assert_ne!(fresh.id, old.id);
      let before = snapshot(&project, "signed");
      assert_eq!(project.decide(&old, "accept").code, 2);
      assert_eq!(snapshot(&project, "signed"), before);
      assert_eq!(project.decide(&fresh, "accept").code, 0);
    }

    #[test]
    fn a_decision_cut_off_before_its_effect_finishes_once_at_the_next_command() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();
      assert!(Command::new("chmod").arg("555").arg(project.root.join(".saga/state")).status().unwrap().success());
      let cut = project.decide(&request, "accept");
      assert!(Command::new("chmod").arg("755").arg(project.root.join(".saga/state")).status().unwrap().success());
      assert!(state_folder(&project).join("decided").join(format!("{}.toml", request.id)).exists());

      project.saga(&["status"]);

      assert_ne!(cut.code, 0, "{}", cut.text);
      assert!(project.saga(&["status"]).text.contains("  passed  1. Show the user\n"));
      assert_eq!(project.read(".saga/history/signed.log").matches("Step 1 passed").count(), 1);
      assert!(project.requests().is_empty());
    }

    #[test]
    fn a_decision_cut_off_before_its_cleanup_removes_its_request_without_acting_again() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();
      project.freeze_requests();
      let cut = project.decide(&request, "accept");
      let passed = project.saga(&["status"]).text;
      let left = project.key_path(&request).exists() && project.key_path(&request).with_extension("toml").exists();
      project.thaw_requests();
      assert!(passed.contains("  passed  1. Show the user\n"), "{}", passed);
      assert!(left);
      assert!(state_folder(&project).join("decided").join(format!("{}.toml", request.id)).exists());

      project.saga(&["status"]);

      assert_eq!(cut.code, 0, "{}", cut.text);
      assert_eq!(project.read(".saga/history/signed.log").matches("Step 1 passed").count(), 1);
      assert!(project.requests().is_empty());
    }

    #[test]
    fn send_back_on_a_held_check_returns_it_to_the_agent() {
      let project = Project::new();
      project.write("sagas/checked.toml", &one_step(r#"{ gate = "file_exists", path = "done.txt" }"#));
      project.saga(&["start", "checked"]);
      for _ in 0..HOLD_AFTER {
        project.advance(&[]);
      }

      let run = project.decide(&project.held_request(), "send-back");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("sent back step 1\n"), "{}", run.text);
      assert!(project.requests().is_empty());
      project.write("done.txt", "");
      assert!(project.advance(&[]).says_complete());
    }

    #[test]
    fn a_failed_retry_keeps_the_hold_under_a_usable_fresh_request() {
      let project = Project::new();
      project.write("sagas/checked.toml", &one_step(r#"{ gate = "file_exists", path = "done.txt" }"#));
      project.saga(&["start", "checked"]);
      for _ in 0..HOLD_AFTER {
        project.advance(&[]);
      }
      let first = project.held_request();

      let run = project.decide(&first, "accept");

      assert_eq!(run.code, 1, "{}", run.text);
      assert!(run.text.starts_with("not yet: "), "{}", run.text);
      let fresh = project.held_request();
      assert_ne!(fresh.id, first.id);
      project.write("done.txt", "");
      assert!(project.decide(&fresh, "accept").text.starts_with("passed step 1\n"));
    }

    #[test]
    fn an_orphan_key_is_removed() {
      let project = Project::new();
      begun(&project);
      let orphan = project.request_folder().join("0123456789abcdef.key");
      fs::write(&orphan, "0123456789abcdef0123456789abcdef").unwrap();

      project.saga(&["status"]);

      assert!(!orphan.exists());
    }

    #[test]
    fn accept_on_a_sign_off_passes_the_held_step() {
      let project = Project::new();
      begun(&project);

      let run = project.decide(&project.held_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("passed step 1\n"), "{}", run.text);
    }

    #[test]
    fn reject_on_a_sign_off_keeps_the_hold_under_a_usable_fresh_request() {
      let project = Project::new();
      begun(&project);
      let first = project.held_request();

      let run = project.decide(&first, "reject");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("rejected step 1: by the user\n"), "{}", run.text);
      let fresh = project.held_request();
      assert_ne!(fresh.id, first.id);
      assert_eq!(project.decide(&fresh, "accept").code, 0);
    }

    #[test]
    fn send_back_on_a_user_step_exits_2_and_changes_nothing() {
      let project = Project::new();
      begun(&project);
      let request = project.held_request();
      let before = snapshot(&project, "signed");

      let run = project.decide(&request, "send-back");

      assert_eq!(run.code, 2, "{}", run.text);
      assert_eq!(snapshot(&project, "signed"), before);
    }

    #[test]
    fn a_held_check_retry_cut_off_mid_check_runs_it_once_and_keeps_the_hold() {
      let project = Project::new();
      let check = r#"{ gate = "command_succeed", run = "echo ran >> runs; if [ -f armed ]; then touch started; while [ ! -f go ]; do sleep 0.05; done; fi; false" }"#;
      project.write("sagas/checked.toml", &one_step(check));
      project.saga(&["start", "checked"]);
      for _ in 0..HOLD_AFTER {
        project.advance(&[]);
      }
      let runs_before = project.read("runs").lines().count();
      let request = project.held_request();
      project.write("armed", "");
      let mut deciding = project.spawn(&["decide", &request.id, "accept", "--key", &request.key]);
      assert!(wait_until(|| project.root.join("started").exists()));
      deciding.kill().unwrap();
      deciding.wait().unwrap();

      let recovered = project.saga(&["status"]);
      project.write("go", "");

      assert_eq!(recovered.code, 3, "{}", recovered.text);
      assert_eq!(project.read("runs").lines().count(), runs_before + 1);
      let fresh = project.held_request();
      assert_ne!(fresh.id, request.id);
      assert_eq!(project.decide(&request, "accept").code, 2);
    }

    #[test]
    fn unlock_refuses_a_held_steps_request() {
      let project = Project::new();
      begun(&project);

      let run = project.saga(&["unlock", &project.held_request().key, "approve"]);

      assert_eq!(run.code, 2, "{}", run.text);
    }

    #[test]
    fn a_drop_request_is_answered_by_decide() {
      let project = Project::new();
      begun(&project);
      assert_eq!(project.saga(&["drop", "--reason", "done with it", "signed"]).code, 3);

      let run = project.decide(&project.drop_request(), "accept");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("dropped signed\n"), "{}", run.text);
    }

    #[test]
    fn keep_on_a_drop_request_leaves_the_saga() {
      let project = Project::new();
      begun(&project);
      project.saga(&["drop", "--reason", "done with it", "signed"]);

      let run = project.decide(&project.drop_request(), "reject");

      assert_eq!(run.code, 0, "{}", run.text);
      assert!(run.text.starts_with("kept signed\n"), "{}", run.text);
      assert!(project.root.join(".saga/state/signed.toml").exists());
    }

    #[test]
    fn key_on_start_accept_or_drop_exits_2_and_changes_nothing() {
      let project = Project::new();
      begun(&project);
      project.saga(&["drop", "--reason", "done with it", "signed"]);
      let key = project.drop_request().key;
      let before = snapshot(&project, "signed");

      let runs = [
        project.saga(&["start", "--force", "--key", &key, "signed"]),
        project.saga(&["accept", "--saga", "signed", "--yes", "--key", &key]),
        project.saga(&["drop", "--reason", "done with it", "--key", &key, "signed"]),
      ];

      for run in &runs {
        assert_eq!(run.code, 2, "{}", run.text);
      }
      assert_eq!(snapshot(&project, "signed"), before);
    }
  }
}

mod decline {
  use super::*;

  // Starts the two-review saga with a reviewer that keeps each brief in `.brief`, and rejects its first review with two
  // findings.
  fn rejected(project: &Project) {
    let reviewer = reviewer_script(project, "tee -a .briefs | tee .brief | sh scripts/review");
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": reviewer }, "round_cap": 5 } }).to_string());
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    project.saga(&["start", "reviews"]);
    let run = project.review("reject\n1. src/a.rs:1: one\n2. src/b.rs:2: two");
    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn a_decline_marks_the_finding_declined_with_its_reason() {
    let project = Project::new();
    rejected(&project);

    let run = project.saga(&["decline", "1", "the plan settles it"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("declined finding 1\n"), "{}", run.text);
    let current = project.saga(&["current"]).text;
    assert!(current.contains("finding: 1. src/a.rs:1: one (declined: the plan settles it)"), "{}", current);
  }

  #[test]
  fn a_decline_with_a_blank_reason_is_refused() {
    let project = Project::new();
    rejected(&project);

    let run = project.saga(&["decline", "1", "  "]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: a decline needs its reason"), "{}", run.text);
  }

  #[test]
  fn a_decline_reason_holding_a_newline_is_refused() {
    let project = Project::new();
    rejected(&project);
    let before = project.read(".saga/state/reviews.toml");

    let run = project.saga(&["decline", "1", "settled\n    open    9. extra"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: a decline reason must be one line with no control characters"), "{}", run.text);
    assert_eq!(project.read(".saga/state/reviews.toml"), before);
  }

  #[test]
  fn a_decline_of_a_finding_already_closed_is_refused() {
    let project = Project::new();
    rejected(&project);
    project.saga(&["resolve", "1"]);

    let run = project.saga(&["decline", "1", "settled"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn a_declined_finding_counts_as_closed_so_the_review_runs_again() {
    let project = Project::new();
    rejected(&project);
    project.saga(&["decline", "1", "settled"]);
    project.write(".answer", "approve");
    let run = project.saga(&["resolve", "2"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("reviewed 1. Review the first draft (approved, 2 rounds)\n"), "{}", run.text);
  }

  #[test]
  fn status_labels_a_declined_finding_with_its_reason() {
    let project = Project::new();
    rejected(&project);

    project.saga(&["decline", "1", "settled"]);

    let status = project.saga(&["status"]).text;
    assert!(status.contains("    declined 1. src/a.rs:1: one: settled"), "{}", status);
  }

  #[test]
  fn the_brief_carries_the_settled_decisions() {
    let project = Project::new();
    rejected(&project);
    project.write(".saga/decisions.md", "60. No upgrade paths\n");
    project.saga(&["resolve", "1"]);
    project.write(".answer", "approve");
    project.saga(&["resolve", "2"]);

    let brief = project.read(".brief");
    let decisions = "Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:\n60. No upgrade paths\n";
    assert!(brief.contains(decisions), "{}", brief);
  }

  #[test]
  fn the_brief_carries_the_findings_declined_in_earlier_rounds() {
    let project = Project::new();
    rejected(&project);
    project.saga(&["decline", "1", "settled"]);
    project.write(".answer", "approve");
    project.saga(&["resolve", "2"]);

    let brief = project.read(".briefs");
    let heading = "Findings the working agent declined with its reason, which you weigh, raising one again when its reason does not hold:\n";
    assert!(brief.contains(&format!("{}1. src/a.rs:1: one (declined: settled)\n", heading)), "{}", brief);
  }

  #[test]
  fn an_unreadable_decisions_file_refuses_the_review() {
    let project = Project::new();
    rejected(&project);
    fs::create_dir_all(project.root.join(".saga/decisions.md")).unwrap();
    project.saga(&["resolve", "1"]);
    fs::remove_file(project.root.join(".brief")).unwrap();
    project.write(".answer", "approve");
    let run = project.saga(&["resolve", "2"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga: cannot read .saga/decisions.md: "), "{}", run.text);
    assert!(!project.root.join(".brief").exists(), "the reviewer ran");
    assert!(project.read(".saga/state/reviews.toml").contains("rejected = 1\n"));
  }

  #[test]
  fn a_decline_of_a_finding_the_step_does_not_hold_is_refused() {
    let project = Project::new();
    rejected(&project);
    let before = project.read(".saga/state/reviews.toml");

    let run = project.saga(&["decline", "9", "settled"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: the active step holds no finding 9"), "{}", run.text);
    assert_eq!(project.read(".saga/state/reviews.toml"), before);
  }

  #[test]
  fn a_second_decline_of_one_finding_is_refused() {
    let project = Project::new();
    rejected(&project);
    assert_eq!(project.saga(&["decline", "1", "settled"]).code, 0);
    let before = project.read(".saga/state/reviews.toml");

    let run = project.saga(&["decline", "1", "settled again"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".saga/state/reviews.toml"), before);
  }

  #[test]
  fn a_decline_acts_on_the_saga_it_names_and_leaves_the_other() {
    let project = Project::new();
    rejected(&project);
    project.write("sagas/other.toml", REVIEW_TWICE);
    assert_eq!(project.saga(&["start", "other"]).code, 0);
    assert_eq!(project.review_saga("other", "reject\n1. src/o.rs:1: other one\n2. src/o.rs:2: other two").code, 2);

    let run = project.saga(&["decline", "--saga", "other", "1", "settled"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.saga(&["current", "--saga", "other"]).text.contains("finding: 1. src/o.rs:1: other one (declined: settled)"));
    assert!(project.saga(&["current", "--saga", "reviews"]).text.contains("finding: 1. src/a.rs:1: one (open)"));
  }

  #[test]
  fn a_declined_finding_stays_declined_in_its_kept_round() {
    let project = Project::new();
    rejected(&project);
    assert_eq!(project.saga(&["decline", "1", "settled"]).code, 0);
    project.write(".answer", "reject\n1. src/c.rs:3: three");

    assert_eq!(project.saga(&["resolve", "2"]).code, 2);

    let status = project.saga(&["status"]).text;
    let kept = "    round 1 / reviewer.sh\n    declined 1. src/a.rs:1: one: settled\n    fixed   2. src/b.rs:2: two\n";
    assert!(status.contains(kept), "{}", status);
  }

  #[test]
  fn the_brief_keeps_a_decline_from_an_older_round() {
    let project = Project::new();
    rejected(&project);
    assert_eq!(project.saga(&["decline", "1", "settled"]).code, 0);
    project.write(".answer", "reject\n1. src/c.rs:3: three");
    assert_eq!(project.saga(&["resolve", "2"]).code, 2);
    project.write(".answer", "approve");

    assert_eq!(project.saga(&["resolve", "1"]).code, 0);

    let brief = project.read(".briefs").split("Review step 2 ").next().unwrap_or_default().rsplit("Review step 1 ").next().unwrap_or_default().to_string();
    assert!(brief.contains("1. src/a.rs:1: one (declined: settled)\n"), "{}", brief);
  }

  #[test]
  fn the_brief_leaves_out_another_steps_declines() {
    let project = Project::new();
    rejected(&project);
    assert_eq!(project.saga(&["decline", "1", "settled"]).code, 0);
    project.write(".answer", "approve");

    assert_eq!(project.saga(&["resolve", "2"]).code, 0);

    let brief = project.read(".brief");
    assert!(brief.contains("Review step 2 "), "{}", brief);
    assert!(!brief.contains("declined"), "{}", brief);
  }
}

mod building {
  use super::*;

  const SAGA: &str = env!("CARGO_BIN_EXE_saga");

  const BUILD_THEN_REVIEW: &str =
    "version = 1\nname = \"Built\"\n\n[[step]]\ngoal = \"Write the file\"\ncheck = { gate = \"agent_build\", run = \"test -f done.txt\" }\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";

  const FIX: &str = "version = 1\nname = \"Fix\"\n\n[[step]]\ngoal = \"Write the fix\"\ncheck = { gate = \"agent_build\", run = \"test -f fixed.txt\" }\n";

  const FIXING: &str = "version = 1\nname = \"Fixing\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"fix\"\n";

  fn status_line(project: &Project, saga: &str, number: usize) -> String {
    let text = project.saga(&["status", "--saga", saga]).text;
    let wanted = format!(" {}. ", number);
    String::from(text.lines().find(|line| line.starts_with("  ") && line.contains(&wanted)).unwrap_or(""))
  }

  fn with_builder(builder: &str) -> Project {
    let project = Project::new();
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review", "build": builder } } });
    project.write_config(&config.to_string());
    project.write("sagas/built.toml", BUILD_THEN_REVIEW);
    project.saga(&["start", "built"]);
    project
  }

  #[test]
  fn an_advance_whose_builder_writes_what_the_check_needs_passes_the_step() {
    let project = with_builder("cat > .brief; touch done.txt");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(status_line(&project, "built", 1).starts_with("  passed "), "{}", run.text);
  }

  #[test]
  fn a_builder_run_adds_its_reported_tokens_to_its_step() {
    let project = with_builder(r#"cat > /dev/null; echo '{"tokens": {"new": 600, "cached": 7000}}'; touch done.txt"#);

    project.advance(&[]);

    assert_eq!(project.saga(&["status", "--saga", "built", "--tokens"]).text, "1 1 600 7000\n");
  }

  #[test]
  fn an_advance_whose_builder_leaves_the_check_failing_does_not_pass_the_step() {
    let project = with_builder("cat > /dev/null");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("stop: "), "{}", run.text);
    assert!(status_line(&project, "built", 1).starts_with("  active "), "{}", run.text);
  }

  #[test]
  fn the_next_advance_hands_a_failed_step_to_the_builder_again() {
    let project = with_builder("cat > /dev/null; echo ran >> .runs; test -f .second && touch done.txt; touch .second");

    project.advance(&[]);
    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(project.read(".runs"), "ran\nran\n");
  }

  #[test]
  fn a_process_the_builder_left_running_is_stopped_before_the_check_runs() {
    let project = with_builder("cat > /dev/null; (sleep 1; touch late.txt) & touch done.txt");

    project.advance(&[]);
    std::thread::sleep(std::time::Duration::from_millis(1500));

    assert!(!project.root.join("late.txt").exists());
  }

  #[test]
  fn current_reads_the_step_as_checking_once_its_builder_exited() {
    let project = Project::new();
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review", "build": "cat > /dev/null; touch done.txt" } } });
    project.write_config(&config.to_string());
    let check = format!("'{}' current > .current; test -f done.txt", SAGA);
    project.write("sagas/built.toml", &BUILD_THEN_REVIEW.replace("run = \"test -f done.txt\"", &format!("run = {:?}", check)));
    project.saga(&["start", "built"]);

    project.advance(&[]);

    assert!(project.read(".current").contains("running: check"), "{}", project.read(".current"));
  }

  #[test]
  fn current_tells_the_agent_to_wait_while_the_builder_step_is_checked() {
    let project = Project::new();
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review", "build": "cat > /dev/null; touch done.txt" } } });
    project.write_config(&config.to_string());
    let check = format!("'{}' current > .current; test -f done.txt", SAGA);
    project.write("sagas/built.toml", &BUILD_THEN_REVIEW.replace("run = \"test -f done.txt\"", &format!("run = {:?}", check)));
    project.saga(&["start", "built"]);

    project.advance(&[]);

    assert!(project.read(".current").contains("next: wait for the check, saga passes the step once it holds"), "{}", project.read(".current"));
  }

  #[test]
  fn a_builder_that_exits_non_zero_still_has_its_check_decide() {
    let project = with_builder("cat > /dev/null; touch done.txt; exit 1");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn the_builder_reads_the_step_goal_and_check_on_its_input() {
    let project = with_builder("cat > .brief; touch done.txt");

    project.advance(&[]);

    let brief = project.read(".brief");
    assert!(brief.contains("Write the file"), "{}", brief);
    assert!(brief.contains("test -f done.txt"), "{}", brief);
  }

  #[test]
  fn the_builder_reads_each_settled_decision_on_its_input() {
    let project = with_builder("cat > .brief; touch done.txt");
    project.write(".saga/decisions.md", "7. Builds go through saga\n");

    project.advance(&[]);

    assert!(project.read(".brief").contains("7. Builds go through saga"), "{}", project.read(".brief"));
  }

  #[test]
  fn the_builder_runs_with_its_session_folder_set() {
    let project = with_builder("cat > /dev/null; printf '%s' \"$SAGA_BUILD_DIR\" > .dir; touch done.txt");

    project.advance(&[]);

    assert!(project.read(".dir").ends_with(".saga/build/built/"), "{}", project.read(".dir"));
  }

  #[test]
  fn current_prints_running_build_while_the_builder_runs() {
    let project = with_builder(&format!("cat > /dev/null; '{}' current > .current 2>&1; touch done.txt", SAGA));

    project.advance(&[]);

    assert!(project.read(".current").contains("running: build"), "{}", project.read(".current"));
  }

  #[test]
  fn current_tells_the_agent_to_work_elsewhere_while_the_builder_writes() {
    let project = with_builder(&format!("cat > /dev/null; '{}' current > .current 2>&1; touch done.txt", SAGA));

    project.advance(&[]);

    assert!(project.read(".current").contains("next: wait for the builder, saga runs the check once it finishes"), "{}", project.read(".current"));
  }

  #[test]
  fn a_command_changing_the_step_while_the_builder_runs_is_refused() {
    let project = with_builder(&format!("cat > /dev/null; '{}' label 1 x > .inner 2>&1; echo $? > .inner-code; touch done.txt", SAGA));

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(project.read(".inner-code"), "2\n");
    assert!(project.read(".inner").contains("a build of step 1 is running; wait for it to finish"), "{}", project.read(".inner"));
  }

  #[test]
  fn an_advance_on_an_agent_review_gate_runs_no_builder() {
    let project = with_builder("cat > /dev/null; touch done.txt; touch .ran");
    project.advance(&[]);
    fs::remove_file(project.root.join(".ran")).unwrap();

    project.advance(&[]);

    assert!(!project.root.join(".ran").exists());
  }

  #[test]
  fn an_advance_during_a_rejected_review_hands_its_build_fix_to_the_builder() {
    let project = with_builder("cat > /dev/null; touch fixed.txt");
    project.write("chapters/fix.toml", FIX);
    project.write("sagas/fixing.toml", FIXING);
    project.saga(&["start", "fixing"]);
    project.write(".answer", "reject\n1. too long");
    project.advance(&["--saga", "fixing"]);

    let run = project.advance(&["--saga", "fixing"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(project.root.join("fixed.txt").exists(), "{}", run.text);
    let current = project.saga(&["current", "--saga", "fixing"]).text;
    assert!(!current.contains("fix 1 of 1"), "{}", current);
    assert!(current.contains("finding: 1. too long (open)"), "{}", current);
    assert!(status_line(&project, "fixing", 1).starts_with("  active "), "{}", run.text);
  }

  #[test]
  fn an_advance_with_no_builder_set_is_refused_before_anything_runs() {
    let project = Project::new();
    project.write("sagas/built.toml", BUILD_THEN_REVIEW);
    project.saga(&["start", "built"]);
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("no agent build set: add saga.hooks.build to"), "{}", run.text);
    assert!(status_line(&project, "built", 1).starts_with("  active "), "{}", run.text);
  }

  #[test]
  fn an_advance_with_a_builder_that_is_not_a_string_is_refused() {
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review", "build": 3 } } }).to_string());
    project.write("sagas/built.toml", BUILD_THEN_REVIEW);
    project.saga(&["start", "built"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("cannot read "), "{}", run.text);
  }

  #[test]
  fn changing_the_builder_mid_run_needs_no_accept() {
    let project = with_builder("cat > /dev/null");
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review", "build": "cat > /dev/null; touch done.txt" } } });
    project.write_config(&config.to_string());

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn saga_build_is_gone_and_prints_the_usage() {
    let project = with_builder("cat > /dev/null; touch .ran");

    let run = project.saga(&["build"]);

    assert_eq!(run.code, 2);
    assert!(run.text.contains("usage:"), "{}", run.text);
    assert!(!project.root.join(".ran").exists());
  }

  #[test]
  fn marks_name_an_agent_build_step_by_its_gate() {
    let project = with_builder("cat > /dev/null");

    let run = project.saga(&["status", "--marks"]);

    assert_eq!(run.text, "built 1 agent_build\nbuilt 2 agent_review\n");
  }

  #[test]
  fn next_on_an_agent_build_step_says_advance_hands_it_to_the_builder() {
    let project = with_builder("cat > /dev/null");

    let current = project.saga(&["current"]).text;

    assert!(current.contains("next: work toward the goal, then stop"), "{}", current);
  }
}

mod gate_router {
  use super::*;

  // Sets a file's modification time to long before any step started, as an old file left from earlier work.
  fn age(project: &Project, path: &str) {
    assert!(Command::new("touch").args(["-d", "2000-01-01", path]).current_dir(&project.root).status().unwrap().success());
  }

  fn started(check: &str) -> Project {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(check));
    let run = project.saga(&["start", "one"]);
    assert_eq!(run.code, 0, "{}", run.text);
    project
  }

  #[test]
  fn file_exists_passes_on_a_regular_file() {
    let project = started(r#"{ gate = "file_exists", path = "done.txt" }"#);
    project.write("done.txt", "");

    assert_eq!(project.advance(&[]).code, 0);
  }

  #[test]
  fn file_exists_fails_on_a_folder() {
    let project = started(r#"{ gate = "file_exists", path = "done" }"#);
    fs::create_dir(project.root.join("done")).unwrap();

    assert_eq!(project.advance(&[]).code, 2);
  }

  #[test]
  fn file_updated_passes_on_a_file_written_since_the_step_started() {
    let project = started(r#"{ gate = "file_updated", path = "notes.md" }"#);
    std::thread::sleep(std::time::Duration::from_millis(20));
    project.write("notes.md", "written");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn file_updated_fails_on_a_file_last_written_before_the_step_started() {
    let project = Project::new();
    project.write("notes.md", "old");
    age(&project, "notes.md");
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_updated", path = "notes.md" }"#));
    project.saga(&["start", "one"]);

    assert_eq!(project.advance(&[]).code, 2);
  }

  #[test]
  fn file_updated_fails_on_an_empty_file_written_since_the_step_started() {
    let project = started(r#"{ gate = "file_updated", path = "notes.md" }"#);
    project.write("notes.md", "");

    assert_eq!(project.advance(&[]).code, 2);
  }

  #[test]
  fn file_updated_fails_on_a_missing_file() {
    let project = started(r#"{ gate = "file_updated", path = "notes.md" }"#);

    assert_eq!(project.advance(&[]).code, 2);
  }

  #[test]
  fn file_updated_on_a_folder_passes_once_a_file_in_it_is_written_since_the_step_started() {
    let project = Project::new();
    project.write("screens/old.png", "old");
    age(&project, "screens/old.png");
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_updated", path = "screens/" }"#));
    project.saga(&["start", "one"]);
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(project.root.join("screens/new.png"), [0x89, b'P', b'N', b'G']).unwrap();

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn file_updated_on_a_folder_fails_when_only_older_files_are_in_it() {
    let project = Project::new();
    project.write("screens/old.png", "old");
    age(&project, "screens/old.png");
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_updated", path = "screens/" }"#));
    project.saga(&["start", "one"]);

    assert_eq!(project.advance(&[]).code, 2);
  }

  #[test]
  fn file_updated_on_a_folder_fails_when_its_new_file_is_empty() {
    let project = started(r#"{ gate = "file_updated", path = "screens/" }"#);
    project.write("screens/new.png", "");

    assert_eq!(project.advance(&[]).code, 2);
  }

  #[test]
  fn run_on_a_file_gate_makes_the_saga_invalid() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_exists", path = "a", run = "true" }"#));

    assert_eq!(project.saga(&["start", "one"]).code, 2);
  }

  #[test]
  fn path_on_a_command_gate_makes_the_saga_invalid() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "true", path = "a" }"#));

    assert_eq!(project.saga(&["start", "one"]).code, 2);
  }

  #[test]
  fn output_on_a_file_gate_makes_the_saga_invalid() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "file_updated", path = "a", output = "0" }"#));

    assert_eq!(project.saga(&["start", "one"]).code, 2);
  }

  #[test]
  fn output_on_an_agent_build_gate_is_allowed() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "agent_build", run = "echo 0", output = "0" }"#));

    assert_eq!(project.saga(&["start", "one"]).code, 0);
  }

  #[test]
  fn next_on_a_file_updated_step_says_to_work_toward_the_goal() {
    let project = started(r#"{ gate = "file_updated", path = "notes.md" }"#);

    let current = project.saga(&["current"]).text;

    assert!(current.contains("next: work toward the goal, then stop"), "{}", current);
  }
}

mod agent_log {
  use super::*;

  const REVIEWED: &str = "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";

  const BUILT: &str = "version = 1\nname = \"Built\"\n\n[[step]]\ngoal = \"Write the file\"\ncheck = { gate = \"agent_build\", run = \"test -f done.txt\" }\n";

  // A reviewer that echoes its whole brief, the unlock id included, then approves with that id.
  const ECHOING: &str = "brief=$(cat); printf '%s\\n' \"$brief\"; id=$(printf '%s\\n' \"$brief\" | sed -n 's/^unlock id: //p'); printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"";

  fn started(contents: &str, name: &str) -> Project {
    let project = Project::new();
    project.write(&format!("sagas/{}.toml", name), contents);
    assert_eq!(project.saga(&["start", name]).code, 0);
    project
  }

  fn output(project: &Project, name: &str) -> Run {
    project.saga(&["status", "--saga", name, "--agent-output"])
  }

  fn built(builder: &str) -> Project {
    let project = started(BUILT, "built");
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review", "build": builder } } }).to_string());
    project
  }

  #[test]
  fn agent_output_prints_nothing_before_any_agent_ran() {
    let project = started(REVIEWED, "reviewed");

    let run = output(&project, "reviewed");

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text, "");
  }

  #[test]
  fn agent_output_of_a_saga_not_started_exits_2() {
    let project = started(REVIEWED, "reviewed");

    let run = output(&project, "other");

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn a_finished_builder_run_is_headed_by_its_agent_and_step_and_kept_with_its_lines() {
    let project = built("cat > /dev/null; echo building the file; echo a warning >&2; touch done.txt");
    assert_eq!(project.advance(&[]).code, 0);

    let run = output(&project, "built");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("builder step 1: Write the file\nended "), "{}", run.text);
    assert_eq!(ended(&run.text).2, "check passed", "{}", run.text);
    assert!(run.text.contains("building the file\n"), "{}", run.text);
    assert!(run.text.contains("a warning\n"), "{}", run.text);
    assert!(project.root.join(".saga/agents/built.log").exists());
  }

  #[test]
  fn a_running_builder_reads_as_running_with_the_lines_printed_so_far() {
    let saga = env!("CARGO_BIN_EXE_saga");
    // The builder waits, up to five seconds, until its line reaches the log before reading it back.
    let ready = "for i in $(seq 100); do grep -q 'first line' .saga/agents/built.log 2>/dev/null && break; sleep 0.05; done";
    let builder = format!("cat > /dev/null; echo first line; {}; '{}' status --saga built --agent-output > mid.txt; touch done.txt", ready, saga);
    let project = built(&builder);

    project.advance(&[]);

    let mid = project.read("mid.txt");
    assert!(mid.starts_with("builder step 1: Write the file\nrunning "), "{}", mid);
    let started = mid.lines().nth(1).and_then(|line| line.strip_prefix("running ")).and_then(|at| at.parse::<u64>().ok());
    assert!(started.is_some_and(|at| at > 0), "{}", mid);
    assert!(mid.contains("first line\n"), "{}", mid);
  }

  const WRITE_ONE: &str = "[[step]]\ngoal = \"Write one\"\ncheck = { gate = \"agent_build\", run = \"test -f one.txt\" }\n";

  const WRITE_TWO: &str = "[[step]]\ngoal = \"Write two\"\ncheck = { gate = \"agent_build\", run = \"test -f two.txt\" }\n";

  fn twice() -> Project {
    let project = started(&format!("version = 1\nname = \"Twice\"\n\n{}\n{}", WRITE_ONE, WRITE_TWO), "twice");
    let builder = "cat > /dev/null; if [ -f one.txt ]; then echo writing two; touch two.txt; else echo writing one; touch one.txt; fi";
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review", "build": builder } } }).to_string());
    project
  }

  #[test]
  fn a_step_keeps_its_run_after_the_next_step_ran() {
    let project = twice();
    assert_eq!(project.advance(&[]).code, 0);
    assert_eq!(project.advance(&[]).code, 0);

    let run = project.saga(&["status", "--saga", "twice", "--agent-output", "--step", "1"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("builder step 1: Write one\nended "), "{}", run.text);
    assert!(run.text.contains("writing one\n"), "{}", run.text);
    assert!(!run.text.contains("writing two"), "{}", run.text);
  }

  fn chained() -> Project {
    let one = "[[step]]\ngoal = \"Check one\"\ncheck = { gate = \"command_succeed\", run = \"echo checking one\" }\n";
    let two = "[[step]]\ngoal = \"Check two\"\ncheck = { gate = \"command_succeed\", run = \"echo checking two; test -f two.txt\" }\n";
    started(&format!("version = 1\nname = \"Chained\"\n\n{}\n{}", one, two), "chained")
  }

  #[test]
  fn a_step_reached_by_a_chain_keeps_no_check_of_the_step_before() {
    let project = chained();
    project.advance(&[]);

    let run = project.saga(&["status", "--saga", "chained", "--agent-output", "--step", "2"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("check step 2: Check two\nended "), "{}", run.text);
    assert!(run.text.contains("checking two\n"), "{}", run.text);
    assert!(!run.text.contains("checking one"), "{}", run.text);
  }

  #[test]
  fn a_step_reached_by_a_chain_keeps_every_run_of_its_own() {
    let project = chained();
    project.advance(&[]);
    project.write("two.txt", "");
    assert_eq!(project.saga(&["retry", "--saga", "chained"]).code, 0);

    let run = project.saga(&["status", "--saga", "chained", "--agent-output", "--step", "2"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text.matches("checking two\n").count(), 2, "{}", run.text);
    assert!(!run.text.contains("checking one"), "{}", run.text);
  }

  #[test]
  fn a_step_that_never_ran_prints_nothing() {
    let project = twice();

    let run = project.saga(&["status", "--saga", "twice", "--agent-output", "--step", "2"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text, "");
  }

  #[test]
  fn a_step_the_saga_does_not_hold_exits_2() {
    let project = twice();

    let run = project.saga(&["status", "--saga", "twice", "--agent-output", "--step", "9"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("no step 9 in twice"), "{}", run.text);
  }

  // The state line of an ended run: its start and end in epoch milliseconds and its outcome.
  fn ended(text: &str) -> (u64, u64, String) {
    let line = text.lines().nth(1).and_then(|line| line.strip_prefix("ended ")).unwrap_or_default();
    let mut words = line.splitn(3, ' ');
    let mut time = || words.next().and_then(|at| at.parse::<u64>().ok()).unwrap_or_default();
    let (started, ended) = (time(), time());
    (started, ended, words.next().unwrap_or_default().to_string())
  }

  #[test]
  fn an_ended_run_names_when_it_started_and_ended() {
    let project = built("cat > /dev/null; sleep 0.2; touch done.txt");
    assert_eq!(project.advance(&[]).code, 0);

    let (started, ended, _) = ended(&output(&project, "built").text);

    assert!(started > 0 && ended >= started + 200, "{} {}", started, ended);
  }

  #[test]
  fn a_builder_whose_check_fails_ends_with_the_checks_failure() {
    let project = built("cat > /dev/null; echo not done");
    assert_eq!(project.advance(&[]).code, 2);

    let run = output(&project, "built");

    assert_eq!(ended(&run.text).2, "check failed", "{}", run.text);
  }

  #[test]
  fn a_rejecting_review_ends_rejected() {
    let reviewer = "brief=$(cat); id=$(printf '%s\\n' \"$brief\" | sed -n 's/^unlock id: //p'); printf '{\"verdict\": \"reject\", \"id\": \"%s\", \"findings\": [\"src/a.rs:1 a finding\"]}\\n' \"$id\"";
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": reviewer_script(&project, reviewer) } } }).to_string());
    project.write("sagas/reviewed.toml", REVIEWED);
    assert_eq!(project.saga(&["start", "reviewed"]).code, 0);
    project.advance(&[]);

    let run = output(&project, "reviewed");

    assert_eq!(ended(&run.text).2, "rejected", "{}", run.text);
  }

  #[test]
  fn each_run_is_logged_with_its_start_under_its_head_and_its_end_and_outcome_last() {
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": reviewer_script(&project, ECHOING) } } }).to_string());
    project.write("sagas/reviewed.toml", REVIEWED);
    assert_eq!(project.saga(&["start", "reviewed"]).code, 0);
    project.advance(&[]);

    let log = project.read(".saga/agents/reviewed.log");

    let lines: Vec<&str> = log.lines().collect();
    let started = lines.get(1).and_then(|line| line.strip_prefix("run: started ")).unwrap_or_else(|| panic!("{}", log));
    let ended = lines.last().and_then(|line| line.strip_prefix("run: ended ")).unwrap_or_else(|| panic!("{}", log));
    let (at, outcome) = ended.split_once(' ').unwrap_or_else(|| panic!("{}", log));
    let (started, agent) = started.split_once(' ').unwrap_or_else(|| panic!("{}", log));
    assert_eq!(agent, "reviewer reviewer.sh round 1", "{}", log);
    assert!(started.parse::<u64>().unwrap() <= at.parse::<u64>().unwrap(), "{}", log);
    assert_eq!(outcome, "approved", "{}", log);
  }

  #[test]
  fn a_review_run_is_logged_as_the_reviewers_with_its_unlock_id_masked() {
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": reviewer_script(&project, ECHOING) } } }).to_string());
    project.write("sagas/reviewed.toml", REVIEWED);
    assert_eq!(project.saga(&["start", "reviewed"]).code, 0);
    let reviewed = project.advance(&[]);
    assert_eq!(reviewed.code, 0, "{}", reviewed.text);

    let run = output(&project, "reviewed");

    assert!(run.text.starts_with("reviewer step 1: Review it\nended "), "{}", run.text);
    assert_eq!(ended(&run.text).2, "approved", "{}", run.text);
    assert!(run.text.contains("unlock id: <id>\n"), "{}", run.text);
    assert!(run.text.contains("{\"verdict\": \"approve\", \"id\": \"<id>\"}\n"), "{}", run.text);
    let leaked = run.text.lines().any(|line| line.strip_prefix("unlock id: ").is_some_and(|id| id != "<id>"));
    assert!(!leaked, "{}", run.text);
  }

  #[test]
  fn the_next_agent_run_of_the_same_step_keeps_the_last_runs_lines() {
    let project = built("cat > /dev/null; if [ -f tried ]; then echo second run; touch done.txt; else echo first run; touch tried; fi");
    assert_eq!(project.advance(&[]).code, 2);
    let first = output(&project, "built").text;

    project.advance(&[]);
    let second = output(&project, "built").text;

    assert!(first.contains("first run\n"), "{}", first);
    assert!(second.contains("first run\n") && second.contains("second run\n"), "{}", second);
  }

  #[test]
  fn a_builder_descendant_holding_its_output_open_does_not_hold_advance() {
    let project = built("cat > /dev/null; setsid sh -c 'sleep 20' & touch done.txt");
    let started = std::time::Instant::now();

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(started.elapsed() < std::time::Duration::from_secs(10), "advance took {:?}", started.elapsed());
  }

  #[test]
  fn a_follow_up_log_takes_no_line_the_first_reviewer_run_left_behind() {
    // The first run answers nothing and leaves a descendant that prints after the follow-up has begun.
    let first = "cat > /dev/null; touch first; setsid sh -c 'sleep 1.5; echo stale line' & :";
    let second = "brief=$(cat); id=$(printf '%s\\n' \"$brief\" | sed -n 's/^unlock id: //p'); sleep 3; printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"";
    let reviewer = format!("if [ -f first ]; then {}; else {}; fi", second, first);
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": reviewer_script(&project, &reviewer) } } }).to_string());
    project.write("sagas/reviewed.toml", REVIEWED);
    assert_eq!(project.saga(&["start", "reviewed"]).code, 0);
    let reviewed = project.advance(&[]);
    assert_eq!(reviewed.code, 0, "{}", reviewed.text);

    let run = output(&project, "reviewed");

    let follow_up = run.text.rsplit("reviewer step 1: Review it\n").next().unwrap_or_default();
    assert!(follow_up.contains("{\"verdict\": \"approve\", \"id\": \"<id>\"}\n"), "{}", run.text);
    assert!(!follow_up.contains("stale line"), "{}", run.text);
  }

  #[test]
  fn a_completed_review_keeps_what_the_reviewer_printed_on_stderr() {
    // The last stderr line has no newline, so it lands only once the stream ends, which a descendant holds off briefly.
    let reviewer = "brief=$(cat); id=$(printf '%s\\n' \"$brief\" | sed -n 's/^unlock id: //p'); printf 'a complaint' >&2; setsid sh -c 'sleep 0.5' >/dev/null 2>&2 </dev/null & printf '{\"verdict\": \"approve\", \"id\": \"%s\"}\\n' \"$id\"";
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": reviewer_script(&project, reviewer) } } }).to_string());
    project.write("sagas/reviewed.toml", REVIEWED);
    assert_eq!(project.saga(&["start", "reviewed"]).code, 0);
    let reviewed = project.advance(&[]);
    assert_eq!(reviewed.code, 0, "{}", reviewed.text);

    let run = output(&project, "reviewed");

    assert!(run.text.contains("a complaint\n"), "{}", run.text);
  }

  #[test]
  fn a_restart_removes_the_agent_log() {
    let project = built("cat > /dev/null; echo built; touch done.txt");
    project.advance(&[]);

    project.saga(&["start", "--force", "built"]);

    assert!(!project.root.join(".saga/agents/built.log").exists());
    assert_eq!(output(&project, "built").text, "");
  }

  const THEN: &str = "\n\n[[step]]\ngoal = \"Then\"\ncheck = { gate = \"user_review\" }\n";

  fn checked(check: &str) -> Project {
    started(&format!("version = 1\nname = \"Checked\"\n\n[[step]]\ngoal = \"Pass it\"\ncheck = {}{}", check, THEN), "checked")
  }

  #[test]
  fn a_passing_command_check_is_logged_as_a_check_run_with_its_command_and_lines() {
    let project = checked(r#"{ gate = "command_succeed", run = "echo checking; echo noted >&2" }"#);
    assert_eq!(project.advance(&[]).code, 0);

    let run = output(&project, "checked");

    assert!(run.text.starts_with("check step 1: Pass it\nended "), "{}", run.text);
    assert_eq!(ended(&run.text).2, "check passed", "{}", run.text);
    assert!(run.text.contains("tool: echo checking; echo noted >&2\n"), "{}", run.text);
    assert!(run.text.contains("tool+ checking\n"), "{}", run.text);
    assert!(run.text.contains("tool+ noted\n"), "{}", run.text);
    assert!(!run.text.contains("tool exit"), "{}", run.text);
  }

  #[test]
  fn a_running_check_reads_as_running_with_the_lines_printed_so_far() {
    let saga = env!("CARGO_BIN_EXE_saga");
    // The check waits, up to five seconds, until its line reaches the log before reading it back.
    let ready = "for i in $(seq 100); do grep -Fxq 'tool+ first line' .saga/agents/checked.log 2>/dev/null && break; sleep 0.05; done";
    let run = format!("echo first line; {}; '{}' status --saga checked --agent-output > mid.txt", ready, saga);
    let project = checked(&format!("{{ gate = \"command_succeed\", run = {} }}", serde_json::to_string(&run).unwrap()));

    project.advance(&[]);

    let mid = project.read("mid.txt");
    assert!(mid.starts_with("check step 1: Pass it\nrunning "), "{}", mid);
    assert!(mid.contains("tool+ first line\n"), "{}", mid);
  }

  #[test]
  fn a_failing_command_check_logs_its_exit_code_and_a_failed_outcome() {
    let project = checked(r#"{ gate = "command_succeed", run = "echo broke; exit 3" }"#);
    assert_eq!(project.advance(&[]).code, 2);

    let run = output(&project, "checked");

    assert_eq!(ended(&run.text).2, "check failed", "{}", run.text);
    assert!(run.text.contains("tool+ broke\ntool exit 3\n"), "{}", run.text);
  }

  #[test]
  fn a_check_with_output_logs_its_output_but_keeps_it_off_the_terminal() {
    let project = checked(r#"{ gate = "command_succeed", run = "echo secretish", output = "secretish" }"#);

    let advanced = project.advance(&[]);

    assert!(!advanced.text.contains("secretish"), "{}", advanced.text);
    assert!(output(&project, "checked").text.contains("tool+ secretish\n"));
  }

  #[test]
  fn a_file_check_logs_nothing() {
    let project = checked(r#"{ gate = "file_exists", path = "done.txt" }"#);
    project.write("done.txt", "");
    assert_eq!(project.advance(&[]).code, 0);

    assert_eq!(output(&project, "checked").text, "");
  }

  #[test]
  fn a_check_after_a_builder_writes_into_the_builder_s_round() {
    let project = built("cat > /dev/null; echo building; touch done.txt");
    assert_eq!(project.advance(&[]).code, 0);

    let run = output(&project, "built");

    let log = project.read(".saga/agents/built.log");

    assert_eq!(log.matches("run: started ").count(), 1, "{}", log);
    assert_eq!(log.matches("run: ended ").count(), 1, "{}", log);
    let check = log.find("tool: test -f done.txt\n").unwrap_or(usize::MAX);
    assert!(log.find("building\n").is_some_and(|at| at < check), "{}", log);
    assert!(log.find("run: ended ").is_some_and(|at| check < at), "{}", log);
    assert!(run.text.starts_with("builder step 1: Write the file\nended "), "{}", run.text);
    assert_eq!(ended(&run.text).2, "check passed", "{}", run.text);
  }
}

mod verifying_runs {
  use super::*;

  const SAGA: &str = env!("CARGO_BIN_EXE_saga");

  const REFUSAL: &str = "no saga run started this agent: saga starts builder and reviewer runs from agent_build and agent_review steps";

  const BUILT: &str = "version = 1\nname = \"Built\"\n\n[[step]]\ngoal = \"Write the file\"\ncheck = { gate = \"agent_build\", run = \"test -f done.txt\" }\n";

  const REVIEWED: &str = "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";

  fn with_builder(builder: &str) -> Project {
    let project = Project::new();
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review", "build": builder } } });
    project.write_config(&config.to_string());
    project.write("sagas/built.toml", BUILT);
    project.saga(&["start", "built"]);
    project
  }

  fn verify(project: &Project, token: Option<&str>) -> Run {
    let mut command = project.command(&["verify-run"]);
    command.env_remove("SAGA_RUN_TOKEN");
    if let Some(token) = token {
      command.env("SAGA_RUN_TOKEN", token);
    }
    Run::from(command.output().unwrap())
  }

  #[test]
  fn a_run_with_no_token_exits_2() {
    let project = with_builder("cat > /dev/null");

    let run = verify(&project, None);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with(REFUSAL), "{}", run.text);
  }

  #[test]
  fn a_token_saga_never_issued_exits_2() {
    let project = with_builder("cat > /dev/null");

    let run = verify(&project, Some("0123456789abcdef0123456789abcdef"));

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with(REFUSAL), "{}", run.text);
  }

  #[test]
  fn a_builder_saga_starts_holds_a_token_verify_run_accepts() {
    let project = with_builder(&format!("cat > /dev/null; '{}' verify-run > .verify-out 2>&1; echo $? > .verified; touch done.txt", SAGA));

    project.advance(&[]);

    assert_eq!(project.read(".verified"), "0\n", "{}", project.read(".verify-out"));
    assert_eq!(project.read(".verify-out"), "");
  }

  #[test]
  fn a_reviewer_saga_starts_holds_a_token_verify_run_accepts() {
    let project = Project::new();
    project.write("sagas/reviewed.toml", REVIEWED);
    project.saga(&["start", "reviewed"]);
    project.write(".during", &format!("'{}' verify-run > .verify-out 2>&1; echo $? > .verified\n", SAGA));

    project.advance(&[]);

    assert_eq!(project.read(".verified"), "0\n", "{}", project.read(".verify-out"));
  }

  #[test]
  fn during_a_live_run_only_its_own_token_passes() {
    let builder = [
      String::from("cat > /dev/null"),
      format!("'{}' verify-run > /dev/null 2>&1; echo $? > .own", SAGA),
      format!("env -u SAGA_RUN_TOKEN '{}' verify-run > /dev/null 2>&1; echo $? > .missing", SAGA),
      format!("SAGA_RUN_TOKEN=0123456789abcdef0123456789abcdef '{}' verify-run > /dev/null 2>&1; echo $? > .forged", SAGA),
      String::from("touch done.txt"),
    ]
    .join("; ");
    let project = with_builder(&builder);

    project.advance(&[]);

    assert_eq!(project.read(".own"), "0\n");
    assert_eq!(project.read(".missing"), "2\n");
    assert_eq!(project.read(".forged"), "2\n");
  }

  #[test]
  fn a_builder_token_is_refused_once_the_check_after_it_runs() {
    let project = Project::new();
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review", "build": "cat > /dev/null; printf '%s' \"$SAGA_RUN_TOKEN\" > .token; touch done.txt" } } });
    project.write_config(&config.to_string());
    let check = format!("env -u SAGA_CHECK -u SAGA_STATE SAGA_RUN_TOKEN=$(cat .token) '{}' verify-run > /dev/null 2>&1; echo $? > .during-check; test -f done.txt", SAGA);
    project.write("sagas/built.toml", &BUILT.replace("run = \"test -f done.txt\"", &format!("run = {:?}", check)));
    project.saga(&["start", "built"]);

    project.advance(&[]);

    assert_eq!(project.read(".during-check"), "2\n");
  }

  #[test]
  fn a_follow_up_review_gets_a_fresh_token_and_the_first_one_stops_working() {
    let project = Project::new();
    let reviewer = [
      String::from("#!/bin/sh"),
      String::from("id=$(sed -n 's/^unlock id: //p')"),
      String::from("if [ ! -f .first ]; then printf '%s' \"$SAGA_RUN_TOKEN\" > .first; exit 0; fi"),
      format!("'{}' verify-run > /dev/null 2>&1; echo $? > .own", SAGA),
      format!("SAGA_RUN_TOKEN=$(cat .first) '{}' verify-run > /dev/null 2>&1; echo $? > .old", SAGA),
      format!("'{}' unlock \"$id\" approve", SAGA),
    ]
    .join("\n");
    project.write("scripts/review", &reviewer);
    project.write("sagas/reviewed.toml", REVIEWED);
    project.saga(&["start", "reviewed"]);

    project.advance(&[]);

    assert_eq!(project.read(".own"), "0\n");
    assert_eq!(project.read(".old"), "2\n");
  }

  #[test]
  fn a_token_kept_after_its_run_ended_is_refused() {
    let project = with_builder("cat > /dev/null; printf '%s' \"$SAGA_RUN_TOKEN\" > .token; touch done.txt");
    project.advance(&[]);
    let token = project.read(".token");

    let run = verify(&project, Some(&token));

    assert_eq!(token.len(), 32, "{}", token);
    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with(REFUSAL), "{}", run.text);
  }

  #[test]
  fn an_argument_exits_2_with_the_usage() {
    let project = with_builder("cat > /dev/null");

    let run = Run::from(project.command(&["verify-run", "extra"]).output().unwrap());

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("usage"), "{}", run.text);
  }
}

mod features {
  use super::*;

  const CHECKED: &str = "version = 1\nname = \"Checked\"\n\n[[step]]\ngoal = \"Run it\"\ncheck = { gate = \"command_succeed\", run = \"touch ran.txt\" }\n";

  const REVIEWED: &str = "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";

  const BUILT: &str = "version = 1\nname = \"Built\"\n\n[[step]]\ngoal = \"Write the file\"\ncheck = { gate = \"agent_build\", run = \"test -f done.txt\" }\n";

  fn with_saga(saga: serde_json::Value) -> Project {
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": saga }).to_string());
    project.write("sagas/built.toml", BUILT);
    project.saga(&["start", "built"]);
    project
  }

  fn with_window(window: serde_json::Value) -> Project {
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review" } }, "saga-window": window }).to_string());
    project.write("sagas/built.toml", BUILT);
    project.saga(&["start", "built"]);
    project
  }

  #[test]
  fn with_the_builder_off_advance_runs_only_the_check_and_no_builder() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review", "build": "touch .ran" }, "features": { "builder": false } }));
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!project.root.join(".ran").exists());
  }

  #[test]
  fn with_the_builder_off_the_check_still_decides_the_step() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review" }, "features": { "builder": false } }));

    let failed = project.advance(&[]);
    project.write("done.txt", "");
    let passed = project.advance(&[]);

    assert_eq!(failed.code, 2, "{}", failed.text);
    assert!(failed.text.contains("stop: "), "{}", failed.text);
    assert_eq!(passed.code, 0, "{}", passed.text);
  }

  #[test]
  fn with_the_builder_off_advance_needs_no_agent_build_command() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review" }, "features": { "builder": false } }));
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn with_the_builder_off_current_words_the_step_as_a_command_step() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review" }, "features": { "builder": false } }));

    let current = project.saga(&["current"]);

    assert!(current.text.contains("next: work toward the goal, then stop"), "{}", current.text);
  }

  #[test]
  fn with_the_builder_on_advance_hands_the_step_to_the_builder() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review", "build": "cat > /dev/null; touch .ran done.txt" }, "features": { "builder": true } }));

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.root.join(".ran").exists());
  }

  #[test]
  fn with_the_sidebar_off_the_agent_output_reads_sidebar_off() {
    let project = with_window(serde_json::json!({ "sidebar": false }));

    let run = project.saga(&["status", "--saga", "built", "--agent-output"]);

    assert_eq!((run.code, run.text.as_str()), (0, "sidebar off\n"), "{}", run.text);
  }

  #[test]
  fn features_lists_every_known_feature_on_or_off_in_name_order() {
    let project = with_window(serde_json::json!({ "sound": false }));

    let run = project.saga(&["status", "--features"]);

    assert_eq!((run.code, run.text.as_str()), (0, "builder on\nconfig_approval on\nsidebar on\nsound off\n"), "{}", run.text);
  }

  #[test]
  fn sound_is_on_by_default() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review" } }));

    let run = project.saga(&["status", "--features"]);

    assert!(run.text.contains("sound on\n"), "{}", run.text);
  }

  #[test]
  fn features_with_an_unreadable_config_exits_2() {
    let project = with_window(serde_json::json!({ "sound": "no" }));

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.sound takes true or false"), "{}", run.text);
  }

  #[test]
  fn a_window_setting_left_in_saga_features_exits_2_naming_the_known_features() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review" }, "features": { "sidebar": false } }));

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("unknown feature sidebar in "), "{}", run.text);
    assert!(run.text.contains("; known: builder, config_approval\n"), "{}", run.text);
  }

  #[test]
  fn auto_accept_prints_only_the_always_keys_of_a_begun_saga_s_map_in_key_order() {
    let project = with_window(serde_json::json!({ "auto_accept": { "saga:begin": "always", "other:ignored": "ask", "other:changed": "always" } }));

    let run = project.saga(&["status", "--auto-accept"]);

    assert_eq!((run.code, run.text.as_str()), (0, "other:changed always\nsaga:begin always\n"), "{}", run.text);
  }

  #[test]
  fn auto_accept_prints_nothing_while_the_only_saga_waits_to_begin() {
    let project = Project::new();
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review" } }, "saga-window": { "auto_accept": { "saga:begin": "always" } } });
    project.write_config(&config.to_string());
    project.write("sagas/built.toml", BUILT);
    Run::from(project.command(&["start", "built"]).output().unwrap());

    let run = project.saga(&["status", "--auto-accept"]);

    assert_eq!((run.code, run.text.as_str()), (0, ""), "{}", run.text);
  }

  #[test]
  fn auto_accept_prints_nothing_while_a_changed_map_waits_on_the_user_s_accept() {
    let project = with_window(serde_json::json!({ "auto_accept": { "saga:begin": "always" } }));
    let widened = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review" } }, "saga-window": { "auto_accept": { "saga:begin": "always", "saga:sign-off": "always" } } });
    project.write_config(&widened.to_string());

    let run = project.saga(&["status", "--auto-accept"]);

    assert_eq!((run.code, run.text.as_str()), (0, ""), "{}", run.text);
  }

  #[test]
  fn auto_accept_prints_nothing_while_a_changed_reviewer_waits_on_the_user_s_accept() {
    let project = with_window(serde_json::json!({ "auto_accept": { "saga:accept": "always" } }));
    let changed = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review --agent codex" } }, "saga-window": { "auto_accept": { "saga:accept": "always" } } });
    project.write_config(&changed.to_string());

    let run = project.saga(&["status", "--auto-accept"]);

    assert_eq!((run.code, run.text.as_str()), (0, ""), "{}", run.text);
  }

  #[test]
  fn a_changed_auto_accept_map_needs_the_user_s_accept() {
    let project = with_window(serde_json::json!({ "auto_accept": { "saga:begin": "always" } }));
    let widened = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review" } }, "saga-window": { "auto_accept": { "saga:sign-off": "always" } } });
    project.write_config(&widened.to_string());

    let run = project.saga(&["accept"]);

    assert_eq!(run.code, 1, "{}", run.text);
    let named = "changed config: saga-window.auto_accept\nwas: saga:begin always\nnow: saga:sign-off always\n";
    assert!(run.text.starts_with(named), "{}", run.text);
  }

  #[test]
  fn a_changed_auto_accept_map_needs_the_user_s_accept_without_a_saga_section() {
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga-window": { "auto_accept": { "saga:begin": "always" } } }).to_string());
    project.write("sagas/built.toml", BUILT);
    project.saga(&["start", "built"]);
    project.write_config(&serde_json::json!({ "saga-window": { "auto_accept": { "saga:sign-off": "always" } } }).to_string());

    let run = project.saga(&["accept"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert!(run.text.contains("changed config"), "{}", run.text);
  }

  #[test]
  fn auto_accept_prints_the_map_the_user_accepted() {
    let project = with_window(serde_json::json!({ "auto_accept": { "saga:begin": "always" } }));
    let widened = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review" } }, "saga-window": { "auto_accept": { "saga:sign-off": "always" } } });
    project.write_config(&widened.to_string());
    project.accept_yes(&[]);

    let run = project.saga(&["status", "--auto-accept"]);

    assert_eq!((run.code, run.text.as_str()), (0, "saga:sign-off always\n"), "{}", run.text);
  }

  #[test]
  fn one_accept_of_a_changed_map_approves_it_for_every_begun_saga() {
    let project = with_window(serde_json::json!({ "auto_accept": { "saga:begin": "always" } }));
    project.write("sagas/other.toml", BUILT);
    project.saga(&["start", "other"]);
    let widened = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review" } }, "saga-window": { "auto_accept": { "saga:sign-off": "always" } } });
    project.write_config(&widened.to_string());
    project.saga(&["accept", "--saga", "built"]);
    project.saga(&["accept", "--saga", "other"]);

    let before = project.saga(&["status", "--auto-accept"]);
    project.decide(&project.request("accept", "built:"), "accept");
    let after = project.saga(&["status", "--auto-accept"]);

    assert_eq!((before.code, before.text.as_str()), (0, ""), "{}", before.text);
    assert_eq!((after.code, after.text.as_str()), (0, "saga:sign-off always\n"), "{}", after.text);
  }

  #[test]
  fn an_auto_accept_key_that_is_not_tool_and_kind_exits_2() {
    let project = with_window(serde_json::json!({ "auto_accept": { "begin": "always" } }));

    let run = project.saga(&["status", "--auto-accept"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.auto_accept key begin is not <tool>:<kind>"), "{}", run.text);
  }

  #[test]
  fn an_auto_accept_key_holding_a_control_character_exits_2() {
    let project = with_window(serde_json::json!({ "auto_accept": { "saga:be\u{202e}gin": "always" } }));

    let run = project.saga(&["status", "--auto-accept"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn an_auto_accept_value_other_than_always_or_ask_exits_2() {
    let project = with_window(serde_json::json!({ "auto_accept": { "saga:begin": "yes" } }));

    let run = project.saga(&["status", "--auto-accept"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.auto_accept.saga:begin takes always or ask"), "{}", run.text);
  }

  #[test]
  fn an_auto_accept_that_is_not_an_object_exits_2() {
    let project = with_window(serde_json::json!({ "auto_accept": true }));

    let run = project.saga(&["status", "--auto-accept"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.auto_accept is not an object"), "{}", run.text);
  }

  #[test]
  fn auto_accept_with_another_flag_exits_2_with_the_usage() {
    let project = with_window(serde_json::json!({}));

    let run = project.saga(&["status", "--auto-accept", "--marks"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("usage"), "{}", run.text);
  }

  #[test]
  fn an_unknown_saga_window_setting_exits_2() {
    let project = with_window(serde_json::json!({ "theme": "dark" }));

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.theme is not a saga-window setting"), "{}", run.text);
  }

  #[test]
  fn a_saga_window_that_is_not_an_object_exits_2() {
    let project = with_window(serde_json::json!(true));

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window is not an object"), "{}", run.text);
  }

  #[test]
  fn features_with_another_flag_exits_2_with_the_usage() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review" } }));

    let run = project.saga(&["status", "--features", "--marks"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("usage"), "{}", run.text);
  }

  #[test]
  fn with_the_sidebar_on_the_agent_output_reads_the_log() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review" } }));

    let run = project.saga(&["status", "--saga", "built", "--agent-output"]);

    assert_eq!((run.code, run.text.as_str()), (0, ""), "{}", run.text);
  }

  #[test]
  fn an_unknown_feature_exits_2_naming_the_known_ones() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review" }, "features": { "parallel": true } }));

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("unknown feature parallel in "), "{}", run.text);
    assert!(run.text.contains("; known: builder, config_approval"), "{}", run.text);
  }

  #[test]
  fn an_unknown_feature_refuses_a_command_step_before_its_check_runs() {
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review" }, "features": { "parallel": true } } }).to_string());
    project.write("sagas/checked.toml", CHECKED);
    project.saga(&["start", "checked"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("unknown feature parallel in "), "{}", run.text);
    assert!(!project.root.join("ran.txt").exists());
  }

  #[test]
  fn an_unknown_feature_refuses_a_review_before_the_reviewer_starts() {
    let project = Project::new();
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/review" }, "features": { "parallel": true } } }).to_string());
    project.write("sagas/reviewed.toml", REVIEWED);
    project.saga(&["start", "reviewed"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("unknown feature parallel in "), "{}", run.text);
    assert!(!project.root.join(".last-id").exists());
  }

  #[test]
  fn a_feature_that_is_not_true_or_false_exits_2() {
    let project = with_saga(serde_json::json!({ "hooks": { "review": "sh scripts/review" }, "features": { "builder": "yes" } }));

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("feature builder in "), "{}", run.text);
    assert!(run.text.contains(" takes true or false"), "{}", run.text);
  }
}

mod pinned_scripts {
  use super::*;

  // A script the pinned command runs first, which rewrites the second script after saga checked its bytes.
  // Rewrites the named script after saga checked its bytes.
  fn swap(target: &str) -> String {
    format!("printf '#!/bin/sh\\ntouch .swapped\\nexit 1\\n' > {}\n", target)
  }

  #[test]
  fn the_reviewer_runs_the_script_bytes_saga_pinned_even_when_swapped_mid_command() {
    let project = Project::new();
    project.write("scripts/swap", &swap("scripts/review"));
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/swap; sh scripts/review\" } } }");
    project.write("sagas/reviews.toml", REVIEW_TWICE);
    assert_eq!(project.saga(&["start", "reviews"]).code, 0);

    let run = project.review_saga("reviews", "approve");

    assert!(!project.root.join(".swapped").exists(), "the swapped reviewer ran: {}", run.text);
    assert!(run.text.contains("the saga config changed while the review ran"), "{}", run.text);
  }

  #[test]
  fn an_issue_a_helper_prints_after_the_issues_script_exits_is_still_read() {
    let project = Project::new();
    project.write("scripts/list", "#!/bin/sh\n(sleep 1; echo '{\"id\": \"a\", \"title\": \"Late\", \"status\": \"open\"}') &\nexit 0\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh scripts/list\" } } }");
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Work\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n");
    assert_eq!(project.saga(&["start", "one"]).code, 0);

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("Late"), "{}", run.text);
  }

  #[test]
  fn the_issues_command_runs_the_script_bytes_saga_pinned_even_when_swapped_mid_command() {
    let project = Project::new();
    project.write("scripts/swap", &swap("scripts/list"));
    project.write("scripts/list", "#!/bin/sh\necho '{\"id\": \"a\", \"title\": \"Accepted\", \"status\": \"open\"}'\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh scripts/swap; sh scripts/list\" } } }");
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Work\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n");
    assert_eq!(project.saga(&["start", "one"]).code, 0);

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("Accepted"), "{}", run.text);
    assert!(!project.root.join(".swapped").exists(), "the swapped script ran: {}", run.text);
  }
}

mod issues {
  use super::*;

  const ONE: &str = "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Work\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  // Sets the issues command, then starts a saga, so the command is pinned as the user accepted it.
  fn configured(project: &Project, issues: &str) {
    project.write("issues.sh", &format!("{}\n", issues));
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh issues.sh\" } } }");
    project.write("sagas/one.toml", ONE);
    assert_eq!(project.saga(&["start", "one"]).code, 0);
  }

  fn tracked(project: &Project, lines: &str) {
    project.write("backlog.jsonl", lines);
    configured(project, "cat backlog.jsonl");
  }

  #[test]
  fn a_run_whose_saga_file_is_gone_blocks_no_issues_and_asks_the_user_to_drop_it() {
    let project = Project::new();
    project.write("backlog.jsonl", "{\"status\": \"open\", \"title\": \"Ship it\", \"id\": \"b-1\"}\n");
    configured(&project, "cat backlog.jsonl");
    project.write("sagas/gone.toml", ONE);
    assert_eq!(project.saga(&["start", "gone"]).code, 0);
    project.remove("sagas/gone.toml");
    project.write("issues.sh", "cat backlog.jsonl\n\n");
    assert_eq!(project.accept_yes(&["--saga", "one"]).code, 0);

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("{\"id\":\"b-1\",\"title\":\"Ship it\",\"status\":\"open\"}\n"), "{}", run.text);
    let asked = project.requests().iter().any(|request| request.toml.contains("kind = \"drop\"") && request.toml.contains("gone"));
    assert!(asked, "{:?}", project.requests().iter().map(|request| request.toml.clone()).collect::<Vec<_>>());
  }

  #[test]
  fn with_every_run_s_saga_file_gone_a_changed_command_never_runs() {
    let project = Project::new();
    configured(&project, "exit 0");
    project.remove("sagas/one.toml");
    project.write("issues.sh", "touch ran\n");

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.starts_with("issues off\n"), "{}", run.text);
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn with_no_issues_command_it_prints_issues_off() {
    let project = Project::new();

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text, "issues off\n");
  }

  #[test]
  fn each_issue_prints_with_its_keys_in_order_and_absent_ones_left_out() {
    let project = Project::new();
    let full = r#"{"link": "a.md", "deps": ["b-1"], "labels": ["ui"], "priority": 1, "status": "open", "title": "Show issues", "id": "a-1"}"#;
    tracked(&project, &format!("{}\n\n{{\"status\": \"closed\", \"title\": \"Ship it\", \"id\": \"b-1\"}}\n", full));

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    let printed = [
      r#"{"id":"a-1","title":"Show issues","status":"open","priority":1,"labels":["ui"],"deps":["b-1"],"link":"a.md"}"#,
      r#"{"id":"b-1","title":"Ship it","status":"closed"}"#,
    ];
    assert_eq!(run.text, format!("{}\n{}\n", printed[0], printed[1]));
  }

  #[test]
  fn a_line_that_is_not_an_issue_exits_2_naming_its_line() {
    let bad = [
      r#"{"id": "a-1", "status": "open"}"#,
      r#"{"id": "a-1", "title": "T", "status": "done"}"#,
      r#"{"id": "a-1", "title": "T", "status": "open", "priority": 5}"#,
      r#"{"id": "a-1", "title": "T", "status": "open", "owner": "me"}"#,
      r#"{"id": "", "title": "T", "status": "open"}"#,
      r#"{"id": "a-1", "title": "T\u0007", "status": "open"}"#,
      r#"{"id": "a-1", "title": "T", "status": "open", "labels": "ui"}"#,
      r#"{"id": "a-1", "title": "T", "status": "open", "labels": ["ui", ""]}"#,
      r#"{"id": "a-1", "title": "T", "status": "open", "deps": [3]}"#,
      r#"{"id": "a-1", "title": "T", "status": "open", "deps": ["b\n1"]}"#,
      r#"{"id": "a-1", "title": "T", "status": "open", "link": 1}"#,
      r#"{"id": "a-1", "title": "T", "status": "open", "link": ""}"#,
      "not json",
    ];
    for line in bad {
      let project = Project::new();
      tracked(&project, &format!("{{\"id\": \"ok\", \"title\": \"Fine\", \"status\": \"open\"}}\n{}\n", line));

      let run = project.saga(&["issues"]);

      assert_eq!(run.code, 2, "{}: {}", line, run.text);
      assert!(run.text.starts_with("saga: saga.hooks.issues line 2 is not an issue: "), "{}: {}", line, run.text);
      assert!(!run.text.contains("\"Fine\""), "{}", run.text);
    }
  }

  #[test]
  fn a_command_that_fails_exits_2_with_its_first_stderr_line() {
    let project = Project::new();
    project.write("backlog.jsonl", "{\"id\": \"a-1\", \"title\": \"Leaked\", \"status\": \"open\"}\n");
    configured(&project, "cat backlog.jsonl; echo no tracker >&2; echo more >&2; exit 3");

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: saga.hooks.issues exited 3: no tracker\n"), "{}", run.text);
    assert!(!run.text.contains("Leaked"), "{}", run.text);
  }

  #[test]
  fn an_issues_setting_that_is_not_a_command_exits_2() {
    for value in ["7", "\"  \""] {
      let project = Project::new();
      project.write_config(&format!("{{ \"saga\": {{ \"hooks\": {{ \"issues\": {} }} }} }}", value));

      let run = project.saga(&["issues"]);

      assert_eq!(run.code, 2, "{}: {}", value, run.text);
      assert!(run.text.starts_with("saga: cannot read .saga/config.toml: saga.hooks.issues is not a command\n"), "{}: {}", value, run.text);
    }
  }

  #[test]
  fn a_tracker_writing_more_stderr_than_a_pipe_holds_still_prints_its_issues() {
    let project = Project::new();
    project.write("backlog.jsonl", "{\"id\": \"a-1\", \"title\": \"T\", \"status\": \"open\"}\n");
    configured(&project, "head -c 1048576 /dev/zero >&2; cat backlog.jsonl");

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text, "{\"id\":\"a-1\",\"title\":\"T\",\"status\":\"open\"}\n");
  }

  #[test]
  fn a_tracker_printing_text_that_is_not_utf8_exits_2() {
    let project = Project::new();
    configured(&project, "printf '\\377\\n'");

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: saga.hooks.issues printed text that is not UTF-8\n"), "{}", run.text);
  }

  #[test]
  fn with_no_saga_started_it_prints_issues_off_and_runs_nothing() {
    let project = Project::new();
    project.write("ran.sh", "touch ran\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh ran.sh\" } } }");

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text, "issues off\n");
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn a_changed_issues_command_runs_only_once_the_user_accepts_it() {
    let project = Project::new();
    configured(&project, "true");
    project.write("ran.sh", "touch ran\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh ran.sh\" } } }");

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: the saga config changed since saga start"), "{}", run.text);
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn a_changed_issues_command_names_the_tab_that_holds_its_accept() {
    let project = Project::new();
    configured(&project, "true");
    project.write("ran.sh", "touch ran\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh ran.sh\" } } }");

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: the saga config changed since saga start: the user accepts it on one's tab in the window\n"), "{}", run.text);
    assert!(project.request("accept", "").toml.contains("saga = \"one\""));
  }

  #[test]
  fn among_a_clean_a_waiting_and_a_stale_saga_issues_names_the_stale_saga_s_tab() {
    let project = Project::new();
    project.write("issues.sh", "true\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh issues.sh\" } } }");
    project.write("sagas/a.toml", ONE);
    project.write("sagas/b.toml", ONE);
    project.write("sagas/c.toml", ONE);
    assert_eq!(project.saga(&["start", "c"]).code, 0);
    assert_eq!(Run::from(project.command(&["start", "b"]).output().unwrap()).code, 0);
    project.write("ran.sh", "touch ran\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh ran.sh\" } } }");
    assert_eq!(project.saga(&["start", "a"]).code, 0);

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: the saga config changed since saga start: the user accepts it on c's tab in the window\n"), "{}", run.text);
    assert!(!project.root.join("ran").exists());
    assert!(project.request("accept", "").toml.contains("saga = \"c\""));
  }

  #[test]
  fn a_saga_waiting_for_begin_never_blocks_issues_once_the_begun_saga_accepted_the_config() {
    let project = Project::new();
    configured(&project, "true");
    project.write("sagas/two.toml", ONE);
    assert_eq!(Run::from(project.command(&["start", "two"]).output().unwrap()).code, 0);
    project.write("backlog.jsonl", "{\"id\": \"a-1\", \"title\": \"T\", \"status\": \"open\"}\n");
    project.write("ran.sh", "cat backlog.jsonl\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh ran.sh\" } } }");
    assert_eq!(project.saga(&["accept", "--saga", "one"]).code, 1);
    let accept = project.request("accept", "");
    assert_eq!(project.decide(&accept, "accept").code, 0);

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text, "{\"id\":\"a-1\",\"title\":\"T\",\"status\":\"open\"}\n");
  }

  #[test]
  fn editing_the_script_the_issues_command_runs_needs_the_users_accept() {
    let project = Project::new();
    configured(&project, "true");
    project.write("issues.sh", "touch ran\n");

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: the saga config changed since saga start"), "{}", run.text);
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn an_unreadable_script_is_refused_rather_than_run() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new();
    project.write("issues.sh", "touch ran\n");
    fs::set_permissions(project.root.join("issues.sh"), fs::Permissions::from_mode(0o000)).unwrap();
    project.write_config("{ \"saga\": { \"hooks\": { \"issues\": \"sh issues.sh\" } } }");
    project.write("sagas/one.toml", ONE);
    assert_eq!(project.saga(&["start", "one"]).code, 0);

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("cannot copy saga.hooks.issues' scripts into saga's state"), "{}", run.text);
  }

  #[test]
  fn issues_takes_no_argument() {
    let project = Project::new();

    let run = project.saga(&["issues", "extra"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: usage:"), "{}", run.text);
  }
}

mod stale_accept {
  use super::*;

  const PLAN: &str = "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Write one\"\ncheck = { gate = \"file_exists\", path = \"one\" }\n\n[[step]]\ngoal = \"Write two\"\ncheck = { gate = \"file_exists\", path = \"two\" }\n";

  // Starts the plan, passes its first step, then edits that passed step so an accept request is filed for it.
  fn changed() -> Project {
    let project = Project::new();
    project.write("sagas/plan.toml", PLAN);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    project.write("one", "");
    assert_eq!(project.advance(&[]).code, 2);
    project.write("sagas/plan.toml", &PLAN.replace("Write one", "Write one again"));
    assert_eq!(project.saga(&["current"]).code, 2);
    project.accept_request();
    project
  }

  #[test]
  fn an_accept_request_whose_change_was_put_back_is_removed_even_with_its_record_gone() {
    let project = changed();
    fs::remove_file(project.root.join(".saga/state/plan.accept")).unwrap();
    project.write("sagas/plan.toml", PLAN);

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.requests().iter().all(|request| !request.toml.contains("kind = \"accept\"")), "{:?}", project.requests());
  }
}

mod the_press_stream {
  use super::*;

  fn stream(project: &Project) -> PathBuf {
    let root = fs::canonicalize(&project.root).unwrap();
    let folder = project.state_home().join("saga").join(root.strip_prefix("/").unwrap());
    fs::create_dir_all(&folder).unwrap();
    folder.join("presses.log")
  }

  // Appends one line as the window writes it.
  fn press(project: &Project, line: &str) {
    use std::io::Write;
    let mut file = fs::OpenOptions::new().create(true).append(true).open(stream(project)).unwrap();
    writeln!(file, "{}", line).unwrap();
  }

  const ACTED: &str = "1\tother\tp-1\taccept\tKeep the header\taccept\tacted";

  // A sign-off, then a command step the agent acts on once the user accepts.
  const SIGNED: &str = "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Sign it\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  // A command step the agent acts on from the start.

  // A wait past its ready line, its further output gathered as it arrives.
  struct Waiting {
    child: Child,
    lines: std::sync::mpsc::Receiver<String>,
  }

  // Spawns a wait and waits for its ready line, so a change made after it lands past the wait's starting point.
  fn waiting(mut child: Child) -> Waiting {
    use std::io::BufRead;
    let stdout = child.stdout.take().unwrap();
    let (send_line, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
      let mut reader = std::io::BufReader::new(stdout);
      loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || send_line.send(line).is_err() {
          return;
        }
      }
    });
    let line = lines.recv_timeout(std::time::Duration::from_secs(10)).unwrap_or_default();
    if line != "waiting for the user\n" {
      child.kill().unwrap();
      child.wait().unwrap();
      panic!("saga go --session printed {:?} rather than its ready line", line);
    }
    Waiting { child, lines }
  }

  // The wait's exit and everything it printed after its ready line, stdout then stderr.
  fn finished(mut wait: Waiting) -> Run {
    for _ in 0..200 {
      if wait.child.try_wait().unwrap().is_some() {
        let output = wait.child.wait_with_output().unwrap();
        let mut text = String::new();
        while let Ok(line) = wait.lines.recv_timeout(std::time::Duration::from_secs(10)) {
          text.push_str(&line);
        }
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        return Run { code: output.status.code().unwrap(), text };
      }
      std::thread::sleep(std::time::Duration::from_millis(50));
    }
    wait.child.kill().unwrap();
    panic!("saga wait did not exit");
  }

  fn stop(mut wait: Waiting) {
    wait.child.kill().unwrap();
    wait.child.wait().unwrap();
  }

  fn exited_soon(mut child: Child) -> Run {
    for _ in 0..200 {
      if child.try_wait().unwrap().is_some() {
        return Run::from(child.wait_with_output().unwrap());
      }
      std::thread::sleep(std::time::Duration::from_millis(50));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    panic!("saga go --session did not exit");
  }

  fn woken_again(project: &Project, wait: Waiting) -> Waiting {
    project.write(".saga/state/unrelated.txt", "");
    let line = wait.lines.recv_timeout(std::time::Duration::from_secs(10));
    assert_eq!(line.as_deref(), Ok("waiting for the user\n"));
    wait
  }

  // Whether the wait is still waiting a while after the change, stopping it either way.
  fn still_waiting(mut wait: Waiting) -> bool {
    std::thread::sleep(std::time::Duration::from_millis(700));
    let asleep = wait.child.try_wait().unwrap().is_none();
    stop(wait);
    asleep
  }

  // A held sign-off with a wait of session s1 ready on it.
  fn held_with_wait(project: &Project) -> (Request, Waiting) {
    project.write("sagas/plan.toml", SIGNED);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    let sign_off = project.request("sign-off", "");
    let child = waiting(project.spawn(&["go", "--session", "s1"]));
    (sign_off, child)
  }

  #[test]
  fn a_press_on_a_saga_wakes_its_owner_and_leaves_another_session_waiting() {
    let project = Project::new();
    project.write("sagas/plan.toml", SIGNED);
    project.write("sagas/mine.toml", &SIGNED.replace("name = \"Plan\"", "name = \"Mine\""));
    assert_eq!(project.saga(&["start", "--session", "s2", "plan"]).code, 0);
    assert_eq!(project.saga(&["start", "--session", "s1", "mine"]).code, 0);
    let sign_off = project.request("sign-off", "plan");
    let other = waiting(project.spawn(&["go", "--session", "s1"]));
    let owner = waiting(project.spawn(&["go", "--session", "s2"]));

    press(&project, &format!("1\tsaga\t{}\tsign-off\tplan: step 1. Sign it\treject\tacted", sign_off.id));

    assert!(still_waiting(other));
    let woke = finished(owner);
    assert_eq!(woke.code, 2, "{}", woke.text);
    assert!(woke.text.contains("the user pressed reject on the sign-off request of saga: plan: step 1. Sign it"), "{}", woke.text);
  }

  #[test]
  fn an_acted_press_completing_the_last_saga_before_the_first_look_is_reported() {
    let project = Project::new();
    project.write("sagas/plan.toml", "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Sign it\"\ncheck = { gate = \"user_review\" }\n");
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    let sign_off = project.request("sign-off", "");
    stop(waiting(project.spawn(&["go", "--session", "s1"])));

    assert_eq!(project.decide(&sign_off, "accept").code, 0);
    press(&project, &format!("1\tsaga\t{}\tsign-off\tSign it\taccept\tacted", sign_off.id));
    let run = project.saga(&["go", "--session", "s1"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("the user pressed accept on the sign-off request of saga: Sign it"), "{}", run.text);
  }

  #[test]
  fn a_sign_off_accepted_into_a_step_the_agent_acts_on_wakes_the_wait_with_that_step() {
    let project = Project::new();
    let (sign_off, child) = held_with_wait(&project);

    project.decide(&sign_off, "accept");
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("Plan: stopped at step 2 of 2\n"), "{}", run.text);
    assert!(run.text.contains("stop: check failed: done.txt is not a file\n"), "{}", run.text);
    assert!(run.text.contains("next: "), "{}", run.text);
    assert!(run.text.contains("skill: read saga's SKILL.md before acting on this output"), "{}", run.text);
  }

  #[test]
  fn a_wake_following_a_press_names_the_press_above_the_step() {
    let project = Project::new();
    let (sign_off, child) = held_with_wait(&project);
    stop(child);

    assert_eq!(project.decide(&sign_off, "accept").code, 0);
    press(&project, &format!("1\tsaga\t{}\tsign-off\tSign it\taccept\tacted", sign_off.id));
    let run = exited_soon(project.spawn(&["go", "--session", "s1"]));

    let pressed = run.text.find("the user pressed accept on the sign-off request of saga: Sign it\n");
    let step = run.text.find("Plan: stopped at step 2 of 2");
    assert!(pressed.is_some() && pressed < step, "{}", run.text);
  }

  #[test]
  fn a_press_the_window_records_after_its_wake_is_reported_once_by_the_next_wait_and_never_again() {
    let project = Project::new();
    let (sign_off, child) = held_with_wait(&project);

    assert_eq!(project.decide(&sign_off, "accept").code, 0);
    let woke = finished(child);
    press(&project, &format!("1\tsaga\t{}\tsign-off\tSign it\taccept\tacted", sign_off.id));
    let late = exited_soon(project.spawn(&["go", "--session", "s1"]));
    let again = still_waiting(waiting(project.spawn(&["go", "--session", "s1"])));

    assert_eq!(woke.code, 2, "{}", woke.text);
    assert!(woke.text.contains("Plan: stopped at step 2 of 2"), "{}", woke.text);
    assert_eq!(late.code, 2, "{}", late.text);
    assert!(late.text.starts_with("the user pressed accept on the sign-off request of saga: Sign it\n"), "{}", late.text);
    assert!(again);
  }

  #[test]
  fn a_failed_press_above_the_step_names_its_reason() {
    let project = Project::new();
    let (sign_off, child) = held_with_wait(&project);

    press(&project, "1\tsaga\tq-1\tsign-off\tSign it\taccept\tfailed: no key");
    project.decide(&sign_off, "accept");
    let run = finished(child);

    assert!(run.text.contains(", which failed: no key\n"), "{}", run.text);
  }

  fn read_to_the_end(project: &Project, deadline: std::time::Instant) {
    let cursor = stream(project).with_file_name("waits").join("s1.cursor");
    let end = fs::metadata(stream(project)).unwrap().len().to_string();
    while !fs::read_to_string(&cursor).is_ok_and(|at| at.trim() == end) {
      assert!(std::time::Instant::now() < deadline, "the wait never read the press stream to its end");
      std::thread::sleep(std::time::Duration::from_millis(20));
    }
  }

  #[test]
  fn a_failed_press_read_on_an_earlier_wake_is_named_when_the_sign_off_wakes_the_wait() {
    let project = Project::new();
    let (sign_off, child) = held_with_wait(&project);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);

    press(&project, "1\tsaga\tq-1\tsign-off\tSign it\taccept\tfailed: no key");
    read_to_the_end(&project, deadline);
    press(&project, "skipped");
    read_to_the_end(&project, deadline);
    project.decide(&sign_off, "accept");
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    let woke = run.text.rsplit_once("waiting for the user\n").map_or(run.text.as_str(), |(_, after)| after);
    let pressed = woke.find(", which failed: no key\n");
    let stopped = woke.find("Plan: stopped at step 2 of 2\n");
    assert!(pressed.is_some() && pressed < stopped, "{}", run.text);
  }

  #[test]
  fn a_rejected_sign_off_wakes_the_wait_with_the_press_and_the_held_saga() {
    let project = Project::new();
    let (sign_off, child) = held_with_wait(&project);

    project.decide(&sign_off, "reject");
    press(&project, "1\tsaga\tq-1\tsign-off\tSign it\treject\tacted");
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    let pressed = run.text.find("the user pressed reject on the sign-off request of saga: Sign it\n");
    let held = run.text.find("Plan: held\n");
    assert!(pressed.is_some() && pressed < held, "{}", run.text);
    assert!(run.text.contains("skill: read saga's SKILL.md before acting on this output"), "{}", run.text);
  }

  #[test]
  fn a_dismissed_press_alone_leaves_the_wait_asleep() {
    let project = Project::new();
    let (_, child) = held_with_wait(&project);

    press(&project, "1\tsaga\tq-1\tsign-off\tSign it\tdismiss\tdismissed");

    assert!(still_waiting(child), "the wait woke on a dismissal, which decides nothing");
  }

  #[test]
  fn an_acted_press_with_no_saga_started_wakes_the_wait_with_the_press_alone() {
    let project = Project::new();
    let child = waiting(project.spawn(&["go", "--session", "s1"]));

    press(&project, ACTED);
    let run = finished(child);

    let expected = "the user pressed accept on the accept request of other: Keep the header\n";
    assert_eq!((run.code, run.text.as_str()), (2, expected));
  }

  #[test]
  fn a_wake_names_the_acted_press_over_a_later_line_that_decided_nothing() {
    let project = Project::new();
    let (_, child) = held_with_wait(&project);

    press(&project, &format!("{}\n1\tsaga\tq-1\tsign-off\tSign it\tdismiss\tdismissed", ACTED));
    let run = finished(child);

    assert!(run.text.starts_with("the user pressed accept on the accept request of other: Keep the header\n"), "{}", run.text);
    assert!(!run.text.contains("which was dismissed"), "{}", run.text);
  }

  #[test]
  fn a_failed_press_alone_leaves_the_wait_asleep() {
    let project = Project::new();
    let (_, child) = held_with_wait(&project);

    press(&project, "1\tsaga\tq-1\tsign-off\tSign it\taccept\tfailed: no key");

    assert!(still_waiting(child), "the wait woke on a failed press, which decides nothing");
  }

  #[test]
  fn a_stale_press_alone_leaves_the_wait_asleep() {
    let project = Project::new();
    let (_, child) = held_with_wait(&project);

    press(&project, "1\tsaga\tq-1\tsign-off\tSign it\taccept\tstale");

    assert!(still_waiting(child), "the wait woke on a stale press, which decides nothing");
  }

  #[test]
  fn a_session_s_first_wait_skips_presses_from_before_it() {
    let project = Project::new();
    press(&project, ACTED);

    let child = waiting(project.spawn(&["go", "--session", "s1"]));
    stop(child);
  }

  #[test]
  fn a_malformed_cursor_exits_2() {
    let project = Project::new();
    let child = waiting(project.spawn(&["go", "--session", "s1"]));
    stop(child);
    let cursor = stream(&project).with_file_name("waits").join("s1.cursor");
    fs::write(&cursor, "garbage").unwrap();

    let refused = project.saga(&["go", "--session", "s1"]);

    assert_eq!(refused.code, 2, "{}", refused.text);
  }

  #[test]
  fn a_session_that_reported_one_rejection_wakes_when_a_review_already_running_rejects_again() {
    let project = Project::new();
    project.write("sagas/plain.toml", "version = 1\nname = \"Plain\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n");
    project.saga(&["start", "plain"]);
    project.write(".answer", "reject\n1. the first finding");
    let first = project.saga(&["go", "--session", "s1"]);
    assert_eq!(first.code, 2, "{}", first.text);
    project.write(".answer", "reject\n1. the second finding");
    project.write(".during", "for _ in $(seq 300); do [ -f release ] && break; sleep 0.05; done\n");
    project.remove(".last-id");
    let mut resolve = project.spawn(&["resolve", "1"]);
    let reviewing = (0..300).any(|_| {
      std::thread::sleep(std::time::Duration::from_millis(50));
      project.root.join(".last-id").exists()
    });
    resolve.kill().unwrap();
    resolve.wait().unwrap();
    assert!(reviewing, "the second review never started");

    let mut child = project.spawn(&["go", "--session", "s1"]);
    std::thread::sleep(std::time::Duration::from_millis(500));
    project.write("release", "");
    let exited = (0..300).any(|_| {
      std::thread::sleep(std::time::Duration::from_millis(50));
      child.try_wait().unwrap().is_some()
    });
    if !exited {
      child.kill().unwrap();
      child.wait().unwrap();
      panic!("the session slept through the second rejection");
    }
    let second = Run::from(child.wait_with_output().unwrap());

    assert_eq!(second.code, 2, "{}", second.text);
    assert!(second.text.contains("the second finding"), "{}", second.text);
  }

  #[test]
  fn a_session_wakes_on_the_first_agent_stop_without_running_later_sagas() {
    let project = Project::new();
    project.write("sagas/a.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 1" }"#));
    project.write("sagas/b.toml", &one_step(r#"{ gate = "command_succeed", run = "touch ran-b" }"#));
    project.saga(&["start", "a"]);
    project.saga(&["start", "b"]);

    let run = project.saga(&["go", "--session", "s1"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(!project.root.join("ran-b").exists(), "{}", run.text);
  }

  #[test]
  fn an_unreadable_cursor_exits_2() {
    let project = Project::new();
    let child = waiting(project.spawn(&["go", "--session", "s1"]));
    stop(child);
    let cursor = stream(&project).with_file_name("waits").join("s1.cursor");
    fs::remove_file(&cursor).unwrap();
    fs::create_dir(&cursor).unwrap();

    let refused = project.saga(&["go", "--session", "s1"]);

    assert_eq!(refused.code, 2, "{}", refused.text);
    assert!(refused.text.contains("cannot read "), "{}", refused.text);
  }

  #[test]
  fn a_cursor_it_cannot_write_warns_and_goes_on() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "exit 0" }"#));
    project.saga(&["start", "one"]);
    assert!(project.advance(&[]).says_complete());
    let partial = stream(&project).with_file_name("waits").join("s1.cursor.partial");
    fs::create_dir_all(partial.join("full")).unwrap();

    let run = project.saga(&["go", "--session", "s1"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("warning: cannot write "), "{}", run.text);
  }

  #[test]
  fn a_dismissed_press_above_the_step_says_it_was_dismissed() {
    let project = Project::new();
    let (sign_off, child) = held_with_wait(&project);

    press(&project, "1\tsaga\tq-1\tsign-off\tSign it\tdismiss\tdismissed");
    project.decide(&sign_off, "accept");
    let run = finished(child);

    assert!(run.text.contains(", which was dismissed\n"), "{}", run.text);
  }

  #[test]
  fn a_stale_press_above_the_step_says_it_was_stale() {
    let project = Project::new();
    let (sign_off, child) = held_with_wait(&project);

    press(&project, "1\tsaga\tq-1\tsign-off\tSign it\taccept\tstale");
    project.decide(&sign_off, "accept");
    let run = finished(child);

    assert!(run.text.contains(", which was stale\n"), "{}", run.text);
  }

  #[test]
  fn a_line_without_seven_fields_is_skipped_with_a_warning() {
    let project = Project::new();
    let (sign_off, child) = held_with_wait(&project);

    press(&project, "1\tsaga\tbroken");
    project.decide(&sign_off, "accept");
    let run = finished(child);

    assert!(run.text.contains("warning: "), "{}", run.text);
    assert!(run.text.contains("stop: check failed: done.txt is not a file\n"), "{}", run.text);
  }

  #[test]
  fn a_second_wait_for_the_same_session_replaces_the_first() {
    let project = Project::new();
    let (sign_off, first) = held_with_wait(&project);
    let first = woken_again(&project, first);
    let second = waiting(project.spawn(&["go", "--session", "s1"]));

    let replaced = finished(first);
    project.decide(&sign_off, "accept");
    let woken = finished(second);

    assert_eq!(replaced.code, 0, "{}", replaced.text);
    assert!(replaced.text.lines().all(|line| line == "waiting for the user"), "{}", replaced.text);
    assert_eq!(woken.code, 2, "{}", woken.text);
  }

  #[test]
  fn of_two_waiting_sessions_only_the_owner_wakes_on_a_new_step() {
    let project = Project::new();
    project.write("sagas/mine.toml", &SIGNED.replace("name = \"Plan\"", "name = \"Mine\""));
    assert_eq!(project.saga(&["start", "--session", "s2", "mine"]).code, 0);
    project.write("sagas/plan.toml", SIGNED);
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    let sign_off = project.request("sign-off", "plan");
    let first = waiting(project.spawn(&["go", "--session", "s1"]));
    let second = waiting(project.spawn(&["go", "--session", "s2"]));

    project.decide(&sign_off, "accept");

    assert_eq!(finished(first).code, 2);
    assert!(still_waiting(second));
  }

  #[test]
  fn a_session_id_holding_anything_but_letters_digits_and_dashes_exits_2() {
    let project = Project::new();

    let run = project.saga(&["go", "--session", "../x"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn wait_with_an_argument_exits_2() {
    let project = Project::new();

    let run = project.saga(&["wait", "now"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn a_sign_off_accepted_on_the_last_step_wakes_nothing() {
    let project = Project::new();
    project.write("sagas/plan.toml", "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Sign it\"\ncheck = { gate = \"user_review\" }\n");
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    let sign_off = project.request("sign-off", "");
    let child = waiting(project.spawn(&["go", "--session", "s1"]));

    project.decide(&sign_off, "accept");

    assert!(still_waiting(child), "the wait woke on a complete saga");
  }
}

mod chapter_kinds {
  use super::*;

  const KINDS: &str = "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" }, \"kinds\": { \"feature\": \"green\", \"bugfix\": \"red\" } } }";

  fn with_chapter(kind_line: &str) -> Project {
    let project = Project::new();
    project.write_config(KINDS);
    let plan = format!(
      "version = 1\nname = \"Plan\"\n\n[[step]]\nid = \"build\"\n{}goal = \"Write one\"\ncheck = {{ gate = \"file_exists\", path = \"one\" }}\n",
      kind_line
    );
    project.write("sagas/plan.toml", &plan);
    project
  }

  #[test]
  fn a_labeled_chapter_with_a_kind_is_headed_with_its_kind_and_color() {
    let project = with_chapter("label = \"Build it\"\nkind = \"feature\"\n");
    assert_eq!(project.saga(&["start", "plan"]).code, 0);

    let run = project.saga(&["status", "--saga", "plan"]);

    assert!(run.text.contains("\nchapter 1 / feature green: Build it\n"), "{}", run.text);
  }

  #[test]
  fn a_labeled_chapter_without_a_kind_is_headed_as_before() {
    let project = with_chapter("label = \"Build it\"\n");
    assert_eq!(project.saga(&["start", "plan"]).code, 0);

    let run = project.saga(&["status", "--saga", "plan"]);

    assert!(run.text.contains("\nchapter 1: Build it\n"), "{}", run.text);
  }

  #[test]
  fn a_kind_the_tools_config_does_not_name_exits_2() {
    let project = with_chapter("label = \"Build it\"\nkind = \"design\"\n");

    let run = project.saga(&["start", "plan"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("entry build in "), "{}", run.text);
    assert!(run.text.contains(" has kind design, which saga.kinds in the saga config does not name"), "{}", run.text);
  }

  #[test]
  fn a_kind_on_an_entry_with_no_label_exits_2() {
    let project = with_chapter("kind = \"feature\"\n");

    let run = project.saga(&["start", "plan"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains(" has a kind but no label"), "{}", run.text);
  }

  #[test]
  fn a_milestone_entry_with_a_kind_exits_2() {
    let project = with_chapter("label = \"Build it\"\n");
    let milestone = "[[step]]\nmilestone = \"Release\"\nkind = \"feature\"\n\n[[step]]\nid = \"build\"";
    let plan = project.read("sagas/plan.toml").replace("[[step]]\nid = \"build\"", milestone);
    project.write("sagas/plan.toml", &plan);

    let run = project.saga(&["start", "plan"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("a milestone entry holds only its label"), "{}", run.text);
  }

  #[test]
  fn a_project_without_kinds_has_none() {
    let project = with_chapter("label = \"Build it\"\nkind = \"feature\"\n");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" } } }");

    let run = project.saga(&["start", "plan"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  fn refused_kinds(kinds: &str) -> Run {
    let project = with_chapter("label = \"Build it\"\n");
    project.write_config(&format!("{{ \"saga\": {{ \"hooks\": {{ \"review\": \"sh scripts/review\" }}, \"kinds\": {} }} }}", kinds));
    project.saga(&["start", "plan"])
  }

  #[test]
  fn kinds_that_are_not_an_object_exit_2() {
    let run = refused_kinds("[\"feature\"]");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.kinds"), "{}", run.text);
  }

  #[test]
  fn a_kind_name_of_anything_but_lowercase_letters_and_dashes_exits_2() {
    let run = refused_kinds("{ \"Feature_1\": \"green\" }");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.kinds"), "{}", run.text);
  }

  #[test]
  fn a_kind_color_that_is_not_a_string_exits_2() {
    let run = refused_kinds("{ \"feature\": 3 }");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.kinds"), "{}", run.text);
  }

  #[test]
  fn a_kind_color_outside_the_window_s_colors_exits_2() {
    let run = refused_kinds("{ \"feature\": \"purple\" }");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.kinds"), "{}", run.text);
  }

  #[test]
  fn every_window_color_names_a_kind() {
    let run = refused_kinds("{ \"a\": \"blue\", \"b\": \"green\", \"c\": \"red\", \"d-e\": \"amber\", \"f\": \"muted\" }");

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn changing_a_kind_s_color_needs_no_accept() {
    let project = with_chapter("label = \"Build it\"\nkind = \"feature\"\n");
    assert_eq!(project.saga(&["start", "plan"]).code, 0);
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" }, \"kinds\": { \"feature\": \"blue\" } } }");

    let run = project.saga(&["status", "--saga", "plan"]);

    assert_eq!(run.code, 1, "{}", run.text);
    assert!(run.text.contains("\nchapter 1 / feature blue: Build it\n"), "{}", run.text);
  }
}

mod reviewer_pin_fails_closed {
  use super::*;

  const PLAN: &str = "version = 1\nname = \"Plan\"\n\n[[step]]\ngoal = \"Write one\"\ncheck = { gate = \"file_exists\", path = \"one\" }\n";

  fn reviewing_with(project: &Project, command: &str) -> Run {
    project.write("r.sh", "true\n");
    project.write("sagas/plan.toml", PLAN);
    let config = serde_json::json!({ "saga": { "hooks": { "review": command } } });
    project.write_config(&config.to_string());
    project.saga(&["start", "plan"])
  }

  #[test]
  fn a_script_after_a_newline_is_pinned_as_after_a_semicolon() {
    let project = Project::new();
    assert_eq!(reviewing_with(&project, "sh r.sh --first\nsh r.sh").code, 0);
    project.write("sagas/plan.toml", &format!("{}\n[[step]]\ngoal = \"Write two\"\ncheck = {{ gate = \"file_exists\", path = \"two\" }}\n", PLAN));
    project.write("one", "");
    assert_eq!(project.advance(&[]).code, 2);
    project.write("r.sh", "touch ran\n");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.starts_with("saga: the saga config changed since saga start"), "{}", run.text);
  }

  #[test]
  fn an_issues_command_saga_cannot_pin_exits_2_naming_it() {
    let project = Project::new();
    reviewing_with(&project, "sh r.sh");
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh r.sh", "issues": "sh -c 'sh r.sh'" } } });
    project.write_config(&config.to_string());

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.issues uses sh with a flag before its script, which saga cannot read for the script it runs"), "{}", run.text);
  }

  #[test]
  fn an_installed_command_is_refused_since_its_own_files_go_unpinned() {
    let project = Project::new();

    let run = reviewing_with(&project, "codex exec resume --last -");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.review uses codex, which is not a project script"), "{}", run.text);
  }

  #[test]
  fn a_missing_script_is_refused_rather_than_run_from_its_path_later() {
    let project = Project::new();
    project.write("sagas/plan.toml", PLAN);
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": "sh later.sh" } } }).to_string());

    let run = project.saga(&["start", "plan"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.review uses later.sh, which is not a project script"), "{}", run.text);
  }

  #[test]
  fn a_plain_script_command_is_accepted() {
    let project = Project::new();

    let run = reviewing_with(&project, "sh r.sh --agent codex; ./r.sh");

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_single_quoted_dollar_is_plain_text() {
    let project = Project::new();

    let run = reviewing_with(&project, "sh r.sh '$HOME'");

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn every_construct_saga_cannot_read_for_its_script_exits_2_naming_it() {
    let cases = [
      ("env sh r.sh", "env, which is not a project script"),
      ("/usr/bin/env sh r.sh", "/usr/bin/env, outside the folder of this file"),
      ("exec sh r.sh", "exec, which is not a project script"),
      ("nice sh r.sh", "nice, which is not a project script"),
      ("timeout 9 sh r.sh", "timeout, which is not a project script"),
      ("cd . ; sh r.sh", "cd, which is not a project script"),
      ("sh $SCRIPT", "$"),
      ("sh \"$SCRIPT\"", "$"),
      ("sh `echo r.sh`", "`"),
      ("(sh r.sh)", "("),
      ("{ sh r.sh; }", "{"),
      ("sh r.sh > out", ">"),
      ("sh < r.sh", "<"),
      ("sh -c 'sh r.sh'", "sh with a flag before its script"),
      ("cat r.sh | sh", "cat, which is not a project script"),
      ("true | sh", "true, which is not a project script"),
      ("sh r.sh; sh", "sh with no script file"),
      ("A=1 sh r.sh", "A=1, which is not a project script"),
      ("eval sh r.sh", "eval, which is not a project script"),
      (". r.sh", "., which is not a project script"),
      ("xargs sh r.sh", "xargs, which is not a project script"),
      ("sh r.sh \\\n; true", "\\"),
      ("sh r*.sh", "*"),
      ("awk 'BEGIN { system(\"sh r.sh\") }'", "awk, which is not a project script"),
      ("git -c 'alias.x=!sh r.sh' x", "git, which is not a project script"),
      ("make", "make, which is not a project script"),
      ("sh r.sh | cat", "cat, which is not a project script"),
      ("sh \"r\\.sh\"", "\\"),
    ];
    for (command, construct) in cases {
      let project = Project::new();

      let run = reviewing_with(&project, command);

      assert_eq!(run.code, 2, "{}: {}", command, run.text);
      let named = format!("saga.hooks.review uses {}, which saga cannot read for the script it runs", construct);
      assert!(run.text.contains(&named), "{}: {}", command, run.text);
    }
  }
}

// Writes an inline reviewer into a project script, since saga refuses an agent_review whose script it cannot pin.
fn reviewer_script(project: &Project, body: &str) -> String {
  project.write("reviewer.sh", &format!("{}\n", body));
  String::from("sh reviewer.sh")
}

mod several_reviewers {
  use super::*;

  const REVIEWED: &str = "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  // Two reviewers, each printing the JSON line in `.answer-<k>`, approve when absent, and noting its session folder in `.dir-<k>`.
  fn reviewed(project: &Project, config: &str) {
    let scripts = ["1", "2"].map(|k| {
      [
        String::from("id=$(sed -n 's/^unlock id: //p')"),
        format!("printf '%s' \"$SAGA_REVIEW_DIR\" > .dir-{}", k),
        format!(
          "if [ -f .answer-{k} ]; then sed \"s/ID/$id/\" .answer-{k}; else echo \"{{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"$id\\\"}}\"; fi",
          k = k
        ),
      ]
      .join("\n")
    });
    reviewed_by(project, config, &scripts);
  }

  // Starts the saga with `scripts[k - 1]` as reviewer k, written before the start pins them.
  fn reviewed_by(project: &Project, config: &str, scripts: &[String; 2]) {
    for (k, script) in scripts.iter().enumerate() {
      project.write(&format!("scripts/r{}", k + 1), script);
    }
    project.write_config(config);
    project.write("sagas/reviewed.toml", REVIEWED);
    assert_eq!(project.saga(&["start", "reviewed"]).code, 0);
  }

  const TWO: &str = "{ \"saga\": { \"hooks\": { \"review\": [\"sh scripts/r1\", \"sh scripts/r2\"] } } }";

  #[test]
  fn every_reviewer_approving_passes_the_step() {
    let project = Project::new();
    reviewed(&project, TWO);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("reviewed 1. "), "{}", run.text);
  }

  #[test]
  fn each_list_reviewer_s_start_line_names_it_by_its_command_s_last_word() {
    let project = Project::new();
    reviewed(&project, TWO);

    project.advance(&[]);

    let log = project.read(".saga/agents/reviewed.log");
    // Reviewers run at once, so each run's lines land in the order the runs end.
    let mut started: Vec<&str> = log.lines().filter(|line| line.starts_with("run: started ")).map(|line| line.splitn(4, ' ').nth(3).unwrap_or_default()).collect();
    started.sort_unstable();
    assert_eq!(started, ["reviewer 1 r1 round 1", "reviewer 2 r2 round 1"], "{}", log);
  }

  const NAMED: &str = "{ \"saga\": { \"hooks\": { \"review\": [\"sh scripts/r1 --model m1\", \"sh scripts/r2 --agent agy\"] } } }";

  #[test]
  fn a_start_line_names_its_reviewer_by_agent_or_script_with_its_model_and_round() {
    let project = Project::new();
    reviewed(&project, NAMED);

    project.advance(&[]);

    let log = project.read(".saga/agents/reviewed.log");
    let mut started: Vec<&str> = log.lines().filter(|line| line.starts_with("run: started ")).map(|line| line.splitn(4, ' ').nth(3).unwrap_or_default()).collect();
    started.sort_unstable();
    assert_eq!(started, ["reviewer 1 r1 round 1 model m1", "reviewer 2 agy round 1"], "{}", log);
  }

  #[test]
  fn a_round_heading_names_its_reviewers_and_models() {
    let project = Project::new();
    reviewed(&project, NAMED);
    project.write(".answer-2", "{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [\"src/a.rs:1: one\"]}\n");
    project.advance(&[]);

    let status = project.saga(&["status"]);

    assert!(status.text.contains("    round 1 / r1 (m1), agy\n"), "{}", status.text);
  }

  #[test]
  fn one_reviewer_rejecting_rejects_with_its_findings_tagged() {
    let project = Project::new();
    reviewed(&project, TWO);
    project.write(".answer-2", "{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [\"src/a.rs:1: one\", \"src/b.rs:2: two\"]}\n");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    let current = project.saga(&["current"]);
    assert!(current.text.contains("finding: 1. [2] src/a.rs:1: one (open)"), "{}", current.text);
    assert!(current.text.contains("finding: 2. [2] src/b.rs:2: two (open)"), "{}", current.text);
  }

  #[test]
  fn findings_number_across_reviewers_in_list_order() {
    let project = Project::new();
    reviewed(&project, TWO);
    project.write(".answer-1", "{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [\"src/a.rs:1: one\"]}\n");
    project.write(".answer-2", "{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [\"src/b.rs:2: two\"]}\n");

    project.advance(&[]);

    let current = project.saga(&["current"]);
    assert!(current.text.contains("finding: 1. [1] src/a.rs:1: one (open)"), "{}", current.text);
    assert!(current.text.contains("finding: 2. [2] src/b.rs:2: two (open)"), "{}", current.text);
  }

  #[test]
  fn an_escalation_holds_the_step_over_a_rejection() {
    let project = Project::new();
    reviewed(&project, TWO);
    project.write(".answer-1", "{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [\"src/a.rs:1: one\"]}\n");
    project.write(".answer-2", "{\"verdict\": \"escalate\", \"id\": \"ID\", \"reason\": \"ask the user\"}\n");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("held step 1: [2] ask the user"), "{}", run.text);
  }

  #[test]
  fn a_silent_reviewer_never_lets_the_step_pass() {
    let project = Project::new();
    reviewed(&project, TWO);
    project.write(".answer-2", "no answer\n");

    let run = project.advance(&[]);

    assert!(run.text.contains("held step 1: [2] the reviewer gave no answer"), "{}", run.text);
    let status = project.saga(&["status", "--saga", "reviewed"]);
    assert!(status.text.contains("  held    1. Review it"), "{}", status.text);
  }

  #[test]
  fn a_direct_unlock_records_its_verdict_and_leaves_the_step_to_the_combined_outcome() {
    let project = Project::new();
    let saga = env!("CARGO_BIN_EXE_saga");
    let direct = [String::from("id=$(sed -n 's/^unlock id: //p')"), format!("'{}' unlock \"$id\" approve > .unlocked-1 2>&1", saga)].join("\n");
    project.write("scripts/r1", &direct);
    project.write(".answer-2", "{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [\"src/a.rs:1: one\"]}\n");
    let second = [
      String::from("id=$(sed -n 's/^unlock id: //p')"),
      format!("'{}' status --saga reviewed > .status-during 2>&1", saga),
      String::from("sed \"s/ID/$id/\" .answer-2"),
    ]
    .join("\n");
    project.write("scripts/r2", &second);
    project.write_config(TWO);
    project.write("sagas/reviewed.toml", REVIEWED);
    assert_eq!(project.saga(&["start", "reviewed"]).code, 0);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    let during = fs::read_to_string(project.root.join(".status-during")).unwrap();
    assert!(during.contains("  active  1. Review it"), "{}", during);
    let current = project.saga(&["current"]);
    assert!(current.text.contains("finding: 1. [2] src/a.rs:1: one (open)"), "{}", current.text);
  }

  #[test]
  fn each_reviewer_keeps_its_own_session_folder() {
    let project = Project::new();
    reviewed(&project, TWO);

    project.advance(&[]);

    let first = fs::read_to_string(project.root.join(".dir-1")).unwrap();
    let second = fs::read_to_string(project.root.join(".dir-2")).unwrap();
    assert!(first.ends_with("review/reviewed/1"), "{}", first);
    assert!(second.ends_with("review/reviewed/2"), "{}", second);
  }

  #[test]
  fn each_reviewer_heads_its_own_run_in_the_log() {
    let project = Project::new();
    reviewed(&project, TWO);
    project.write(".answer-2", "{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [\"src/a.rs:1: one\"]}\n");

    project.advance(&[]);

    let log = fs::read_to_string(project.root.join(".saga/agents/reviewed.log")).unwrap();
    assert!(log.contains("reviewer 1 step 1: Review it\n"), "{}", log);
    assert!(log.contains("reviewer 2 step 1: Review it\n"), "{}", log);
  }

  // A loop of at most ten seconds that exits once `<file>` exists, so a reviewer can wait on the other.
  fn waits_for(file: &str) -> String {
    format!("i=0; while [ ! -f {file} ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done", file = file)
  }

  // Approves once `<file>` exists and otherwise rejects, so a reviewer that waited in vain fails the step outright
  // rather than giving no answer, which a follow-up would retry after the other reviewer had run.
  fn approves_if(file: &str) -> String {
    format!(
      "if [ -f {file} ]; then echo \"{{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"$id\\\"}}\"; else echo \"{{\\\"verdict\\\": \\\"reject\\\", \\\"id\\\": \\\"$id\\\", \\\"findings\\\": [\\\"{file} never appeared\\\"]}}\"; fi",
      file = file
    )
  }

  #[test]
  fn every_reviewer_of_a_list_runs_at_once() {
    let project = Project::new();
    let first = [String::from("id=$(sed -n 's/^unlock id: //p')"), String::from("touch .started-1"), waits_for(".started-2"), approves_if(".started-2")].join("\n");
    let second = [String::from("id=$(sed -n 's/^unlock id: //p')"), String::from("touch .started-2"), waits_for(".started-1"), approves_if(".started-1")].join("\n");
    reviewed_by(&project, TWO, &[first, second]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("reviewed 1. "), "{}", run.text);
  }

  #[test]
  fn a_reviewer_s_follow_up_runs_while_the_others_still_review() {
    let project = Project::new();
    let first = [String::from("id=$(sed -n 's/^unlock id: //p')"), waits_for(".followed-2"), approves_if(".followed-2")].join("\n");
    let second = [
      String::from("id=$(sed -n 's/^.*\"id\": \"\\([^\"]*\\)\".*$/\\1/p; s/^unlock id: //p' | head -n 1)"),
      String::from("if [ -f .ran-2 ]; then touch .followed-2; echo \"{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"$id\\\"}\"; else touch .ran-2; echo no answer; fi"),
    ]
    .join("\n");
    reviewed_by(&project, TWO, &[first, second]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("reviewed 1. "), "{}", run.text);
  }

  #[test]
  fn each_reviewer_s_lines_stay_together_in_the_log() {
    let project = Project::new();
    let scripts = [("1", "2"), ("2", "1")].map(|(k, other)| {
      [
        String::from("id=$(sed -n 's/^unlock id: //p')"),
        format!("echo line-{}-a", k),
        format!("touch .said-{}", k),
        waits_for(&format!(".said-{}", other)),
        format!("echo line-{}-b", k),
        String::from("echo \"{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"$id\\\"}\""),
      ]
      .join("\n")
    });
    reviewed_by(&project, TWO, &scripts);

    project.advance(&[]);

    let log = fs::read_to_string(project.root.join(".saga/agents/reviewed.log")).unwrap();
    assert!(log.contains("line-1-a\nline-1-b\n"), "{}", log);
    assert!(log.contains("line-2-a\nline-2-b\n"), "{}", log);
    let parts = fs::read_dir(project.root.join(".saga/agents"))
      .unwrap()
      .filter_map(|entry| entry.ok())
      .filter(|entry| entry.file_name().to_string_lossy().ends_with(".part"))
      .count();
    assert_eq!(parts, 0);
  }

  #[test]
  fn a_reviewer_s_token_is_refused_once_it_answered_while_another_still_reviews() {
    let project = Project::new();
    let saga = env!("CARGO_BIN_EXE_saga");
    let first = [
      String::from("id=$(sed -n 's/^unlock id: //p')"),
      String::from("printf '%s' \"$SAGA_RUN_TOKEN\" > .token-1"),
      String::from("echo \"{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"$id\\\"}\""),
    ]
    .join("\n");
    let second = [
      String::from("id=$(sed -n 's/^unlock id: //p')"),
      waits_for(".token-1"),
      format!(
        "i=0; while SAGA_RUN_TOKEN=$(cat .token-1) '{}' verify-run && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done; [ $i -lt 100 ] && touch .refused",
        saga
      ),
      String::from("echo \"{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"$id\\\"}\""),
    ]
    .join("\n");
    reviewed_by(&project, TWO, &[first, second]);

    project.advance(&[]);

    assert!(project.root.join(".refused").exists());
  }

  #[test]
  fn a_list_review_whose_log_cannot_be_written_still_decides_the_step() {
    let project = Project::new();
    reviewed(&project, TWO);
    project.write(".saga/agents", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("reviewed 1. "), "{}", run.text);
    assert!(run.text.contains("warning: cannot write .saga/agents/reviewed.1.part"), "{}", run.text);
  }

  #[test]
  fn a_restart_removes_a_part_log_left_behind() {
    let project = Project::new();
    reviewed(&project, TWO);
    project.write(".saga/agents/reviewed.2.part", "reviewer 2 step 1: Review it\n");

    project.saga(&["start", "--force", "reviewed"]);

    assert!(!project.root.join(".saga/agents/reviewed.2.part").exists());
  }

  #[test]
  fn a_list_review_whose_waiter_died_keeps_every_reviewer_running() {
    let project = Project::new();
    let scripts = ["1", "2"].map(|k| format!("echo $$ > .pid-{k}\ni=0; while [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done", k = k));
    reviewed_by(&project, TWO, &scripts);
    let mut reviewing = project.spawn(&["go"]);
    assert!(wait_until(|| project.root.join(".pid-1").exists() && project.root.join(".pid-2").exists()));
    let alive = |k: &str| Path::new("/proc").join(project.read(&format!(".pid-{}", k)).trim()).exists();

    reviewing.kill().unwrap();
    reviewing.wait().unwrap();
    let label = project.saga(&["label", "1", "Recovered"]);
    let running = alive("1") && alive("2");
    for k in ["1", "2"] {
      signal(project.read(&format!(".pid-{}", k)).trim().parse().unwrap(), "KILL");
    }

    assert_eq!(label.code, 2, "{}", label.text);
    assert!(running);
    assert!(!project.read(".saga/history/reviewed.log").contains("review interrupted"));
  }

  #[test]
  fn an_empty_list_is_refused_before_any_review() {
    let project = Project::new();
    reviewed(&project, "{ \"saga\": { \"hooks\": { \"review\": [\"sh scripts/r1\"] } } }");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": [] } } }");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.review must name at least one command"), "{}", run.text);
  }

  #[test]
  fn a_blank_command_in_the_list_is_refused() {
    let project = Project::new();
    reviewed(&project, "{ \"saga\": { \"hooks\": { \"review\": [\"sh scripts/r1\"] } } }");
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": [\"sh scripts/r1\", \" \"] } } }");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.review must name at least one command"), "{}", run.text);
  }

  #[test]
  fn a_reordered_list_needs_the_user_s_accept() {
    let project = Project::new();
    reviewed(&project, TWO);
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": [\"sh scripts/r2\", \"sh scripts/r1\"] } } }");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("the saga config changed since saga start"), "{}", run.text);
  }
}

mod chapter_began {
  use super::*;

  const TWO: &str = "version = 1\nname = \"Two\"\n\n[[step]]\nlabel = \"First\"\ngoal = \"Write a\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\n\n[[step]]\nlabel = \"Second\"\ngoal = \"Write b\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n";

  fn began(text: &str, chapter: &str) -> Option<u64> {
    let mut lines = text.lines().skip_while(|line| !line.starts_with(chapter)).skip(1);
    lines.next().and_then(|line| line.strip_prefix("    began ")).and_then(|at| at.parse().ok())
  }

  #[test]
  fn a_chapter_reached_prints_when_its_first_step_became_active() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);

    let run = project.saga(&["status", "--saga", "two"]);

    assert!(began(&run.text, "chapter 1: First").is_some(), "{}", run.text);
    assert_eq!(began(&run.text, "chapter 2: Second"), None, "{}", run.text);
  }

  #[test]
  fn an_entry_added_beside_a_begun_chapter_leaves_its_time() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);
    project.write("a.txt", "a");
    project.advance(&[]);
    let before = began(&project.saga(&["status", "--saga", "two"]).text, "chapter 2: Second");

    project.saga(&["add", "--after", "2", "{ label = \"Inserted\", goal = \"Write c\", check = { gate = \"file_exists\", path = \"c.txt\" } }"]);

    let after = project.saga(&["status", "--saga", "two"]);
    assert!(before.is_some());
    assert_eq!(began(&after.text, "chapter 2: Second"), before, "{}", after.text);
    assert_eq!(began(&after.text, "chapter 3: Inserted"), None, "{}", after.text);
  }
}

mod screens {
  use super::*;

  const TWO: &str = "version = 1\nname = \"Two\"\n\n[[step]]\nlabel = \"First\"\ngoal = \"Write a\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\n\n[[step]]\nlabel = \"Second\"\ngoal = \"Write b\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n";

  // Sets a file's modification time, since the file system's coarse clock can stamp a fresh write a few milliseconds
  // before the chapter's recorded start.
  fn stamp(project: &Project, path: &str, at: std::time::SystemTime) {
    let file = std::fs::File::options().write(true).open(project.root.join(path)).unwrap();
    file.set_modified(at).unwrap();
  }

  fn later() -> std::time::SystemTime {
    std::time::SystemTime::now() + std::time::Duration::from_secs(60)
  }

  #[test]
  fn screens_lists_the_pngs_written_since_the_step_s_chapter_began_in_name_order() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);
    project.write(".saga/screens/old.png", "old");
    stamp(&project, ".saga/screens/old.png", std::time::UNIX_EPOCH);
    project.write(".saga/screens/b.png", "b");
    stamp(&project, ".saga/screens/b.png", later());
    project.write(".saga/screens/a.png", "a");
    stamp(&project, ".saga/screens/a.png", later());
    project.write(".saga/screens/notes.txt", "not a picture");

    let run = project.saga(&["status", "--saga", "two", "--screens", "1"]);

    let folder = project.root.join(".saga/screens");
    let expected = format!("{}\n{}\n", folder.join("a.png").display(), folder.join("b.png").display());
    assert_eq!((run.code, run.text), (0, expected));
  }

  #[test]
  fn screens_lists_the_designs_written_since_the_step_s_chapter_began_before_its_captures() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);
    project.write(".saga/design/old.png", "old");
    stamp(&project, ".saga/design/old.png", std::time::UNIX_EPOCH);
    project.write(".saga/design/frame.png", "frame");
    stamp(&project, ".saga/design/frame.png", later());
    project.write(".saga/design/frame.md", "not a picture");
    project.write(".saga/screens/a.png", "a");
    stamp(&project, ".saga/screens/a.png", later());

    let run = project.saga(&["status", "--saga", "two", "--screens", "1"]);

    let design = project.root.join(".saga/design/frame.png");
    let capture = project.root.join(".saga/screens/a.png");
    assert_eq!((run.code, run.text), (0, format!("{}\n{}\n", design.display(), capture.display())));
  }

  #[test]
  fn screens_lists_the_designs_when_no_capture_folder_exists() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);
    project.write(".saga/design/frame.png", "frame");
    stamp(&project, ".saga/design/frame.png", later());

    let run = project.saga(&["status", "--saga", "two", "--screens", "1"]);

    assert_eq!((run.code, run.text), (0, format!("{}\n", project.root.join(".saga/design/frame.png").display())));
  }

  // A chapter of two steps: the label opens it at step 1 and step 2 belongs to it.
  const CHAPTER: &str =
    "version = 1\nname = \"Chapter\"\n\n[[step]]\nlabel = \"Only\"\ngoal = \"Write a\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\n\n[[step]]\ngoal = \"Write b\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n";

  #[test]
  fn screens_of_a_later_step_list_what_its_chapter_captured_before_that_step_began() {
    let project = Project::new();
    project.write("sagas/chapter.toml", CHAPTER);
    project.saga(&["start", "chapter"]);
    let status = project.saga(&["status", "--saga", "chapter"]).text;
    let began: u64 = status.lines().find_map(|line| line.strip_prefix("    began ")).and_then(|at| at.parse().ok()).unwrap();
    project.write(".saga/screens/early.png", "early");
    stamp(&project, ".saga/screens/early.png", std::time::UNIX_EPOCH + std::time::Duration::from_millis(began));
    project.write("a.txt", "a");
    project.advance(&[]);

    let run = project.saga(&["status", "--saga", "chapter", "--screens", "2"]);

    let expected = format!("{}\n", project.root.join(".saga/screens/early.png").display());
    assert_eq!((run.code, run.text), (0, expected));
  }

  const TWO_CHAPTERS: &str = "version = 1\nname = \"Chapters\"\n\n[[step]]\nlabel = \"First\"\ngoal = \"Write a\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\n\n[[step]]\nlabel = \"Second\"\ngoal = \"Write b\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n";

  #[test]
  fn screens_of_a_step_in_an_ended_chapter_stop_where_the_next_chapter_began() {
    let project = Project::new();
    project.write("sagas/chapters.toml", TWO_CHAPTERS);
    project.saga(&["start", "chapters"]);
    project.write("a.txt", "a");
    project.advance(&[]);
    let status = project.saga(&["status", "--saga", "chapters"]).text;
    let began: Vec<u64> = status.lines().filter_map(|line| line.strip_prefix("    began ")?.parse().ok()).collect();
    let at = |ms: u64| std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms);
    project.write(".saga/screens/first.png", "first");
    stamp(&project, ".saga/screens/first.png", at(began[0]));
    project.write(".saga/screens/second.png", "second");
    stamp(&project, ".saga/screens/second.png", at(began[1]));

    let first = project.saga(&["status", "--saga", "chapters", "--screens", "1"]);
    let second = project.saga(&["status", "--saga", "chapters", "--screens", "2"]);

    let path = |name: &str| format!("{}\n", project.root.join(".saga/screens").join(name).display());
    assert_eq!((first.code, first.text), (0, path("first.png")));
    assert_eq!((second.code, second.text), (0, path("second.png")));
  }

  const TWO_SIGN_OFFS: &str = "version = 1\nname = \"Signs\"\n\n[[step]]\nlabel = \"Both\"\ngoal = \"Sign one\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\ngoal = \"Sign two\"\ncheck = { gate = \"user_review\" }\n";

  #[test]
  fn screens_of_a_signed_off_step_stop_where_its_sign_off_passed() {
    let project = Project::new();
    project.write("sagas/signs.toml", TWO_SIGN_OFFS);
    project.saga(&["start", "signs"]);
    let status = project.saga(&["status", "--saga", "signs"]).text;
    let began: u64 = status.lines().find_map(|line| line.strip_prefix("    began ")).and_then(|at| at.parse().ok()).unwrap();
    project.write(".saga/screens/first.png", "first");
    stamp(&project, ".saga/screens/first.png", std::time::UNIX_EPOCH + std::time::Duration::from_millis(began));
    assert_eq!(project.decide(&project.request("sign-off", ""), "accept").code, 0);
    project.write(".saga/screens/second.png", "second");
    stamp(&project, ".saga/screens/second.png", later());

    let first = project.saga(&["status", "--saga", "signs", "--screens", "1"]);
    let second = project.saga(&["status", "--saga", "signs", "--screens", "2"]);

    let path = |name: &str| project.root.join(".saga/screens").join(name).display().to_string();
    let kept: Vec<&str> = first.text.lines().collect();
    assert_eq!((first.code, kept.len()), (0, 1), "{}", first.text);
    assert!(kept[0].ends_with("/screens/first.png") && kept[0].contains("/signed/signs/"), "{}", first.text);
    assert_eq!((second.code, second.text), (0, format!("{}\n{}\n", path("first.png"), path("second.png"))));
  }

  #[test]
  fn a_signed_off_step_keeps_the_picture_it_showed_when_the_file_is_written_again() {
    let project = Project::new();
    project.write("sagas/signs.toml", TWO_SIGN_OFFS);
    project.saga(&["start", "signs"]);
    let status = project.saga(&["status", "--saga", "signs"]).text;
    let began: u64 = status.lines().find_map(|line| line.strip_prefix("    began ")).and_then(|at| at.parse().ok()).unwrap();
    project.write(".saga/design/frame.png", "approved");
    stamp(&project, ".saga/design/frame.png", std::time::UNIX_EPOCH + std::time::Duration::from_millis(began));
    assert_eq!(project.decide(&project.request("sign-off", ""), "accept").code, 0);
    project.write(".saga/design/frame.png", "exported again");

    let run = project.saga(&["status", "--saga", "signs", "--screens", "1"]);

    let kept = run.text.trim_end();
    assert!(kept.ends_with("/design/frame.png") && kept.contains("/signed/signs/"), "{}", run.text);
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "approved");
  }

  #[test]
  fn a_picture_saga_cannot_keep_warns_and_the_sign_off_still_passes() {
    let project = Project::new();
    project.write("sagas/signs.toml", TWO_SIGN_OFFS);
    project.saga(&["start", "signs"]);
    let status = project.saga(&["status", "--saga", "signs"]).text;
    let began: u64 = status.lines().find_map(|line| line.strip_prefix("    began ")).and_then(|at| at.parse().ok()).unwrap();
    project.write(".saga/screens/first.png", "first");
    stamp(&project, ".saga/screens/first.png", std::time::UNIX_EPOCH + std::time::Duration::from_millis(began));
    let root = std::fs::canonicalize(&project.root).unwrap();
    let folder = project.state_home().join("saga").join(root.strip_prefix("/").unwrap());
    std::fs::write(folder.join("signed"), "in the way").unwrap();

    let run = project.decide(&project.request("sign-off", ""), "accept");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("warning: cannot keep .saga/screens/first.png for its sign-off: "), "{}", run.text);
    let listed = project.saga(&["status", "--saga", "signs", "--screens", "1"]);
    assert_eq!((listed.code, listed.text), (0, String::new()));
  }

  #[test]
  fn a_copy_left_unfinished_is_never_listed_as_a_kept_picture() {
    let project = Project::new();
    project.write("sagas/signs.toml", TWO_SIGN_OFFS);
    project.saga(&["start", "signs"]);
    let status = project.saga(&["status", "--saga", "signs"]).text;
    let began: u64 = status.lines().find_map(|line| line.strip_prefix("    began ")).and_then(|at| at.parse().ok()).unwrap();
    project.write(".saga/screens/first.png", "first");
    stamp(&project, ".saga/screens/first.png", std::time::UNIX_EPOCH + std::time::Duration::from_millis(began));
    assert_eq!(project.decide(&project.request("sign-off", ""), "accept").code, 0);
    let kept = std::path::PathBuf::from(project.saga(&["status", "--saga", "signs", "--screens", "1"]).text.trim_end());
    std::fs::write(kept.with_file_name(".second.png.partial"), "half").unwrap();

    let run = project.saga(&["status", "--saga", "signs", "--screens", "1"]);

    assert_eq!((run.code, run.text), (0, format!("{}\n", kept.display())));
  }

  #[test]
  fn a_hidden_picture_a_sign_off_showed_stays_listed_once_it_passes() {
    let project = Project::new();
    project.write("sagas/signs.toml", TWO_SIGN_OFFS);
    project.saga(&["start", "signs"]);
    let status = project.saga(&["status", "--saga", "signs"]).text;
    let began: u64 = status.lines().find_map(|line| line.strip_prefix("    began ")).and_then(|at| at.parse().ok()).unwrap();
    project.write(".saga/screens/.preview.png", "hidden");
    stamp(&project, ".saga/screens/.preview.png", std::time::UNIX_EPOCH + std::time::Duration::from_millis(began));
    assert_eq!(project.decide(&project.request("sign-off", ""), "accept").code, 0);

    let run = project.saga(&["status", "--saga", "signs", "--screens", "1"]);

    assert!(run.text.trim_end().ends_with("/screens/.preview.png") && run.text.contains("/signed/signs/"), "{}", run.text);
  }

  #[test]
  fn a_sign_off_that_showed_no_picture_lists_none_written_later_with_its_time() {
    let project = Project::new();
    project.write("sagas/signs.toml", TWO_SIGN_OFFS);
    project.saga(&["start", "signs"]);
    let status = project.saga(&["status", "--saga", "signs"]).text;
    let began: u64 = status.lines().find_map(|line| line.strip_prefix("    began ")).and_then(|at| at.parse().ok()).unwrap();
    assert_eq!(project.decide(&project.request("sign-off", ""), "accept").code, 0);
    project.write(".saga/screens/late.png", "late");
    stamp(&project, ".saga/screens/late.png", std::time::UNIX_EPOCH + std::time::Duration::from_millis(began));

    let run = project.saga(&["status", "--saga", "signs", "--screens", "1"]);

    assert_eq!((run.code, run.text), (0, String::new()));
  }

  #[test]
  fn starting_a_saga_again_forgets_the_pictures_its_sign_offs_kept() {
    let project = Project::new();
    project.write("sagas/signs.toml", TWO_SIGN_OFFS);
    project.saga(&["start", "signs"]);
    let status = project.saga(&["status", "--saga", "signs"]).text;
    let began: u64 = status.lines().find_map(|line| line.strip_prefix("    began ")).and_then(|at| at.parse().ok()).unwrap();
    project.write(".saga/screens/first.png", "first");
    stamp(&project, ".saga/screens/first.png", std::time::UNIX_EPOCH + std::time::Duration::from_millis(began));
    assert_eq!(project.decide(&project.request("sign-off", ""), "accept").code, 0);
    let kept = project.saga(&["status", "--saga", "signs", "--screens", "1"]).text;

    project.saga(&["start", "--force", "signs"]);

    assert!(kept.contains("/signed/signs/"), "{}", kept);
    assert!(!std::path::Path::new(kept.trim_end()).exists(), "{}", kept);
  }

  #[test]
  fn screens_of_a_signed_off_step_keep_their_bound_once_an_add_stamps_the_entry_ids() {
    let project = Project::new();
    project.write("sagas/signs.toml", TWO_SIGN_OFFS);
    project.saga(&["start", "signs"]);
    assert_eq!(project.decide(&project.request("sign-off", ""), "accept").code, 0);
    project.write(".saga/screens/after.png", "after");
    stamp(&project, ".saga/screens/after.png", later());

    let added = project.saga(&["add", "--saga", "signs", "--after", "2", "{ goal = \"Sign three\", check = { gate = \"user_review\" } }"]);
    let run = project.saga(&["status", "--saga", "signs", "--screens", "1"]);

    assert_eq!(added.code, 0, "{}", added.text);
    assert!(project.read("sagas/signs.toml").contains("id = \"c1\""));
    assert_eq!((run.code, run.text), (0, String::new()));
  }

  #[test]
  fn screens_of_a_step_whose_chapter_has_not_begun_prints_nothing() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);
    project.write(".saga/screens/a.png", "a");

    let run = project.saga(&["status", "--saga", "two", "--screens", "2"]);

    assert_eq!((run.code, run.text), (0, String::new()));
  }

  #[test]
  fn screens_with_no_screens_folder_prints_nothing() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);

    let run = project.saga(&["status", "--saga", "two", "--screens", "1"]);

    assert_eq!((run.code, run.text), (0, String::new()));
  }

  #[test]
  fn screens_of_a_step_the_saga_does_not_hold_exits_2_naming_it() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);

    let run = project.saga(&["status", "--saga", "two", "--screens", "9"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("two holds no step 9"), "{}", run.text);
  }

  #[test]
  fn screens_without_a_step_number_exits_2_with_the_usage() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);

    let run = project.saga(&["status", "--saga", "two", "--screens", "x"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("usage"), "{}", run.text);
  }

  #[test]
  fn screens_without_a_saga_exits_2_with_the_usage() {
    let project = Project::new();
    project.write("sagas/two.toml", TWO);
    project.saga(&["start", "two"]);

    let run = project.saga(&["status", "--screens", "1"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("usage"), "{}", run.text);
  }
}

mod score_history {
  use super::*;

  fn history(project: &Project) -> Vec<String> {
    let text = project.read(".saga/history/one.log");
    text.lines().map(|line| line.splitn(4, ' ').nth(3).unwrap_or_default().to_string()).collect()
  }

  #[test]
  fn a_failed_check_is_recorded_with_its_reason() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "false" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    let lines = history(&project);
    assert!(lines.iter().any(|line| line.starts_with("Check failed on step 1: ")), "{:?}", lines);
  }

  #[test]
  fn a_passing_check_records_no_failure() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "true" }"#));
    project.saga(&["start", "one"]);

    project.advance(&[]);

    assert!(!history(&project).iter().any(|line| line.starts_with("Check failed")));
  }

  #[test]
  fn a_check_run_records_its_agent_outcome_duration_and_lines() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "echo a; echo b" }"#));
    project.saga(&["start", "one"]);

    project.advance(&[]);

    let lines = history(&project);
    let ended = lines.iter().find_map(|line| line.strip_prefix("Run ended on step 1: ")).unwrap_or_else(|| panic!("{:?}", lines));
    let words: Vec<&str> = ended.split(' ').collect();
    assert_eq!((words[0], words[1], words[2]), ("check", "check", "passed"), "{}", ended);
    assert!(words[3].parse::<u64>().is_ok(), "{}", ended);
    assert_eq!(words[4], "2", "{}", ended);
  }

  #[test]
  fn a_run_whose_log_cannot_open_still_records_its_end() {
    let project = Project::new();
    project.write("sagas/one.toml", &one_step(r#"{ gate = "command_succeed", run = "true" }"#));
    project.saga(&["start", "one"]);
    fs::create_dir_all(project.root.join(".saga/agents/one.log")).unwrap();

    project.advance(&[]);

    let lines = history(&project);
    assert!(lines.iter().any(|line| line.starts_with("Run ended on step 1: check check passed ")), "{:?}", lines);
  }

  #[test]
  fn a_review_run_records_its_outcome() {
    let project = Project::new();
    let reviewer = reviewer_script(&project, "id=$(grep -o 'unlock id: .*' | cut -d' ' -f3); echo looked; echo \"{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"$id\\\"}\"");
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": reviewer } } }).to_string());
    project.write("sagas/one.toml", &one_step(r#"{ gate = "agent_review" }"#));
    project.saga(&["start", "one"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    let lines = history(&project);
    let ended = lines.iter().find_map(|line| line.strip_prefix("Run ended on step 1: reviewer approved ")).unwrap_or_else(|| panic!("{:?}", lines));
    assert!(ended.split(' ').all(|word| word.parse::<u64>().is_ok()), "{}", ended);
  }
}

mod stats {
  use super::*;

  const SAGA: &str =
    "version = 1\nname = \"Scored\"\n\n[[step]]\nlabel = \"Build\"\ngoal = \"Write a file now\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n";

  fn score(project: &Project) -> toml::Table {
    let run = project.saga(&["stats", "--saga", "scored"]);
    assert_eq!(run.code, 0, "{}", run.text);
    let path = run.text.lines().find_map(|line| line.strip_prefix("wrote ")).unwrap_or_else(|| panic!("{}", run.text));
    project.read(path).parse().unwrap()
  }

  fn chapter(table: &toml::Table, k: usize) -> &toml::Table {
    table["chapter"].as_array().unwrap()[k].as_table().unwrap()
  }

  fn number(table: &toml::Table, group: &str, key: &str) -> i64 {
    table[group][key].as_integer().unwrap_or_else(|| panic!("{} {}", group, key))
  }

  #[test]
  fn stats_writes_the_runs_score_file_named_for_its_saga_and_run() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);

    let run = project.saga(&["stats", "--saga", "scored"]);

    let path = format!(".saga/scores/scored-{}.toml", project.saga(&["list"]).text.split_whitespace().last().unwrap());
    assert_eq!(run.text.trim(), format!("wrote {}", path));
    let table: toml::Table = project.read(&path).parse().unwrap();
    assert_eq!(table["run"]["saga"].as_str(), Some("scored"));
    assert_eq!(table["version"].as_integer(), Some(1));
  }

  #[test]
  fn a_failed_check_counts_on_its_step_and_chapter() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    project.advance(&[]);
    project.write("a.txt", "a");
    project.advance(&[]);

    let table = score(&project);

    let build = chapter(&table, 0);
    assert_eq!(number(build, "efficiency", "failed_checks"), 1);
    assert_eq!(build["step"].as_array().unwrap()[0]["failed_checks"].as_integer(), Some(1));
  }

  #[test]
  fn a_step_held_by_its_failures_counts_a_hold() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    for _ in 0..HOLD_AFTER {
      project.advance(&[]);
    }

    let build = chapter(&score(&project), 0).clone();

    assert_eq!(number(&build, "efficiency", "holds"), 1);
  }

  #[test]
  fn a_rejected_review_counts_a_round_and_its_findings_and_no_first_pass() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    project.write("a.txt", "a");
    project.review("reject\n1. one\n2. two");
    project.saga(&["resolve", "1"]);
    project.write(".answer", "approve");
    project.saga(&["resolve", "2"]);

    let build = chapter(&score(&project), 0).clone();

    assert_eq!(number(&build, "efficiency", "rounds"), 1);
    assert_eq!(number(&build, "efficiency", "reviews"), 1);
    assert_eq!(number(&build, "efficiency", "first_pass_reviews"), 0);
    assert_eq!(number(&build, "verbosity", "findings"), 2);
  }

  #[test]
  fn a_review_passed_at_once_counts_a_first_pass() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    project.write("a.txt", "a");
    project.review("approve");

    let build = chapter(&score(&project), 0).clone();

    assert_eq!(number(&build, "efficiency", "first_pass_reviews"), 1);
    assert_eq!(number(&build, "efficiency", "rounds"), 0);
  }

  #[test]
  fn a_reviewers_tokens_count_toward_its_chapter() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    project.write("a.txt", "a");
    project.write(".during", r#"echo '{"tokens": {"new": 10, "cached": 5}}'"#);
    project.review("approve");

    let build = chapter(&score(&project), 0).clone();

    assert_eq!(number(&build, "verbosity", "tokens_new"), 10);
    assert_eq!(number(&build, "verbosity", "tokens_cached"), 5);
  }

  #[test]
  fn goal_words_count_each_steps_goal() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);

    let build = chapter(&score(&project), 0).clone();

    assert_eq!(number(&build, "verbosity", "goal_words"), 6);
  }

  const TWO: &str = "version = 1\nname = \"Scored\"\n\n[[step]]\nsaga = \"one\"\nlabel = \"Build\"\n\n[[step]]\nlabel = \"Check\"\ngoal = \"Write b\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n";

  const ONE: &str = "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write a\"\ncheck = { gate = \"file_exists\", path = \"a.txt\" }\n";

  #[test]
  fn each_chapter_counts_its_own_steps_and_names_its_include() {
    let project = Project::new();
    project.write("chapters/one.toml", ONE);
    project.write("sagas/scored.toml", TWO);
    project.saga(&["start", "scored"]);
    project.write("a.txt", "a");
    project.advance(&[]);
    project.advance(&[]);

    let table = score(&project);

    let (build, check) = (chapter(&table, 0), chapter(&table, 1));
    assert_eq!((build["include"].as_str(), check["include"].as_str()), (Some("one"), Some("")));
    assert_eq!((build["step"].as_array().unwrap().len(), check["step"].as_array().unwrap().len()), (1, 1));
    assert_eq!((number(build, "efficiency", "failed_checks"), number(check, "efficiency", "failed_checks")), (0, 2));
  }

  #[test]
  fn a_kept_run_is_scored_by_its_id_after_another_run_starts() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    let kept = project.saga(&["list"]).text.split_whitespace().last().unwrap().to_string();
    project.advance(&[]);
    project.write("a.txt", "a");
    project.review("approve");
    project.saga(&["drop", "--reason", "done", "scored"]);
    project.saga(&["start", "scored"]);

    let run = project.saga(&["stats", "--saga", "scored", "--run", &kept]);

    assert_eq!(run.code, 0, "{}", run.text);
    let table: toml::Table = project.read(&format!(".saga/scores/scored-{}.toml", kept)).parse().unwrap();
    assert_eq!(table["run"]["run"].as_str(), Some(kept.as_str()));
    assert_eq!(number(chapter(&table, 0), "efficiency", "failed_checks"), 1);
  }

  #[test]
  fn a_kept_run_is_scored_from_its_copied_includes_after_the_live_chapter_changes() {
    let project = Project::new();
    project.write("chapters/one.toml", ONE);
    project.write("sagas/scored.toml", TWO);
    project.saga(&["start", "scored"]);
    let kept = project.saga(&["list"]).text.split_whitespace().last().unwrap().to_string();
    project.drop_yes("scored");
    project.write("chapters/one.toml", &format!("{}\n[[step]]\ngoal = \"Write c\"\ncheck = {{ gate = \"file_exists\", path = \"c.txt\" }}\n", ONE));
    project.write("sagas/scored.toml", SAGA);

    let run = project.saga(&["stats", "--saga", "scored", "--run", &kept]);

    assert_eq!(run.code, 0, "{}", run.text);
    let table: toml::Table = project.read(&format!(".saga/scores/scored-{}.toml", kept)).parse().unwrap();
    let build = chapter(&table, 0);
    assert_eq!((build["include"].as_str(), build["step"].as_array().unwrap().len()), (Some("one"), 1));
  }

  #[test]
  fn a_kept_run_is_scored_after_its_live_chapter_is_deleted() {
    let project = Project::new();
    project.write("chapters/one.toml", ONE);
    project.write("sagas/scored.toml", TWO);
    project.saga(&["start", "scored"]);
    let kept = project.saga(&["list"]).text.split_whitespace().last().unwrap().to_string();
    project.drop_yes("scored");
    project.remove("chapters/one.toml");

    let run = project.saga(&["stats", "--saga", "scored", "--run", &kept]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_chapter_holds_only_the_keys_the_readme_names() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);

    let build = chapter(&score(&project), 0).clone();

    let mut keys: Vec<&str> = build.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["efficiency", "include", "label", "number", "step", "verbosity"]);
  }

  #[test]
  fn a_token_count_of_a_place_its_entry_lacks_is_left_out() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    project.write(".saga/agents/scored.tokens", "@1 99 1 5 5\n");

    let build = chapter(&score(&project), 0).clone();

    assert_eq!(number(&build, "verbosity", "tokens_new"), 0);
  }

  #[test]
  fn a_reviewed_run_scores_its_run_steps_and_declines() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    project.advance(&[]);
    project.write("a.txt", "a");
    project.write(".during", "echo looked; echo again");
    project.review("reject\n1. one\n2. two");
    project.saga(&["resolve", "1"]);
    project.write(".answer", "approve");
    project.saga(&["decline", "2", "settled"]);

    let table = score(&project);

    let run = table["run"].as_table().unwrap();
    assert_eq!((run["steps"].as_integer(), run["chapters_passed"].as_integer(), run["chapters_dropped"].as_integer()), (Some(2), Some(1), Some(0)));
    assert!(run["ended"].as_integer() >= run["started"].as_integer(), "{:?}", run);
    let build = chapter(&table, 0);
    assert_eq!((build["number"].as_integer(), build["label"].as_str()), (Some(1), Some("Build")));
    assert_eq!(number(build, "verbosity", "findings_declined"), 1);
    assert!(number(build, "verbosity", "agent_lines") >= 2, "{:?}", build);
    assert_eq!(build["efficiency"]["dropped"].as_bool(), Some(false));
    let steps = build["step"].as_array().unwrap();
    let gates: Vec<_> = steps.iter().map(|step| step["gate"].as_str().unwrap()).collect();
    assert_eq!(gates, ["file_exists", "agent_review"]);
    assert_eq!((steps[0]["failed_checks"].as_integer(), steps[1]["rounds"].as_integer(), steps[1]["findings"].as_integer()), (Some(1), Some(1), Some(2)));
    let unspent = |step: &toml::Value| step["duration_ms"].as_integer() >= Some(0) && step["tokens_new"].as_integer() == Some(0) && step["tokens_cached"].as_integer() == Some(0);
    assert!(steps.iter().all(unspent));
  }

  #[test]
  fn steps_before_the_first_label_score_as_chapter_0() {
    let project = Project::new();
    let later = "\n[[step]]\nlabel = \"Later\"\ngoal = \"Write b\"\ncheck = { gate = \"file_exists\", path = \"b.txt\" }\n";
    project.write("sagas/scored.toml", &format!("{}{}", SAGA.replace("label = \"Build\"\n", ""), later));
    project.saga(&["start", "scored"]);

    let table = score(&project);

    let numbers: Vec<_> = table["chapter"].as_array().unwrap().iter().map(|chapter| chapter["number"].as_integer().unwrap()).collect();
    assert_eq!(numbers, [0, 1]);
  }

  #[test]
  fn a_goal_reading_held_counts_its_pass_and_no_hold() {
    let project = Project::new();
    project.write("sagas/scored.toml", &SAGA.replace("Review it", "Review it held: twice"));
    project.saga(&["start", "scored"]);
    project.write("a.txt", "a");
    project.review("approve");

    let build = chapter(&score(&project), 0).clone();

    assert_eq!((number(&build, "efficiency", "holds"), number(&build, "efficiency", "first_pass_reviews")), (0, 1));
  }

  #[test]
  fn a_drop_reason_reading_passed_counts_no_passed_chapter() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    project.saga(&["drop", "--chapter", "1", "--reason", "it passed: elsewhere", "scored"]);
    project.decide(&project.drop_request(), "accept");

    let table = score(&project);

    assert_eq!((table["run"]["chapters_passed"].as_integer(), table["run"]["chapters_dropped"].as_integer()), (Some(0), Some(1)));
  }

  #[test]
  fn a_run_not_kept_exits_2_naming_it() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);

    let run = project.saga(&["stats", "--saga", "scored", "--run", "7"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("scored has no kept run 7"), "{}", run.text);
  }

  #[test]
  fn scoring_unchanged_records_again_writes_the_same_file() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);
    project.advance(&[]);
    let once = project.saga(&["stats", "--saga", "scored"]);
    let path = format!(".saga/scores/scored-{}.toml", project.saga(&["list"]).text.split_whitespace().last().unwrap());
    let first = project.read(&path);

    let again = project.saga(&["stats", "--saga", "scored"]);

    assert_eq!((once.code, again.code), (0, 0), "{}{}", once.text, again.text);
    let second = project.read(&path);

    assert_eq!(first, second);
  }

  #[test]
  fn stats_without_a_started_saga_exits_2() {
    let project = Project::new();

    let run = project.saga(&["stats", "--saga", "scored"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn stats_without_saga_exits_2_with_the_usage() {
    let project = Project::new();

    let run = project.saga(&["stats"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("stats --saga <name> [--run <id>]"), "{}", run.text);
  }

  #[test]
  fn stats_with_another_argument_exits_2_with_the_usage() {
    let project = Project::new();
    project.write("sagas/scored.toml", SAGA);
    project.saga(&["start", "scored"]);

    let run = project.saga(&["stats", "--saga", "scored", "extra"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("stats --saga <name> [--run <id>]"), "{}", run.text);
  }

  #[test]
  fn stats_without_a_started_saga_names_the_refusal() {
    let project = Project::new();

    let run = project.saga(&["stats", "--saga", "scored"]);

    assert!(run.text.contains("scored"), "{}", run.text);
  }
}

mod brief_template {
  use super::*;

  const HEAD: &str = "version = 1\nname = \"Briefed\"\n\n[[step]]\ngoal = \"Review the screens\"\ncheck = { gate = \"agent_review\" }\n";

  fn with_brief(brief: &str) -> String {
    format!("{}brief = {}\n", HEAD, toml_string(brief))
  }

  fn toml_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
  }

  // Starts the saga with a reviewer that keeps its brief in `.brief`, and runs one approving review.
  fn reviewed(project: &Project, saga: &str) -> String {
    let reviewer = reviewer_script(project, "tee -a .briefs | tee .brief | sh scripts/review");
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": reviewer } } }).to_string());
    project.write("sagas/briefed.toml", saga);
    project.saga(&["start", "briefed"]);
    project.review("approve");
    project.read(".brief")
  }

  #[test]
  fn a_brief_follows_the_fixed_opening_and_precedes_the_verdict_instruction() {
    let project = Project::new();

    let brief = reviewed(&project, &with_brief("Compare each screenshot with .saga/design/."));

    let opening = brief.find("Number each finding and open it with the path:line it concerns.").unwrap();
    let template = brief.find("Compare each screenshot with .saga/design/.").unwrap();
    let verdict = brief.find("End your reply with one JSON line").unwrap();
    assert!(opening < template && template < verdict, "{}", brief);
  }

  #[test]
  fn a_brief_fills_goal_project_saga_and_step() {
    let project = Project::new();
    let root = fs::canonicalize(&project.root).unwrap();

    let brief = reviewed(&project, &with_brief("{goal} / {project} / {saga} / {step}"));

    let filled = format!("Review the screens / {} / Briefed / 1", root.display());
    assert!(brief.contains(&filled), "{}", brief);
  }

  #[test]
  fn a_brief_fills_each_placeholder_once_leaving_braces_in_its_value() {
    let project = Project::new();
    let saga = with_brief("[{goal}]").replace("goal = \"Review the screens\"", "goal = \"Review {step} again\"");

    let brief = reviewed(&project, &saga);

    assert!(brief.contains("[Review {step} again]"), "{}", brief);
  }

  #[test]
  fn a_brief_with_an_unknown_placeholder_is_refused() {
    let project = Project::new();
    project.write("sagas/briefed.toml", &with_brief("read {files}"));

    let run = project.saga(&["start", "briefed"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("uses {files}, which is not goal, project, saga or step"), "{}", run.text);
  }

  #[test]
  fn a_brief_on_a_command_step_is_refused() {
    let project = Project::new();
    let saga = "version = 1\nname = \"Briefed\"\n\n[[step]]\ngoal = \"Pass\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\nbrief = \"read it\"\n";
    project.write("sagas/briefed.toml", saga);

    let run = project.saga(&["start", "briefed"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("brief is allowed only on an agent_review step"), "{}", run.text);
  }

  #[test]
  fn a_blank_brief_is_refused() {
    let project = Project::new();
    project.write("sagas/briefed.toml", &with_brief("   "));

    let run = project.saga(&["start", "briefed"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("is empty"), "{}", run.text);
  }

  #[test]
  fn a_brief_edited_while_its_review_runs_cancels_it_counting_nothing() {
    let project = Project::new();
    project.write("sagas/briefed.toml", &with_brief("first"));
    project.saga(&["start", "briefed"]);
    project.write(".during", "sed -i 's/brief = \"first\"/brief = \"second\"/' sagas/briefed.toml");

    let run = project.review("approve");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!project.read(".saga/state/briefed.toml").contains("failures"));
    assert!(!project.saga(&["current"]).text.contains("running: "));
  }

  #[test]
  fn an_edited_brief_on_a_passed_step_needs_the_users_accept() {
    let project = Project::new();
    let saga = format!("{}\n[[step]]\ngoal = \"Write it\"\ncheck = {{ gate = \"file_exists\", path = \"done.txt\" }}\n", with_brief("first"));
    reviewed(&project, &saga);
    project.write("sagas/briefed.toml", &saga.replace("brief = \"first\"", "brief = \"second\""));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }
}

mod named_agents {
  use super::*;

  const NAMED: &str = "version = 1\nname = \"Named\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\nagent = \"panel\"\n";

  fn configured(project: &Project, agents: serde_json::Value) {
    project.write("named.sh", "touch .named\nsh scripts/review\n");
    project.write("default.sh", "touch .default\nsh scripts/review\n");
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh default.sh" }, "agents": agents } });
    project.write_config(&config.to_string());
  }

  #[test]
  fn a_step_naming_an_agent_hands_its_review_to_that_agent() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "panel": "sh named.sh" }));
    project.write("sagas/named.toml", NAMED);
    project.saga(&["start", "named"]);

    let run = project.review("approve");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(project.root.join(".named").exists() && !project.root.join(".default").exists());
  }

  #[test]
  fn a_named_list_reviews_as_a_reviewer_list_does() {
    let project = Project::new();
    let approve = "id=$(sed -n 's/^unlock id: //p'); echo \"{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"$id\\\"}\"\n";
    let reject = "id=$(sed -n 's/^unlock id: //p'); echo \"{\\\"verdict\\\": \\\"reject\\\", \\\"id\\\": \\\"$id\\\", \\\"findings\\\": [\\\"src/a.rs:1: one\\\"]}\"\n";
    project.write("scripts/r1", approve);
    project.write("scripts/r2", reject);
    configured(&project, serde_json::json!({ "panel": ["sh scripts/r1", "sh scripts/r2"] }));
    project.write("sagas/named.toml", NAMED);
    project.saga(&["start", "named"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(project.saga(&["current"]).text.contains("finding: 1. [2] src/a.rs:1: one (open)"));
  }

  #[test]
  fn a_build_step_naming_an_agent_hands_its_build_to_that_agent() {
    let project = Project::new();
    project.write("build.sh", "cat > /dev/null\ntouch done.txt\n");
    configured(&project, serde_json::json!({ "local": "sh build.sh" }));
    let saga = "version = 1\nname = \"Named\"\n\n[[step]]\ngoal = \"Build\"\ncheck = { gate = \"agent_build\", run = \"test -f done.txt\" }\nagent = \"local\"\n";
    project.write("sagas/named.toml", saga);
    project.saga(&["start", "named"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn an_edited_named_agent_script_needs_the_users_accept() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "panel": "sh named.sh" }));
    project.write("sagas/named.toml", NAMED);
    project.saga(&["start", "named"]);
    project.write("named.sh", "sh scripts/review\n");

    let run = project.review("approve");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("the saga config changed since saga start"), "{}", run.text);
  }

  #[test]
  fn a_step_naming_an_agent_needs_no_default_reviewer() {
    let project = Project::new();
    project.write("named.sh", "sh scripts/review\n");
    project.write_config(&serde_json::json!({ "saga": { "agents": { "panel": "sh named.sh" } } }).to_string());
    project.write("sagas/named.toml", NAMED);
    project.saga(&["start", "named"]);

    let run = project.review("approve");

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_step_naming_an_unknown_agent_is_refused() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "other": "sh named.sh" }));
    project.write("sagas/named.toml", NAMED);

    let run = project.saga(&["start", "named"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("names agent panel, which saga.agents in the saga config does not name"), "{}", run.text);
  }

  #[test]
  fn an_agent_on_a_command_step_is_refused() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "panel": "sh named.sh" }));
    let saga = "version = 1\nname = \"Named\"\n\n[[step]]\ngoal = \"Pass\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\nagent = \"panel\"\n";
    project.write("sagas/named.toml", saga);

    let run = project.saga(&["start", "named"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("agent is allowed only on an agent_review or agent_build step"), "{}", run.text);
  }

  #[test]
  fn a_build_step_naming_a_list_agent_is_refused() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "panel": ["sh named.sh", "sh default.sh"] }));
    let saga = "version = 1\nname = \"Named\"\n\n[[step]]\ngoal = \"Build\"\ncheck = { gate = \"agent_build\", run = \"true\" }\nagent = \"panel\"\n";
    project.write("sagas/named.toml", saga);

    let run = project.saga(&["start", "named"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("names agent panel, a list, which only an agent_review step takes"), "{}", run.text);
  }

  #[test]
  fn an_agent_name_of_another_form_is_refused() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "Panel": "sh named.sh" }));
    project.write("sagas/named.toml", NAMED);

    let run = project.saga(&["start", "named"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.agents.Panel is not a name of lowercase letters, digits and dashes"), "{}", run.text);
  }

  #[test]
  fn an_empty_agent_list_is_refused() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "panel": [] }));
    project.write("sagas/named.toml", NAMED);

    let run = project.saga(&["start", "named"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.agents.panel must name at least one command"), "{}", run.text);
  }

  #[test]
  fn a_changed_agents_map_needs_the_users_accept() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "panel": "sh named.sh" }));
    project.write("sagas/named.toml", NAMED);
    project.saga(&["start", "named"]);
    project.write("other.sh", "sh scripts/review\n");
    configured(&project, serde_json::json!({ "panel": "sh other.sh" }));

    let run = project.review("approve");

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("the saga config changed since saga start"), "{}", run.text);
  }

  #[test]
  fn an_edited_agent_on_a_passed_steps_fix_needs_the_users_accept() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "panel": "sh named.sh", "other": "sh default.sh" }));
    let fix = "version = 1\nname = \"Fix\"\n\n[[step]]\ngoal = \"Fix it\"\ncheck = { gate = \"agent_build\", run = \"true\" }\nagent = \"panel\"\n";
    project.write("chapters/fix.toml", fix);
    let saga = "version = 1\nname = \"Named\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"fix\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";
    project.write("sagas/named.toml", saga);
    project.saga(&["start", "named"]);
    project.review("approve");
    project.write("chapters/fix.toml", &fix.replace("agent = \"panel\"", "agent = \"other\""));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }

  #[test]
  fn an_edited_agent_on_a_passed_step_needs_the_users_accept() {
    let project = Project::new();
    configured(&project, serde_json::json!({ "panel": "sh named.sh", "other": "sh default.sh" }));
    let saga = format!("{}\n[[step]]\ngoal = \"Write it\"\ncheck = {{ gate = \"file_exists\", path = \"done.txt\" }}\n", NAMED);
    project.write("sagas/named.toml", &saga);
    project.saga(&["start", "named"]);
    project.review("approve");
    project.write("sagas/named.toml", &saga.replace("agent = \"panel\"", "agent = \"other\""));

    let run = project.saga(&["current"]);

    assert_eq!(run.code, 2, "{}", run.text);
  }
}

mod placeholders {
  use super::*;

  const REVIEWED: &str = "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  // A reviewer that notes its first argument in `.arg` and its session folder in `.dir`, then approves.
  const NOTING: &str = "printf '%s' \"$1\" > .arg\nprintf '%s' \"$SAGA_REVIEW_DIR\" > .dir\nid=$(sed -n 's/^unlock id: //p')\necho \"{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"$id\\\"}\"\n";

  fn configured(project: &Project, config: serde_json::Value) -> Run {
    project.write("scripts/r", NOTING);
    project.write_config(&config.to_string());
    project.write("sagas/reviewed.toml", REVIEWED);
    project.saga(&["start", "reviewed"])
  }

  #[test]
  fn a_review_command_gets_its_own_folder_for_review_dir() {
    let project = Project::new();
    assert_eq!(configured(&project, serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r {review_dir}" } } })).code, 0);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(project.read(".arg"), project.read(".dir"));
  }

  #[test]
  fn an_unknown_placeholder_exits_2_naming_the_ones_its_key_takes() {
    let project = Project::new();

    let run = configured(&project, serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r {project}" } } }));

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.review uses {project}, which is not review_dir"), "{}", run.text);
  }

  #[test]
  fn the_run_token_is_never_a_placeholder() {
    let project = Project::new();

    let run = configured(&project, serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r {run_token}" } } }));

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.review uses {run_token}, which is not review_dir"), "{}", run.text);
  }

  #[test]
  fn an_issues_command_takes_no_placeholder() {
    let project = Project::new();
    project.write("scripts/issues", "true\n");

    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r", "issues": "sh scripts/issues {review_dir}" } } });
    let run = configured(&project, config);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.issues uses {review_dir}, which is not nothing"), "{}", run.text);
  }

  #[test]
  fn a_named_agent_takes_either_folder_and_names_its_key() {
    let project = Project::new();

    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r" }, "agents": { "panel": ["sh scripts/r {state}"] } } });
    let run = configured(&project, config);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.agents.panel uses {state}, which is not review_dir or build_dir"), "{}", run.text);
  }

  #[test]
  fn a_placeholder_where_the_script_stands_exits_2() {
    let project = Project::new();

    let run = configured(&project, serde_json::json!({ "saga": { "hooks": { "review": "sh {review_dir}" } } }));

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.review runs {review_dir}, which saga cannot read for the script it runs"), "{}", run.text);
  }

  #[test]
  fn a_review_step_naming_an_agent_that_uses_build_dir_exits_2() {
    let project = Project::new();
    project.write("scripts/r", NOTING);
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r" }, "agents": { "local": "sh scripts/r {build_dir}" } } });
    project.write_config(&config.to_string());
    project.write("sagas/named.toml", "version = 1\nname = \"Named\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\nagent = \"local\"\n");

    let run = project.saga(&["start", "named"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("names agent local, whose command uses {build_dir}, which an agent_review step does not give"), "{}", run.text);
  }

  #[test]
  fn each_reviewer_of_a_list_gets_its_own_folder_for_review_dir() {
    let project = Project::new();
    for k in ["1", "2"] {
      project.write(&format!("scripts/r{}", k), &NOTING.replace(".arg", &format!(".arg-{}", k)).replace(".dir", &format!(".dir-{}", k)));
    }
    let config = serde_json::json!({ "saga": { "hooks": { "review": ["sh scripts/r1 {review_dir}", "sh scripts/r2 {review_dir}"] } } });
    project.write_config(&config.to_string());
    project.write("sagas/reviewed.toml", REVIEWED);
    assert_eq!(project.saga(&["start", "reviewed"]).code, 0);

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    let folders = [project.read(".arg-1"), project.read(".arg-2")];
    assert_eq!(folders, [project.read(".dir-1"), project.read(".dir-2")]);
    assert_ne!(folders[0], folders[1]);
  }

  const BUILT: &str = "version = 1\nname = \"Built\"\n\n[[step]]\ngoal = \"Build it\"\ncheck = { gate = \"agent_build\", run = \"test -f built\" }\n";

  #[test]
  fn a_build_command_gets_its_own_folder_for_build_dir() {
    let project = Project::new();
    project.write("scripts/b", "cat > /dev/null\nprintf '%s' \"$1\" > .arg\nprintf '%s' \"$SAGA_BUILD_DIR\" > .dir\ntouch built\n");
    project.write("scripts/r", NOTING);
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r", "build": "sh scripts/b {build_dir}" } } });
    project.write_config(&config.to_string());
    project.write("sagas/built.toml", BUILT);
    assert_eq!(project.saga(&["start", "built"]).code, 0);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(project.read(".arg"), project.read(".dir"));
  }

  #[test]
  fn a_build_command_takes_only_build_dir() {
    let project = Project::new();
    project.write("scripts/b", "true\n");

    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r", "build": "sh scripts/b {review_dir}" } } });
    let run = configured(&project, config);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.build uses {review_dir}, which is not build_dir"), "{}", run.text);
  }

  #[test]
  fn a_build_step_naming_an_agent_that_uses_review_dir_exits_2() {
    let project = Project::new();
    project.write("scripts/r", NOTING);
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r" }, "agents": { "local": "sh scripts/r {review_dir}" } } });
    project.write_config(&config.to_string());
    project.write("sagas/built.toml", &BUILT.replace("test -f built\" }", "test -f built\" }\nagent = \"local\""));

    let run = project.saga(&["start", "built"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("names agent local, whose command uses {review_dir}, which an agent_build step does not give"), "{}", run.text);
  }

  #[test]
  fn a_folder_holding_spaces_reaches_the_command_as_one_argument() {
    let project = Project::new();
    project.write("scripts/r", NOTING);
    project.write_config(&serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r {review_dir}" } } }).to_string());
    project.write("sagas/reviewed.toml", REVIEWED);
    let spaced = project.root.join("state home");
    let with = |args: &[&str]| Run::from(project.command(args).env("XDG_STATE_HOME", &spaced).output().unwrap());
    let started = with(&["start", "reviewed"]);
    assert_eq!(started.code, 0, "{}", started.text);
    let spaced_requests = requests_under(&spaced.join("saga/unlock"));
    let begin = spaced_requests.iter().find(|request| request.toml.contains("kind = \"begin\"")).expect("a begin request");
    assert_eq!(with(&["decide", &begin.id, "accept", "--key", &begin.key]).code, 0);

    let run = with(&["go"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(project.read(".arg").contains("state home"), "{}", project.read(".arg"));
    assert_eq!(project.read(".arg"), project.read(".dir"));
  }

  #[test]
  fn saga_issues_runs_a_config_whose_reviewer_holds_a_placeholder() {
    let project = Project::new();
    project.write("scripts/issues", "echo '{\"id\": \"a\", \"title\": \"One\", \"status\": \"open\"}'\n");
    let config = serde_json::json!({ "saga": { "hooks": { "review": "sh scripts/r {review_dir}", "issues": "sh scripts/issues" } } });
    assert_eq!(configured(&project, config).code, 0);

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("\"id\": \"a\"") || run.text.contains("\"id\":\"a\""), "{}", run.text);
  }
}

mod config_search {
  use super::*;

  const ONE: &str = "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write the file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  fn global(project: &Project, toml: &str) {
    let strict = if toml.contains("[saga") && !toml.contains("features") {
      format!("{}\n[saga.features]\nconfig_approval = true\n", toml)
    } else {
      String::from(toml)
    };
    project.write("config-home/saga/config.toml", &strict);
  }

  fn here(project: &Project) -> String {
    project.root.canonicalize().unwrap().display().to_string()
  }

  #[test]
  fn the_global_config_reaches_a_project_with_no_config_of_its_own() {
    let project = Project::new();
    project.write("config-home/saga/scripts/review", "#!/bin/sh\n");
    project.remove(".saga/config.toml");
    global(&project, "[saga]\nhooks.review = \"sh scripts/review\"\nfeatures = { builder = false }\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("builder off"), "{}", run.text);
  }

  #[test]
  fn a_tools_config_json_is_read_by_nothing() {
    let project = Project::new();
    project.write("tools.config.json", "{ \"saga\": { \"features\": { \"config_approval\": true } } }");

    let run = project.saga(&["status", "--features"]);

    assert!(run.text.contains("builder on"), "{}", run.text);
  }

  #[test]
  fn nothing_above_the_project_is_read() {
    let project = Project::new();
    project.write("repo/.keep", "");
    let run = Run::from(project.command(&["status", "--features"]).current_dir(project.root.join("repo")).output().unwrap());

    assert!(run.text.contains("builder on"), "{}", run.text);
  }

  #[test]
  fn a_project_table_matching_the_project_overrides_the_global_defaults() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    global(&project, &format!("[saga]\nfeatures = {{ builder = true }}\n\n[project.\"{}\".saga]\nfeatures = {{ builder = false }}\n", here(&project)));

    let run = project.saga(&["status", "--features"]);

    assert!(run.text.contains("builder off"), "{}", run.text);
  }

  #[test]
  fn a_project_table_ending_in_two_stars_matches_every_project_inside_its_folder() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    let parent = project.root.canonicalize().unwrap().parent().unwrap().display().to_string();
    global(&project, &format!("[project.\"{}/**\".saga]\nfeatures = {{ builder = false }}\n", parent));

    let run = project.saga(&["status", "--features"]);

    assert!(run.text.contains("builder off"), "{}", run.text);
  }

  #[test]
  fn the_most_specific_project_table_wins() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    let parent = project.root.canonicalize().unwrap().parent().unwrap().display().to_string();
    let toml = format!("[project.\"{}\".saga]\nfeatures = {{ builder = false }}\n\n[project.\"{}/**\".saga]\nfeatures = {{ builder = true }}\n", here(&project), parent);
    global(&project, &toml);

    let run = project.saga(&["status", "--features"]);

    assert!(run.text.contains("builder off"), "{}", run.text);
  }

  #[test]
  fn a_project_table_for_another_project_changes_nothing() {
    let project = Project::new();
    global(&project, "[project.\"/nowhere/else\".saga]\nfeatures = { builder = false }\n");

    let run = project.saga(&["status", "--features"]);

    assert!(run.text.contains("builder on"), "{}", run.text);
  }

  #[test]
  fn a_global_script_linked_into_the_project_is_refused() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    project.write("scripts/review", "#!/bin/sh\n");
    project.write("config-home/saga/.keep", "");
    std::os::unix::fs::symlink(project.root.join("scripts"), project.root.join("config-home/saga/scripts")).unwrap();
    global(&project, "[saga]\nhooks.review = \"sh scripts/review\"\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("outside the folder of this file"), "{}", run.text);
  }

  #[test]
  fn a_local_command_naming_a_global_script_by_absolute_path_is_refused() {
    let project = Project::new();
    let home = PathBuf::from(format!("{}-config", project.root.display()));
    fs::create_dir_all(home.join("saga/scripts")).unwrap();
    fs::write(home.join("saga/scripts/review"), "#!/bin/sh\n").unwrap();
    let script = home.join("saga/scripts/review");
    project.write(".saga/config.toml", &format!("[saga]\nhooks.review = \"sh {}\"\n", script.display()));

    let run = Run::from(project.command(&["status", "--features"]).env("XDG_CONFIG_HOME", &home).output().unwrap());
    fs::remove_dir_all(&home).unwrap();

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("outside the folder of this file, which saga cannot read for the script it runs"), "{}", run.text);
  }

  #[test]
  fn a_global_command_naming_a_project_script_by_absolute_path_is_refused() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    project.write("scripts/review", "#!/bin/sh\n");
    let script = project.root.join("scripts/review");
    global(&project, &format!("[saga]\nhooks.review = \"sh {}\"\n", script.display()));

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("outside the folder of this file, which saga cannot read for the script it runs"), "{}", run.text);
  }

  #[test]
  fn a_command_naming_its_own_folder_s_script_by_absolute_path_runs_it() {
    let project = Project::new();
    project.write("scripts/review", "#!/bin/sh\n");
    project.write("config-home/saga/scripts/global", "#!/bin/sh\n");
    let local = project.root.canonicalize().unwrap().join("scripts/review");
    let global_script = project.root.join("config-home/saga/scripts/global");
    global(&project, &format!("[saga]\nhooks.issues = \"sh {}\"\n", global_script.display()));
    project.write(".saga/config.toml", &format!("[saga]\nhooks.review = \"sh {}\"\n", local.display()));

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_global_folder_reached_through_a_link_runs_its_own_scripts() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    let shared = PathBuf::from(format!("{}-shared", project.root.display()));
    fs::create_dir_all(shared.join("scripts")).unwrap();
    fs::write(shared.join("scripts/review"), "#!/bin/sh\n").unwrap();
    fs::write(
      shared.join("config.toml"),
      format!("[saga]\nhooks.review = \"sh {}\"\nhooks.issues = \"sh scripts/review\"\n", shared.join("scripts/review").display()),
    )
    .unwrap();
    fs::create_dir_all(project.root.join("config-home")).unwrap();
    std::os::unix::fs::symlink(&shared, project.root.join("config-home/saga")).unwrap();

    let run = project.saga(&["status", "--features"]);
    fs::remove_dir_all(&shared).unwrap();

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn with_no_xdg_config_home_the_global_config_sits_under_home() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    project.write("home/.config/saga/config.toml", "[saga]\nfeatures = { config_approval = true }\n");

    let run = Run::from(project.command(&["status", "--features"]).env_remove("XDG_CONFIG_HOME").env("HOME", project.root.join("home")).output().unwrap());

    assert!(run.text.contains("config_approval on"), "{}", run.text);
  }

  #[test]
  fn a_global_reviewer_list_and_named_agents_run_their_scripts_from_the_global_folder() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    project.write("config-home/saga/scripts/one", "#!/bin/sh\n");
    project.write("config-home/saga/scripts/two", "#!/bin/sh\n");
    global(
      &project,
      "[saga]\nhooks.review = [\"sh scripts/one\", \"sh scripts/two\"]\n\n[saga.agents]\npanel = [\"sh scripts/one\"]\nsolo = \"sh scripts/two\"\n",
    );
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "one"]);
    project.write("config-home/saga/scripts/two", "#!/bin/sh\necho rewritten\n");
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("changed since saga start"), "{}", run.text);
  }

  #[test]
  fn a_project_path_starting_with_a_tilde_names_the_home_folder() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    let root = project.root.canonicalize().unwrap();
    let name = root.file_name().unwrap().to_str().unwrap().to_string();
    global(&project, &format!("[project.\"~/{}\".saga]\nfeatures = {{ config_approval = true }}\n", name));

    let run = Run::from(project.command(&["status", "--features"]).env("HOME", root.parent().unwrap()).output().unwrap());

    assert!(run.text.contains("config_approval on"), "{}", run.text);
  }

  #[test]
  fn the_local_config_overrides_one_setting_and_keeps_the_rest_from_the_global() {
    let project = Project::new();
    project.write("config-home/saga/scripts/review", "#!/bin/sh\n");
    global(&project, "[saga]\nhooks.review = \"sh scripts/review\"\nfeatures = { config_approval = true }\n");
    project.write(".saga/config.toml", "[saga]\nround_cap = 2\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("config_approval on"), "{}", run.text);
  }

  #[test]
  fn a_global_config_that_does_not_parse_exits_2_naming_it() {
    let project = Project::new();
    global(&project, "[saga\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("config-home/saga/config.toml"), "{}", run.text);
  }

  #[test]
  fn a_project_key_that_is_not_an_absolute_or_home_path_exits_2() {
    let project = Project::new();
    global(&project, "[project.\"repo\".saga]\nround_cap = 2\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("project.repo is not an absolute or ~/ path"), "{}", run.text);
  }

  #[test]
  fn a_sound_command_outside_the_global_top_level_exits_2() {
    let project = Project::new();
    project.write(".saga/config.toml", "[saga-window]\nsound_command = [\"paplay\"]\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.sound_command is allowed only in the top-level [saga-window] of"), "{}", run.text);
  }

  #[test]
  fn a_global_sound_command_is_accepted() {
    let project = Project::new();
    global(&project, "[saga-window]\nsound_command = [\"pw-play\", \"-\"]\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn a_global_subpixel_text_is_accepted_and_is_no_feature_flag() {
    let project = Project::new();
    global(&project, "[saga-window]\nsubpixel_text = false\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text.lines().count(), 4, "{}", run.text);
    assert!(!run.text.contains("subpixel_text"), "{}", run.text);
  }

  #[test]
  fn a_subpixel_text_that_is_not_true_or_false_exits_2() {
    let project = Project::new();
    global(&project, "[saga-window]\nsubpixel_text = \"no\"\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("config-home/saga/config.toml"), "{}", run.text);
    assert!(run.text.contains("saga-window.subpixel_text takes true or false"), "{}", run.text);
  }

  #[test]
  fn a_subpixel_text_in_the_project_config_exits_2_naming_the_global_file() {
    let project = Project::new();
    project.write(".saga/config.toml", "[saga-window]\nsubpixel_text = false\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.subpixel_text is allowed only in the top-level [saga-window] of"), "{}", run.text);
    assert!(run.text.contains("config-home/saga/config.toml"), "{}", run.text);
  }

  #[test]
  fn a_subpixel_text_in_a_project_table_exits_2() {
    let project = Project::new();
    global(&project, "[project.\"/\".saga-window]\nsubpixel_text = false\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.subpixel_text is allowed only in the top-level [saga-window] of"), "{}", run.text);
  }

  #[test]
  fn a_global_shortcuts_on_start_is_accepted_and_is_no_feature_flag() {
    let project = Project::new();
    global(&project, "[saga-window]\nshortcuts_on_start = false\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(run.text.lines().count(), 4, "{}", run.text);
    assert!(!run.text.contains("shortcuts_on_start"), "{}", run.text);
  }

  #[test]
  fn a_shortcuts_on_start_that_is_not_true_or_false_exits_2() {
    let project = Project::new();
    global(&project, "[saga-window]\nshortcuts_on_start = \"no\"\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("config-home/saga/config.toml"), "{}", run.text);
    assert!(run.text.contains("saga-window.shortcuts_on_start takes true or false"), "{}", run.text);
  }

  #[test]
  fn a_shortcuts_on_start_in_the_project_config_exits_2_naming_the_global_file() {
    let project = Project::new();
    project.write(".saga/config.toml", "[saga-window]\nshortcuts_on_start = false\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.shortcuts_on_start is allowed only in the top-level [saga-window] of"), "{}", run.text);
    assert!(run.text.contains("config-home/saga/config.toml"), "{}", run.text);
  }

  #[test]
  fn a_shortcuts_on_start_in_a_project_table_exits_2() {
    let project = Project::new();
    global(&project, "[project.\"/\".saga-window]\nshortcuts_on_start = false\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga-window.shortcuts_on_start is allowed only in the top-level [saga-window] of"), "{}", run.text);
  }

  #[test]
  fn a_global_reviewer_runs_its_script_from_the_global_folder() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    project.remove("scripts/review");
    project.write("sagas/review.toml", "version = 1\nname = \"Review\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\n");
    project.write(
      "config-home/saga/scripts/review",
      &format!("#!/bin/sh\nid=$(sed -n 's/^unlock id: //p')\n'{}' unlock \"$id\" approve\n", env!("CARGO_BIN_EXE_saga")),
    );
    global(&project, "[saga]\nhooks.review = \"sh scripts/review\"\n");
    project.saga(&["start", "review"]);

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("complete"), "{}", run.text);
  }

  #[test]
  fn a_global_saga_starts_in_a_project_holding_none() {
    let project = Project::new();
    project.write("config-home/saga/sagas/one.toml", ONE);

    let run = project.saga(&["show", "one"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("Write the file"), "{}", run.text);
  }

  #[test]
  fn a_global_chapter_is_included() {
    let project = Project::new();
    project.write("config-home/saga/chapters/shared.toml", &ONE.replace("name = \"One\"\n", "name = \"Shared\"\n"));
    project.write("sagas/uses.toml", "version = 1\nname = \"Uses\"\n\n[[step]]\nsaga = \"shared\"\n");

    let run = project.saga(&["show", "uses"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("Write the file"), "{}", run.text);
  }

  const USES_SHARED: &str = "version = 1\nname = \"Uses\"\n\n[[step]]\nsaga = \"shared\"\n";

  fn chapter_writing(file: &str) -> String {
    format!("version = 1\nname = \"Shared\"\n\n[[step]]\ngoal = \"Write {}\"\ncheck = {{ gate = \"file_exists\", path = \"{}\" }}\n", file, file)
  }

  #[test]
  fn a_chapter_in_dot_saga_chapters_is_included() {
    let project = Project::new();
    project.write(".saga/chapters/shared.toml", &chapter_writing("local.txt"));
    project.write("sagas/uses.toml", USES_SHARED);

    let run = project.saga(&["show", "uses"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("Write local.txt"), "{}", run.text);
  }

  #[test]
  fn a_dot_saga_chapter_comes_before_a_global_one() {
    let project = Project::new();
    project.write(".saga/chapters/shared.toml", &chapter_writing("local.txt"));
    project.write("config-home/saga/chapters/shared.toml", &chapter_writing("global.txt"));
    project.write("sagas/uses.toml", USES_SHARED);

    let run = project.saga(&["show", "uses"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("Write local.txt") && !run.text.contains("Write global.txt"), "{}", run.text);
  }

  #[test]
  fn a_chapter_in_both_project_folders_exits_2() {
    let project = Project::new();
    project.write("chapters/shared.toml", &chapter_writing("tracked.txt"));
    project.write(".saga/chapters/shared.toml", &chapter_writing("local.txt"));
    project.write("sagas/uses.toml", USES_SHARED);

    let run = project.saga(&["show", "uses"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("shared is in both chapters/ and .saga/chapters/: rename one"), "{}", run.text);
  }

  #[test]
  fn a_chapter_found_nowhere_names_every_folder_looked_in() {
    let project = Project::new();
    project.write("sagas/uses.toml", USES_SHARED);

    let run = project.saga(&["show", "uses"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("no chapter shared: looked in chapters, .saga/chapters, "), "{}", run.text);
    assert!(run.text.contains("config-home/saga/chapters"), "{}", run.text);
  }

  #[test]
  fn an_on_dirty_name_resolves_from_dot_saga_chapters() {
    let project = Project::new();
    project.write(".saga/chapters/shared.toml", &chapter_writing("fixed.txt"));
    project.write(
      "sagas/reviewed.toml",
      "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"shared\"\n",
    );

    let run = project.saga(&["show", "reviewed"]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn an_on_dirty_name_in_both_project_folders_exits_2() {
    let project = Project::new();
    project.write("chapters/shared.toml", &chapter_writing("tracked.txt"));
    project.write(".saga/chapters/shared.toml", &chapter_writing("local.txt"));
    project.write(
      "sagas/reviewed.toml",
      "version = 1\nname = \"Reviewed\"\n\n[[step]]\ngoal = \"Review it\"\ncheck = { gate = \"agent_review\" }\non_dirty = \"shared\"\n",
    );

    let run = project.saga(&["show", "reviewed"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("shared is in both chapters/ and .saga/chapters/: rename one"), "{}", run.text);
  }

  #[test]
  fn a_saga_found_nowhere_names_every_folder_looked_in() {
    let project = Project::new();

    let run = project.saga(&["show", "gone"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("no saga gone: looked in"), "{}", run.text);
    assert!(run.text.contains("config-home/saga/sagas"), "{}", run.text);
  }

  #[test]
  fn start_names_each_config_file_it_read_the_global_first() {
    let project = Project::new();
    project.write("sagas/one.toml", ONE);
    global(&project, "[saga]\nround_cap = 3\n");

    let run = Run::from(project.command(&["start", "one"]).output().unwrap());

    assert_eq!(run.code, 0, "{}", run.text);
    let shown = format!("config: {}\nconfig: {}\n", project.root.join("config-home/saga/config.toml").display(), project.root.join(".saga/config.toml").display());
    assert!(run.text.contains(&shown), "{}", run.text);
  }

  #[test]
  fn the_old_hook_keys_directly_in_saga_are_refused_as_unknown_settings() {
    for key in ["agent_review", "agent_build", "issues"] {
      let project = Project::new();
      project.write(".saga/config.toml", &format!("[saga]\n{} = \"sh scripts/review\"\n", key));

      let run = project.saga(&["status", "--features"]);

      assert_eq!(run.code, 2, "{}", run.text);
      assert!(run.text.contains(&format!("saga.{} is not a saga setting", key)), "{}", run.text);
    }
  }

  #[test]
  fn a_quoted_dotted_hook_key_in_saga_is_refused_as_an_unknown_setting() {
    let project = Project::new();
    project.write(".saga/config.toml", "[saga]\n\"hooks.review\" = \"sh scripts/review\"\n");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.review is not a saga setting"), "{}", run.text);
  }

  #[test]
  fn hooks_that_are_not_a_table_or_name_an_unknown_hook_are_refused() {
    let project = Project::new();
    project.write(".saga/config.toml", "[saga]\nhooks = \"sh scripts/review\"\n");
    let run = project.saga(&["status", "--features"]);
    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks is not a table"), "{}", run.text);

    project.write(".saga/config.toml", "[saga.hooks]\nreview = \"sh scripts/review\"\nlint = \"sh scripts/review\"\n");
    let run = project.saga(&["status", "--features"]);
    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("saga.hooks.lint is not a hook"), "{}", run.text);
  }

  #[test]
  fn a_project_setting_one_hook_keeps_the_global_file_s_other_hooks() {
    let project = Project::new();
    project.write("config-home/saga/scripts/review", "#!/bin/sh\n");
    project.write("config-home/saga/scripts/issues", "echo '{\"id\": \"g\", \"title\": \"Global\", \"status\": \"open\"}'\n");
    global(&project, "[saga.hooks]\nreview = \"sh scripts/review\"\nissues = \"sh scripts/issues\"\nbuild = \"touch global-built\"\n");
    project.write(".saga/config.toml", "[saga.hooks]\nbuild = \"touch built; cat > /dev/null\"\n");
    project.write("sagas/one.toml", "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Build\"\ncheck = { gate = \"agent_build\", run = \"test -f built\" }\n");
    project.saga(&["start", "one"]);

    let init = project.saga(&["init"]);
    let issues = project.saga(&["issues"]);
    let built = project.advance(&[]);

    assert!(init.text.contains("kept the saga config"), "{}", init.text);
    assert!(issues.text.contains("Global"), "{}", issues.text);
    assert_eq!(built.code, 0, "{}", built.text);
    assert!(project.root.join("built").exists() && !project.root.join("global-built").exists());
  }

  #[test]
  fn a_change_to_the_global_reviewer_needs_the_user_accept() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    global(&project, "[saga]\nhooks.review = \"sh scripts/review\"\n");
    project.write("config-home/saga/scripts/review", "#!/bin/sh\n");
    project.write("config-home/saga/scripts/other", "#!/bin/sh\n");
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "one"]);
    global(&project, "[saga]\nhooks.review = \"sh scripts/other\"\n");
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("changed since saga start"), "{}", run.text);
  }

  #[test]
  fn a_global_script_rewritten_in_place_needs_the_user_accept() {
    let project = Project::new();
    project.remove(".saga/config.toml");
    global(&project, "[saga]\nhooks.review = \"sh scripts/review\"\n");
    project.write("config-home/saga/scripts/review", "#!/bin/sh\n");
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "one"]);
    project.write("config-home/saga/scripts/review", "#!/bin/sh\necho rewritten\n");
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("changed since saga start"), "{}", run.text);
  }

  #[test]
  fn a_global_change_the_local_config_shadows_needs_no_accept() {
    let project = Project::new();
    project.write("config-home/saga/scripts/elsewhere", "#!/bin/sh\n");
    project.write("config-home/saga/scripts/moved", "#!/bin/sh\n");
    global(&project, "[saga]\nhooks.review = \"sh scripts/elsewhere\"\n");
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "one"]);
    global(&project, "[saga]\nhooks.review = \"sh scripts/moved\"\n");
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
  }

  #[test]
  fn changing_subpixel_text_mid_run_needs_no_accept() {
    let project = Project::new();
    project.write("config-home/saga/scripts/review", "#!/bin/sh\n");
    global(&project, "[saga]\nhooks.review = \"sh scripts/review\"\n\n[saga-window]\nsubpixel_text = true\n");
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "one"]);
    global(&project, "[saga]\nhooks.review = \"sh scripts/review\"\n\n[saga-window]\nsubpixel_text = false\n");
    project.write("done.txt", "");

    let accept = project.saga(&["accept", "--saga", "one"]);
    let run = project.advance(&[]);

    assert_eq!(accept.code, 0, "{}", accept.text);
    assert!(accept.text.contains("nothing to accept"), "{}", accept.text);
    assert_eq!(run.code, 0, "{}", run.text);
  }
}

mod config_approval {
  use super::*;

  const ONE: &str = "version = 1\nname = \"One\"\n\n[[step]]\ngoal = \"Write the file\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  fn started(project: &Project, json: &str) {
    project.write("other", "true\n");
    project.write_config_as_written(json);
    project.write("sagas/one.toml", ONE);
    project.saga(&["start", "one"]);
  }

  fn accepts(project: &Project) -> usize {
    project.requests().into_iter().filter(|request| request.toml.contains("kind = \"accept\"")).count()
  }

  #[test]
  fn with_approval_off_a_changed_reviewer_is_recorded_at_once_and_asks_nothing() {
    let project = Project::new();
    started(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" } } }");
    project.write_config_as_written("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(accepts(&project), 0);
  }

  #[test]
  fn with_approval_on_a_changed_reviewer_waits_on_the_users_accept() {
    let project = Project::new();
    started(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" }, \"features\": { \"config_approval\": true } } }");
    project.write_config_as_written("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" }, \"features\": { \"config_approval\": true } } }");
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("changed since saga start"), "{}", run.text);
    assert_eq!(accepts(&project), 1);
  }

  #[test]
  fn turning_approval_off_while_a_saga_recorded_it_on_waits_on_the_users_accept() {
    let project = Project::new();
    started(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" }, \"features\": { \"config_approval\": true } } }");
    project.write_config_as_written("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" } } }");
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(accepts(&project), 1);
    assert_eq!(project.decide(&project.accept_request(), "accept").code, 0);
    project.write_config_as_written("{ \"saga\": { \"hooks\": { \"review\": \"sh other\" } } }");
    let run = project.advance(&[]);
    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(accepts(&project), 0);
  }

  #[test]
  fn with_approval_off_a_changed_auto_accept_map_still_waits_on_the_users_accept() {
    let project = Project::new();
    started(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" } } }");
    project.write_config_as_written("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" } }, \"saga-window\": { \"auto_accept\": { \"saga:sign-off\": \"always\" } } }");
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert_eq!(accepts(&project), 1);
  }

  #[test]
  fn with_approval_off_saga_issues_as_the_first_command_after_a_changed_script_runs_it() {
    let project = Project::new();
    project.write("scripts/list", "#!/bin/sh\necho '{\"id\": \"a\", \"title\": \"First\", \"status\": \"open\"}'\n");
    started(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\", \"issues\": \"sh scripts/list\" } } }");
    project.write("scripts/list", "#!/bin/sh\necho '{\"id\": \"a\", \"title\": \"Second\", \"status\": \"open\"}'\n");

    let run = project.saga(&["issues"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("Second"), "{}", run.text);
  }

  #[test]
  fn with_approval_on_an_added_ask_entry_changes_no_pin() {
    let project = Project::new();
    started(&project, "{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" }, \"features\": { \"config_approval\": true } } }");
    project.write_config_as_written("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" }, \"features\": { \"config_approval\": true } }, \"saga-window\": { \"auto_accept\": { \"saga:sign-off\": \"ask\" } } }");
    project.write("done.txt", "");

    let run = project.advance(&[]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert_eq!(accepts(&project), 0);
  }

  #[test]
  fn features_lists_config_approval_off_by_default() {
    let project = Project::new();
    project.write_config_as_written("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" } } }");

    let run = project.saga(&["status", "--features"]);

    assert!(run.text.contains("config_approval off\n"), "{}", run.text);
  }
}

mod longship {
  use super::*;

  fn saga_of(steps: &[(&str, &str)]) -> String {
    let mut text = String::from("version = 1\nname = \"Ship\"\n");
    for (goal, check) in steps {
      text.push_str(&format!("\n[[step]]\ngoal = \"{}\"\ncheck = {}\n", goal, check));
    }
    text
  }

  fn started(steps: &[(&str, &str)]) -> Project {
    let project = Project::new();
    project.write("sagas/ship.toml", &saga_of(steps));
    assert_eq!(project.saga(&["start", "ship"]).code, 0);
    project
  }

  const PASS: &str = r#"{ gate = "command_succeed", run = "exit 0" }"#;
  const NEEDS_OK: &str = r#"{ gate = "command_succeed", run = "test -f ok" }"#;
  const REVIEW: &str = r#"{ gate = "agent_review" }"#;
  const USER: &str = r#"{ gate = "user_review" }"#;

  #[test]
  fn go_runs_every_passing_check_to_completion_and_exits_0() {
    let project = started(&[("First", PASS), ("Second", PASS)]);

    let run = project.saga(&["go"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("passed step 1\npassed step 2\n"), "{}", run.text);
    assert!(run.text.contains("Ship: complete"), "{}", run.text);
  }

  #[test]
  fn go_stops_at_a_failing_check_with_the_stop_message_and_exits_2() {
    let project = started(&[("First", PASS), ("Second", NEEDS_OK)]);

    let run = project.saga(&["go"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("Ship: stopped at step 2 of 2\n"), "{}", run.text);
    assert!(run.text.contains("since your last answer:\n  passed 1. First\n"), "{}", run.text);
    assert!(run.text.contains("stop: check failed: `test -f ok` exited with"), "{}", run.text);
    assert!(run.text.ends_with("next: fix what failed, then run saga retry\n"), "{}", run.text);
  }

  #[test]
  fn go_runs_a_review_and_goes_on_past_its_approval() {
    let project = started(&[("Review it", REVIEW), ("After", PASS)]);

    let run = project.saga(&["go"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("reviewed 1. Review it (approved, 1 rounds)\npassed step 2\n"), "{}", run.text);
  }

  #[test]
  fn go_stops_at_a_rejected_review_with_its_findings() {
    let project = started(&[("Review it", REVIEW), ("After", PASS)]);
    project.write(".answer", "reject\n1. src/a.rs:3: the empty case is wrong");

    let run = project.saga(&["go"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("stop: review rejected (round 1)\n  1. src/a.rs:3: the empty case is wrong\n"), "{}", run.text);
    assert!(run.text.ends_with("next: fix each open finding, then run saga resolve <k> for it\n"), "{}", run.text);
  }

  #[test]
  fn go_reaching_a_user_step_holds_it_and_exits_0() {
    let project = started(&[("First", PASS), ("Sign off", USER)]);

    let run = project.saga(&["go"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("held step 2: by user"), "{}", run.text);
  }

  #[test]
  fn retry_reruns_the_failed_check_and_goes_on() {
    let project = started(&[("Make ok", NEEDS_OK), ("After", PASS)]);
    assert_eq!(project.saga(&["go"]).code, 2);
    project.write("ok", "");

    let run = project.saga(&["retry"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("passed step 1\npassed step 2\n"), "{}", run.text);
    assert!(project.saga(&["current"]).text.starts_with("complete"));
  }

  #[test]
  fn retry_still_failing_counts_and_stops_again() {
    let project = started(&[("Make ok", NEEDS_OK)]);
    assert_eq!(project.saga(&["go"]).code, 2);

    let run = project.saga(&["retry"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("stop: check failed"), "{}", run.text);
  }

  #[test]
  fn retry_with_no_failed_check_exits_2() {
    let project = started(&[("Review it", REVIEW)]);

    let run = project.saga(&["retry"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("step 1 has no failed check to retry"), "{}", run.text);
  }

  #[test]
  fn resolving_the_last_finding_starts_the_next_review() {
    let project = started(&[("Review it", REVIEW), ("After", PASS)]);
    project.write(".answer", "reject\n1. src/a.rs:3: wrong");
    assert_eq!(project.saga(&["go"]).code, 2);
    fs::remove_file(project.root.join(".answer")).unwrap();

    let run = project.saga(&["resolve", "1"]);

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(run.text.contains("resolved finding 1\n"), "{}", run.text);
    assert!(run.text.contains("reviewed 1. Review it (approved, 2 rounds)\npassed step 2\n"), "{}", run.text);
  }

  #[test]
  fn a_command_step_tells_the_agent_to_stop() {
    let project = started(&[("Make ok", NEEDS_OK)]);

    let run = project.saga(&["current"]);

    assert!(run.text.ends_with("next: work toward the goal, then stop\n"), "{}", run.text);
  }

  #[test]
  fn advance_and_wait_are_gone() {
    let project = started(&[("First", PASS)]);

    for command in ["advance", "wait"] {
      let run = project.saga(&[command]);
      assert_eq!(run.code, 2, "{}: {}", command, run.text);
      assert!(run.text.contains("usage"), "{}: {}", command, run.text);
    }
  }

  #[test]
  fn auto_advance_is_no_longer_a_feature() {
    let project = Project::new();
    project.write_config("{ \"saga\": { \"hooks\": { \"review\": \"sh scripts/review\" }, \"features\": { \"auto_advance\": true } } }");

    let run = project.saga(&["status", "--features"]);

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("unknown feature auto_advance"), "{}", run.text);
    assert!(run.text.contains("known: builder, config_approval"), "{}", run.text);
  }

  fn exited(mut child: Child) -> Run {
    for _ in 0..400 {
      if child.try_wait().unwrap().is_some() {
        return Run::from(child.wait_with_output().unwrap());
      }
      std::thread::sleep(std::time::Duration::from_millis(50));
    }
    child.kill().unwrap();
    panic!("saga go --session did not exit");
  }

  fn sleeping(mut child: Child) -> (Child, std::sync::mpsc::Receiver<String>) {
    use std::io::BufRead;
    let stdout = child.stdout.take().unwrap();
    let (send_ready, ready) = std::sync::mpsc::channel();
    let (send_rest, rest) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
      let mut reader = std::io::BufReader::new(stdout);
      let mut seen = String::new();
      let mut line = String::new();
      while reader.read_line(&mut line).unwrap_or(0) > 0 {
        let done = line == "waiting for the user\n";
        seen.push_str(&line);
        line.clear();
        if done {
          let _ = send_ready.send(());
          break;
        }
      }
      let mut tail = String::new();
      let _ = std::io::Read::read_to_string(&mut reader, &mut tail);
      seen.push_str(&tail);
      let _ = send_rest.send(seen);
    });
    assert!(ready.recv_timeout(std::time::Duration::from_secs(20)).is_ok(), "saga go --session never slept");
    (child, rest)
  }

  #[test]
  fn an_accepted_sign_off_alone_leaves_the_next_check_unrun() {
    let project = started(&[("Sign off", USER), ("Make ok", r#"{ gate = "command_succeed", run = "touch began" }"#)]);
    let sign_off = project.request("sign-off", "");

    let run = project.decide(&sign_off, "accept");

    assert_eq!(run.code, 0, "{}", run.text);
    assert!(!project.root.join("began").exists(), "{}", run.text);
  }

  #[test]
  fn a_session_driver_waits_on_a_sign_off_and_drives_on_after_the_press() {
    let project = started(&[("Sign off", USER), ("Make ok", r#"{ gate = "command_succeed", run = "touch began; test -f ok" }"#)]);
    let sign_off = project.request("sign-off", "");
    let (mut child, rest) = sleeping(project.spawn(&["go", "--session", "s1"]));
    assert!(!project.root.join("began").exists());

    project.decide(&sign_off, "accept");
    let mut code = None;
    for _ in 0..400 {
      if let Some(status) = child.try_wait().unwrap() {
        code = status.code();
        break;
      }
      std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if code.is_none() {
      child.kill().unwrap();
    }
    let output = child.wait_with_output().unwrap();
    let text = format!("{}{}", rest.recv_timeout(std::time::Duration::from_secs(10)).unwrap_or_default(), String::from_utf8_lossy(&output.stderr));

    assert_eq!(code, Some(2), "{}", text);
    assert!(project.root.join("began").exists());
    assert!(text.contains("Ship: stopped at step 2 of 2\n"), "{}", text);
    assert!(text.contains("stop: check failed"), "{}", text);
  }

  #[test]
  fn a_session_driver_wakes_once_when_its_own_run_completes_the_saga() {
    let project = started(&[("First", PASS)]);

    let first = exited(project.spawn(&["go", "--session", "s1"]));
    let second = exited(project.spawn(&["go", "--session", "s1"]));

    assert_eq!(first.code, 2, "{}", first.text);
    assert!(first.text.contains("Ship: complete"), "{}", first.text);
    assert_eq!(second.code, 0, "{}", second.text);
  }

  #[test]
  fn a_session_driver_visits_a_saga_with_a_ready_check_beside_one_held() {
    let project = Project::new();
    project.write("sagas/a.toml", &saga_of(&[("Sign off", USER)]));
    project.write("sagas/b.toml", &saga_of(&[("Make ok", NEEDS_OK)]));
    assert_eq!(project.saga(&["start", "a"]).code, 0);
    assert_eq!(project.saga(&["start", "b"]).code, 0);

    let run = exited(project.spawn(&["go", "--session", "s1"]));

    assert_eq!(run.code, 2, "{}", run.text);
    assert!(run.text.contains("stopped at step 1 of 1"), "{}", run.text);
    assert!(run.text.contains("saga retry --saga b"), "{}", run.text);
  }
}

mod session_owned {
  use super::*;

  const WRITE: &str = "version = 1\nname = \"Run\"\n\n[[step]]\ngoal = \"Write it\"\ncheck = { gate = \"file_exists\", path = \"done.txt\" }\n";

  fn written(name: &str) -> Project {
    let project = Project::new();
    project.write(&format!("sagas/{}.toml", name), WRITE);
    project
  }

  #[test]
  fn another_sessions_saga_is_named_with_how_to_claim_it() {
    let project = written("run");
    assert_eq!(project.saga(&["start", "--session", "a", "run"]).code, 0);

    let current = project.saga(&["current", "--session", "b"]);

    assert_eq!(current.code, 0, "{}", current.text);
    assert!(current.text.contains("owned by a: run"), "{}", current.text);
    assert!(current.text.contains("next: saga claim --session b run to take it"), "{}", current.text);
    assert!(!current.text.contains("Write it"), "{}", current.text);
  }

  #[test]
  fn a_sessions_own_saga_prints_its_step() {
    let project = written("run");
    project.saga(&["start", "--session", "a", "run"]);

    let current = project.saga(&["current", "--session", "a"]);

    assert!(current.text.contains("Write it"), "{}", current.text);
    assert!(!current.text.contains("owned by"), "{}", current.text);
  }

  #[test]
  fn an_unowned_saga_prints_for_any_session() {
    let project = written("run");
    project.saga(&["start", "run"]);

    let current = project.saga(&["current", "--session", "b"]);

    assert!(current.text.contains("Write it"), "{}", current.text);
  }

  #[test]
  fn a_claim_moves_a_saga_to_the_claiming_session() {
    let project = written("run");
    project.saga(&["start", "--session", "a", "run"]);

    let claimed = project.saga(&["claim", "--session", "b", "run"]);

    assert_eq!(claimed.code, 0, "{}", claimed.text);
    assert!(claimed.text.contains("claimed run for b"), "{}", claimed.text);
    assert!(project.saga(&["current", "--session", "b"]).text.contains("Write it"));
    assert!(project.saga(&["current", "--session", "a"]).text.contains("owned by b: run"));
  }

  #[test]
  fn a_claim_of_no_started_saga_exits_2() {
    let project = written("run");

    let claimed = project.saga(&["claim", "--session", "b", "run"]);

    assert_eq!(claimed.code, 2, "{}", claimed.text);
    assert!(claimed.text.contains("no saga named run is started"), "{}", claimed.text);
  }

  #[test]
  fn a_session_with_no_saga_started_exits_2() {
    let project = written("run");

    let current = project.saga(&["current", "--session", "b"]);

    assert_eq!(current.code, 2, "{}", current.text);
  }

  #[test]
  fn several_sagas_of_other_sessions_name_the_claim_by_placeholder() {
    let project = written("run");
    project.write("sagas/two.toml", WRITE);
    project.saga(&["start", "--session", "a", "run"]);
    project.saga(&["start", "--session", "c", "two"]);

    let current = project.saga(&["current", "--session", "b"]);

    assert!(current.text.contains("owned by a: run\nowned by c: two\nnext: saga claim --session b <name> to take it"), "{}", current.text);
  }

  #[test]
  fn a_forced_start_with_a_session_owns_the_saga() {
    let project = written("run");
    project.saga(&["start", "--session", "a", "run"]);

    assert_eq!(project.saga(&["start", "--force", "--session", "c", "run"]).code, 0);

    assert!(project.saga(&["current", "--session", "b"]).text.contains("owned by c: run"));
  }

  #[test]
  fn a_session_id_of_other_characters_exits_2() {
    let project = written("run");

    for args in [vec!["start", "--session", "a b", "run"], vec!["current", "--session", "a/b"], vec!["claim", "--session", "", "run"]] {
      let run = project.saga(&args);
      assert_eq!(run.code, 2, "{:?} {}", args, run.text);
      assert!(run.text.contains("--session takes an id of letters, digits and dashes"), "{:?} {}", args, run.text);
    }
  }

  #[test]
  fn a_driver_claims_an_unowned_saga() {
    let project = written("run");
    project.saga(&["start", "run"]);

    let driven = project.saga(&["go", "--session", "a"]);

    assert_eq!(driven.code, 2, "{}", driven.text);
    assert!(project.saga(&["current", "--session", "b"]).text.contains("owned by a: run"));
  }

  #[test]
  fn a_driver_skips_another_sessions_saga() {
    let project = written("run");
    project.write("sagas/mine.toml", &WRITE.replace("name = \"Run\"", "name = \"Mine\""));
    project.saga(&["start", "--session", "a", "run"]);
    project.saga(&["start", "mine"]);

    let driven = project.saga(&["go", "--session", "b"]);

    assert_eq!(driven.code, 2, "{}", driven.text);
    assert!(!driven.text.contains("Run:"), "{}", driven.text);
  }

  #[test]
  fn a_driver_with_only_another_sessions_saga_exits_0_at_once() {
    let project = written("run");
    project.saga(&["start", "--session", "a", "run"]);

    let mut child = project.spawn(&["go", "--session", "b"]);
    let exited = (0..100).find_map(|_| {
      std::thread::sleep(std::time::Duration::from_millis(50));
      child.try_wait().unwrap()
    });
    if exited.is_none() {
      child.kill().unwrap();
      child.wait().unwrap();
    }

    assert_eq!(exited.and_then(|status| status.code()), Some(0));
  }

  #[test]
  fn starting_again_unowned_drops_the_owner() {
    let project = written("run");
    project.saga(&["start", "--session", "a", "run"]);

    project.saga(&["start", "--force", "run"]);

    assert!(project.saga(&["current", "--session", "b"]).text.contains("Write it"));
  }
}

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(root: &Path, args: &[&str]) {
  let ran = Command::new("git")
    .args(args)
    .current_dir(root)
    .env("HOME", root)
    .env("GIT_CONFIG_GLOBAL", "/dev/null")
    .env("GIT_AUTHOR_NAME", "test")
    .env("GIT_AUTHOR_EMAIL", "test@example.com")
    .env("GIT_COMMITTER_NAME", "test")
    .env("GIT_COMMITTER_EMAIL", "test@example.com")
    .status()
    .unwrap();
  assert!(ran.success(), "git {:?}", args);
}

fn executable(path: &Path, text: &str) {
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
  fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

// A repository whose untangle and untangle-replay branches hold one planned commit, with `scripts/check` and
// `scripts/prepare` written to the main tree but never committed, as a project keeps them.
fn untangled(name: &str) -> PathBuf {
  let root = std::env::temp_dir().join(format!("saga-library-{}-{}", name, std::process::id()));
  let _ = fs::remove_dir_all(&root);
  fs::create_dir_all(root.join(".saga")).unwrap();
  git(&root, &["init", "-q", "-b", "main"]);
  git(&root, &["commit", "--allow-empty", "-q", "-m", "start"]);
  git(&root, &["checkout", "-q", "-b", "untangle"]);
  fs::write(root.join("feature.txt"), "done\n").unwrap();
  git(&root, &["add", "feature.txt"]);
  git(&root, &["commit", "-q", "-m", "feature"]);
  git(&root, &["branch", "untangle-replay"]);
  git(&root, &["checkout", "-q", "main"]);
  fs::write(root.join(".saga/untangle.md"), "## 1. Feature\n").unwrap();
  executable(&root.join("scripts/prepare"), "#!/bin/sh\ntouch prepared\n");
  executable(&root.join("scripts/check"), "#!/bin/sh\ntest -f prepared && test -f feature.txt\n");
  root
}

fn replay_check() -> String {
  let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../chapters/untangle-replay.toml");
  let chapter: toml::Value = toml::from_str(&fs::read_to_string(path).unwrap()).unwrap();
  chapter["step"][0]["check"]["run"].as_str().unwrap().to_string()
}

fn runs(root: &Path, command: &str) -> bool {
  Command::new("sh").arg("-c").arg(command).current_dir(root).env("HOME", root).env("GIT_CONFIG_GLOBAL", "/dev/null").status().unwrap().success()
}

#[test]
fn the_replay_check_prepares_each_commit_and_runs_the_main_trees_check() {
  let root = untangled("replay");

  let passed = runs(&root, &replay_check());

  assert!(passed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_replay_check_fails_a_commit_the_projects_check_fails() {
  let root = untangled("failing");
  executable(&root.join("scripts/check"), "#!/bin/sh\nexit 1\n");

  let passed = runs(&root, &replay_check());

  assert!(!passed);
  let _ = fs::remove_dir_all(&root);
}

// A folder holding stub `codex` and `saga` commands and a session folder, for running the library's `scripts/review`.
// The stub codex logs each call to `calls.txt`, refuses to resume while `expired` exists, and otherwise starts thread
// `t-1` and approves, or replies with the file `reply` when it exists; the stub saga passes verify-run, logs any other arguments to `unlocked.txt`, prints two lines and exits with `unlock-exit`.
fn reviewing(name: &str) -> PathBuf {
  let root = std::env::temp_dir().join(format!("saga-review-{}-{}", name, std::process::id()));
  let _ = fs::remove_dir_all(&root);
  fs::create_dir_all(root.join("session")).unwrap();
  let codex = [
    "#!/bin/sh",
    "echo \"$*\" >> \"$STUBS/calls.txt\"",
    "case \"$*\" in *resume*) test -e \"$STUBS/expired\" && exit 1 ;; esac",
    "test -e \"$STUBS/broken\" && exit 3",
    "out=''",
    "while [ $# -gt 0 ]; do [ \"$1\" = -o ] && out=$2; shift; done",
    "cat > /dev/null",
    "if [ -e \"$STUBS/reply\" ]; then cat \"$STUBS/reply\" > \"$out\"; else printf '{\"verdict\": \"approve\", \"id\": \"abc\"}\\n' > \"$out\"; fi",
    "echo '{\"type\":\"thread.started\",\"thread_id\":\"t-1\"}'",
    "echo '{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"reading the diff\"}}'",
    "echo 'thinking about it' >&2",
    "echo '{\"type\":\"item.completed\",\"item\":{\"type\":\"command_execution\",\"command\":\"rg -n\\\\nfoo src\",\"exit_code\":0}}'",
    "echo '{\"type\":\"item.completed\",\"item\":{\"type\":\"command_execution\",\"command\":\"cargo test\",\"exit_code\":101}}'",
    "echo '{\"type\":\"turn.completed\",\"usage\":{\"input_tokens\":9000,\"cached_input_tokens\":8000,\"output_tokens\":300}}'",
  ];
  executable(&root.join("bin/codex"), &codex.join("\n"));
  let saga = [
    "#!/bin/sh",
    "test \"$1\" = verify-run && exit 0",
    "echo \"$*\" >> \"$STUBS/unlocked.txt\"",
    "echo 'passed step 3'",
    "echo 'hint: next'",
    "exit \"$(cat \"$STUBS/unlock-exit\" 2>/dev/null || echo 0)\"",
  ];
  executable(&root.join("bin/saga"), &saga.join("\n"));
  root
}

// Runs the review and returns what it printed on stdout, then stderr, as saga appends both to the agent log,
// checking it exited as the stub saga's unlock did, the code in `unlock-exit` or 0.
fn review_in(root: &Path) -> String {
  let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/review");
  let path = format!("{}:{}", root.join("bin").display(), std::env::var("PATH").unwrap());
  let mut child = Command::new("sh")
    .arg(script)
    .args(["--agent", "codex"])
    .current_dir(root)
    .env("PATH", path)
    .env("STUBS", root)
    .env("SAGA_REVIEW_DIR", root.join("session"))
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped())
    .spawn()
    .unwrap();
  use std::io::Write;
  child.stdin.take().unwrap().write_all(b"Review the work\nunlock id: abc\n").unwrap();
  let output = child.wait_with_output().unwrap();
  let unlocked = fs::read_to_string(root.join("unlock-exit")).map_or(0, |code| code.trim().parse().unwrap());
  assert_eq!(output.status.code(), Some(unlocked));
  format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

fn calls(root: &Path) -> String {
  fs::read_to_string(root.join("calls.txt")).unwrap()
}

#[test]
fn the_first_review_starts_a_session_and_keeps_its_id() {
  let root = reviewing("first");

  review_in(&root);

  assert!(!calls(&root).contains("resume"), "{}", calls(&root));
  assert_eq!(fs::read_to_string(root.join("session/codex.session")).unwrap().trim(), "t-1");
  assert!(!root.join("unlocked.txt").exists());
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_fresh_review_prints_the_reviewer_progress_for_the_agent_log() {
  let root = reviewing("fresh-progress");

  let printed = review_in(&root);

  assert!(printed.contains("reading the diff"), "{}", printed);
  assert!(printed.contains("thinking about it"), "{}", printed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn each_codex_turn_prints_its_tokens_new_then_cached() {
  let root = reviewing("tokens");

  let printed = review_in(&root);

  assert!(printed.lines().any(|line| line == "tokens: 1300 8000"), "{}", printed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_resumed_review_with_no_kept_total_prints_no_tokens() {
  let root = reviewing("untallied");
  fs::write(root.join("session/codex.session"), "t-1\n").unwrap();

  let printed = review_in(&root);

  assert!(!printed.contains("tokens:"), "{}", printed);
  assert!(root.join("session/codex.usage").exists());
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_resumed_review_prints_only_the_tokens_its_turn_added_to_the_thread() {
  let root = reviewing("resumed-tokens");
  fs::write(root.join("session/codex.session"), "t-1\n").unwrap();
  fs::write(root.join("session/codex.usage"), "{\"input_tokens\":5000,\"cached_input_tokens\":4500,\"output_tokens\":100}\n").unwrap();

  let printed = review_in(&root);

  assert!(printed.lines().any(|line| line == "tokens: 700 3500"), "{}", printed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn each_command_codex_ran_prints_exactly_as_reported_one_marked_line_per_line() {
  let root = reviewing("tools");

  let printed = review_in(&root);

  let lines: Vec<&str> = printed.lines().collect();
  let at = lines.iter().position(|line| *line == "tool: rg -n").unwrap_or_else(|| panic!("{}", printed));
  assert_eq!(lines.get(at + 1), Some(&"tool+ foo src"), "{}", printed);
  assert!(!lines.iter().any(|line| line.starts_with("tool exit") && lines.get(at + 2) == Some(line)), "{}", printed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_command_that_exited_non_zero_is_followed_by_its_exit_code() {
  let root = reviewing("tool-exit");

  let printed = review_in(&root);

  let lines: Vec<&str> = printed.lines().collect();
  let at = lines.iter().position(|line| *line == "tool: cargo test").unwrap_or_else(|| panic!("{}", printed));
  assert_eq!(lines.get(at + 1), Some(&"tool exit 101"), "{}", printed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_output_ends_with_the_agents_final_reply_and_the_script_settles_nothing() {
  let root = reviewing("reply");
  fs::write(root.join("reply"), "two problems\n{\"verdict\": \"reject\", \"id\": \"abc\", \"findings\": [\"src/a.rs:1: one\"]}\n").unwrap();

  let printed = review_in(&root);

  let output = printed.lines().rfind(|line| *line != "thinking about it");
  assert_eq!(output, Some("{\"verdict\": \"reject\", \"id\": \"abc\", \"findings\": [\"src/a.rs:1: one\"]}"), "{}", printed);
  assert!(!root.join("unlocked.txt").exists());
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_failed_claude_run_still_ends_the_output_with_its_reply() {
  let root = reviewing("claude-failed");
  executable(&root.join("bin/claude"), "#!/bin/sh\ncat > /dev/null\necho '{\"verdict\": \"approve\", \"id\": \"abc\"}'\nexit 1\n");
  let path = format!("{}:{}", root.join("bin").display(), std::env::var("PATH").unwrap());
  let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/review");
  let mut child = Command::new("sh")
    .arg(script)
    .args(["--agent", "claude"])
    .current_dir(&root)
    .env("PATH", path)
    .env("STUBS", &root)
    .env("SAGA_REVIEW_DIR", root.join("session"))
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .spawn()
    .unwrap();
  use std::io::Write;
  child.stdin.take().unwrap().write_all(b"Review the work\nunlock id: abc\n").unwrap();

  let output = child.wait_with_output().unwrap();

  assert_eq!(String::from_utf8_lossy(&output.stdout), "{\"verdict\": \"approve\", \"id\": \"abc\"}\n");
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn antigravity_reviews_with_read_only_commands_allowed_so_its_first_run_answers() {
  let root = reviewing("agy-allowed");
  let agy = "#!/bin/sh\nfor arg in \"$@\"; do printf '%s\\n' \"$arg\"; done >> \"$STUBS/calls.txt\"\necho '{\"conversation_id\": \"c-1\", \"response\": \"{\\\"verdict\\\": \\\"approve\\\", \\\"id\\\": \\\"abc\\\"}\"}'\n";
  executable(&root.join("bin/agy"), agy);
  let path = format!("{}:{}", root.join("bin").display(), std::env::var("PATH").unwrap());
  let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/review");
  let mut child = Command::new("sh")
    .arg(script)
    .args(["--agent", "agy"])
    .current_dir(&root)
    .env("PATH", path)
    .env("STUBS", &root)
    .env("SAGA_REVIEW_DIR", root.join("session"))
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .spawn()
    .unwrap();
  use std::io::Write;
  child.stdin.take().unwrap().write_all(b"Review the work\nunlock id: abc\n").unwrap();

  let output = child.wait_with_output().unwrap();

  assert!(output.status.success());
  assert_eq!(String::from_utf8_lossy(&output.stdout), "{\"verdict\": \"approve\", \"id\": \"abc\"}\n");
  let args: Vec<String> = calls(&root).lines().map(String::from).collect();
  assert_eq!(args.iter().filter(|arg| arg.as_str() == "-p").count(), 1, "{:?}", args);
  let settings = args.iter().position(|arg| arg == "--settings").map(|at| args[at + 1].clone()).unwrap_or_default();
  let parsed: serde_json::Value = serde_json::from_str(&settings).unwrap_or_default();
  let allowed: Vec<&str> = parsed["permissions"]["allow"].as_array().map(|rules| rules.iter().filter_map(|rule| rule.as_str()).collect()).unwrap_or_default();
  assert!(allowed.contains(&"command(grep)"), "{:?}", args);
  let prompt = args.iter().position(|arg| arg == "-p").map(|at| args[at + 1..].join("\n")).unwrap_or_default();
  assert!(prompt.contains("the working tree's diff against HEAD is below"), "{}", prompt);
  let runs_or_writes = |rule: &&str| ["command(find", "command(rg", "command(git"].iter().any(|start| rule.starts_with(start));
  assert!(!allowed.iter().any(runs_or_writes), "{:?}", allowed);
  assert!(!args.iter().any(|arg| arg == "--dangerously-skip-permissions"), "{:?}", args);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_failed_fresh_review_settles_nothing_so_saga_asks_again() {
  let root = reviewing("broken");
  fs::write(root.join("broken"), "").unwrap();

  review_in(&root);

  assert!(!root.join("unlocked.txt").exists());
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_resumed_review_prints_the_reviewer_progress_for_the_agent_log() {
  let root = reviewing("resumed-progress");
  fs::write(root.join("session/codex.session"), "t-1\n").unwrap();

  let printed = review_in(&root);

  assert!(printed.contains("reading the diff"), "{}", printed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_later_review_resumes_the_kept_session() {
  let root = reviewing("later");
  fs::write(root.join("session/codex.session"), "t-1\n").unwrap();

  review_in(&root);

  assert!(calls(&root).contains("resume t-1"), "{}", calls(&root));
  assert_eq!(calls(&root).lines().count(), 1, "{}", calls(&root));
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_expired_session_starts_a_fresh_one() {
  let root = reviewing("expired");
  fs::write(root.join("session/codex.session"), "old\n").unwrap();
  fs::write(root.join("expired"), "").unwrap();

  review_in(&root);

  let lines: Vec<String> = calls(&root).lines().map(String::from).collect();
  assert!(lines[0].contains("resume old"), "{:?}", lines);
  assert!(!lines[1].contains("resume"), "{:?}", lines);
  assert_eq!(fs::read_to_string(root.join("session/codex.session")).unwrap().trim(), "t-1");
  let _ = fs::remove_dir_all(&root);
}

fn chapter(name: &str) -> toml::Value {
  let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../chapters/{}.toml", name));
  toml::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

// A project whose `scripts/check test` exits as `suite_fails` says, with a checkpoint written before the fix began.
fn proving(name: &str, suite_fails: bool) -> PathBuf {
  let root = std::env::temp_dir().join(format!("saga-prove-{}-{}", name, std::process::id()));
  let _ = fs::remove_dir_all(&root);
  fs::create_dir_all(root.join("crates/app/src")).unwrap();
  fs::write(root.join("crates/app/src/lib.rs"), "pub fn add() {}\n").unwrap();
  fs::write(root.join("checkpoint"), "").unwrap();
  std::thread::sleep(std::time::Duration::from_millis(20));
  let test_exit = if suite_fails { 1 } else { 0 };
  executable(&root.join("scripts/check"), &format!("#!/bin/sh\n[ \"$1\" = lint ] && exit 0\nexit {}\n", test_exit));
  root
}

fn reproduces(root: &Path) -> bool {
  let run = chapter("prove")["step"][0]["check"]["run"].as_str().unwrap().to_string();
  Command::new("sh").arg("-c").arg(run).current_dir(root).env("SAGA_STATE", root.join("checkpoint")).status().unwrap().success()
}

#[test]
fn the_reproduce_step_passes_once_a_test_written_since_the_fix_began_fails() {
  let root = proving("failing", true);
  fs::write(root.join("crates/app/src/lib.rs"), "#[test]\nfn adds() { panic!() }\n").unwrap();

  let passed = reproduces(&root);

  assert!(passed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_reproduce_step_refuses_a_test_written_since_the_fix_began_that_passes() {
  let root = proving("passing", false);
  fs::create_dir_all(root.join("crates/app/tests")).unwrap();
  fs::write(root.join("crates/app/tests/ui.rs"), "#[gpui::test]\nfn shows() {}\n").unwrap();

  let passed = reproduces(&root);

  assert!(!passed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_reproduce_step_passes_a_fix_that_wrote_no_test() {
  let root = proving("style", false);

  let passed = reproduces(&root);

  assert!(passed);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn tdd_s_implementation_review_proves_its_findings_and_its_tests_review_does_not() {
  for name in ["tdd", "tdd-checked"] {
    let steps = chapter(name)["step"].as_array().unwrap().clone();
    let reviewed = steps.iter().filter(|step| step.get("check").and_then(|check| check.get("gate")).and_then(|gate| gate.as_str()) == Some("agent_review"));
    let reviews: Vec<Option<&str>> = reviewed.map(|step| step.get("on_dirty").and_then(|value| value.as_str())).collect();

    assert_eq!(reviews, [None, Some("prove")], "{}", name);
  }
}

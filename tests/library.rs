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
  let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("chapters/untangle-replay.toml");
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
// `t-1` and approves; the stub saga passes verify-run and logs any other arguments to `unlocked.txt`.
fn reviewing(name: &str) -> PathBuf {
  let root = std::env::temp_dir().join(format!("saga-review-{}-{}", name, std::process::id()));
  let _ = fs::remove_dir_all(&root);
  fs::create_dir_all(root.join("session")).unwrap();
  let codex = [
    "#!/bin/sh",
    "echo \"$*\" >> \"$STUBS/calls.txt\"",
    "case \"$*\" in *resume*) test -e \"$STUBS/expired\" && exit 1 ;; esac",
    "out=''",
    "while [ $# -gt 0 ]; do [ \"$1\" = -o ] && out=$2; shift; done",
    "cat > /dev/null",
    "printf 'approve\\n' > \"$out\"",
    "echo '{\"type\":\"thread.started\",\"thread_id\":\"t-1\"}'",
  ];
  executable(&root.join("bin/codex"), &codex.join("\n"));
  executable(&root.join("bin/saga"), "#!/bin/sh\ntest \"$1\" = verify-run && exit 0\necho \"$*\" >> \"$STUBS/unlocked.txt\"\n");
  root
}

fn review_in(root: &Path) {
  let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/review");
  let path = format!("{}:{}", root.join("bin").display(), std::env::var("PATH").unwrap());
  let mut child = Command::new("sh")
    .arg(script)
    .args(["--agent", "codex"])
    .current_dir(root)
    .env("PATH", path)
    .env("STUBS", root)
    .env("SAGA_REVIEW_DIR", root.join("session"))
    .stdin(std::process::Stdio::piped())
    .spawn()
    .unwrap();
  use std::io::Write;
  child.stdin.take().unwrap().write_all(b"Review the work\nunlock id: abc\n").unwrap();
  assert!(child.wait().unwrap().success());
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
  assert_eq!(fs::read_to_string(root.join("unlocked.txt")).unwrap(), "unlock abc approve\n");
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

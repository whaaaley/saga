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

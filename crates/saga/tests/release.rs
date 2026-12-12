use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

// A throwaway repository with two commits and a `gh` stub that records its arguments, under its own HOME.
fn repository(name: &str) -> PathBuf {
  let root = std::env::temp_dir().join(format!("saga-release-test-{}-{}", name, std::process::id()));
  let _ = fs::remove_dir_all(&root);
  fs::create_dir_all(root.join("bin")).unwrap();
  let stub = root.join("bin/gh");
  fs::write(&stub, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/gh-args\"\n").unwrap();
  fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
  for message in ["first", "second"] {
    git(&root, &["commit", "--allow-empty", "-q", "-m", message]);
  }
  root
}

fn git(root: &Path, args: &[&str]) -> String {
  if !root.join(".git").exists() {
    run_git(root, &["init", "-q"]);
  }
  run_git(root, args)
}

fn run_git(root: &Path, args: &[&str]) -> String {
  let output = Command::new("git")
    .args(args)
    .current_dir(root)
    .env("HOME", root)
    .env("GIT_CONFIG_GLOBAL", "/dev/null")
    .env("GIT_AUTHOR_NAME", "test")
    .env("GIT_AUTHOR_EMAIL", "test@example.com")
    .env("GIT_COMMITTER_NAME", "test")
    .env("GIT_COMMITTER_EMAIL", "test@example.com")
    .output()
    .unwrap();
  String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn the_release_tags_the_checked_commit_not_the_newest_one() {
  let root = repository("target");
  let checked = git(&root, &["rev-parse", "HEAD~1"]);
  fs::write(root.join("saga-linux-x86_64.tar.gz"), "archive").unwrap();
  let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ci/create-release.sh");
  let path = format!("{}:{}", root.join("bin").display(), std::env::var("PATH").unwrap_or_default());

  let ran = Command::new("bash")
    .arg(script)
    .current_dir(&root)
    .env("HOME", &root)
    .env("PATH", path)
    .env("GITHUB_RUN_NUMBER", "7")
    .env("GITHUB_SHA", &checked)
    .status()
    .unwrap();

  assert!(ran.success());
  let args = fs::read_to_string(root.join("gh-args")).unwrap();
  assert!(args.contains(&format!("--target\n{}\n", checked)), "{}", args);
  let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_release_publishes_the_archive_sha256_beside_it() {
  let root = repository("digest");
  let head = git(&root, &["rev-parse", "HEAD"]);
  fs::write(root.join("saga-linux-x86_64.tar.gz"), "archive").unwrap();
  let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ci/create-release.sh");
  let path = format!("{}:{}", root.join("bin").display(), std::env::var("PATH").unwrap_or_default());

  let ran = Command::new("bash")
    .arg(script)
    .current_dir(&root)
    .env("HOME", &root)
    .env("PATH", path)
    .env("GITHUB_RUN_NUMBER", "8")
    .env("GITHUB_SHA", &head)
    .status()
    .unwrap();

  assert!(ran.success());
  let args = fs::read_to_string(root.join("gh-args")).unwrap();
  assert!(args.lines().any(|line| line == "saga-linux-x86_64.tar.gz.sha256"), "{}", args);
  let _ = fs::remove_dir_all(&root);
}

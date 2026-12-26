use anyhow::Context;
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

const REPOS: &str = ".saga/repos";

struct Repo {
  path: PathBuf,
  base: Option<String>,
}

pub(crate) fn write(name: &str) -> anyhow::Result<Vec<String>> {
  let folder = Path::new(".saga/review").join(name);
  match fs::remove_dir_all(&folder) {
    Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error).with_context(|| format!("cannot clear {}", folder.display())),
    _ => {}
  }
  let repos = repos()?;
  if repos.is_empty() {
    return Ok(Vec::new());
  }
  fs::create_dir_all(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
  repos.iter().enumerate().map(|(at, repo)| write_one(name, &folder, at + 1, repo)).collect()
}

fn repos() -> anyhow::Result<Vec<Repo>> {
  match fs::read_to_string(REPOS) {
    Ok(text) => {
      let listed = parse(&text);
      if !listed.is_empty() {
        return Ok(listed);
      }
    }
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
    Err(error) => return Err(error).with_context(|| format!("cannot read {}", REPOS)),
  }
  let here = std::env::current_dir().context("cannot find the project folder")?;
  let kept = |folder: &Path| folder.join(".git").is_file() || folder.join(".git/HEAD").exists();
  let inside = here.ancestors().any(kept);
  Ok(inside.then(|| Repo { path: PathBuf::from("."), base: None }).into_iter().collect())
}

pub(crate) fn folders() -> anyhow::Result<Vec<PathBuf>> {
  Ok(repos()?.into_iter().map(|repo| repo.path).collect())
}

pub(crate) fn last_edit(folder: &Path) -> anyhow::Result<Option<SystemTime>> {
  let listed = git(folder, &["ls-files", "--modified", "--others", "--exclude-standard", "-z"], &[], None)?;
  let edited = listed.split(|byte| *byte == 0).filter(|path| !path.is_empty()).map(|path| folder.join(OsStr::from_bytes(path)));
  let moved = folder.join(line(folder, &["rev-parse", "--git-path", "logs/HEAD"])?);
  let times = edited.chain([moved]).filter_map(|path| fs::symlink_metadata(path).ok()?.modified().ok());
  Ok(times.max())
}

/// A line for each commit since `since`, in epoch seconds: when its author made it, who, and its subject.
pub(crate) fn authored(folder: &Path, since: u64) -> anyhow::Result<String> {
  let since = format!("--since=@{}", since);
  let found = git(folder, &["log", "--exclude=refs/stash", "--all", "--no-merges", &since, "--format=%at %ae %s"], &[], None)?;
  Ok(String::from_utf8_lossy(&found).into_owned())
}

fn parse(text: &str) -> Vec<Repo> {
  let lines = text.lines().filter_map(|line| {
    let mut words = line.split_whitespace();
    words.next().map(|path| Repo {
      path: PathBuf::from(path),
      base: words.next().map(String::from),
    })
  });
  lines.collect()
}

fn write_one(name: &str, folder: &Path, at: usize, repo: &Repo) -> anyhow::Result<String> {
  let gathered = gather(repo, &folder.join("index")).with_context(|| format!("cannot read the changes of {}", repo.path.display()))?;
  let root = fs::canonicalize(&repo.path).with_context(|| format!("cannot find {}", repo.path.display()))?;
  let called = root.file_name().map_or_else(|| String::from("root"), |name| name.to_string_lossy().into_owned());
  let file = format!("{}-{}.diff", at, called);
  let path = folder.join(&file);
  fs::write(&path, gathered).with_context(|| format!("cannot write {}", path.display()))?;
  Ok(format!(".saga/review/{}/{}", name, file))
}

fn gather(repo: &Repo, index: &Path) -> anyhow::Result<Vec<u8>> {
  let top = line(&repo.path, &["rev-parse", "--show-toplevel"])?;
  let top = Path::new(&top);
  let born = born(top)?;
  let mut text = format!("# {}\n\n# Files not committed\n", top.display()).into_bytes();
  text.extend(git(top, &["status", "--short", "--untracked-files=all"], &[], None)?);
  text.extend(b"\n# Edits and new files not committed\n");
  text.extend(edits(top, born, index)?);
  let (title, range) = commits(top, born, repo.base.as_deref())?;
  text.extend(format!("\n# {}\n", title).into_bytes());
  if let Some(range) = range {
    let shown = ["log", "--patch", "--cc", "--no-color", "--no-ext-diff", "--no-textconv"];
    let args: Vec<&str> = shown.into_iter().chain(range.iter().map(String::as_str)).chain(["--"]).collect();
    text.extend(git(top, &args, &[], None)?);
  }
  Ok(text)
}

fn edits(top: &Path, born: bool, index: &Path) -> anyhow::Result<Vec<u8>> {
  let index = std::path::absolute(index).context("cannot find the project folder")?;
  let kept = top.join(line(top, &["rev-parse", "--git-path", "index"])?);
  if kept.exists() {
    fs::copy(&kept, &index).with_context(|| format!("cannot copy {}", kept.display()))?;
  }
  let listed = git(top, &["ls-files", "--others", "--exclude-standard", "-z"], &[], None)?;
  let files: Vec<&[u8]> = listed.split(|byte| *byte == 0).filter(|path| !path.is_empty() && !path.ends_with(b"/")).collect();
  if !files.is_empty() {
    let add = ["--literal-pathspecs", "add", "--intent-to-add", "--pathspec-from-file=-", "--pathspec-file-nul"];
    git(top, &add, &files.join(&0), Some(&index))?;
  }
  let since = if born { String::from("HEAD") } else { line(top, &["hash-object", "-t", "tree", "--stdin"])? };
  let shown = git(top, &["diff", "--no-color", "--no-ext-diff", "--no-textconv", &since, "--"], &[], Some(&index))?;
  let _ = fs::remove_file(&index);
  Ok(shown)
}

fn commits(top: &Path, born: bool, base: Option<&str>) -> anyhow::Result<(String, Option<Vec<String>>)> {
  if let Some(base) = base {
    return Ok((format!("Commits since {}", base), Some(vec![format!("{}..HEAD", base)])));
  }
  if !born {
    return Ok((String::from("No commits yet"), None));
  }
  if !line(top, &["for-each-ref", "--count=1", "refs/remotes"])?.is_empty() {
    let range = ["HEAD", "--not", "--remotes"];
    return Ok((String::from("Commits not pushed"), Some(range.map(String::from).to_vec())));
  }
  Ok((format!("Commits left out: this repository has no remote to compare with, and {} names no base commit for it", REPOS), None))
}

fn command(folder: &Path, args: &[&str], index: Option<&Path>) -> Command {
  let mut command = Command::new("git");
  command.args(["--no-optional-locks", "-c", "core.quotePath=false"]).args(args).current_dir(folder);
  command.env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE").env_remove("GIT_PREFIX");
  if let Some(index) = index {
    command.env("GIT_INDEX_FILE", index);
  }
  command
}

fn exit(folder: &Path, args: &[&str]) -> anyhow::Result<Option<i32>> {
  let asked = command(folder, args, None).stdin(Stdio::null()).output().context("cannot run git")?;
  Ok(asked.status.code())
}

fn born(top: &Path) -> anyhow::Result<bool> {
  const MISSING: Option<i32> = Some(2);
  if exit(top, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])? == Some(0) {
    return Ok(true);
  }
  let branch = line(top, &["symbolic-ref", "HEAD"])?;
  match exit(top, &["show-ref", "--exists", &branch])? {
    MISSING => Ok(false),
    _ => anyhow::bail!("git failed: {} names no commit", branch),
  }
}

fn git(folder: &Path, args: &[&str], input: &[u8], index: Option<&Path>) -> anyhow::Result<Vec<u8>> {
  let mut child = command(folder, args, index).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("cannot run git")?;
  let given = child.stdin.take().map(|mut stdin| stdin.write_all(input));
  let ran = child.wait_with_output().context("cannot run git")?;
  if !ran.status.success() {
    let said = String::from_utf8_lossy(&ran.stderr);
    anyhow::bail!("git failed: {}", said.trim().lines().next().unwrap_or("it said nothing"));
  }
  given.transpose().context("cannot give git its input")?;
  Ok(ran.stdout)
}

fn line(folder: &Path, args: &[&str]) -> anyhow::Result<String> {
  let said = git(folder, args, &[], None)?;
  Ok(String::from(String::from_utf8_lossy(&said).trim_end_matches(['\n', '\r'])))
}

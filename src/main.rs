use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::time::{SystemTime, UNIX_EPOCH};

const STATE_FOLDER: &str = ".saga";
const STATES: &str = ".saga/state";
// Where one saga ran before a project could run many, moved under its name by the first command that finds it.
const OLD_STATE: &str = ".saga/state.toml";
const LOCK_FILE: &str = ".saga/lock";
const NO_SAGA: &str = "no saga is started; run `saga start <saga>`";
// Deeper includes than this are refused rather than risking the stack.
const INCLUDE_DEPTH: usize = 64;
// The failing advance that brings a chapter's count to this holds it, so a chapter the agent cannot pass is never looped on.
const HOLD_AFTER: usize = 5;
const USAGE: &str = "usage: saga init | lint <saga> | start [--force] <saga> | current [--saga <name>] | advance [--saga <name>] [--step <n>] | review [--saga <name>] [--step <n>] | unlock <id> approve | unlock <id> reject <findings> | unlock <id> escalate <reason> | status [--saga <name>] [--marks] | resolve [--saga <name>] [--step <n>] <k> | list | drop [--force] [--run <id>] <name> | add [--saga <name>] (--before | --after) <n> '<table>' | move [--saga <name>] <n> (--before | --after) <m> | label [--saga <name>] <n> '<text>' | accept [--saga <name>] [--yes [--run <id>]] | window [<project>...]";
const HELD_NEXT: &str = "next: tell the user these steps wait on them, then stop";
const EDITED: &str = "saga status shows the new order and numbers";
const NO_DODGE: &str = "add or move an entry to get past a failing step";
const ACCEPT_HINT: &str = "accept is the user's sign-off: run saga accept --yes only once the user approves the change in chat";
const SKILL_LINE: &str = "skill: read saga's SKILL.md before acting on this output";
const HAND_OFF: &str = "saga review hands the work to your reviewer, asking it to number each finding and open it with the path:line it concerns; the reviewer answers with its own key, and the step waits until it does";
const NO_KEY_FOLDER: &str = "no folder for unlock keys: set XDG_STATE_HOME";
const IN_CHECK: &str = "a check cannot change a saga";
// The longest a check or a review may run before saga stops it and rejects the attempt.
const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);
const REVIEW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60 * 60);
// How long a reviewer's printed output may stay open after it exits, held by a child it left, before its answer applies.
const OUTPUT_GRACE: std::time::Duration = std::time::Duration::from_secs(1);
const CHECKPOINTS: &str = ".saga/checkpoints";
// The most entries active at once, the second opening only beside a review, so the work stays mostly in order.
const PARALLEL_LIMIT: usize = 2;

// A saga as written, where each chapter is either its own goal and check or another saga to splice in.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SagaFile {
  name: String,
  #[serde(flatten)]
  texts: Texts,
  #[serde(rename = "step")]
  chapter: Vec<ChapterEntry>,
}

// The `next:` lines a saga writes in place of the built-in ones, each for one state of a chapter.
#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
struct Texts {
  next: Option<String>,
  next_review: Option<String>,
  next_dirty: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChapterEntry {
  id: Option<String>,
  label: Option<String>,
  goal: Option<String>,
  check: Option<WrittenCheck>,
  saga: Option<String>,
  on_dirty: Option<String>,
  resolves: Option<String>,
  needs: Option<Vec<String>>,
  #[serde(flatten)]
  texts: Texts,
}

// A saga with every included saga spliced in, which every command reads.
#[derive(PartialEq)]
struct Saga {
  name: String,
  chapter: Vec<Chapter>,
  entries: Vec<Entry>,
}

struct Chapter {
  goal: String,
  check: Check,
  // Only the user records this chapter's verdict, so advance holds it rather than waiting.
  by_user: bool,
  // The fix steps a dirty verdict sends the agent through before the review repeats.
  steps: Vec<Chapter>,
  texts: Texts,
}

// Guidance says how to work a chapter, not what passing it means, so two chapters differing only in it are the same work.
impl PartialEq for Chapter {
  fn eq(&self, other: &Chapter) -> bool {
    self.goal == other.goal && self.check == other.check && self.by_user == other.by_user && self.steps == other.steps
  }
}

// One top-level chapter entry: its id, written or `@<n>` by position, the chapters it spliced in, and
// the label of the group it starts, if it starts one.
#[derive(PartialEq)]
struct Entry {
  id: String,
  first: usize,
  count: usize,
  group: Option<String>,
  // The id of an earlier entry whose held chapters this entry's passing supersedes.
  resolves: Option<String>,
  // The entries this one needs: its written `needs`, or else the entry before it, which a hold never blocks.
  needs: Vec<String>,
  written: bool,
}

// A check as written, its kind naming who opens the gate.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum WrittenCheck {
  Command {
    run: String,
    #[serde(default)]
    expect: Expect,
    output: Option<String>,
  },
  File {
    path: String,
  },
  // Struct variants, so a field such as `output` on an agent or user check is refused like any unknown field.
  Agent {},
  User {},
}

// A check as saga works it, an agent or user gate both a verdict, the user's marked by its step's `by_user`, so the
// fingerprint of a saga written before the gates were renamed stays the same.
#[derive(PartialEq, Clone)]
enum Check {
  Command { run: String, expect: Expect, output: Option<String> },
  File { path: String },
  Verdict {},
}

#[derive(Deserialize, Default, PartialEq, Clone)]
#[serde(rename_all = "lowercase")]
enum Expect {
  #[default]
  Pass,
  Fail,
}

// Plain values come before `passed` and `verdict`, since TOML writes every value of a table before its subtables.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct State {
  saga: String,
  run: u64,
  // Only a state from before ids holds the active chapter's number, read once and never written again.
  #[serde(default, skip_serializing)]
  chapter: Option<usize>,
  #[serde(default)]
  complete: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  entry: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  inner: Option<usize>,
  #[serde(skip_serializing_if = "Option::is_none")]
  worked: Option<String>,
  #[serde(default, skip_serializing_if = "is_zero")]
  failures: usize,
  // The active chapter's rejected reviews that held nothing, so its round is one more.
  #[serde(default, skip_serializing_if = "is_zero")]
  rejected: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  fixing: Option<usize>,
  // The last attempt number given out, so every attempt and every consumed key has its own.
  #[serde(default, skip_serializing_if = "is_zero")]
  attempts: usize,
  // The current work checkpoint's file under .saga/checkpoints, which a check reads as SAGA_STATE.
  #[serde(skip_serializing_if = "Option::is_none")]
  checkpoint: Option<String>,
  #[serde(default)]
  passed: Vec<Passed>,
  #[serde(default)]
  held: Vec<Held>,
  #[serde(default)]
  rounds: Vec<Rounds>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  superseded: Vec<Superseded>,
  // The active chapter's findings from its last rejected review, each open until the worker resolves it.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  findings: Vec<Finding>,
  // Every finished round's findings as they stood, a record that resolve and advance never read.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  kept: Vec<Kept>,
  // The one check or review being decided, which every write to the saga waits out.
  #[serde(skip_serializing_if = "Option::is_none")]
  running: Option<Attempt>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  receipts: Vec<Receipt>,
  // Every other active entry, opened beside a review, each with its own progress and attempt.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  others: Vec<Active>,
  // Attempts no active entry carries: held checks' retries, and any attempt of an entry appended chapters displaced,
  // kept until its opener answers so its waiter gets a cancellation.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  detached: Vec<Attempt>,
  // The active chapter's place among the spliced chapters, worked out by `load`.
  #[serde(skip)]
  at: usize,
}

// An active entry besides the one a command works on, holding what the state's own active fields hold for that one.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Active {
  entry: String,
  inner: usize,
  worked: String,
  #[serde(default, skip_serializing_if = "is_zero")]
  failures: usize,
  #[serde(default, skip_serializing_if = "is_zero")]
  rejected: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  fixing: Option<usize>,
  #[serde(skip_serializing_if = "Option::is_none")]
  checkpoint: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  findings: Vec<Finding>,
  #[serde(skip_serializing_if = "Option::is_none")]
  running: Option<Attempt>,
}

// A top-level entry the agent has worked past, each of its chapters passed or held.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Passed {
  id: String,
  fingerprint: String,
  chapters: usize,
}

// A chapter set aside for the user: its entry, its place in that entry, why, the hash of the user key that opens it,
// and the work fingerprint that key is bound to.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Held {
  id: String,
  inner: usize,
  reason: String,
  #[serde(default)]
  key: String,
  #[serde(default)]
  work: String,
}

// A running process, known by its id, its start time and the boot it started in, so a reused id never matches.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Identity {
  pid: u32,
  start: u64,
  boot: String,
}

// A check or review being decided: what it decides, the hash of the key its opener presents, the work it was
// issued for, and the processes that prove it alive.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Attempt {
  number: usize,
  gate: Gate,
  hash: String,
  entry: String,
  inner: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  fixing: Option<usize>,
  work: String,
  // The fingerprint of every entry of the saga when the attempt was issued, so any edit to the work cancels it.
  whole: String,
  started: u64,
  supervisor: Identity,
  #[serde(skip_serializing_if = "Option::is_none")]
  runner: Option<Identity>,
  // The user key a held check's retry consumed, kept for its receipt.
  #[serde(skip_serializing_if = "Option::is_none")]
  consumed: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Gate {
  Check,
  Review,
  Retry,
}

// What one unlock applied, kept until its waiter reads it, so a repeated unlock replays it rather than applying again.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Receipt {
  number: usize,
  hashes: Vec<String>,
  outcome: String,
  // The exit code of the unlock that applied it, and of the waiting command.
  code: i32,
  waiter: i32,
  // Whether a hold it made has no published key, so its command exits 2 naming the missing folder.
  #[serde(default)]
  keyless: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Finding {
  text: String,
  resolved: bool,
}

// One review round's findings, kept under the chapter its entry and place name.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Kept {
  id: String,
  inner: usize,
  round: usize,
  findings: Vec<Finding>,
}

// A held chapter no longer waiting on the user, since the entry `by` resolved it.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Superseded {
  id: String,
  inner: usize,
  by: String,
}

// A chapter worked past after more than one round: its entry, its place in that entry, and its rounds.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Rounds {
  id: String,
  inner: usize,
  rounds: usize,
}

// Where a saga stands: an active chapter left, only held chapters left, or neither.
#[derive(PartialEq)]
enum Lifecycle {
  InProgress,
  Held,
  Complete,
}

// Every command either finishes with an exit code, or fails with a message and exit 2.
type Outcome = Result<i32, String>;

fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  let words: Vec<&str> = args.iter().map(|arg| arg.as_str()).collect();

  let is_window = matches!(words.as_slice(), ["window", ..]);
  // The window and hooks read list and status, so their refusals stay one line.
  let is_read = matches!(words.as_slice(), ["window", ..] | ["list", ..] | ["status", ..]);
  let outcome = match words.as_slice() {
    ["window", ..] => window(args[1..].to_vec()),
    // Copying the library needs no started saga, so it skips the state migration every other command runs first.
    ["init"] if std::env::var_os("SAGA_CHECK").is_some() => Err(String::from(IN_CHECK)),
    ["init"] => init(),
    ["init", ..] => Err(String::from(USAGE)),
    // Linting reads only the saga file, so it skips the state migration too.
    ["lint", saga] => lint(saga),
    ["lint", ..] => Err(String::from(USAGE)),
    _ => match migrate() {
      Ok(()) => run(words),
      Err(message) => Err(message),
    },
  };

  let code = match outcome {
    Ok(code) => code,
    Err(message) => {
      eprintln!("saga: {}", message);
      if !is_read {
        for line in hint_lines("run saga status to see every started saga and its steps", &[String::from("edit the state under .saga/state to get past a refusal")]) {
          eprintln!("{}", line);
        }
      }
      2
    }
  };
  // Enrolling comes after the command's own output, so its one warning line never interrupts it.
  let found_saga = !is_window && started().is_ok_and(|names| !names.is_empty());
  if found_saga && let Err(problem) = enroll() {
    warn(problem);
  }
  for problem in WARNINGS.lock().map(|warnings| warnings.clone()).unwrap_or_default() {
    eprintln!("warning: {}", problem.replace('\n', " "));
  }
  exit(code);
}

// Problems that cost only a side record, printed as one `warning: ` line each after the command's own output.
static WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn warn(problem: String) {
  if let Ok(mut warnings) = WARNINGS.lock() {
    warnings.push(problem);
  }
}

fn history_path(name: &str) -> String {
  format!("{}/history/{}.log", STATE_FOLDER, name)
}

// Appends the events a command caused to its saga's history, each stamped with the time it is written; a failure warns
// and changes nothing else, since the history only reports what the state already records.
fn record(name: &str, events: &[String]) {
  use std::io::Write;
  let append = || -> std::io::Result<()> {
    fs::create_dir_all(format!("{}/history", STATE_FOLDER))?;
    let mut file = fs::OpenOptions::new().create(true).append(true).open(history_path(name))?;
    let mut lines = String::new();
    for event in events {
      let millis = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis()).unwrap_or_default();
      lines.push_str(&format!("{} {}\n", millis, event.replace('\n', " ")));
    }
    file.write_all(lines.as_bytes())
  };
  if let Err(error) = append() {
    warn(format!("cannot write {}: {}", history_path(name), error));
  }
}

// The pass of one chapter, followed by the completion it brings when no chapter is left.
fn passed_events(number: usize, goal: &str, after: &State) -> Vec<String> {
  let mut events = vec![format!("Step {} passed: {}", number, goal)];
  if lifecycle(after) == Lifecycle::Complete {
    events.push(String::from("Saga complete"));
  }
  events
}

// The per-user list of every project a saga was started in, or none with neither folder set.
fn registry_path() -> Option<PathBuf> {
  let state_home = std::env::var_os("XDG_STATE_HOME").filter(|folder| !folder.is_empty());
  match state_home {
    Some(folder) => Some(PathBuf::from(folder).join("saga/projects")),
    None => std::env::var_os("HOME").filter(|folder| !folder.is_empty()).map(|home| PathBuf::from(home).join(".local/state/saga/projects")),
  }
}

fn listed_projects(bytes: &[u8]) -> Vec<PathBuf> {
  bytes.split(|byte| *byte == 0).filter(|path| !path.is_empty()).map(|path| PathBuf::from(std::ffi::OsStr::from_bytes(path))).collect()
}

// Adds this project to the registry when it is not listed, dropping listed projects whose state folder is gone, and
// replaces the file whole so a reader never sees a half-written list.
fn enroll() -> Result<(), String> {
  let Some(registry) = registry_path() else { return Ok(()) };
  let project = fs::canonicalize(".").map_err(|error| format!("cannot resolve this project: {}", error))?;
  if fs::read(&registry).is_ok_and(|bytes| listed_projects(&bytes).contains(&project)) {
    return Ok(());
  }
  let folder = registry.with_file_name("");
  fs::create_dir_all(&folder).map_err(|error| format!("cannot create {}: {}", folder.display(), error))?;
  let lock_path = registry.with_file_name("projects.lock");
  let opened = fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path);
  let lock = opened.map_err(|error| format!("cannot open {}: {}", lock_path.display(), error))?;
  lock.lock().map_err(|error| format!("cannot lock {}: {}", lock_path.display(), error))?;
  let listed = match fs::read(&registry) {
    Ok(bytes) => listed_projects(&bytes),
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
    Err(error) => return Err(format!("cannot read {}: {}", registry.display(), error)),
  };
  let mut kept: Vec<PathBuf> = listed.into_iter().filter(|listed| listed.join(STATES).is_dir()).collect();
  if !kept.contains(&project) {
    kept.push(project);
  }
  let mut bytes = Vec::new();
  for listed in &kept {
    bytes.extend_from_slice(listed.as_os_str().as_bytes());
    bytes.push(0);
  }
  let temporary = registry.with_file_name(format!("projects.{}.tmp", std::process::id()));
  fs::write(&temporary, bytes).map_err(|error| format!("cannot write {}: {}", temporary.display(), error))?;
  fs::rename(&temporary, &registry).map_err(|error| format!("cannot replace {}: {}", registry.display(), error))
}

fn run(words: Vec<&str>) -> Outcome {
  // `--saga <name>` always follows the command word, so it comes off before the rest is matched.
  let (chosen, words) = match words.as_slice() {
    [_, "--saga", name, ..] => (Some(name.to_string()), [&words[..1], &words[3..]].concat()),
    _ => (None, words),
  };
  let bare = chosen.is_none();
  // A check reads saga but never changes it, so its result stays the check's own.
  let is_write = !matches!(words.as_slice(), ["current"] | ["status", ..] | ["list"]);
  if is_write && std::env::var_os("SAGA_CHECK").is_some() {
    return Err(String::from(IN_CHECK));
  }
  match words.as_slice() {
    ["start", "--force", saga] if bare => start(saga, true),
    ["start", saga] if bare => start(saga, false),
    ["current"] => current(chosen),
    ["advance"] => advance(chosen, None),
    ["advance", "--step", number] => advance(chosen, Some(number)),
    ["review"] => review(chosen, None),
    ["review", "--step", number] => review(chosen, Some(number)),
    ["unlock", id, "approve"] if bare => unlock(id, Answer::Approve),
    ["unlock", id, "reject", text] if bare => unlock(id, Answer::Reject(text.to_string())),
    ["unlock", id, "escalate", text] if bare => unlock(id, Answer::Escalate(text.to_string())),
    ["status"] => status(chosen, false),
    ["status", "--marks"] => status(chosen, true),
    ["list"] if bare => list(),
    ["drop", "--force", name] if bare => drop_saga(name, true, None),
    ["drop", name] if bare => drop_saga(name, false, None),
    ["drop", "--force", "--run", run, name] if bare => drop_saga(name, true, Some(run)),
    ["drop", "--run", run, name] if bare => drop_saga(name, false, Some(run)),
    ["add", side, number, table] => add(chosen, side, number, table),
    ["move", number, side, target] => move_entry(chosen, number, side, target),
    ["label", number, text] => label(chosen, number, text),
    ["resolve", number] => resolve_finding(chosen, None, number),
    ["resolve", "--step", chapter, number] => resolve_finding(chosen, Some(chapter), number),
    ["accept"] => accept(chosen, false, None),
    ["accept", "--yes"] => accept(chosen, true, None),
    ["accept", "--yes", "--run", run] => accept(chosen, true, Some(run)),
    _ => Err(String::from(USAGE)),
  }
}

// Runs the saga-window beside this executable, or else the one on the PATH, and exits as it does.
fn window(projects: Vec<String>) -> Outcome {
  let mut found = Vec::new();
  if let Ok(executable) = std::env::current_exe() {
    found.push(executable.with_file_name("saga-window"));
  }
  found.push(PathBuf::from("saga-window"));
  for program in found {
    if let Ok(status) = Command::new(program).args(&projects).status() {
      return Ok(status.code().unwrap_or(1));
    }
  }
  Err(String::from("saga-window not found; install it with cargo install --path . --features window"))
}

fn start(argument: &str, force: bool) -> Outcome {
  let path = resolve("sagas", argument);
  let name = stem(&path);
  if name.chars().any(|letter| letter.is_whitespace()) {
    return Err(format!("the saga name `{}` holds whitespace; rename {}", name, path));
  }
  let saga = read_saga(&path)?;

  fs::create_dir_all(STATES).map_err(|error| error.to_string())?;
  let _lock = lock()?;
  let replacing = Path::new(&state_path(&name)).exists();
  if replacing && let Ok(old) = read_state(&name) {
    refuse_any(&old)?;
  }
  if !force && replacing {
    let old = read_state(&name)?;
    if old.saga != path {
      return Err(format!("{} was started from {}; drop it or start with --force", name, old.saga));
    }
    // A saga whose file is gone or broken since can no longer reopen it, so its saved flags decide.
    let unfinished = match load(&name) {
      Ok((_, loaded)) => lifecycle(&loaded) != Lifecycle::Complete,
      Err(_) => lifecycle(&old) != Lifecycle::Complete,
    };
    if unfinished {
      return Err(format!("{} is not complete; finish it or start with --force", name));
    }
  }

  let run = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos() as u64;
  let fresh = State {
    saga: path,
    run,
    chapter: None,
    complete: false,
    entry: None,
    inner: None,
    worked: None,
    failures: 0,
    rejected: 0,
    fixing: None,
    attempts: 0,
    checkpoint: None,
    passed: Vec::new(),
    held: Vec::new(),
    rounds: Vec::new(),
    superseded: Vec::new(),
    findings: Vec::new(),
    kept: Vec::new(),
    running: None,
    receipts: Vec::new(),
    others: Vec::new(),
    detached: Vec::new(),
    at: 0,
  };
  let state = place(&saga, fresh, 0, 0);
  fs::write(format!("{}/.gitignore", STATE_FOLDER), "*\n").map_err(|error| error.to_string())?;
  write_state(&name, &state)?;
  // The old run's keys open nothing now, so its key files go with it.
  if replacing {
    retire_keys(&name);
  }
  if replacing {
    record(&name, &[format!("Saga restarted: {}", name)]);
  }

  print_chapter(&saga, &state, &name)?;
  Ok(0)
}

fn current(chosen: Option<String>) -> Outcome {
  if let Some(name) = chosen {
    check_started(&name)?;
    let (saga, state) = load(&name)?;
    print_saga(&saga, &state, &name)?;
    return Ok(0);
  }

  if started()?.is_empty() {
    return Err(String::from(NO_SAGA));
  }
  print_waiting()?;
  Ok(0)
}

// Prints every in-progress saga's chapter, then every held saga's held chapters, or `complete` when neither is left.
fn print_waiting() -> Result<(), String> {
  let mut shown = Vec::new();
  for wanted in [Lifecycle::InProgress, Lifecycle::Held] {
    for name in started()? {
      let (saga, state) = load(&name)?;
      if lifecycle(&state) == wanted {
        shown.push((saga, state, name));
      }
    }
  }
  if shown.is_empty() {
    println!("complete");
  }
  for (index, (saga, state, name)) in shown.iter().enumerate() {
    if index > 0 {
      println!();
    }
    print_saga(saga, state, name)?;
  }
  Ok(())
}

// Prints a saga's active chapter, its held chapters once only they are left, or `complete`.
fn print_saga(saga: &Saga, state: &State, name: &str) -> Result<(), String> {
  match lifecycle(state) {
    Lifecycle::InProgress => {
      for (index, active) in in_file_order(saga, actives(state)).into_iter().enumerate() {
        if index > 0 {
          println!();
        }
        print_chapter(saga, &focus(saga, state.clone(), &active.entry), name)?;
      }
    }
    Lifecycle::Held => print_held(saga, state, name)?,
    Lifecycle::Complete => println!("complete"),
  }
  Ok(())
}

fn print_held(saga: &Saga, state: &State, name: &str) -> Result<(), String> {
  println!("{}: held", saga.name);
  for (index, held) in held_places(saga, state) {
    println!("held: {}. {} ({})", index + 1, saga.chapter[index].goal, held.reason);
  }
  let waits = waiting(saga, state);
  for (place, entry) in saga.entries.iter().enumerate() {
    if is_blocked(state, entry, &waits[place]) {
      println!("blocked: {}. {}{}", entry.first + 1, saga.chapter[entry.first].goal, needs_suffix(&waits[place]));
    }
  }
  print_held_guide(name)
}

fn print_held_guide(name: &str) -> Result<(), String> {
  let hint = "held steps wait on the user's sign-off, given with the window's buttons, which hold the only key";
  print_named(hint_lines(hint, &[]), name)?;
  println!("{}", HELD_NEXT);
  Ok(())
}

// The hint block for where a command leaves a saga.
fn print_after(saga: &Saga, state: &State, name: &str) -> Result<(), String> {
  match lifecycle(state) {
    Lifecycle::InProgress => print_guide(saga, state, name),
    Lifecycle::Held => print_held_guide(name),
    Lifecycle::Complete => {
      print_lines(hint_lines("the saga is complete; saga list shows every started saga and saga drop <name> clears a finished one", &[]));
      Ok(())
    }
  }
}

// The blank line, hint, skill and don't lines that end an output, the next step left for the caller to print last.
fn hint_lines(hint: &str, donts: &[String]) -> Vec<String> {
  let mut lines = vec![String::new(), format!("hint: {}", hint), String::from(SKILL_LINE)];
  lines.extend(donts.iter().map(|dont| format!("don't: {}", dont)));
  lines
}

fn print_lines(lines: Vec<String>) {
  for line in lines {
    println!("{}", line);
  }
}

// Prints lines, naming the saga in every command they give when several sagas are started, so none refuses.
fn print_named(lines: Vec<String>, name: &str) -> Result<(), String> {
  let named = started()?.len() > 1;
  for line in lines {
    println!("{}", if named { with_saga(&line, name) } else { line });
  }
  Ok(())
}

fn advance(chosen: Option<String>, selector: Option<&str>) -> Outcome {
  let guard = lock()?;
  let Some(name) = pick(chosen)? else {
    drop(guard);
    refuse_selector(selector)?;
    print_waiting()?;
    return Ok(0);
  };
  let (saga, loaded) = load(&name)?;
  let state = select(&saga, loaded, selector)?;
  if state.complete {
    print_saga(&saga, &state, &name)?;
    return Ok(0);
  }
  refuse_running(&state)?;

  let open = state.findings.iter().filter(|finding| !finding.resolved).count();
  if state.fixing.is_none() && open > 0 {
    println!("not yet: {} findings open", open);
    print_guide(&saga, &state, &name)?;
    return Ok(1);
  }

  let chapter = &saga.chapter[state.at];
  let number = state.at + 1;
  if state.fixing.is_none() && chapter.by_user {
    let (held, published) = hold(&name, &saga, record_rounds(keep_findings(state)), String::from("by user"));
    let written = write_state(&name, &step(&saga, held))?;
    record(&name, &[format!("Step {} held: {}", number, chapter.goal)]);
    println!("held step {}: by user", number);
    print_saga(&saga, &written, &name)?;
    return if published { Ok(0) } else { Err(String::from(NO_KEY_FOLDER)) };
  }
  if state.fixing.is_none()
    && let Check::Verdict {} = chapter.check
  {
    println!("not yet: run saga review");
    print_guide(&saga, &state, &name)?;
    return Ok(1);
  }

  let working = match state.fixing {
    Some(index) => &chapter.steps[index],
    None => chapter,
  };
  let target = Target {
    entry: state.entry.clone().unwrap_or_default(),
    inner: state.inner.unwrap_or_default(),
    fixing: state.fixing,
    work: state.worked.clone().unwrap_or_default(),
    whole: entry_whole(&saga, &state.entry.clone().unwrap_or_default()),
  };
  let advanced = target.entry.clone();
  let (id, launched, _) = issue(&name, state, Gate::Check, target, &working.check, None)?;
  drop(guard);
  let answer = run_runner(launched, &working.check);

  let guard = lock()?;
  let Unlocked::Applied { receipt, .. } = unlock_key(&guard, &id, answer)? else {
    return Err(String::from("the check's key opened no gate"));
  };
  acknowledge(&name, &receipt)?;
  drop(guard);
  // A check whose work changed while it ran decided nothing, so the advance is refused rather than failed.
  if receipt.code == 2 {
    return Err(receipt.outcome);
  }
  if !receipt.outcome.starts_with("passed ") {
    println!("{}", receipt.outcome);
  }
  // Another entry's unaccepted edit refuses the next command rather than this outcome, which already applied.
  match load(&name) {
    Ok((fresh, after)) if receipt.waiter == 1 => print_guide(&fresh, &focus(&fresh, after, &advanced), &name)?,
    Ok((fresh, after)) => print_saga(&fresh, &after, &name)?,
    Err(problem) => warn(problem),
  }
  if receipt.keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(receipt.waiter)
}

// A rejected review's reason as findings: one per line starting `<k>. `, counting up from 1, or the whole reason as one.
fn split_findings(reason: &str) -> Vec<Finding> {
  let lines: Vec<String> = reason.lines().map(str::trim).filter(|line| !line.is_empty()).map(String::from).collect();
  let mut starts = Vec::new();
  for (index, line) in lines.iter().enumerate() {
    if line.starts_with(&format!("{}. ", starts.len() + 1)) {
      starts.push(index);
    }
  }
  if starts.is_empty() {
    return vec![Finding { text: lines.join(" "), resolved: false }];
  }
  // Each finding runs to the next numbered line, its own lines joined, so every finding stays one line.
  let ends = starts.iter().skip(1).copied().chain(std::iter::once(lines.len()));
  starts
    .iter()
    .zip(ends)
    .enumerate()
    .map(|(number, (start, end))| {
      let joined = lines[*start..end].join(" ");
      let prefix = format!("{}. ", number + 1);
      Finding {
        text: joined.strip_prefix(&prefix).unwrap_or(&joined).to_string(),
        resolved: false,
      }
    })
    .collect()
}

// Saves the active chapter's round count once it took more than one round, before the chapter unlocks.
fn record_rounds(state: State) -> State {
  if state.rejected == 0 {
    return state;
  }
  let record = Rounds {
    id: state.entry.clone().unwrap_or_default(),
    inner: state.inner.unwrap_or_default(),
    rounds: state.rejected + 1,
  };
  let rounds = state.rounds.iter().cloned().chain(std::iter::once(record)).collect();
  State { rounds, ..state }
}

// Moves the live findings into the kept rounds under the active chapter, numbered by the round that found them.
fn keep_findings(state: State) -> State {
  if state.findings.is_empty() {
    return state;
  }
  let round = Kept {
    id: state.entry.clone().unwrap_or_default(),
    inner: state.inner.unwrap_or_default(),
    round: state.rejected,
    findings: state.findings.clone(),
  };
  let kept = state.kept.iter().cloned().chain(std::iter::once(round)).collect();
  State { kept, findings: Vec::new(), ..state }
}

// Sets the active chapter aside for the user under a fresh user key, published before the state that names it, so
// advance moves past it rather than looping on it; the flag says whether the key reached the user's folder.
fn hold(name: &str, saga: &Saga, state: State, reason: String) -> (State, bool) {
  let id = state.entry.clone().unwrap_or_default();
  let inner = state.inner.unwrap_or_default();
  let work = saga.entries.iter().position(|entry| entry.id == id).map(|entry| fingerprint(saga, entry, inner + 1)).unwrap_or_default();
  let mut held = Held { id, inner, reason, key: String::new(), work };
  let published = publish_key(name, saga, &mut held);
  let all = state.held.iter().cloned().chain(std::iter::once(held)).collect();
  (State { held: all, ..state }, published)
}

// The answer an opener presents with a gate's key.
enum Answer {
  Approve,
  Reject(String),
  Escalate(String),
}

// What presenting a key did: applied an outcome, replayed one a receipt kept, or consumed a held check's user key and
// started its retry, whose own key the caller presents once the check returns.
enum Unlocked {
  Applied { name: String, receipt: Receipt },
  Replayed { name: String, receipt: Receipt },
  Retry { name: String, id: String, launched: Launched, check: Check },
}

// The chapter or fix step an attempt decides, and the work fingerprint it was issued for.
struct Target {
  entry: String,
  inner: usize,
  fixing: Option<usize>,
  work: String,
  whole: String,
}

// A check's runner, started blocked so nothing runs before the attempt that owns it is written.
enum Launched {
  Command { child: std::process::Child },
  File,
}

// Starts the check's runner blocked, then writes the attempt that owns it in one state write, returning the
// attempt's key, which only the caller holds.
fn issue(name: &str, state: State, gate: Gate, target: Target, check: &Check, consumed: Option<String>) -> Result<(String, Launched, State), String> {
  let state = with_checkpoint(name, state)?;
  let checkpoint = state.checkpoint.clone().unwrap_or_default();
  let id = fresh_id()?;
  let launched = launch(check, &checkpoint)?;
  let runner = match &launched {
    Launched::Command { child } => identity(child.id()),
    Launched::File => None,
  };
  let number = state.attempts + 1;
  let attempt = Attempt {
    number,
    gate,
    hash: hash_key(&id),
    entry: target.entry,
    inner: target.inner,
    fixing: target.fixing,
    work: target.work,
    whole: target.whole,
    started: now_millis(),
    supervisor: own_identity()?,
    runner,
    consumed,
  };
  let issued = match gate {
    Gate::Retry => {
      let mut detached = state.detached.clone();
      detached.push(attempt);
      State { attempts: number, detached, ..state }
    }
    Gate::Check | Gate::Review => State {
      attempts: number,
      running: Some(attempt),
      ..state
    },
  };
  let written = write_state(name, &issued)?;
  Ok((id, launched, written))
}

// A command check's runner: a shell leading its own process group that waits for one line before it runs the check,
// with SAGA_CHECK set so the check cannot change a saga, and SAGA_STATE naming the work checkpoint.
fn launch(check: &Check, checkpoint: &str) -> Result<Launched, String> {
  use std::os::unix::process::CommandExt;
  let Check::Command { run, output, .. } = check else { return Ok(Launched::File) };
  let mut command = Command::new("sh");
  command.args(["-c", "read _released; exec sh -c \"$1\" < /dev/null", "sh", run]).process_group(0).stdin(Stdio::piped());
  command.env("SAGA_CHECK", "1").env("SAGA_STATE", checkpoint);
  if output.is_some() {
    command.stdout(Stdio::piped());
  }
  let child = command.spawn().map_err(|error| format!("could not start the runner for `{}`: {}", run, error))?;
  Ok(Launched::Command { child })
}

// Releases a check's runner and waits for it within CHECK_TIMEOUT, then answers its key with the result: approve on
// the result the check expects, reject with the reason otherwise, and `check timed out` on a stopped check.
fn run_runner(launched: Launched, check: &Check) -> Answer {
  use std::io::{Read, Write};
  let (Launched::Command { mut child }, Check::Command { run, expect, output }) = (launched, check) else {
    return match check {
      Check::File { path } if Path::new(path).is_file() => Answer::Approve,
      Check::File { path } => Answer::Reject(format!("{} is not a file", path)),
      _ => Answer::Reject(String::from("this step has no check saga runs")),
    };
  };
  if let Some(mut released) = child.stdin.take() {
    let _ = released.write_all(b"\n");
  }
  let reader = child.stdout.take().map(|mut printed| {
    std::thread::spawn(move || {
      let mut bytes = Vec::new();
      printed.read_to_end(&mut bytes).map(|_| bytes)
    })
  });
  let started = now_millis();
  let status = loop {
    // The check is over once its command exits, so processes it left behind in its group, which would hold its output
    // open, are stopped while the unreaped runner still holds the group's id, and only then is the runner reaped.
    if exited_unreaped(child.id()) {
      stop_group(child.id());
      match child.wait() {
        Ok(status) => break Some(status),
        Err(error) => return Answer::Reject(format!("could not wait for `{}`: {}", run, error)),
      }
    }
    if past_deadline(started, now_millis(), CHECK_TIMEOUT) {
      stop_group(child.id());
      let _ = child.wait();
      break None;
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
  };
  let printed = match reader.map(|handle| handle.join()) {
    None => None,
    Some(Ok(Ok(bytes))) => Some(bytes),
    Some(_) => return Answer::Reject(format!("could not read the output of `{}`", run)),
  };
  let Some(status) = status else { return Answer::Reject(String::from("check timed out")) };
  let met = check_met(Some(status.success()), expect);
  let exited = format!("`{}` exited with {}, expected {}", run, status, describe_expect(expect));
  let (Some(wanted), Some(printed)) = (output, printed) else {
    return if met { Answer::Approve } else { Answer::Reject(exited) };
  };
  let actual = String::from_utf8_lossy(&printed);
  let actual = actual.trim_end();
  let compared = format!("expected output {}, got {}", wanted, actual);
  if !met {
    return Answer::Reject(format!("{}\n{}", exited, compared));
  }
  if actual == wanted { Answer::Approve } else { Answer::Reject(format!("`{}` printed other output\n{}", run, compared)) }
}

// Whether a check's exit meets its expect, where a check that never exited, as one timed out, never does.
fn check_met(success: Option<bool>, expect: &Expect) -> bool {
  match (success, expect) {
    (None, _) => false,
    (Some(passed), Expect::Pass) => passed,
    (Some(passed), Expect::Fail) => !passed,
  }
}

fn past_deadline(started: u64, now: u64, limit: std::time::Duration) -> bool {
  now.saturating_sub(started) >= limit.as_millis() as u64
}

// The one unlock function every gate goes through, under the lock its caller holds: it finds the pending attempt or
// held chapter whose key hashes to the id's, applies its gate's outcome and leaves a receipt in one state write, or
// replays the receipt an earlier unlock with that key left.
fn unlock_key(_guard: &fs::File, id: &str, answer: Answer) -> Result<Unlocked, String> {
  let hash = hash_key(id);
  for name in started()? {
    let Ok(stored) = read_state(&name) else { continue };
    if let Some(attempt) = all_attempts(&stored).into_iter().find(|attempt| attempt.hash == hash) {
      let receipt = settle_attempt(&name, stored, attempt, answer)?;
      return Ok(Unlocked::Applied { name, receipt });
    }
    if stored.held.iter().any(|held| !held.key.is_empty() && held.key == hash) {
      return open_hold(&name, stored, hash, answer);
    }
    if let Some(receipt) = stored.receipts.iter().find(|receipt| receipt.hashes.contains(&hash)) {
      return Ok(Unlocked::Replayed { name, receipt: receipt.clone() });
    }
  }
  Err(String::from("no gate waits on that key"))
}

// Applies an answer to the running attempt, or cancels it when the work it was issued for changed meanwhile.
fn settle_attempt(name: &str, stored: State, attempt: Attempt, answer: Answer) -> Result<Receipt, String> {
  let mut hashes = vec![attempt.hash.clone()];
  hashes.extend(attempt.consumed.clone());
  let cleared = without_attempt(stored.clone(), &attempt.hash);
  let read = read_saga(&stored.saga);
  let standing = read.as_ref().ok().and_then(|saga| {
    let entry = saga.entries.iter().position(|found| found.id == attempt.entry)?;
    (attempt.inner < saga.entries[entry].count).then_some(entry)
  });
  let unchanged = matches!((&read, standing), (Ok(saga), Some(entry)) if fingerprint(saga, entry, attempt.inner + 1) == attempt.work && entry_whole(saga, &attempt.entry) == attempt.whole);
  let (Ok(saga), true) = (read, unchanged) else {
    return cancel(name, cleared, &attempt, hashes);
  };
  // A file failing the needs refusal decides nothing, as an edit to the attempt's own work does not.
  let deciding = Some(attempt.entry.as_str());
  let Ok(settled) = settle_for(&saga, cleared.clone(), deciding) else {
    return cancel(name, cleared, &attempt, hashes);
  };
  // Appended chapters can displace the entry an attempt decides, which then decides nothing.
  // A retry stands while its hold does, and a check or review while its entry is active; displacement ends either.
  let standing_active = match attempt.gate {
    Gate::Retry => settled.held.iter().any(|held| held.id == attempt.entry && held.inner == attempt.inner),
    Gate::Check | Gate::Review => is_active(&settled, &attempt.entry),
  };
  if !standing_active {
    return cancel(name, cleared, &attempt, hashes);
  }
  let state = if attempt.gate == Gate::Retry { settled } else { focus(&saga, settled, &attempt.entry) };
  let moved = state.inner != Some(attempt.inner) || state.fixing != attempt.fixing;
  if attempt.gate != Gate::Retry && moved {
    return cancel(name, cleared, &attempt, hashes);
  }
  let number = attempt.number;
  let (state, outcome, events, code, waiter, keyless) = match attempt.gate {
    Gate::Check => check_outcome(name, &saga, state, answer)?,
    Gate::Review => review_outcome(name, &saga, state, answer)?,
    Gate::Retry => retry_outcome(name, &saga, state, &attempt, answer)?,
  };
  let receipt = Receipt {
    number,
    hashes,
    outcome,
    code,
    waiter,
    keyless,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  write_state(name, &State { receipts, ..state })?;
  record(name, &events);
  Ok(receipt)
}

// An attempt whose work changed while it ran counts nothing; a review's chapter starts over on its new wording, and a
// held check's retry keeps its hold under a fresh key.
fn cancel(name: &str, cleared: State, attempt: &Attempt, hashes: Vec<String>) -> Result<Receipt, String> {
  let reason = format!("{} changed during the {}", cleared.saga, gate_word(attempt.gate));
  let mut state = cleared;
  let mut keyless = false;
  if attempt.gate == Gate::Retry {
    let saga = read_saga(&state.saga).ok();
    if let Some(held) = state.held.iter_mut().find(|held| held.id == attempt.entry && held.inner == attempt.inner) {
      held.reason = reason.clone();
      keyless = !saga.as_ref().is_some_and(|saga| publish_key(name, saga, held));
    }
  } else if let Ok(saga) = read_saga(&state.saga)
    && let Some(entry) = saga.entries.iter().position(|found| found.id == attempt.entry)
    && attempt.inner < saga.entries[entry].count
    && is_active(&state, &attempt.entry)
  {
    let mut list = actives(&state);
    for active in list.iter_mut().filter(|active| active.entry == attempt.entry) {
      active.worked = fingerprint(&saga, entry, attempt.inner + 1);
    }
    state = with_actives(state, list);
  }
  let receipt = Receipt {
    number: attempt.number,
    hashes,
    outcome: format!("cancelled: {}", reason),
    code: 2,
    waiter: 1,
    keyless,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  write_state(name, &State { receipts, ..state })?;
  Ok(receipt)
}

// The state an outcome leaves, its printed outcome, its history events, the unlock's and the waiter's exit codes, and
// whether a hold it made has no published key.
type Applied = (State, String, Vec<String>, i32, i32, bool);

// A check gate's policy: approve passes the chapter or fix step, and a reject counts one failed advance, holding the
// chapter at HOLD_AFTER.
fn check_outcome(name: &str, saga: &Saga, state: State, answer: Answer) -> Result<Applied, String> {
  let chapter = &saga.chapter[state.at];
  let number = state.at + 1;
  match (answer, state.fixing) {
    (Answer::Approve, Some(index)) => {
      let fixing = if index + 1 < chapter.steps.len() { Some(index + 1) } else { None };
      Ok((State { fixing, ..state }, format!("passed fix {}", index + 1), Vec::new(), 0, 0, false))
    }
    (Answer::Approve, None) => Ok(pass_active(saga, state)),
    (Answer::Reject(why), _) if state.failures + 1 >= HOLD_AFTER => {
      let (held, published) = hold(name, saga, record_rounds(keep_findings(state)), why.clone());
      let events = vec![format!("Step {} held: {}", number, chapter.goal)];
      Ok((step(saga, held), format!("held step {}: {}", number, why), events, 0, 0, !published))
    }
    (Answer::Reject(why), _) => {
      let failures = state.failures + 1;
      Ok((State { failures, ..state }, format!("not yet: {}", why), Vec::new(), 0, 1, false))
    }
    (Answer::Escalate(_), _) => Err(String::from("a check gate takes approve or reject")),
  }
}

// A review gate's policy: approve passes the chapter, a reject counts one failed advance and opens a round with its
// findings and fix steps, holding the chapter at HOLD_AFTER, and escalate holds it for the user at once.
fn review_outcome(name: &str, saga: &Saga, state: State, answer: Answer) -> Result<Applied, String> {
  let chapter = &saga.chapter[state.at];
  let number = state.at + 1;
  let held_event = format!("Step {} held: {}", number, chapter.goal);
  match answer {
    Answer::Approve => Ok(pass_active(saga, state)),
    Answer::Reject(text) => {
      let rejected_event = format!("Review rejected on step {}: {}", number, text);
      if state.failures + 1 >= HOLD_AFTER {
        // A reject that holds the chapter is a round of its own, kept as the last one.
        let mut kept = keep_findings(state);
        let round = Kept {
          id: kept.entry.clone().unwrap_or_default(),
          inner: kept.inner.unwrap_or_default(),
          round: kept.rejected + 1,
          findings: split_findings(&text),
        };
        kept.kept.push(round);
        let (held, published) = hold(name, saga, record_rounds(kept), text.clone());
        return Ok((step(saga, held), format!("held step {}: {}", number, text), vec![rejected_event, held_event], 0, 0, !published));
      }
      let entering = !chapter.steps.is_empty();
      let kept = keep_findings(state);
      let rejected = State {
        findings: split_findings(&text),
        failures: kept.failures + 1,
        rejected: kept.rejected + 1,
        fixing: if entering { Some(0) } else { None },
        ..kept
      };
      Ok((rejected, format!("not yet: {}", text), vec![rejected_event], 0, 1, false))
    }
    Answer::Escalate(reason) => {
      let (held, published) = hold(name, saga, record_rounds(keep_findings(state)), reason.clone());
      Ok((step(saga, held), format!("held step {}: {}", number, reason), vec![held_event], 0, 0, !published))
    }
  }
}

// A held check's retry: a pass passes the held chapter, and anything else keeps the hold under a fresh key, counting nothing.
fn retry_outcome(name: &str, saga: &Saga, state: State, attempt: &Attempt, answer: Answer) -> Result<Applied, String> {
  let Some(place) = state.held.iter().position(|held| held.id == attempt.entry && held.inner == attempt.inner) else {
    return Err(String::from("the held step this retry checks is no longer held"));
  };
  match answer {
    Answer::Approve => Ok(pass_held(saga, state, place)),
    Answer::Reject(why) | Answer::Escalate(why) => {
      let mut kept = state;
      kept.held[place].reason = why.clone();
      let published = publish_key(name, saga, &mut kept.held[place]);
      Ok((kept, format!("not yet: {}", why), Vec::new(), 1, 1, !published))
    }
  }
}

// Passes the active chapter, unlocking the next one and superseding what its entry resolves.
fn pass_active(saga: &Saga, state: State) -> Applied {
  let number = state.at + 1;
  let worked = record_rounds(keep_findings(state));
  let index = worked.at;
  let passed = wake(saga, supersede(saga, index, step(saga, worked)));
  let events = passed_events(number, &saga.chapter[index].goal, &passed);
  (passed, format!("passed step {}", number), events, 0, 0, false)
}

fn pass_held(saga: &Saga, state: State, place: usize) -> Applied {
  let index = held_index(saga, &state.held[place]);
  let held = without(&state.held, place);
  let passed = wake(saga, supersede(saga, index, State { held, ..state }));
  let events = passed_events(index + 1, &saga.chapter[index].goal, &passed);
  (passed, format!("passed step {}", index + 1), events, 0, 0, false)
}

// A user key presented for a held chapter: approve passes it, or for a held check starts a fresh check attempt in the
// same write that consumes the key, and reject keeps the hold with the user's reason under a fresh key.
fn open_hold(name: &str, stored: State, hash: String, answer: Answer) -> Result<Unlocked, String> {
  let saga = read_saga(&stored.saga)?;
  let state = settle(&saga, stored)?;
  // Settling can displace an earlier hold, so the hold is found again by its key rather than by its old place.
  let Some(place) = state.held.iter().position(|held| held.key == hash) else {
    return Err(String::from("no gate waits on that key"));
  };
  let held = state.held[place].clone();
  let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else {
    return Err(format!("{} no longer holds the held entry {}; restore it", state.saga, held.id));
  };
  if fingerprint(&saga, entry, held.inner + 1) != held.work {
    return Err(format!("step {} changed since its key was issued; run saga accept", held_index(&saga, &held) + 1));
  }
  let index = held_index(&saga, &held);
  let number = state.attempts + 1;
  let (state, outcome, events, code, keyless) = match answer {
    Answer::Escalate(_) => return Err(String::from("a held step takes approve or reject")),
    Answer::Approve if !matches!(saga.chapter[index].check, Check::Verdict {}) => {
      let target = Target {
        entry: held.id.clone(),
        inner: held.inner,
        fixing: None,
        work: held.work.clone(),
        whole: entry_whole(&saga, &held.id),
      };
      let mut consumed = state;
      consumed.held[place].key = String::new();
      let check = saga.chapter[index].check.clone();
      let (id, launched, _) = issue(name, consumed, Gate::Retry, target, &check, Some(hash))?;
      return Ok(Unlocked::Retry {
        name: String::from(name),
        id,
        launched,
        check,
      });
    }
    Answer::Approve => {
      let (passed, outcome, events, code, _, keyless) = pass_held(&saga, state, place);
      (passed, outcome, events, code, keyless)
    }
    Answer::Reject(reason) => {
      let mut kept = state;
      kept.held[place].reason = reason.clone();
      let published = publish_key(name, &saga, &mut kept.held[place]);
      let event = format!("Sign-off rejected on step {}: {}", index + 1, reason);
      (kept, format!("rejected step {}: {}", index + 1, reason), vec![event], if published { 0 } else { 2 }, !published)
    }
  };
  let receipt = Receipt {
    number,
    hashes: vec![hash],
    outcome,
    code,
    waiter: code,
    keyless,
  };
  let receipts = state.receipts.iter().cloned().chain(std::iter::once(receipt.clone())).collect();
  write_state(name, &State { attempts: number, receipts, ..state })?;
  record(name, &events);
  Ok(Unlocked::Applied { name: String::from(name), receipt })
}

// Removes a receipt its waiter read, matching its attempt number and every key it consumed.
fn acknowledge(name: &str, receipt: &Receipt) -> Result<(), String> {
  let state = read_state(name)?;
  let receipts: Vec<Receipt> = state.receipts.iter().filter(|kept| kept.number != receipt.number || kept.hashes != receipt.hashes).cloned().collect();
  if receipts.len() == state.receipts.len() {
    return Err(String::from("the result was lost to a restart"));
  }
  write_state(name, &State { receipts, ..state })?;
  Ok(())
}

fn gate_word(gate: Gate) -> &'static str {
  match gate {
    Gate::Check | Gate::Retry => "check",
    Gate::Review => "review",
  }
}

// Refuses a write to the active chapter a state works on while its check or review runs, naming it.
fn refuse_running(state: &State) -> Result<(), String> {
  match &state.running {
    Some(attempt) => Err(running_message(state, attempt, "")),
    None => Ok(()),
  }
}

// Refuses a write to the whole saga while any check or review of it runs, naming the saga.
fn refuse_any(state: &State) -> Result<(), String> {
  match all_attempts(state).first() {
    Some(attempt) => Err(running_message(state, attempt, &format!(" of {}", state.saga))),
    None => Ok(()),
  }
}

fn running_message(state: &State, attempt: &Attempt, of: &str) -> String {
  let index = read_saga(&state.saga).ok().and_then(|saga| index_of(&saga, &attempt.entry, attempt.inner)).unwrap_or(attempt.inner);
  format!("a {} of step {}{} is running; wait for it to finish", gate_word(attempt.gate), index + 1, of)
}

// Every attempt a state carries: each active entry's, then the detached ones.
fn all_attempts(state: &State) -> Vec<Attempt> {
  let carried = actives(state).into_iter().filter_map(|active| active.running);
  carried.chain(state.detached.iter().cloned()).collect()
}

fn without_attempt(state: State, hash: &str) -> State {
  let mut list = actives(&state);
  for active in list.iter_mut() {
    if active.running.as_ref().is_some_and(|attempt| attempt.hash == hash) {
      active.running = None;
    }
  }
  let detached = state.detached.iter().filter(|attempt| attempt.hash != hash).cloned().collect();
  with_actives(State { detached, ..state }, list)
}

// A `--chapter` naming any chapter where no chapter is active names one that is not.
fn refuse_selector(selector: Option<&str>) -> Result<(), String> {
  match selector {
    Some(number) => Err(format!("step {} is not active", number)),
    None => Ok(()),
  }
}

// The state turned to the active chapter `--chapter` names, or without it to the earliest one with nothing running.
fn select(saga: &Saga, state: State, selector: Option<&str>) -> Result<State, String> {
  let list = in_file_order(saga, actives(&state));
  let place = |active: &Active| index_of(saga, &active.entry, active.inner).unwrap_or_default();
  if let Some(number) = selector {
    let wanted: usize = number.parse().map_err(|_| format!("{} is not a step number", number))?;
    let Some(found) = list.iter().find(|active| place(active) + 1 == wanted) else {
      return Err(format!("step {} is not active", wanted));
    };
    return Ok(focus(saga, state.clone(), &found.entry));
  }
  if list.len() < 2 {
    return Ok(state);
  }
  if let Some(idle) = list.iter().find(|active| active.running.is_none()) {
    return Ok(focus(saga, state.clone(), &idle.entry));
  }
  let numbers: Vec<String> = list.iter().map(|active| (place(active) + 1).to_string()).collect();
  Err(format!("every active step's check or review runs: steps {}", numbers.join(", ")))
}

fn review(chosen: Option<String>, selector: Option<&str>) -> Outcome {
  use std::io::{Read, Write};
  use std::os::unix::process::CommandExt;
  let guard = lock()?;
  let Some(name) = pick(chosen)? else {
    refuse_selector(selector)?;
    return Err(String::from("no saga is in progress"));
  };
  let (saga, loaded) = load(&name)?;
  let state = select(&saga, loaded, selector)?;
  if state.complete {
    return Err(String::from("the saga has no active step"));
  }
  refuse_running(&state)?;
  let chapter = &saga.chapter[state.at];
  let number = state.at + 1;
  if !matches!(chapter.check, Check::Verdict {}) || chapter.by_user {
    return Err(format!("step {} is not a review gate", number));
  }
  if let Some(index) = state.fixing {
    return Err(format!("step {} is on fix {}; run saga advance until its steps pass", number, index + 1));
  }
  let open = state.findings.iter().filter(|finding| !finding.resolved).count();
  if open > 0 {
    return Err(format!("{} findings are open; fix each and run saga resolve <k> before the next review", open));
  }

  let reviewer = configured_reviewer()?;
  let id = fresh_id()?;
  let mut command = Command::new("sh");
  command.args(["-c", "read _released; exec sh -c \"$1\"", "sh", &reviewer]).process_group(0);
  let spawned = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
  let mut child = spawned.map_err(|error| format!("could not start the reviewer `{}`: {}", reviewer, error))?;
  // The output gathers as it arrives, so a child that escaped the reviewer's group and holds its output open never
  // keeps the printed answer from applying.
  let gathered = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
  let (ended, at_end) = std::sync::mpsc::channel::<()>();
  if let Some(mut output) = child.stdout.take() {
    let into = std::sync::Arc::clone(&gathered);
    std::thread::spawn(move || {
      let mut chunk = [0u8; 4096];
      while let Ok(count) = output.read(&mut chunk) {
        if count == 0 {
          break;
        }
        if let Ok(mut held) = into.lock() {
          held.extend_from_slice(&chunk[..count]);
        }
      }
      let _ = ended.send(());
    });
  }
  let mut exited_at: Option<u64> = None;
  let mut output_ended = false;
  let mut answered = false;
  let state = with_checkpoint(&name, state)?;
  let attempt_number = state.attempts + 1;
  let attempt = Attempt {
    number: attempt_number,
    gate: Gate::Review,
    hash: hash_key(&id),
    entry: state.entry.clone().unwrap_or_default(),
    inner: state.inner.unwrap_or_default(),
    fixing: None,
    work: state.worked.clone().unwrap_or_default(),
    whole: entry_whole(&saga, &state.entry.clone().unwrap_or_default()),
    started: now_millis(),
    supervisor: own_identity()?,
    runner: identity(child.id()),
    consumed: None,
  };
  let run = state.run;
  let issued = State {
    attempts: attempt_number,
    running: Some(attempt),
    ..state
  };
  write_state(&name, &open_beside(&saga, issued))?;
  drop(guard);

  let brief = brief(&saga, number, &id);
  if let Some(mut released) = child.stdin.take() {
    let _ = released.write_all(format!("\n{}", brief).as_bytes());
  }
  let started = now_millis();
  let receipt = loop {
    let exited = exited_at.is_none() && exited_unreaped(child.id());
    let Ok(now) = read_state(&name) else { return Err(String::from("the result was lost to a restart")) };
    if now.run != run {
      return Err(String::from("the result was lost to a restart"));
    }
    if let Some(found) = now.receipts.iter().find(|receipt| receipt.number == attempt_number) {
      break found.clone();
    }
    // The exited reviewer stays unreaped until its group is stopped, so its id cannot pass to another process first.
    if exited {
      stop_group(child.id());
      let _ = child.wait();
      exited_at = Some(now_millis());
    }

    // A reviewer that exited without unlocking answers through what it printed, which saga presents with the id it holds
    // once the output ends or OUTPUT_GRACE passes.
    output_ended = output_ended || at_end.try_recv().is_ok();
    let drained = output_ended || exited_at.is_some_and(|at| past_deadline(at, now_millis(), OUTPUT_GRACE));
    if !answered && exited_at.is_some() && drained {
      answered = true;
      let output = gathered.lock().map(|held| String::from_utf8_lossy(&held).into_owned()).unwrap_or_default();
      let guard = lock()?;
      if let Ok(Unlocked::Applied { receipt, .. }) = unlock_key(&guard, &id, printed_answer(&output)) {
        break receipt;
      }
      continue;
    }
    if past_deadline(started, now_millis(), REVIEW_TIMEOUT) {
      if exited_at.is_none() {
        stop_group(child.id());
        let _ = child.wait();
      }
      let guard = lock()?;
      if let Ok(Unlocked::Applied { receipt, .. }) = unlock_key(&guard, &id, Answer::Reject(String::from("review timed out"))) {
        break receipt;
      }
      continue;
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
  };

  let guard = lock()?;
  acknowledge(&name, &receipt)?;
  drop(guard);
  println!("{}", receipt.outcome);
  // Another entry's unaccepted edit refuses the next command rather than this outcome, which already applied.
  match load(&name) {
    Ok((fresh, after)) => {
      print_saga(&fresh, &after, &name)?;
      if lifecycle(&after) == Lifecycle::Complete {
        print_after(&fresh, &after, &name)?;
      }
    }
    Err(problem) => warn(problem),
  }
  if receipt.keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(receipt.waiter)
}

// The answer a reviewer printed: its last line holding only approve, reject or escalate, with the lines after it as the
// findings or reason, or an escalation when it printed none.
fn printed_answer(output: &str) -> Answer {
  let lines: Vec<&str> = output.lines().collect();
  let Some(start) = lines.iter().rposition(|line| matches!(line.trim(), "approve" | "reject" | "escalate")) else {
    return Answer::Escalate(String::from("the reviewer gave no answer"));
  };
  let text = lines[start + 1..].join("\n").trim().to_string();
  match lines[start].trim() {
    "approve" => Answer::Approve,
    "reject" => Answer::Reject(text),
    _ => Answer::Escalate(text),
  }
}

// The reviewer the user's tools config names, so the working agent never picks its own.
fn configured_reviewer() -> Result<String, String> {
  let config_home = std::env::var_os("XDG_CONFIG_HOME").filter(|folder| !folder.is_empty()).map(PathBuf::from);
  let home_config = || std::env::var_os("HOME").filter(|folder| !folder.is_empty()).map(|home| PathBuf::from(home).join(".config"));
  let Some(folder) = config_home.or_else(home_config) else {
    return Err(String::from("no reviewer set: set XDG_CONFIG_HOME"));
  };
  let path = folder.join("saga/tools.config.json");
  let unset = format!("no reviewer set: add saga.reviewer to {}", path.display());
  let text = match fs::read_to_string(&path) {
    Ok(text) => text,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(unset),
    Err(error) => return Err(format!("cannot read {}: {}", path.display(), error)),
  };
  let unreadable = |reason: &str| format!("cannot read {}: {}", path.display(), reason);
  let config: serde_json::Value = serde_json::from_str(&text).map_err(|error| unreadable(&error.to_string()))?;
  let Some(config) = config.as_object() else { return Err(unreadable("it is not a JSON object")) };
  let Some(tools) = config.get("saga") else { return Err(unset) };
  let Some(tools) = tools.as_object() else { return Err(unreadable("saga is not an object")) };
  let Some(reviewer) = tools.get("reviewer") else { return Err(unset) };
  let Some(reviewer) = reviewer.as_str() else { return Err(unreadable("saga.reviewer is not a string")) };
  if reviewer.trim().is_empty() {
    return Err(unset);
  }
  Ok(reviewer.to_string())
}

// What the reviewer reads on standard input, the chapter under review first and the unlock id on the last line.
fn brief(saga: &Saga, number: usize, id: &str) -> String {
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  let lines = [
    format!("Review step {} of the saga {} in {}: {}", number, saga.name, project, saga.chapter[number - 1].goal),
    String::from("Read the work and run what you need, proving each finding against the code."),
    String::from("Number each finding and open it with the path:line it concerns."),
    String::from("End your reply with a line holding only approve, a line holding only reject followed by your numbered findings, or a line holding only escalate followed by the reason only the user can decide."),
    format!("unlock id: {}", id),
  ];
  format!("{}\n", lines.join("\n"))
}

fn unlock(id: &str, answer: Answer) -> Outcome {
  let guard = lock()?;
  let (name, receipt) = match unlock_key(&guard, id, answer)? {
    Unlocked::Applied { name, receipt } | Unlocked::Replayed { name, receipt } => (name, receipt),
    Unlocked::Retry { name, id, launched, check } => {
      drop(guard);
      let answer = run_runner(launched, &check);
      let guard = lock()?;
      let Unlocked::Applied { receipt, .. } = unlock_key(&guard, &id, answer)? else {
        return Err(String::from("the retry's key opened no gate"));
      };
      acknowledge(&name, &receipt)?;
      (name, receipt)
    }
  };
  println!("{}", receipt.outcome);
  if let Ok((saga, state)) = load(&name) {
    print_after(&saga, &state, &name)?;
  }
  if receipt.keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(receipt.code)
}

// The user's unlock folder, or none when neither XDG_STATE_HOME nor HOME is set.
fn key_folder() -> Option<PathBuf> {
  registry_path().map(|registry| registry.with_file_name("unlock"))
}

// The folder holding this project's keys for one saga, under the user's unlock folder.
fn saga_key_folder(name: &str) -> Option<PathBuf> {
  let project = fs::canonicalize(".").ok()?;
  let relative = project.strip_prefix("/").unwrap_or(&project).to_path_buf();
  Some(key_folder()?.join(relative).join(name))
}

// A held chapter's key file, named for its entry and its number in the saga, the number the window shows it by.
fn key_file(name: &str, saga: &Saga, held: &Held) -> Option<PathBuf> {
  Some(saga_key_folder(name)?.join(format!("{}-{}", held.id, held_index(saga, held) + 1)))
}

// Writes a fresh user key for a held chapter to a private file, synced and renamed over the old one, and only then
// stores its hash in the record, so the state never names a key no file carries.
fn publish_key(name: &str, saga: &Saga, held: &mut Held) -> bool {
  use std::io::Write;
  use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
  let write = || -> Option<String> {
    let path = key_file(name, saga, held)?;
    let folder = path.parent()?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(folder).ok()?;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).ok()?;
    let id = fresh_id().ok()?;
    let temporary = folder.join(format!(".{}.{}.tmp", held.id, std::process::id()));
    // A file left at the temporary path keeps its own mode, so it goes first and the key lands in a new private file.
    let _ = fs::remove_file(&temporary);
    let mut file = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&temporary).ok()?;
    file.write_all(id.as_bytes()).ok()?;
    file.sync_all().ok()?;
    fs::rename(&temporary, &path).ok()?;
    Some(hash_key(&id))
  };
  match write() {
    Some(hash) => {
      held.key = hash;
      true
    }
    None => {
      held.key = String::new();
      false
    }
  }
}

fn key_matches(name: &str, saga: &Saga, held: &Held) -> bool {
  let Some(path) = key_file(name, saga, held) else { return false };
  !held.key.is_empty() && fs::read_to_string(path).is_ok_and(|id| hash_key(id.trim()) == held.key)
}

// Removes every key file of a saga, as when its run ends.
fn retire_keys(name: &str) {
  if let Some(folder) = saga_key_folder(name) {
    let _ = fs::remove_dir_all(folder);
  }
}

// Reissues each held chapter's key whose file is missing, unreadable or mismatched, and removes key files no held
// chapter names, so the user can always open a hold and no passed one keeps a key.
fn repair_keys(name: &str, stored: State) -> Result<(), String> {
  let retrying: Vec<(String, usize)> = stored.detached.iter().filter(|attempt| attempt.gate == Gate::Retry).map(|attempt| (attempt.entry.clone(), attempt.inner)).collect();
  if key_folder().is_none() {
    let unpublished = stored.held.iter().any(|held| held.key.is_empty() && !retrying.contains(&(held.id.clone(), held.inner)));
    return if unpublished { Err(String::from(NO_KEY_FOLDER)) } else { Ok(()) };
  }
  // Without a readable saga no key file can be named, and the command reading it refuses on its own.
  let Ok(saga) = read_saga(&stored.saga) else { return Ok(()) };
  let mut held = stored.held.clone();
  let mut changed = false;
  let mut failed = false;
  for record in held.iter_mut() {
    if retrying.contains(&(record.id.clone(), record.inner)) || key_matches(name, &saga, record) {
      continue;
    }
    if record.work.is_empty()
      && let Some(entry) = saga.entries.iter().position(|found| found.id == record.id)
    {
      record.work = fingerprint(&saga, entry, record.inner + 1);
    }
    changed = true;
    failed |= !publish_key(name, &saga, record);
  }
  let wanted: Vec<PathBuf> = held.iter().filter_map(|record| key_file(name, &saga, record)).collect();
  if let Some(folder) = saga_key_folder(name)
    && let Ok(entries) = fs::read_dir(folder)
  {
    for entry in entries.flatten() {
      if !wanted.contains(&entry.path()) {
        let _ = fs::remove_file(entry.path());
      }
    }
  }
  if changed {
    write_state(name, &State { held, ..stored })?;
  }
  if failed { Err(String::from(NO_KEY_FOLDER)) } else { Ok(()) }
}

// Rejects an attempt whose supervising saga is gone, stopping its runner first, so a crashed check or review never
// leaves the saga locked; a live one is left alone.
fn recover(name: &str, stored: State) -> Result<State, String> {
  let mut state = stored;
  for attempt in all_attempts(&state) {
    if alive(&attempt.supervisor) {
      continue;
    }
    if let Some(runner) = &attempt.runner
      && alive(runner)
    {
      stop_group(runner.pid);
    }
    let reason = format!("{} interrupted", gate_word(attempt.gate));
    settle_attempt(name, state, attempt, Answer::Reject(reason))?;
    state = read_state(name)?;
  }
  Ok(state)
}

// The upkeep every command taking the lock runs first, for every started saga.
fn maintain() {
  let Ok(names) = started() else { return };
  for name in names {
    let Ok(stored) = read_state(&name) else { continue };
    if stored.chapter.is_some() {
      continue;
    }
    match recover(&name, stored) {
      Ok(recovered) => {
        if let Err(problem) = repair_keys(&name, recovered) {
          warn(problem);
        }
      }
      Err(problem) => warn(problem),
    }
  }
}

// A fresh one-time id: 128 random bits from the kernel, as hex.
fn fresh_id() -> Result<String, String> {
  use std::io::Read;
  let mut bytes = [0u8; 16];
  let mut random = fs::File::open("/dev/urandom").map_err(|error| format!("cannot read /dev/urandom: {}", error))?;
  random.read_exact(&mut bytes).map_err(|error| format!("cannot read /dev/urandom: {}", error))?;
  Ok(bytes.iter().map(|byte| format!("{:02x}", byte)).collect())
}

fn hash_key(id: &str) -> String {
  use sha2::Digest;
  sha2::Sha256::digest(id.as_bytes()).iter().map(|byte| format!("{:02x}", byte)).collect()
}

fn now_millis() -> u64 {
  SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
}

fn boot_id() -> String {
  fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|id| id.trim().to_string()).unwrap_or_default()
}

// A process's start time in clock ticks since boot, field 22 of /proc/<pid>/stat, read after the command name.
fn start_time(pid: u32) -> Option<u64> {
  let stat = fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
  let (_, after) = stat.rsplit_once(')')?;
  after.split_whitespace().nth(19)?.parse().ok()
}

fn identity(pid: u32) -> Option<Identity> {
  Some(Identity {
    pid,
    start: start_time(pid)?,
    boot: boot_id(),
  })
}

fn own_identity() -> Result<Identity, String> {
  identity(std::process::id()).ok_or_else(|| String::from("cannot read this process's start time from /proc"))
}

fn alive(identity: &Identity) -> bool {
  identity.boot == boot_id() && start_time(identity.pid) == Some(identity.start)
}

// Kills a runner's whole process group, which it leads.
// Whether a child has exited, leaving it unreaped so its pid, and the group id it leads, cannot be reused yet.
fn exited_unreaped(pid: u32) -> bool {
  let id: libc::id_t = pid;
  // SAFETY: waitid writes only into the zeroed siginfo it is given, and WNOWAIT leaves the child to be reaped later.
  unsafe {
    let mut info: libc::siginfo_t = std::mem::zeroed();
    libc::waitid(libc::P_PID, id, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) == 0 && info.si_pid() != 0
  }
}

fn stop_group(pid: u32) {
  let Ok(group) = i32::try_from(pid) else { return };
  // SAFETY: kill takes plain integers and touches no memory of this process.
  unsafe {
    libc::kill(-group, libc::SIGKILL);
  }
}

fn without(held: &[Held], target: usize) -> Vec<Held> {
  held.iter().enumerate().filter(|(index, _)| *index != target).map(|(_, each)| each.clone()).collect()
}

// Each held chapter's place among the spliced chapters, in order.
fn held_places(saga: &Saga, state: &State) -> Vec<(usize, Held)> {
  let mut places: Vec<(usize, Held)> = state.held.iter().map(|held| (held_index(saga, held), held.clone())).collect();
  places.sort_by_key(|(index, _)| *index);
  places
}

fn held_index(saga: &Saga, held: &Held) -> usize {
  index_of(saga, &held.id, held.inner).unwrap_or(held.inner)
}

fn lifecycle(state: &State) -> Lifecycle {
  if !state.complete {
    Lifecycle::InProgress
  } else if !state.held.is_empty() {
    Lifecycle::Held
  } else {
    Lifecycle::Complete
  }
}

fn is_zero(count: &usize) -> bool {
  *count == 0
}

fn status(chosen: Option<String>, marks: bool) -> Outcome {
  let names = match chosen {
    Some(name) => {
      check_started(&name)?;
      vec![name]
    }
    None => started()?,
  };
  if names.is_empty() {
    return Err(String::from(NO_SAGA));
  }

  // Work an agent can still do outranks work waiting on the user, which outranks none.
  let mut lifecycles = Vec::new();
  for (index, name) in names.iter().enumerate() {
    let (saga, state) = load(name)?;
    if marks {
      print_marks(&saga, &state, name);
    } else {
      if index > 0 {
        println!();
      }
      print_status(&saga, &state);
    }
    lifecycles.push(lifecycle(&state));
  }
  if lifecycles.contains(&Lifecycle::InProgress) {
    return Ok(1);
  }
  if lifecycles.contains(&Lifecycle::Held) {
    return Ok(3);
  }
  Ok(0)
}

// One line per chapter naming its gate, a held chapter's being the user's, whose key alone opens it.
fn print_marks(saga: &Saga, state: &State, name: &str) {
  let held: Vec<usize> = held_places(saga, state).into_iter().map(|(index, _)| index).collect();
  for (index, chapter) in saga.chapter.iter().enumerate() {
    let mark = match &chapter.check {
      _ if held.contains(&index) || chapter.by_user => "user",
      Check::Verdict {} => "agent",
      Check::Command { .. } | Check::File { .. } => "command",
    };
    println!("{} {} {}", name, index + 1, mark);
  }
}

fn print_status(saga: &Saga, state: &State) {
  let held: Vec<usize> = held_places(saga, state).into_iter().map(|(index, _)| index).collect();
  let waits = waiting(saga, state);
  let list = actives(state);
  let mut labeled = 0;
  println!("{}", saga.name);
  for (place, entry) in saga.entries.iter().enumerate() {
    let worked_past = is_worked_past(state, &entry.id);
    let active = list.iter().find(|active| active.entry == entry.id);
    let blocked = is_blocked(state, entry, &waits[place]);
    let focused = active.map(|found| focus(saga, state.clone(), &found.entry));
    if let Some(group) = &entry.group {
      labeled += 1;
      println!("chapter {}: {}", labeled, group);
    }
    for (index, chapter) in saga.chapter.iter().enumerate().skip(entry.first).take(entry.count) {
      let replaced = state.superseded.iter().find(|record| index_of(saga, &record.id, record.inner) == Some(index));
      if let Some(record) = replaced {
        let by = saga.entries.iter().find(|found| found.id == record.by).map_or(0, |found| found.first + found.count);
        println!("  superseded {}. {} (by {})", index + 1, chapter.goal, by);
        continue;
      }
      let inner = index - entry.first;
      let label = match active {
        _ if held.contains(&index) => "held",
        _ if worked_past => "passed",
        Some(found) if inner < found.inner => "passed",
        Some(found) if inner == found.inner => "active",
        None if blocked => "blocked",
        _ => "locked",
      };
      let shown = focused.as_ref().unwrap_or(state);
      let needs = if label == "blocked" { needs_suffix(&waits[place]) } else { String::new() };
      let rounds = round_suffix(saga, shown, index, label);
      let resolves = resolves_suffix(saga, state, entry, index);
      println!("  {:<7} {}. {}{}{}{}", label, index + 1, chapter.goal, rounds, resolves, needs);
      if label == "active" {
        print_steps(chapter, shown);
      }
      for round in state.kept.iter().filter(|round| index_of(saga, &round.id, round.inner) == Some(index)) {
        print_round(round.round, &round.findings);
      }
      if label == "active" && !shown.findings.is_empty() {
        print_round(shown.rejected, &shown.findings);
      }
    }
  }
  if lifecycle(state) == Lifecycle::Complete {
    println!("complete");
  }
}

fn print_round(round: usize, findings: &[Finding]) {
  println!("    round {}", round);
  for (number, finding) in findings.iter().enumerate() {
    println!("    {:<7} {}. {}", if finding.resolved { "fixed" } else { "open" }, number + 1, finding.text);
  }
}

// ` (round <k>)` on the active chapter past its first round, ` (<k> rounds)` on a chapter worked past in more than one,
// and always one of them on a goal that itself ends like one, so a reader taking off one suffix keeps the whole goal.
fn round_suffix(saga: &Saga, state: &State, index: usize, label: &str) -> String {
  let goal = &saga.chapter[index].goal;
  let forced = ends_like_rounds(goal);
  if label == "active" {
    if state.rejected == 0 && !forced {
      return String::new();
    }
    return format!(" (round {})", state.rejected + 1);
  }
  let found = state.rounds.iter().find(|record| index_of(saga, &record.id, record.inner) == Some(index));
  match found {
    Some(record) => format!(" ({} rounds)", record.rounds),
    None if forced => String::from(" (1 rounds)"),
    None => String::new(),
  }
}

// ` (resolves <n>, ...)` on a resolving entry's last chapter, naming the chapters its passing superseded.
fn resolves_suffix(saga: &Saga, state: &State, entry: &Entry, index: usize) -> String {
  if index + 1 != entry.first + entry.count {
    return String::new();
  }
  let mut numbers: Vec<usize> = state
    .superseded
    .iter()
    .filter(|record| record.by == entry.id)
    .filter_map(|record| index_of(saga, &record.id, record.inner))
    .map(|found| found + 1)
    .collect();
  if numbers.is_empty() {
    return String::new();
  }
  numbers.sort();
  let listed: Vec<String> = numbers.iter().map(|number| number.to_string()).collect();
  format!(" (resolves {})", listed.join(", "))
}

// Whether text ends in ` (round <k>)` or ` (<k> rounds)`, as a round suffix does.
fn ends_like_rounds(text: &str) -> bool {
  let Some((_, suffix)) = text.rsplit_once(" (") else { return false };
  let Some(inside) = suffix.strip_suffix(')') else { return false };
  let counted = inside.strip_prefix("round ").or_else(|| inside.strip_suffix(" rounds"));
  counted.is_some_and(|count| count.parse::<usize>().is_ok())
}

fn print_steps(chapter: &Chapter, state: &State) {
  let Some(running) = state.fixing else { return };
  for (index, step) in chapter.steps.iter().enumerate() {
    let label = if index < running {
      "done"
    } else if index == running {
      "active"
    } else {
      "locked"
    };
    println!("    {:<7} {}", label, step.goal);
  }
}

// A chapter's place among the spliced chapters from its entry's id and its place in that entry.
fn index_of(saga: &Saga, id: &str, inner: usize) -> Option<usize> {
  saga.entries.iter().find(|entry| entry.id == id).map(|entry| entry.first + inner)
}

fn list() -> Outcome {
  for name in started()? {
    let (_, state) = load(&name)?;
    let label = match lifecycle(&state) {
      Lifecycle::InProgress => "in progress",
      Lifecycle::Held => "held",
      Lifecycle::Complete => "complete",
    };
    println!("{} {} run {}", name, label, state.run);
  }
  Ok(0)
}

// The library `saga init` copies, each folder's files in name order, as this repository holds them.
const LIBRARY: [(&str, &str); 31] = [
  ("chapters/bugfix.toml", include_str!("../chapters/bugfix.toml")),
  ("chapters/commit.toml", include_str!("../chapters/commit.toml")),
  ("chapters/contract.toml", include_str!("../chapters/contract.toml")),
  ("chapters/demo.toml", include_str!("../chapters/demo.toml")),
  ("chapters/design.toml", include_str!("../chapters/design.toml")),
  ("chapters/feature.toml", include_str!("../chapters/feature.toml")),
  ("chapters/plan.toml", include_str!("../chapters/plan.toml")),
  ("chapters/polish.toml", include_str!("../chapters/polish.toml")),
  ("chapters/probe.toml", include_str!("../chapters/probe.toml")),
  ("chapters/prove.toml", include_str!("../chapters/prove.toml")),
  ("chapters/push.toml", include_str!("../chapters/push.toml")),
  ("chapters/review.toml", include_str!("../chapters/review.toml")),
  ("chapters/saga-create-sign-off.toml", include_str!("../chapters/saga-create-sign-off.toml")),
  ("chapters/saga-create-write.toml", include_str!("../chapters/saga-create-write.toml")),
  ("chapters/saga-refactor-edit.toml", include_str!("../chapters/saga-refactor-edit.toml")),
  ("chapters/saga-refactor-list.toml", include_str!("../chapters/saga-refactor-list.toml")),
  ("chapters/saga-refactor-sign-off.toml", include_str!("../chapters/saga-refactor-sign-off.toml")),
  ("chapters/screens.toml", include_str!("../chapters/screens.toml")),
  ("chapters/tdd.toml", include_str!("../chapters/tdd.toml")),
  ("chapters/try.toml", include_str!("../chapters/try.toml")),
  ("chapters/tweak.toml", include_str!("../chapters/tweak.toml")),
  ("chapters/ui-feature.toml", include_str!("../chapters/ui-feature.toml")),
  ("chapters/ui-tweak.toml", include_str!("../chapters/ui-tweak.toml")),
  ("chapters/untangle-land.toml", include_str!("../chapters/untangle-land.toml")),
  ("chapters/untangle-plan.toml", include_str!("../chapters/untangle-plan.toml")),
  ("chapters/untangle-replay.toml", include_str!("../chapters/untangle-replay.toml")),
  ("chapters/untangle-snapshot.toml", include_str!("../chapters/untangle-snapshot.toml")),
  ("sagas/release.toml", include_str!("../sagas/release.toml")),
  ("sagas/saga-create.toml", include_str!("../sagas/saga-create.toml")),
  ("sagas/saga-refactor.toml", include_str!("../sagas/saga-refactor.toml")),
  ("sagas/untangle.toml", include_str!("../sagas/untangle.toml")),
];

fn init() -> Outcome {
  for folder in ["chapters", "sagas"] {
    fs::create_dir_all(folder).map_err(|error| format!("cannot create {}: {}", folder, error))?;
  }
  for (path, text) in LIBRARY {
    if Path::new(path).exists() {
      println!("kept {}", path);
      continue;
    }
    fs::write(path, text).map_err(|error| format!("cannot write {}: {}", path, error))?;
    println!("wrote {}", path);
  }
  print_lines(hint_lines("saga start <name> begins one of the sagas in sagas/", &[]));
  Ok(0)
}

fn drop_saga(name: &str, force: bool, run: Option<&str>) -> Outcome {
  let _lock = lock()?;
  check_started(name)?;
  check_run(name, run)?;
  refuse_any(&read_state(name)?)?;
  if !force && lifecycle(&load(name)?.1) != Lifecycle::Complete {
    return Err(format!("{} is not complete; finish it or drop it with --force", name));
  }
  fs::remove_file(state_path(name)).map_err(|error| format!("cannot remove {}: {}", state_path(name), error))?;
  retire_keys(name);
  match fs::remove_file(history_path(name)) {
    Err(error) if error.kind() != std::io::ErrorKind::NotFound => warn(format!("cannot remove {}: {}", history_path(name), error)),
    _ => {}
  }
  println!("dropped {}", name);
  print_lines(hint_lines("saga current prints the active step's goal and next step", &[]));
  Ok(0)
}

fn add(chosen: Option<String>, side: &str, number: &str, table: &str) -> Outcome {
  let after = side_of(side)?;
  let parsed: toml_edit::DocumentMut = format!("entry = {}", table).parse().map_err(|error| format!("`{}` is not a TOML inline table: {}", table, error))?;
  let Some(inline) = parsed["entry"].as_inline_table() else {
    return Err(format!("`{}` is not a TOML inline table, such as '{{ goal = \"...\", check = {{ kind = \"verdict\" }} }}'", table));
  };
  let added = inline.clone().into_table();
  let code = reshape(chosen, &[number], |saga, _, tables| {
    let target = entry_of(saga, number)?;
    let position = if after { target + 1 } else { target };
    let mut entry = added.clone();
    entry.insert("id", toml_edit::value(unused_id(&tables)));
    let mut reshaped = tables;
    reshaped.insert(position, entry);
    Ok(reshaped)
  })?;
  print_lines(hint_lines(EDITED, &[String::from(NO_DODGE)]));
  Ok(code)
}

fn move_entry(chosen: Option<String>, number: &str, side: &str, target: &str) -> Outcome {
  let after = side_of(side)?;
  let code = reshape(chosen, &[number, target], |saga, state, tables| {
    let source = entry_of(saga, number)?;
    let destination = entry_of(saga, target)?;
    if is_worked_past(state, &saga.entries[source].id) {
      return Err(format!("step {} has passed, so its entry stays where it was worked", number));
    }
    if is_active(state, &saga.entries[source].id) {
      return Err(format!("step {} is in an active entry, which stays where the agent is working", number));
    }
    let beside = if after { destination + 1 } else { destination };
    // Taking the entry out first shifts every later place down by one.
    let position = if source < beside { beside - 1 } else { beside };
    let mut reshaped = tables;
    let moved = reshaped.remove(source);
    reshaped.insert(position, moved);
    Ok(reshaped)
  })?;
  print_lines(hint_lines(EDITED, &[String::from(NO_DODGE)]));
  Ok(code)
}

fn label(chosen: Option<String>, number: &str, text: &str) -> Outcome {
  let code = reshape(chosen, &[number], |saga, _, tables| {
    let entry = entry_of(saga, number)?;
    let mut reshaped = tables;
    if text.is_empty() {
      reshaped[entry].remove("label");
    } else {
      reshaped[entry].insert("label", toml_edit::value(text));
    }
    Ok(reshaped)
  })?;
  print_lines(hint_lines(EDITED, &[]));
  Ok(code)
}

// Records new fingerprints for passed or active work the saga files changed under, the user's command for a
// deliberate edit, listing the changed entries first and writing only with --yes.
// A command the window queued for one run refuses once the saga was restarted, so it never acts on the new run.
fn check_run(name: &str, run: Option<&str>) -> Result<(), String> {
  let Some(run) = run else { return Ok(()) };
  if read_state(name)?.run.to_string() == run {
    return Ok(());
  }
  Err(format!("{} was restarted since run {}; it acts on no other run", name, run))
}

fn accept(chosen: Option<String>, yes: bool, run: Option<&str>) -> Outcome {
  let _lock = lock()?;
  let name = match chosen {
    Some(name) => {
      check_started(&name)?;
      name
    }
    None => match started()?.as_slice() {
      [only] => only.clone(),
      [] => return Err(String::from(NO_SAGA)),
      several => return Err(format!("several sagas are started: {}; name one with --saga", several.join(", "))),
    },
  };
  check_run(&name, run)?;
  let stored = read_state(&name)?;
  if yes {
    refuse_any(&stored)?;
  }
  let saga = read_saga(&stored.saga)?;
  if settle(&saga, stored.clone()).is_ok() {
    println!("nothing to accept");
    print_lines(hint_lines(ACCEPT_HINT, &[]));
    return Ok(0);
  }

  let mut changed = Vec::new();
  let mut passed = Vec::new();
  for record in &stored.passed {
    let Some(entry) = saga.entries.iter().position(|found| found.id == record.id) else {
      return Err(format!("{} no longer holds the passed entry {}; restore it", stored.saga, record.id));
    };
    let now = passed_entry(&saga, entry);
    if now.fingerprint != record.fingerprint {
      changed.push(entry);
    }
    passed.push(now);
  }
  let mut list = actives(&stored);
  for active in list.iter_mut() {
    let Some(entry) = saga.entries.iter().position(|found| found.id == active.entry) else {
      return Err(format!("{} no longer holds the active entry {}; restore it", stored.saga, active.entry));
    };
    if active.inner >= saga.entries[entry].count {
      return Err(format!("{} now ends the active entry {} before its active step", stored.saga, active.entry));
    }
    let now = fingerprint(&saga, entry, active.inner + 1);
    if active.worked != now {
      changed.push(entry);
    }
    active.worked = now;
  }
  let accepted = with_actives(State { passed, ..stored.clone() }, list);
  settle(&saga, accepted.clone())?;

  let word = if yes { "accepted" } else { "changed" };
  let mut keyless = false;
  if yes {
    // A held chapter whose own work changed gets a fresh key, so a press from an old window cannot pass the new work.
    let mut rekeyed = accepted;
    for held in rekeyed.held.iter_mut() {
      let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else { continue };
      let work = fingerprint(&saga, entry, held.inner + 1);
      if work != held.work {
        held.work = work;
        keyless |= !publish_key(&name, &saga, held);
      }
    }
    write_state(&name, &rekeyed)?;
  }
  for entry in changed {
    let first = saga.entries[entry].first;
    println!("{} {}. {}", word, first + 1, saga.chapter[first].goal);
  }
  print_lines(hint_lines(ACCEPT_HINT, &[]));
  if keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(if yes { 0 } else { 1 })
}

// Marks one of the active chapter's findings resolved, the worker's own record of fixing it.
fn resolve_finding(chosen: Option<String>, selector: Option<&str>, number: &str) -> Outcome {
  let _lock = lock()?;
  let Some(name) = pick(chosen)? else {
    refuse_selector(selector)?;
    return Err(String::from("no saga is in progress"));
  };
  let (saga, loaded) = load(&name)?;
  let state = select(&saga, loaded, selector)?;
  refuse_running(&state)?;
  let wanted: usize = number.parse().map_err(|_| format!("{} is not a finding number", number))?;
  let Some(place) = wanted.checked_sub(1).filter(|place| *place < state.findings.len()) else {
    return Err(format!("the active step holds no finding {}", wanted));
  };
  if state.findings[place].resolved {
    return Err(format!("finding {} is already resolved", wanted));
  }
  let findings = state
    .findings
    .iter()
    .enumerate()
    .map(|(index, finding)| Finding {
      resolved: finding.resolved || index == place,
      text: finding.text.clone(),
    })
    .collect();
  let resolved = State { findings, ..state };
  write_state(&name, &resolved)?;
  println!("resolved finding {}", wanted);
  print_guide(&saga, &resolved, &name)?;
  Ok(0)
}

fn side_of(word: &str) -> Result<bool, String> {
  match word {
    "--before" => Ok(false),
    "--after" => Ok(true),
    _ => Err(String::from(USAGE)),
  }
}

// The top-level entry holding the chapter numbered `number` in saga status.
fn entry_of(saga: &Saga, number: &str) -> Result<usize, String> {
  let wanted: usize = number.parse().map_err(|_| format!("{} is not a step number", number))?;
  let found = saga.entries.iter().position(|entry| wanted > entry.first && wanted <= entry.first + entry.count);
  found.ok_or(format!("{} has no step {}", saga.name, number))
}

// The lowest `c<n>` no entry uses as its id.
fn unused_id(tables: &[toml_edit::Table]) -> String {
  let mut number = 1;
  loop {
    let id = format!("c{}", number);
    if !tables.iter().any(|table| table.get("id").and_then(|item| item.as_str()) == Some(id.as_str())) {
      return id;
    }
    number += 1;
  }
}

// Stamps an id on every top-level entry lacking one, applies `edit` to the entries, checks the result
// reads as a saga, then writes it with its comments, and the state with the stamped ids, under the lock.
// The edit waits out a running check or review of an entry it names or one that entry needs, never another entry's.
fn reshape(chosen: Option<String>, named: &[&str], edit: impl Fn(&Saga, &State, Vec<toml_edit::Table>) -> Result<Vec<toml_edit::Table>, String>) -> Outcome {
  let _lock = lock()?;
  let Some(name) = pick(chosen)? else {
    return Err(String::from("every started saga is complete; name one with --saga"));
  };
  let (saga, state) = load(&name)?;
  let named_ids: Vec<&str> = named.iter().filter_map(|number| entry_of(&saga, number).ok()).map(|entry| saga.entries[entry].id.as_str()).collect();
  for attempt in all_attempts(&state) {
    let Some(entry) = saga.entries.iter().find(|found| found.id == attempt.entry) else { continue };
    let touched = named_ids.iter().any(|id| *id == entry.id || entry.needs.iter().any(|need| need == id));
    if touched {
      return Err(running_message(&state, &attempt, ""));
    }
  }
  let text = fs::read_to_string(&state.saga).map_err(|error| format!("cannot read {}: {}", state.saga, error))?;
  let mut document: toml_edit::DocumentMut = text.parse().map_err(|error| format!("{} is not valid TOML: {}", state.saga, error))?;
  let Some(chapters) = document["step"].as_array_of_tables_mut() else {
    return Err(format!("{} holds no [[step]] tables", state.saga));
  };

  let mut tables: Vec<toml_edit::Table> = chapters.iter().cloned().collect();
  let mut stamped = Vec::new();
  for index in 0..tables.len() {
    if !tables[index].contains_key("id") {
      let id = unused_id(&tables);
      tables[index].insert("id", toml_edit::value(id.clone()));
      stamped.push((format!("@{}", index + 1), id));
    }
  }
  let reshaped = edit(&saga, &state, tables)?;

  // Each table keeps the place it was parsed at, and the writer sorts by that over the array's order.
  chapters.clear();
  for mut table in reshaped {
    table.set_position(None);
    chapters.push(table);
  }
  let written = document.to_string();
  let reshaped_saga = saga_from(&state.saga, &written)?;

  let renamed = |id: String| match stamped.iter().find(|(position, _)| position.clone() == id) {
    Some((_, stamp)) => stamp.clone(),
    None => id,
  };
  let passed = state.passed.iter().cloned().map(|entry| Passed { id: renamed(entry.id.clone()), ..entry }).collect();
  let held = state.held.iter().cloned().map(|chapter| Held { id: renamed(chapter.id.clone()), ..chapter }).collect();
  let rounds = state
    .rounds
    .iter()
    .map(|record| Rounds {
      id: renamed(record.id.clone()),
      ..record.clone()
    })
    .collect();
  let superseded = state
    .superseded
    .iter()
    .map(|record| Superseded {
      id: renamed(record.id.clone()),
      by: renamed(record.by.clone()),
      ..record.clone()
    })
    .collect();
  let kept = state
    .kept
    .iter()
    .map(|round| Kept {
      id: renamed(round.id.clone()),
      ..round.clone()
    })
    .collect();
  // A stamped id names the same work, so the attempt's own-entry fingerprint moves with it.
  let restamp_attempt = |attempt: Attempt| {
    let entry = renamed(attempt.entry.clone());
    if entry == attempt.entry {
      return attempt;
    }
    // Only work unchanged since the attempt was issued moves to the new id, so an edit made meanwhile still cancels it.
    let unchanged = attempt.whole == entry_whole(&saga, &attempt.entry);
    let whole = if unchanged { entry_whole(&reshaped_saga, &entry) } else { attempt.whole.clone() };
    Attempt { whole, entry, ..attempt }
  };
  let others = state
    .others
    .iter()
    .cloned()
    .map(|active| Active {
      entry: renamed(active.entry.clone()),
      running: active.running.map(restamp_attempt),
      ..active
    })
    .collect();
  let restamped = State {
    passed,
    held,
    rounds,
    kept,
    superseded,
    others,
    running: state.running.clone().map(restamp_attempt),
    detached: state.detached.iter().cloned().map(restamp_attempt).collect(),
    entry: state.entry.clone().map(renamed),
    ..state
  };
  settle(&reshaped_saga, restamped.clone())?;
  write_file(&restamped.saga, &written)?;
  // A held chapter's key file is named for its entry's id, so it moves with the id the stamp gave it.
  for (old, new) in state.held.iter().zip(&restamped.held) {
    if let (Some(from), Some(to)) = (key_file(&name, &saga, old), key_file(&name, &reshaped_saga, new))
      && from != to
    {
      let _ = fs::rename(from, to);
    }
  }
  write_state(&name, &restamped)?;
  Ok(0)
}

// Writes a temporary file and renames it over the target, so a killed process never leaves half a file.
fn write_file(path: &str, text: &str) -> Result<(), String> {
  let temporary = format!("{}.{}.tmp", path, std::process::id());
  fs::write(&temporary, text).map_err(|error| format!("cannot write {}: {}", temporary, error))?;
  fs::rename(&temporary, path).map_err(|error| format!("cannot write {}: {}", path, error))
}

// The saga a command without --saga acts on: the one running saga, or none when every started saga is complete.
fn pick(chosen: Option<String>) -> Result<Option<String>, String> {
  if let Some(name) = chosen {
    check_started(&name)?;
    return Ok(Some(name));
  }
  if started()?.is_empty() {
    return Err(String::from(NO_SAGA));
  }
  let names = running_names()?;
  match names.as_slice() {
    [] => Ok(None),
    [only] => Ok(Some(only.clone())),
    _ => Err(format!("several sagas are running: {}; name one with --saga", names.join(", "))),
  }
}

fn check_started(name: &str) -> Result<(), String> {
  if started()?.contains(&String::from(name)) {
    return Ok(());
  }
  Err(format!("no saga named {} is started", name))
}

// Every started saga's name, sorted, read from the state files.
fn started() -> Result<Vec<String>, String> {
  let entries = match fs::read_dir(STATES) {
    Ok(entries) => entries,
    Err(_) => return Ok(Vec::new()),
  };
  let mut names = Vec::new();
  for entry in entries {
    let path = entry.map_err(|error| error.to_string())?.path();
    if path.extension().and_then(|extension| extension.to_str()) == Some("toml") {
      names.push(stem(&path.to_string_lossy()));
    }
  }
  names.sort();
  Ok(names)
}

fn running_names() -> Result<Vec<String>, String> {
  let mut names = Vec::new();
  for name in started()? {
    if !load(&name)?.1.complete {
      names.push(name);
    }
  }
  Ok(names)
}

// Moves a state from before many sagas under its saga's name, then rewrites every state from before ids
// with them, under the lock, so two commands never both move or rewrite one.
fn migrate() -> Result<(), String> {
  if !Path::new(OLD_STATE).exists() && numbered()?.is_empty() {
    return Ok(());
  }
  let _lock = lock()?;
  move_old_state()?;
  for name in numbered()? {
    let state = read_state(&name)?;
    // A saga that cannot be read, or now ends before its chapter, is left as it was, and `load` refuses it.
    if let Ok(converted) = read_saga(&state.saga).and_then(|saga| numbered_state(&saga, &state)) {
      write_state(&name, &converted)?;
    }
  }
  Ok(())
}

// The started sagas whose state still holds a chapter number from before ids.
fn numbered() -> Result<Vec<String>, String> {
  let mut names = Vec::new();
  for name in started()? {
    if matches!(read_state(&name), Ok(State { chapter: Some(_), .. })) {
      names.push(name);
    }
  }
  Ok(names)
}

// Reads a state from before ids against the saga's current chapters, as the binary before ids would.
fn numbered_state(saga: &Saga, state: &State) -> Result<State, String> {
  let index = state.chapter.unwrap_or_default();
  let passed_through = |count: usize| (0..count).map(|entry| passed_entry(saga, entry)).collect();
  if index >= saga.chapter.len() {
    if !state.complete {
      return Err(format!("{} now ends before step {}", state.saga, index + 1));
    }
    let converted = State {
      chapter: None,
      passed: passed_through(saga.entries.len()),
      ..state.clone()
    };
    return Ok(finish(converted));
  }
  let Some(entry) = saga.entries.iter().position(|found| index < found.first + found.count) else {
    return Err(format!("{} now ends before step {}", state.saga, index + 1));
  };
  let converted = State {
    chapter: None,
    passed: passed_through(entry),
    ..state.clone()
  };
  Ok(place(saga, converted, entry, index - saga.entries[entry].first))
}

fn move_old_state() -> Result<(), String> {
  if !Path::new(OLD_STATE).exists() {
    return Ok(());
  }
  let text = fs::read_to_string(OLD_STATE).map_err(|error| format!("cannot read {}: {}", OLD_STATE, error))?;
  let state: State = toml::from_str(&text).map_err(|error| format!("{} is not valid: {}", OLD_STATE, error))?;
  let target = state_path(&stem(&state.saga));
  if Path::new(&target).exists() {
    return Err(format!("cannot move {} to {}, which already exists; remove one of them", OLD_STATE, target));
  }
  fs::create_dir_all(STATES).map_err(|error| error.to_string())?;
  fs::rename(OLD_STATE, &target).map_err(|error| format!("cannot move {} to {}: {}", OLD_STATE, target, error))
}

fn print_chapter(saga: &Saga, state: &State, name: &str) -> Result<(), String> {
  let chapter = &saga.chapter[state.at];
  let place = format!("{}: step {} of {}", saga.name, state.at + 1, saga.chapter.len());
  let working = match state.fixing {
    Some(index) => {
      println!("{}, fix {} of {}", place, index + 1, chapter.steps.len());
      &chapter.steps[index]
    }
    None => {
      println!("{}", place);
      chapter
    }
  };
  if let Some(attempt) = state.running.as_ref().filter(|attempt| attempt.gate != Gate::Retry) {
    println!("running: {}", gate_word(attempt.gate));
  }
  if state.rejected > 0 {
    println!("round: {}", state.rejected + 1);
  }
  println!("goal: {}", working.goal);
  println!("check: {}", describe_check(&working.check));
  for (index, finding) in state.findings.iter().enumerate() {
    println!("finding: {}. {} ({})", index + 1, finding.text, if finding.resolved { "resolved" } else { "open" });
  }
  print_guide(saga, state, name)
}

// The hint block and next line for the chapter or fix step a saga stands on.
fn print_guide(saga: &Saga, state: &State, name: &str) -> Result<(), String> {
  let chapter = &saga.chapter[state.at];
  let working = match state.fixing {
    Some(index) => &chapter.steps[index],
    None => chapter,
  };
  let open = state.findings.iter().any(|finding| !finding.resolved);
  let (hint, donts) = match (&working.check, state.fixing, open) {
    (Check::Verdict {}, None, true) => (
      String::from("each finding is a subtask; fix it, then mark it with saga resolve <k>, and once all are resolved run saga review again"),
      vec![String::from("resolve a finding you have not fixed")],
    ),
    (Check::Verdict {}, _, _) if working.by_user => (String::from("this step waits on the user's own sign-off, given with the window's buttons"), Vec::new()),
    (Check::Verdict {}, _, _) => (String::from(HAND_OFF), Vec::new()),
    (Check::Command { .. } | Check::File { .. }, _, _) => (
      format!("saga advance runs this check itself, so the step passes only once its check holds: {}", describe_check(&working.check)),
      vec![String::from("edit the saga file or its check to make it pass")],
    ),
  };
  let several = actives(state).len() > 1;
  let beside = several || next_met(saga, state).is_some();
  let next = next_action(working, open && state.fixing.is_none(), beside);
  let mut lines = hint_lines(&hint, &donts);
  lines.push(format!("next: {}", next));
  if several {
    lines = lines.iter().map(|line| with_chapter(line, state.at + 1)).collect();
  }
  print_named(lines, name)
}

// The chapter's own text for its state, or else saga's built-in one, a review going to the background when other work
// can go on beside it.
fn next_action(chapter: &Chapter, open: bool, beside: bool) -> String {
  let texts = &chapter.texts;
  let (written, built_in) = match (&chapter.check, open) {
    (Check::Verdict {}, true) => (&texts.next_dirty, "fix each open finding, then run saga resolve <k> for it"),
    (Check::Verdict {}, false) if chapter.by_user => (&texts.next, "show the user the work, then run saga advance, which holds this step for the user's sign-off"),
    (Check::Verdict {}, false) if beside => (&texts.next_review, "run saga review in the background, then run saga current to work the other active step while the reviewer reads"),
    (Check::Verdict {}, false) => (&texts.next_review, "run saga review, which hands the work to your reviewer and waits for its unlock"),
    (Check::Command { .. } | Check::File { .. }, _) => (&texts.next, "work toward the goal, then run saga advance"),
  };
  written.clone().unwrap_or_else(|| String::from(built_in))
}

// Names the chapter in every `saga advance`, `saga review` and `saga resolve` a text gives that names none yet.
fn with_chapter(text: &str, number: usize) -> String {
  let flag = format!(" --step {}", number);
  let mut named = String::from(text);
  for command in ["saga advance", "saga review", "saga resolve"] {
    let pieces: Vec<&str> = named.split(command).collect();
    let mut joined = String::from(pieces[0]);
    for piece in &pieces[1..] {
      joined.push_str(command);
      // A written `--saga <name>` keeps its place first, so the flag goes after it.
      let (named_saga, rest) = match piece.strip_prefix(" --saga ") {
        Some(after) => {
          let end = after.find(' ').unwrap_or(after.len());
          piece.split_at(" --saga ".len() + end)
        }
        None => ("", *piece),
      };
      joined.push_str(named_saga);
      if !rest.starts_with(" --step ") {
        joined.push_str(&flag);
      }
      joined.push_str(rest);
    }
    named = joined;
  }
  named
}

// Names the saga in every `saga advance`, `saga review`, `saga resolve` and `saga accept` a text gives that names none yet.
fn with_saga(text: &str, name: &str) -> String {
  let flag = format!(" --saga {}", shell_quoted(name));
  let mut named = String::from(text);
  for command in ["saga advance", "saga review", "saga resolve", "saga accept"] {
    let pieces: Vec<&str> = named.split(command).collect();
    let mut joined = String::from(pieces[0]);
    for piece in &pieces[1..] {
      joined.push_str(command);
      if !piece.starts_with(" --saga ") {
        joined.push_str(&flag);
      }
      joined.push_str(piece);
    }
    named = joined;
  }
  named
}

// A name as a shell reads it back: bare when it holds only safe letters, else single-quoted.
fn shell_quoted(name: &str) -> String {
  let safe = name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-' || letter == '_' || letter == '.');
  if safe {
    return String::from(name);
  }
  format!("'{}'", name.replace('\'', "'\\''"))
}

fn describe_check(check: &Check) -> String {
  match check {
    Check::Command { run, expect, output: None } => format!("command `{}` must {}", run, describe_expect(expect)),
    Check::Command { run, expect, output: Some(output) } => format!("command `{}` must {} and print {}", run, describe_expect(expect), output),
    Check::File { path } => format!("file {} must exist", path),
    Check::Verdict {} => String::from("an approving unlock from its opener"),
  }
}

fn describe_expect(expect: &Expect) -> String {
  match expect {
    Expect::Pass => String::from("pass"),
    Expect::Fail => String::from("fail"),
  }
}

// Warns on each check an empty or untouched file would pass, exiting 1 when any does.
fn lint(name: &str) -> Outcome {
  let saga = read_saga(&resolve("sagas", name))?;
  let mut warnings: Vec<String> = Vec::new();
  for (index, chapter) in saga.chapter.iter().enumerate() {
    let number = index + 1;
    if let Some(warning) = weakness(&chapter.check) {
      warnings.push(format!("warning: step {}: {}", number, warning));
    }
    for (step, fix) in chapter.steps.iter().enumerate() {
      if let Some(warning) = weakness(&fix.check) {
        warnings.push(format!("warning: step {} fix {}: {}", number, step + 1, warning));
      }
    }
  }
  let code = if warnings.is_empty() { 0 } else { 1 };
  // A newline in a path would split a warning, which is one line.
  let mut warnings: Vec<String> = warnings.into_iter().map(|warning| warning.replace('\n', " ")).collect();
  warnings.extend(hint_lines("saga lint names checks an empty or untouched file would pass; strengthen each in the saga file before starting it", &[]));
  print_lines(warnings);
  Ok(code)
}

// Why a check holds for an empty or untouched file, with a stronger one, or none when it does not.
fn weakness(check: &Check) -> Option<String> {
  match check {
    Check::File { path } => Some(format!("an empty file at {} passes; check what it must hold, such as grep -q '<text>' {}", path, path)),
    Check::Command { run, expect: Expect::Pass, output } => {
      if let Some(path) = freshness_path(run) {
        return Some(format!("touching {} passes; check what was written, such as grep -q '<text>' {} beside the -nt test", path, path));
      }
      let counts_anything = output.as_deref().is_none_or(|expected| expected == "0");
      if counts_anything && counts_lines(run) {
        return Some(String::from("a count of lines passes on files with nothing in them; count what they must hold, such as grep -c '<text>'"));
      }
      None
    }
    _ => None,
  }
}

// The path a run tests for freshness when that test is the whole run, as `test <path> -nt <other>`.
fn freshness_path(run: &str) -> Option<String> {
  let mut words: Vec<&str> = run.split_whitespace().collect();
  if let Some(last) = words.last_mut() {
    *last = last.strip_suffix(';').unwrap_or(last);
  }
  let words: Vec<&str> = words.iter().map(|word| unquoted(word)).collect();
  match words.as_slice() {
    ["test", path, "-nt", _] | ["[", path, "-nt", _, "]"] => Some(String::from(*path)),
    _ => None,
  }
}

fn unquoted(word: &str) -> &str {
  for quote in ['\'', '"'] {
    if let Some(inner) = word.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote)) {
      return inner;
    }
  }
  word
}

// Whether a run counts lines, `wc -l` ending the text or followed by anything but a letter, digit or hyphen.
fn counts_lines(run: &str) -> bool {
  run.match_indices("wc -l").any(|(at, found)| {
    let after = run[at + found.len()..].chars().next();
    after.is_none_or(|next| !next.is_alphanumeric() && next != '-')
  })
}

// A name with no slash and no .toml ending means <folder>/<name>.toml, sagas/ to start and chapters/ to include; anything
// else is a path.
fn resolve(folder: &str, name: &str) -> String {
  if name.contains('/') || name.ends_with(".toml") { String::from(name) } else { format!("{}/{}.toml", folder, name) }
}

// A saga's name is its file's stem, as `plan` for `sagas/plan.toml`.
fn stem(path: &str) -> String {
  match Path::new(path).file_stem() {
    Some(found) => found.to_string_lossy().into_owned(),
    None => String::from(path),
  }
}

fn state_path(name: &str) -> String {
  format!("{}/{}.toml", STATES, name)
}

fn read_saga(path: &str) -> Result<Saga, String> {
  let text = fs::read_to_string(path).map_err(|error| format!("cannot read {}: {}", path, error))?;
  saga_from(path, &text)
}

// Reads a saga from text, so a reorganizing command can check its edit before writing it.
fn saga_from(path: &str, text: &str) -> Result<Saga, String> {
  let (name, spliced) = splice(path, text, Vec::new())?;
  let mut chapter = Vec::new();
  let mut entries = Vec::new();
  for (index, (id, group, resolves, written, chapters)) in spliced.into_iter().enumerate() {
    let id = match id {
      Some(written) if written.starts_with('@') => return Err(format!("the id {} in {} starts with @, which saga keeps for positions", written, path)),
      Some(written) => written,
      None => format!("@{}", index + 1),
    };
    if entries.iter().any(|entry: &Entry| entry.id == id) {
      return Err(format!("the id {} appears twice in {}", id, path));
    }
    if let Some(target) = &resolves
      && target.starts_with('@')
    {
      return Err(format!("the entry {} in {} resolves {}, a position; give the entry it resolves an id and name that", id, path, target));
    }
    if let Some(target) = &resolves
      && !entries.iter().any(|entry: &Entry| &entry.id == target)
    {
      return Err(format!("the entry {} in {} resolves {}, which names no earlier entry", id, path, target));
    }
    for need in written.iter().flatten() {
      let earlier = !need.starts_with('@') && entries.iter().any(|entry: &Entry| &entry.id == need);
      if !earlier {
        return Err(format!("entry {} in {} needs {}, which is no earlier entry's id", id, path, need));
      }
    }
    let needs = match &written {
      Some(listed) => listed.clone(),
      None => entries.last().map(|before: &Entry| vec![before.id.clone()]).unwrap_or_default(),
    };
    entries.push(Entry {
      id,
      first: chapter.len(),
      count: chapters.len(),
      group,
      resolves,
      needs,
      written: written.is_some(),
    });
    chapter.extend(chapters);
  }
  Ok(Saga { name, chapter, entries })
}

// One top-level entry as spliced: its written id, the label of the group it starts, and its chapters.
type Spliced = (Option<String>, Option<String>, Option<String>, Option<Vec<String>>, Vec<Chapter>);

// Returns a saga file's name and its top-level entries, each included saga spliced in.
// `open` holds the files being spliced right now, so a file meeting itself again is a cycle.
fn splice(path: &str, text: &str, open: Vec<PathBuf>) -> Result<(String, Vec<Spliced>), String> {
  let file: SagaFile = toml::from_str(text).map_err(|error| format!("{} is not a valid saga: {}", path, error))?;
  if file.chapter.is_empty() {
    return Err(format!("{} has no steps", path));
  }

  let canonical = fs::canonicalize(path).map_err(|error| format!("cannot read {}: {}", path, error))?;
  if open.contains(&canonical) {
    return Err(format!("{} includes itself", path));
  }
  if open.len() >= INCLUDE_DEPTH {
    return Err(format!("{} nests includes deeper than {}", path, INCLUDE_DEPTH));
  }
  let mut inside = open.clone();
  inside.push(canonical);

  check_texts(&file.texts, path)?;
  let mut entries = Vec::new();
  for (index, entry) in file.chapter.into_iter().enumerate() {
    let number = index + 1;
    // An included saga is a method whose order is its meaning, so only the started file orders entries by need.
    if !open.is_empty() && entry.needs.is_some() {
      return Err(format!("needs in {} is allowed only in the started saga file", path));
    }
    let by_user = matches!(entry.check, Some(WrittenCheck::User {}));
    let check = entry.check.map(|written| match written {
      WrittenCheck::Command { run, expect, output } => Check::Command { run, expect, output },
      WrittenCheck::File { path } => Check::File { path },
      WrittenCheck::Agent {} | WrittenCheck::User {} => Check::Verdict {},
    });
    check_texts(&entry.texts, path)?;
    let written = [&entry.texts.next, &entry.texts.next_review, &entry.texts.next_dirty];
    let holds_text = written.iter().any(|text| text.is_some());
    match (entry.saga, entry.goal, check) {
      (Some(included), None, None) => {
        if entry.on_dirty.is_some() || holds_text {
          return Err(format!("step {} of {} includes a saga, so it takes no on_dirty or next text", number, path));
        }
        let (_, chapters) = spliced_chapters(&included, inside.clone())?;
        entries.push((entry.id, entry.label, entry.resolves, entry.needs, chapters));
      }
      (None, Some(goal), Some(check)) => {
        let is_agent = matches!(check, Check::Verdict {}) && !by_user;
        let review_text = entry.texts.next_review.is_some() || entry.texts.next_dirty.is_some();
        if is_agent && entry.texts.next.is_some() {
          return Err(format!("step {} of {} holds next, which an agent step takes as next_review and next_dirty", number, path));
        }
        if !is_agent && review_text {
          return Err(format!("step {} of {} holds a next_review or next_dirty, which only an agent step takes", number, path));
        }
        let steps = match entry.on_dirty {
          None => Vec::new(),
          Some(_) if !is_agent => return Err(format!("step {} of {} holds on_dirty, which only an agent step takes", number, path)),
          Some(gate) => fix_steps(&gate, inside.clone())?,
        };
        let texts = Texts {
          next: entry.texts.next.or(file.texts.next.clone()),
          next_review: entry.texts.next_review.or(file.texts.next_review.clone()),
          next_dirty: entry.texts.next_dirty.or(file.texts.next_dirty.clone()),
        };
        entries.push((entry.id, entry.label, entry.resolves, entry.needs, vec![Chapter { goal, check, by_user, steps, texts }]));
      }
      _ => return Err(format!("step {} of {} must hold either saga, or goal and check", number, path)),
    }
  }

  Ok((file.name, entries))
}

// Every chapter of an included saga, spliced.
fn spliced_chapters(included: &str, inside: Vec<PathBuf>) -> Result<(String, Vec<Chapter>), String> {
  let included_path = resolve("chapters", included);
  let included_text = fs::read_to_string(&included_path).map_err(|error| format!("cannot read {}: {}", included_path, error))?;
  let (name, included_entries) = splice(&included_path, &included_text, inside)?;
  let chapters = included_entries.into_iter().flat_map(|(_, _, _, _, chapters)| chapters).collect();
  Ok((name, chapters))
}

// A gate's fix steps, each a command or file check, so no step waits on a reviewer or the user.
fn fix_steps(gate: &str, inside: Vec<PathBuf>) -> Result<Vec<Chapter>, String> {
  let (_, steps) = spliced_chapters(gate, inside)?;
  for step in &steps {
    if matches!(step.check, Check::Verdict {}) {
      return Err(format!("the fix `{}` in {} is an agent or user check; a fix is a command or file check", step.goal, resolve("chapters", gate)));
    }
  }
  Ok(steps)
}

// A text holding a newline would break every reader of the one-line `next:`.
fn check_texts(texts: &Texts, path: &str) -> Result<(), String> {
  let written = [&texts.next, &texts.next_review, &texts.next_dirty];
  if written.iter().any(|text| text.as_deref().is_some_and(|line| line.contains('\n'))) {
    return Err(format!("{} holds a next text with a newline, which must stay one line", path));
  }
  Ok(())
}

fn read_state(name: &str) -> Result<State, String> {
  let path = state_path(name);
  let text = fs::read_to_string(&path).map_err(|error| match error.kind() {
    std::io::ErrorKind::NotFound => format!("no saga named {} is started", name),
    _ => format!("cannot read {}: {}", path, error),
  })?;
  toml::from_str(&text).map_err(|error| format!("{} is not valid: {}", path, error))
}

// Holds the project's state lock until the returned file drops, so one command at a time checks
// the state and writes it, and a start and an advance can never both publish.
fn lock() -> Result<fs::File, String> {
  if !Path::new(STATE_FOLDER).exists() {
    return Err(String::from(NO_SAGA));
  }
  let opened = fs::OpenOptions::new().create(true).truncate(false).write(true).open(LOCK_FILE);
  let file = opened.map_err(|error| format!("cannot open {}: {}", LOCK_FILE, error))?;
  file.lock().map_err(|error| format!("cannot lock {}: {}", LOCK_FILE, error))?;
  maintain();
  Ok(file)
}

// Writes a saga's state by rename, selecting a fresh work checkpoint first whenever the work it stands on changed.
fn write_state(name: &str, state: &State) -> Result<State, String> {
  let written = with_checkpoint(name, state.clone())?;
  let text = toml::to_string(&written).map_err(|error| error.to_string())?;
  write_file(&state_path(name), &text)?;
  Ok(written)
}

// Gives each active entry its work checkpoint: the stored one while its work stands, a fresh one once its chapter, fix
// step or round changes, and for a state from before checkpoints one dated to the state file's own time.
fn with_checkpoint(name: &str, state: State) -> Result<State, String> {
  let stored = read_state(name).ok().filter(|old| old.run == state.run);
  let modified = fs::metadata(state_path(name)).and_then(|found| found.modified()).ok();
  let mut list = actives(&state);
  if list.is_empty() {
    let same = stored.as_ref().is_some_and(|old| old.complete == state.complete && old.entry.is_none());
    let kept = stored.as_ref().and_then(|old| old.checkpoint.clone()).filter(|_| same);
    let checkpoint = checkpoint_for(name, kept, same, modified)?;
    return Ok(State { checkpoint: Some(checkpoint), ..state });
  }
  let before = stored.as_ref().map(actives).unwrap_or_default();
  for active in list.iter_mut() {
    // Stamping an id renames an entry without changing its work, so its stored checkpoint still matches it.
    let old = before.iter().find(|old| old.entry == active.entry || (old.checkpoint.is_some() && old.checkpoint == active.checkpoint));
    let same = old.is_some_and(|old| old.inner == active.inner && old.fixing == active.fixing && old.rejected == active.rejected);
    let kept = old.and_then(|old| old.checkpoint.clone()).filter(|_| same);
    active.checkpoint = Some(checkpoint_for(name, kept, same, modified)?);
  }
  Ok(with_actives(state, list))
}

// The kept checkpoint while its file stands, or else a fresh file, dated to the state file's time for unchanged work.
fn checkpoint_for(name: &str, kept: Option<String>, same: bool, modified: Option<SystemTime>) -> Result<String, String> {
  if let Some(checkpoint) = kept.filter(|path| Path::new(path).is_file()) {
    return Ok(checkpoint);
  }
  let dated = match (same, modified) {
    (true, Some(modified)) => modified,
    _ => SystemTime::now(),
  };
  fs::create_dir_all(CHECKPOINTS).map_err(|error| format!("cannot create {}: {}", CHECKPOINTS, error))?;
  let mut stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos();
  // Two entries can need a fresh checkpoint in one write, so each takes the next free name.
  while Path::new(&format!("{}/{}-{}", CHECKPOINTS, name, stamp)).exists() {
    stamp += 1;
  }
  let path = format!("{}/{}-{}", CHECKPOINTS, name, stamp);
  let file = fs::File::create(&path).map_err(|error| format!("cannot write {}: {}", path, error))?;
  file.set_modified(dated).map_err(|error| format!("cannot date {}: {}", path, error))?;
  Ok(path)
}

// Reads a saga and its state and works out the active chapter from the state's ids and fingerprints,
// refusing any edit to passed or active work, so no unworked chapter ever counts as passed.
fn load(name: &str) -> Result<(Saga, State), String> {
  let stored = read_state(name)?;
  let saga = read_saga(&stored.saga)?;
  let state = settle(&saga, stored)?;
  Ok((saga, state))
}

// Works out the active chapters of a stored state against a saga, as `load` does.
fn settle(saga: &Saga, stored: State) -> Result<State, String> {
  settle_for(saga, stored, None)
}

// Settles as `settle` does, except that an outcome for the entry `deciding` overlooks edits to other active entries'
// work, which stay unaccepted in the state for the next command to refuse.
fn settle_for(saga: &Saga, stored: State, deciding: Option<&str>) -> Result<State, String> {
  if stored.chapter.is_some() {
    let converted = numbered_state(saga, &stored)?;
    return Ok(converted);
  }
  let list = actives(&stored);
  for active in &list {
    if !saga.entries.iter().any(|found| found.id == active.entry) {
      return Err(format!("{} no longer holds the active entry {}; restore it", stored.saga, active.entry));
    }
  }

  // A held chapter stands in an entry worked past, or in an active entry before its active chapter.
  for held in &stored.held {
    let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else {
      return Err(format!("{} no longer holds the held entry {}; restore it", stored.saga, held.id));
    };
    let before_active = list.iter().any(|active| active.entry == held.id && held.inner < active.inner);
    if !(is_worked_past(&stored, &held.id) || before_active) || held.inner >= saga.entries[entry].count {
      return Err(format!("the held step {} of entry {} no longer stands in worked-past work in {}; restore it", held.inner + 1, held.id, stored.saga));
    }
  }

  for superseded in &stored.superseded {
    for id in [&superseded.id, &superseded.by] {
      if !saga.entries.iter().any(|found| &found.id == id) {
        return Err(format!("{} no longer holds the entry {} a superseded step names; restore it", stored.saga, id));
      }
    }
  }

  // Each worked-past entry still holds the chapters that passed, or reopens for chapters appended to it.
  for (position, passed) in stored.passed.iter().enumerate() {
    let Some(entry) = saga.entries.iter().position(|found| found.id == passed.id) else {
      return Err(format!("{} no longer holds the passed entry {}; restore it in {}", stored.saga, passed.id, stored.saga));
    };
    if fingerprint(saga, entry, saga.entries[entry].count) == passed.fingerprint {
      continue;
    }
    let appended = saga.entries[entry].count > passed.chapters && fingerprint(saga, entry, passed.chapters) == passed.fingerprint;
    if !appended && deciding.is_some_and(|id| id != passed.id) {
      continue;
    }
    if !appended {
      return Err(format!("the passed entry {} changed in {}; restore it", passed.id, stored.saga));
    }
    return reopen(saga, &stored, position, entry, deciding);
  }

  for entry in &saga.entries {
    let open = is_worked_past(&stored, &entry.id) || is_active(&stored, &entry.id);
    if let Some(problem) = unmet(saga, &stored, saga.entries.iter().position(|found| found.id == entry.id).unwrap_or_default()).filter(|_| open) {
      return Err(problem);
    }
  }

  for active in list.iter().filter(|active| deciding.is_none_or(|id| id == active.entry)) {
    let entry = saga.entries.iter().position(|found| found.id == active.entry).unwrap_or_default();
    if active.inner >= saga.entries[entry].count {
      return Err(format!("{} now ends before step {}", stored.saga, saga.entries[entry].first + active.inner + 1));
    }
    if active.worked != fingerprint(saga, entry, active.inner + 1) {
      return Err(format!("the active entry {} changed at or before its active step in {}; restore it", active.entry, stored.saga));
    }
  }

  let Some(first) = list.into_iter().next() else {
    // With no entry active, the earliest met one opens, as when a hold an entry waited on passes or an entry is added.
    let state = match next_met(saga, &stored) {
      Some(entry) => place(saga, stored, entry, 0),
      None => finish(stored),
    };
    return Ok(state);
  };
  Ok(with_primary(saga, stored, Some(first)))
}

// Reopens the worked-past entry at `position` for the chapters appended to it, unless an entry that cannot start over
// needs it; an active entry needing it only as the entry before it is displaced and starts over when reached.
fn reopen(saga: &Saga, stored: &State, position: usize, entry: usize, deciding: Option<&str>) -> Result<State, String> {
  let passed = &stored.passed[position];
  let id = &passed.id;
  for other in saga.entries.iter().filter(|other| other.needs.contains(id)) {
    let fixed = is_worked_past(stored, &other.id) || (other.written && is_active(stored, &other.id));
    if fixed {
      return Err(format!("entry {} needs {}, so {} cannot reopen for steps appended to it", other.id, id, id));
    }
  }
  let displaced: Vec<String> = saga.entries.iter().filter(|other| other.needs.contains(id) && is_active(stored, &other.id)).map(|other| other.id.clone()).collect();
  let is_displaced = |found: &String| displaced.contains(found);
  let mut detached = stored.detached.clone();
  let mut list = Vec::new();
  for active in actives(stored) {
    if is_displaced(&active.entry) {
      detached.extend(active.running);
    } else {
      list.push(active);
    }
  }
  let reopened = fresh_active(saga, entry, passed.chapters);
  // The reopened entry takes the displaced one's place, or else stands beside the active ones.
  let primary_gone = stored.entry.as_ref().is_some_and(is_displaced) || stored.entry.is_none();
  if primary_gone {
    list.insert(0, reopened);
  } else {
    list.push(reopened);
  }
  let shrunk = State {
    passed: stored.passed.iter().enumerate().filter(|(index, _)| *index != position).map(|(_, kept)| kept.clone()).collect(),
    held: stored.held.iter().filter(|held| !is_displaced(&held.id)).cloned().collect(),
    rounds: stored.rounds.iter().filter(|record| !is_displaced(&record.id)).cloned().collect(),
    kept: stored.kept.iter().filter(|round| !is_displaced(&round.id)).cloned().collect(),
    detached,
    entry: None,
    others: Vec::new(),
    ..stored.clone()
  };
  let mut rest = list;
  let first = rest.remove(0);
  let reopened_state = set_primary(State { others: rest, ..shrunk }, Some(first));
  settle_for(saga, reopened_state, deciding)
}

// Makes the chapter at `inner` within the entry active.
fn place(saga: &Saga, state: State, entry: usize, inner: usize) -> State {
  State {
    complete: false,
    entry: Some(saga.entries[entry].id.clone()),
    inner: Some(inner),
    worked: Some(fingerprint(saga, entry, inner + 1)),
    at: saga.entries[entry].first + inner,
    // A newly placed chapter is new work, so it never inherits the checkpoint of the chapter before it.
    checkpoint: None,
    ..state
  }
}

fn finish(state: State) -> State {
  State {
    complete: true,
    entry: None,
    inner: None,
    worked: None,
    ..state
  }
}

fn passed_entry(saga: &Saga, entry: usize) -> Passed {
  Passed {
    id: saga.entries[entry].id.clone(),
    fingerprint: fingerprint(saga, entry, saga.entries[entry].count),
    chapters: saga.entries[entry].count,
  }
}

// Unlocks the chapter after the active one, clearing the failure count, the round and any fix step, so none carries over.
fn step(saga: &Saga, state: State) -> State {
  let entry = saga.entries.iter().position(|found| Some(&found.id) == state.entry.as_ref()).unwrap_or_default();
  let inner = state.inner.unwrap_or_default() + 1;
  let cleared = State {
    failures: 0,
    rejected: 0,
    fixing: None,
    findings: Vec::new(),
    ..state
  };
  if inner < saga.entries[entry].count {
    return place(saga, cleared, entry, inner);
  }
  let passed = cleared.passed.iter().cloned().chain(std::iter::once(passed_entry(saga, entry))).collect();
  open_next(saga, State { passed, ..cleared })
}

// The state's own active entry as an Active, none once no entry is active.
fn primary(state: &State) -> Option<Active> {
  Some(Active {
    entry: state.entry.clone()?,
    inner: state.inner.unwrap_or_default(),
    worked: state.worked.clone().unwrap_or_default(),
    failures: state.failures,
    rejected: state.rejected,
    fixing: state.fixing,
    checkpoint: state.checkpoint.clone(),
    findings: state.findings.clone(),
    running: state.running.clone(),
  })
}

// The state with `active` as its own active entry, the one every command's logic works on.
fn with_primary(saga: &Saga, state: State, active: Option<Active>) -> State {
  let at = active.as_ref().and_then(|found| index_of(saga, &found.entry, found.inner)).unwrap_or(state.at);
  State { at, ..set_primary(state, active) }
}

// The state with `active` as its own active entry, its place among the chapters left for the caller to work out.
fn set_primary(state: State, active: Option<Active>) -> State {
  let Some(active) = active else {
    return State {
      entry: None,
      inner: None,
      worked: None,
      failures: 0,
      rejected: 0,
      fixing: None,
      findings: Vec::new(),
      running: None,
      complete: true,
      ..state
    };
  };
  State {
    complete: false,
    entry: Some(active.entry),
    inner: Some(active.inner),
    worked: Some(active.worked),
    failures: active.failures,
    rejected: active.rejected,
    fixing: active.fixing,
    checkpoint: active.checkpoint,
    findings: active.findings,
    running: active.running,
    ..state
  }
}

// The state with each active entry as listed, its own staying its own while listed, so no command's focus moves.
fn with_actives(state: State, list: Vec<Active>) -> State {
  let mut others = Vec::new();
  let mut own = None;
  for active in list {
    if own.is_none() && state.entry.as_ref() == Some(&active.entry) {
      own = Some(active);
    } else {
      others.push(active);
    }
  }
  if own.is_none() && !others.is_empty() {
    own = Some(others.remove(0));
  }
  set_primary(State { others, ..state }, own)
}

// Every active entry, the state's own first, then the others as stored.
fn actives(state: &State) -> Vec<Active> {
  primary(state).into_iter().chain(state.others.iter().cloned()).collect()
}

// The state turned to work on the active entry `id`, every other active entry kept as it was.
fn focus(saga: &Saga, state: State, id: &str) -> State {
  if state.entry.as_deref() == Some(id) {
    return state;
  }
  let Some(place) = state.others.iter().position(|other| other.entry == id) else { return state };
  let mut others = state.others.clone();
  let chosen = others.remove(place);
  others.extend(primary(&state));
  with_primary(saga, State { others, ..state }, Some(chosen))
}

fn is_worked_past(state: &State, id: &str) -> bool {
  state.passed.iter().any(|passed| passed.id == id)
}

fn is_active(state: &State, id: &str) -> bool {
  actives(state).iter().any(|active| active.entry == id)
}

// Why an entry's need is not met, naming the first such need, or none once every need is: a written need once its
// entry is worked past holding nothing for the user, the entry before it once that entry is worked past.
fn unmet(saga: &Saga, state: &State, entry: usize) -> Option<String> {
  let found = &saga.entries[entry];
  for need in &found.needs {
    let why = if !is_worked_past(state, need) {
      "is not done yet"
    } else if found.written && state.held.iter().any(|held| &held.id == need) {
      "holds a step waiting on the user"
    } else {
      continue;
    };
    return Some(format!("entry {} needs {}, which {}", found.id, need, why));
  }
  None
}

// Each entry's held chapters it waits on, by a written need or through a need itself waiting, in chapter order.
fn waiting(saga: &Saga, state: &State) -> Vec<Vec<usize>> {
  let held = held_places(saga, state);
  let mut waits: Vec<Vec<usize>> = Vec::new();
  for entry in &saga.entries {
    let mut found = Vec::new();
    for need in &entry.needs {
      let Some(place) = saga.entries.iter().position(|other| &other.id == need) else { continue };
      if entry.written {
        found.extend(held.iter().filter(|(_, record)| &record.id == need).map(|(index, _)| *index));
      }
      if !is_worked_past(state, need) {
        found.extend(waits[place].iter().copied());
      }
    }
    found.sort();
    found.dedup();
    waits.push(found);
  }
  waits
}

// The earliest entry neither worked past nor active whose needs are all met.
fn next_met(saga: &Saga, state: &State) -> Option<usize> {
  (0..saga.entries.len()).find(|&entry| {
    let id = &saga.entries[entry].id;
    !is_worked_past(state, id) && !is_active(state, id) && unmet(saga, state, entry).is_none()
  })
}

// Once the state's own active entry is worked past, turns to the earliest other active entry, or with none left makes
// the earliest met entry active, or else leaves none active.
fn open_next(saga: &Saga, state: State) -> State {
  let mut others = in_file_order(saga, state.others.clone());
  if !others.is_empty() {
    let promoted = others.remove(0);
    return with_primary(saga, State { others, ..state }, Some(promoted));
  }
  let cleared = State {
    fixing: None,
    failures: 0,
    rejected: 0,
    findings: Vec::new(),
    running: None,
    ..state
  };
  match next_met(saga, &cleared) {
    Some(entry) => place(saga, cleared, entry, 0),
    None => finish(cleared),
  }
}

// Makes the earliest met entry active once nothing is, as when the last hold a blocked entry waited on passes.
fn wake(saga: &Saga, state: State) -> State {
  if !actives(&state).is_empty() {
    return state;
  }
  match next_met(saga, &state) {
    Some(entry) => place(saga, state, entry, 0),
    None => state,
  }
}

// Opens the earliest met entry beside the state's while a review is issued and fewer than PARALLEL_LIMIT are active.
fn open_beside(saga: &Saga, state: State) -> State {
  if actives(&state).len() >= PARALLEL_LIMIT {
    return state;
  }
  let Some(entry) = next_met(saga, &state) else { return state };
  let mut others = state.others.clone();
  others.push(fresh_active(saga, entry, 0));
  State { others, ..state }
}

fn fresh_active(saga: &Saga, entry: usize, inner: usize) -> Active {
  Active {
    entry: saga.entries[entry].id.clone(),
    inner,
    worked: fingerprint(saga, entry, inner + 1),
    failures: 0,
    rejected: 0,
    fixing: None,
    checkpoint: None,
    findings: Vec::new(),
    running: None,
  }
}

fn in_file_order(saga: &Saga, mut list: Vec<Active>) -> Vec<Active> {
  list.sort_by_key(|active| index_of(saga, &active.entry, active.inner).unwrap_or_default());
  list
}

// Whether an entry neither worked past nor active waits on a hold.
fn is_blocked(state: &State, entry: &Entry, waits: &[usize]) -> bool {
  !waits.is_empty() && !is_worked_past(state, &entry.id) && !is_active(state, &entry.id)
}

// ` (needs <m>, <k>)` naming the held chapters an entry waits on.
fn needs_suffix(waits: &[usize]) -> String {
  let listed: Vec<String> = waits.iter().map(|index| (index + 1).to_string()).collect();
  format!(" (needs {})", listed.join(", "))
}

// Moves every held chapter of the entry the passed entry resolves into the superseded chapters.
// Only a pass supersedes, so it runs after the chapter at `index` passes, and only for its entry's last chapter.
fn supersede(saga: &Saga, index: usize, state: State) -> State {
  let Some(entry) = saga.entries.iter().position(|found| found.first + found.count == index + 1) else { return state };
  let Some(target) = saga.entries[entry].resolves.clone() else { return state };
  let by = saga.entries[entry].id.clone();
  let (resolved, held): (Vec<Held>, Vec<Held>) = state.held.iter().cloned().partition(|held| held.id == target);
  let replaced = resolved.into_iter().map(|held| Superseded {
    id: held.id,
    inner: held.inner,
    by: by.clone(),
  });
  let superseded = state.superseded.iter().cloned().chain(replaced).collect();
  State { held, superseded, ..state }
}

// An FNV-1a hash of every field of an entry's first `count` chapters, written out rather than std's
// hasher, whose output may change between Rust releases and would refuse every saved state.
// Each field is hashed after its length, so no text inside one field can pass for a field boundary.
fn fingerprint(saga: &Saga, entry: usize, count: usize) -> String {
  let mut fields = Vec::new();
  if let Some(target) = &saga.entries[entry].resolves {
    fields.push(format!("resolves {}", target));
  }
  for chapter in saga.chapter.iter().skip(saga.entries[entry].first).take(count) {
    fields.push(chapter.goal.clone());
    fields.extend(check_fields(&chapter.check));
    if chapter.by_user {
      fields.push(String::from("by user"));
    }
    // The count closes the steps, so a chapter moved into or out of a gate never hashes like its neighbor.
    if !chapter.steps.is_empty() {
      fields.push(format!("fix steps {}", chapter.steps.len()));
    }
    for step in &chapter.steps {
      fields.push(step.goal.clone());
      fields.extend(check_fields(&step.check));
    }
  }
  let mut hash: u64 = 0xcbf29ce484222325;
  for field in fields {
    for byte in (field.len() as u64).to_le_bytes().into_iter().chain(field.bytes()) {
      hash ^= u64::from(byte);
      hash = hash.wrapping_mul(0x100000001b3);
    }
  }
  format!("{:016x}", hash)
}

// One entry's id and every chapter's fingerprint together, so an edit anywhere in its work changes it, while guidance
// and every other entry do not.
fn entry_whole(saga: &Saga, id: &str) -> String {
  let Some(entry) = saga.entries.iter().position(|found| found.id == id) else { return String::new() };
  hash_key(&format!("{} {}", id, fingerprint(saga, entry, saga.entries[entry].count)))
}

fn check_fields(check: &Check) -> Vec<String> {
  match check {
    Check::Command { run, expect, output } => {
      // Output folds into the expect field, so a command check always hashes as three fields and one without `output`
      // keeps the fingerprint it had before the field existed.
      let mut expected = describe_expect(expect);
      if let Some(output) = output {
        expected = format!("{}\0output\0{}", expected, output);
      }
      vec![String::from("command"), run.clone(), expected]
    }
    Check::File { path } => vec![String::from("file"), path.clone()],
    Check::Verdict {} => vec![String::from("verdict")],
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::time::Duration;

  #[test]
  fn a_check_that_ran_meets_the_exit_it_expects() {
    assert!(check_met(Some(true), &Expect::Pass));
    assert!(check_met(Some(false), &Expect::Fail));
  }

  #[test]
  fn a_check_that_ran_misses_the_exit_it_does_not_expect() {
    assert!(!check_met(Some(false), &Expect::Pass));
    assert!(!check_met(Some(true), &Expect::Fail));
  }

  #[test]
  fn a_check_that_never_finished_meets_no_expectation_not_even_fail() {
    assert!(!check_met(None, &Expect::Pass));
    assert!(!check_met(None, &Expect::Fail));
  }

  #[test]
  fn a_deadline_is_past_once_the_limit_has_elapsed() {
    assert!(past_deadline(1_000, 2_000, Duration::from_millis(1_000)));
  }

  #[test]
  fn a_deadline_is_not_past_one_millisecond_before_the_limit() {
    assert!(!past_deadline(1_000, 1_999, Duration::from_millis(1_000)));
  }

  #[test]
  fn a_clock_behind_the_start_is_not_past_the_deadline() {
    assert!(!past_deadline(2_000, 1_000, Duration::from_millis(1)));
  }
}

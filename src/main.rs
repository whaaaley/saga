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
const USAGE: &str = "usage: saga init | start [--force] <saga> | current [--saga <name>] | advance [--saga <name>] [--chapter <n>] | verdict [--saga <name>] [--chapter <n>] clean | verdict [--saga <name>] [--chapter <n>] dirty <reason> | status [--saga <name>] [--marks] | resolve [--saga <name>] <k> | list | drop [--force] <name> | add [--saga <name>] (--before | --after) <n> '<table>' | move [--saga <name>] <n> (--before | --after) <m> | label [--saga <name>] <n> '<text>' | accept [--saga <name>] [--yes] | window [<project>...]";
const HELD_NEXT: &str = "next: tell the user these chapters wait on them, then stop";
const CLEAN_HINT: &str = "the clean verdict passes this chapter on the next saga advance";
const EDITED: &str = "saga status shows the new order and numbers";
const NO_DODGE: &str = "add or move an entry to get past a failing chapter";
const ACCEPT_HINT: &str = "accept is the user's sign-off: run saga accept --yes only once the user approves the change in chat";
const SKILL_LINE: &str = "skill: read saga's SKILL.md before acting on this output";
const NO_SELF_VERDICT: &str = "record a verdict yourself";
const HAND_OFF: &str = "hand the work to your reviewer, naming the chapter and what changed and asking it to number each finding and open it with the path:line it concerns; the reviewer records its verdict with saga verdict and tells you, and the chapter waits until it does";

// A saga as written, where each chapter is either its own goal and check or another saga to splice in.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SagaFile {
  name: String,
  #[serde(flatten)]
  texts: Texts,
  chapter: Vec<ChapterEntry>,
}

// The `next:` lines a saga writes in place of the built-in ones, each for one state of a chapter.
#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
struct Texts {
  next: Option<String>,
  next_review: Option<String>,
  next_clean: Option<String>,
  next_dirty: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChapterEntry {
  id: Option<String>,
  label: Option<String>,
  goal: Option<String>,
  check: Option<Check>,
  saga: Option<String>,
  by: Option<String>,
  on_dirty: Option<String>,
  resolves: Option<String>,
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
}

#[derive(Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Check {
  Command {
    run: String,
    #[serde(default)]
    expect: Expect,
    output: Option<String>,
  },
  File {
    path: String,
  },
  // A struct variant, so a field such as `output` on a verdict check is refused like any unknown field.
  Verdict {},
}

#[derive(Deserialize, Default, PartialEq)]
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
  #[serde(skip_serializing_if = "Option::is_none")]
  verdict: Option<Verdict>,
  // The active chapter's place among the spliced chapters, worked out by `load`.
  #[serde(skip)]
  at: usize,
}

// A top-level entry the agent has worked past, each of its chapters passed or held.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Passed {
  id: String,
  fingerprint: String,
  chapters: usize,
}

// A chapter set aside for the user: its entry, its place in that entry, why, and any verdict recorded on it since.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Held {
  id: String,
  inner: usize,
  reason: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  verdict: Option<Verdict>,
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

#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct Verdict {
  clean: bool,
  reason: String,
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
    ["init"] => init(),
    ["init", ..] => Err(String::from(USAGE)),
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
        for line in hint_lines("run saga status to see every started saga and its chapters", &[String::from("edit the state under .saga/state to get past a refusal")]) {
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
  let mut events = vec![format!("Chapter {} passed: {}", number, goal)];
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
  match words.as_slice() {
    ["start", "--force", saga] if bare => start(saga, true),
    ["start", saga] if bare => start(saga, false),
    ["current"] => current(chosen),
    ["advance"] => advance(chosen),
    ["advance", "--chapter", number] => advance_held(chosen, number),
    ["verdict", "clean"] => verdict(chosen, true, String::new()),
    ["verdict", "dirty", reason] => verdict(chosen, false, reason.to_string()),
    ["verdict", "--chapter", number, "clean"] => verdict_held(chosen, number, true, String::new()),
    ["verdict", "--chapter", number, "dirty", reason] => verdict_held(chosen, number, false, reason.to_string()),
    ["status"] => status(chosen, false),
    ["status", "--marks"] => status(chosen, true),
    ["list"] if bare => list(),
    ["drop", "--force", name] if bare => drop_saga(name, true),
    ["drop", name] if bare => drop_saga(name, false),
    ["add", side, number, table] => add(chosen, side, number, table),
    ["move", number, side, target] => move_entry(chosen, number, side, target),
    ["label", number, text] => label(chosen, number, text),
    ["resolve", number] => resolve_finding(chosen, number),
    ["accept"] => accept(chosen, false),
    ["accept", "--yes"] => accept(chosen, true),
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
  let path = resolve(argument);
  let name = stem(&path);
  if name.chars().any(|letter| letter.is_whitespace()) {
    return Err(format!("the saga name `{}` holds whitespace; rename {}", name, path));
  }
  let saga = read_saga(&path)?;

  fs::create_dir_all(STATES).map_err(|error| error.to_string())?;
  let _lock = lock()?;
  let replacing = Path::new(&state_path(&name)).exists();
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
    passed: Vec::new(),
    held: Vec::new(),
    rounds: Vec::new(),
    superseded: Vec::new(),
    findings: Vec::new(),
    kept: Vec::new(),
    verdict: None,
    at: 0,
  };
  let state = place(&saga, fresh, 0, 0);
  fs::write(format!("{}/.gitignore", STATE_FOLDER), "*\n").map_err(|error| error.to_string())?;
  write_state(&name, &state)?;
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
    Lifecycle::InProgress => print_chapter(saga, state, name)?,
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
  print_held_guide(name)
}

fn print_held_guide(name: &str) -> Result<(), String> {
  let hint = "held chapters wait on the user's sign-off, given in chat or with the window's buttons; once the user approves one in chat, pass it with saga verdict --chapter or saga advance --chapter";
  let dont = String::from("run saga accept, saga verdict --chapter or saga advance --chapter before the user approves it");
  print_named(hint_lines(hint, &[dont]), name)?;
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

fn advance(chosen: Option<String>) -> Outcome {
  let Some(name) = pick(chosen)? else {
    print_waiting()?;
    return Ok(0);
  };
  let before = read_state(&name)?;
  let (saga, state) = load(&name)?;

  if state.complete {
    print_saga(&saga, &state, &name)?;
    return Ok(0);
  }

  let open = state.findings.iter().filter(|finding| !finding.resolved).count();
  if state.fixing.is_none() && open > 0 {
    println!("not yet: {} findings open", open);
    print_guide(&saga, &state, &name)?;
    return Ok(1);
  }

  let chapter = &saga.chapter[state.at];
  let working = match state.fixing {
    Some(index) => &chapter.steps[index],
    None => chapter,
  };
  let checked = run_check(&working.check, &state, &name);

  let (_lock, fresh) = unchanged(&name, &before, &saga)?;

  let failures = state.failures + 1;
  let number = state.at + 1;
  let held_reason = match (&checked, state.fixing) {
    (Ok(()), Some(index)) => {
      let moved = if index + 1 < chapter.steps.len() {
        State { fixing: Some(index + 1), ..state }
      } else {
        State { fixing: None, verdict: None, ..state }
      };
      write_state(&name, &moved)?;
      print_saga(&fresh, &moved, &name)?;
      return Ok(0);
    }
    (Ok(()), None) => None,
    (Err(_), None) if chapter.by_user => Some(String::from("by user")),
    (Err(why), _) if failures >= HOLD_AFTER => Some(why.clone()),
    (Err(why), _) => {
      // Only a dirty verdict the review read is a rejected review, which opens a round and any fix steps.
      let rejected = state.fixing.is_none() && matches!(state.verdict, Some(Verdict { clean: false, .. }));
      let entering = rejected && !chapter.steps.is_empty();
      let (state, findings) = match (&state.verdict, rejected) {
        (Some(verdict), true) => {
          let findings = split_findings(&verdict.reason);
          (keep_findings(state), findings)
        }
        _ => {
          let findings = state.findings.clone();
          (state, findings)
        }
      };
      let failed = State {
        findings,
        failures,
        rejected: if rejected { state.rejected + 1 } else { state.rejected },
        fixing: if entering { Some(0) } else { state.fixing },
        ..state
      };
      write_state(&name, &failed)?;
      println!("not yet: {}", why);
      if entering {
        print_saga(&fresh, &failed, &name)?;
      } else {
        print_guide(&fresh, &failed, &name)?;
      }
      return Ok(1);
    }
  };

  let goal = chapter.goal.clone();
  // A dirty verdict that holds the chapter is a round of its own, kept as the last one.
  let holding_review = state.fixing.is_none() && held_reason.is_some() && matches!(state.verdict, Some(Verdict { clean: false, .. }));
  let mut state = keep_findings(state);
  if let (Some(verdict), true) = (&state.verdict, holding_review) {
    let round = Kept {
      id: state.entry.clone().unwrap_or_default(),
      inner: state.inner.unwrap_or_default(),
      round: state.rejected + 1,
      findings: split_findings(&verdict.reason),
    };
    state.kept.push(round);
  }
  let worked = record_rounds(state);
  let state = match &held_reason {
    Some(reason) => step(&saga, hold(worked, reason.clone())),
    None => {
      let index = worked.at;
      supersede(&saga, index, step(&saga, worked))
    }
  };
  write_state(&name, &state)?;
  let events = match held_reason {
    Some(_) => vec![format!("Chapter {} held: {}", number, goal)],
    None => passed_events(number, &goal, &state),
  };
  record(&name, &events);

  if let Some(reason) = held_reason {
    println!("held chapter {}: {}", number, reason);
  }
  print_saga(&fresh, &state, &name)?;
  Ok(0)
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

// Sets the active chapter aside for the user, so advance moves past it rather than looping on it.
fn hold(state: State, reason: String) -> State {
  let held = Held {
    id: state.entry.clone().unwrap_or_default(),
    inner: state.inner.unwrap_or_default(),
    reason,
    verdict: None,
  };
  let all = state.held.iter().cloned().chain(std::iter::once(held)).collect();
  State { held: all, ..state }
}

fn verdict(chosen: Option<String>, clean: bool, reason: String) -> Outcome {
  let _lock = lock()?;
  let Some(name) = pick(chosen)? else {
    return Err(String::from("no saga is in progress"));
  };
  let (saga, state) = load(&name)?;

  if state.complete {
    return Err(String::from("the saga has no active chapter"));
  }

  if !matches!(saga.chapter[state.at].check, Check::Verdict {}) {
    return Err(format!("chapter {} is not checked by a verdict", state.at + 1));
  }

  // A clean verdict ends any fix steps, returning the chapter to its review; a dirty one keeps the current step.
  let fixing = if clean { None } else { state.fixing };
  let dirty = format!("Dirty verdict on chapter {}: {}", state.at + 1, reason);
  // A dirty verdict during fix steps stays in its round, so it replaces that round's findings rather than keeping them.
  let replacing = !clean && state.fixing.is_some();
  let findings = if replacing { split_findings(&reason) } else { Vec::new() };
  let state = if replacing { state } else { keep_findings(state) };
  let recorded = State {
    verdict: Some(Verdict { clean, reason }),
    fixing,
    findings,
    ..state
  };
  write_state(&name, &recorded)?;
  if !clean {
    record(&name, &[dirty]);
  }
  print_after(&saga, &recorded, &name)?;
  Ok(0)
}

// The saga a `--chapter` command acts on: the one named, or else the one started saga holding any chapter.
fn pick_held(chosen: Option<String>) -> Result<String, String> {
  if let Some(name) = chosen {
    check_started(&name)?;
    return Ok(name);
  }
  let mut holding = Vec::new();
  for name in started()? {
    if !load(&name)?.1.held.is_empty() {
      holding.push(name);
    }
  }
  match holding.as_slice() {
    [only] => Ok(only.clone()),
    [] => Err(String::from("no started saga holds a chapter")),
    _ => Err(format!("several sagas hold chapters: {}; name one with --saga", holding.join(", "))),
  }
}

// The place in `held` of the held chapter numbered `number` in saga status.
fn held_target(saga: &Saga, state: &State, number: &str) -> Result<usize, String> {
  let wanted: usize = number.parse().map_err(|_| format!("{} is not a chapter number", number))?;
  if wanted == 0 || wanted > saga.chapter.len() {
    return Err(format!("{} has no chapter {}", saga.name, number));
  }
  state.held.iter().position(|held| held_index(saga, held) + 1 == wanted).ok_or_else(|| format!("chapter {} is not held", wanted))
}

// Records a verdict on a held chapter: clean passes it, dirty keeps it held with the reason.
fn verdict_held(chosen: Option<String>, number: &str, clean: bool, reason: String) -> Outcome {
  let _lock = lock()?;
  let name = pick_held(chosen)?;
  let (saga, state) = load(&name)?;
  let target = held_target(&saga, &state, number)?;
  let index = held_index(&saga, &state.held[target]);
  if !matches!(saga.chapter[index].check, Check::Verdict {}) {
    return Err(format!("chapter {} is not checked by a verdict", index + 1));
  }
  let goal = saga.chapter[index].goal.clone();
  let dirty = format!("Dirty verdict on chapter {}: {}", index + 1, reason);
  let held = if clean {
    without(&state.held, target)
  } else {
    let mut kept = state.held.clone();
    kept[target].verdict = Some(Verdict { clean, reason });
    kept
  };
  let written = State { held, ..state };
  let written = if clean { supersede(&saga, index, written) } else { written };
  write_state(&name, &written)?;
  let events = if clean { passed_events(index + 1, &goal, &written) } else { vec![dirty] };
  record(&name, &events);
  print_after(&saga, &written, &name)?;
  Ok(0)
}

// Runs a held chapter's own check again, against its own verdict, and passes it on success.
fn advance_held(chosen: Option<String>, number: &str) -> Outcome {
  let name = pick_held(chosen)?;
  let before = read_state(&name)?;
  let (saga, state) = load(&name)?;
  let target = held_target(&saga, &state, number)?;
  let index = held_index(&saga, &state.held[target]);
  let own = State {
    verdict: state.held[target].verdict.clone(),
    ..state.clone()
  };
  if let Err(why) = run_check(&saga.chapter[index].check, &own, &name) {
    println!("not yet: {}", why);
    print_after(&saga, &state, &name)?;
    return Ok(1);
  }

  let (_lock, _) = unchanged(&name, &before, &saga)?;
  let goal = saga.chapter[index].goal.clone();
  let written = supersede(&saga, index, State { held: without(&state.held, target), ..state });
  write_state(&name, &written)?;
  record(&name, &passed_events(index + 1, &goal, &written));
  println!("passed chapter {}", index + 1);
  print_after(&saga, &written, &name)?;
  Ok(0)
}

// Takes the lock after a check ran, refusing when the state or saga changed meanwhile: a check can run for minutes, a
// verdict recorded meanwhile is the newer word, and an edited saga could make the successor worked out the wrong one.
// Returns the saga as read now, whose guidance may have changed without changing its work.
fn unchanged(name: &str, before: &State, saga: &Saga) -> Result<(fs::File, Saga), String> {
  let held = lock()?;
  if &read_state(name)? != before {
    return Err(String::from("the saga changed while the check ran"));
  }
  let fresh = read_saga(&before.saga)?;
  if &fresh != saga {
    return Err(format!("{} changed while the check ran; run saga advance again", before.saga));
  }
  Ok((held, fresh))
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
      print_marks(&saga, name);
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

// One line per chapter: `gate` for a check saga runs itself, `free-form` for a verdict, which rests on someone's word.
fn print_marks(saga: &Saga, name: &str) {
  for (index, chapter) in saga.chapter.iter().enumerate() {
    let mark = if matches!(chapter.check, Check::Verdict {}) { "free-form" } else { "gate" };
    println!("{} {} {}", name, index + 1, mark);
  }
}

fn print_status(saga: &Saga, state: &State) {
  let held: Vec<usize> = held_places(saga, state).into_iter().map(|(index, _)| index).collect();
  println!("{}", saga.name);
  for entry in &saga.entries {
    if let Some(group) = &entry.group {
      println!("group: {}", group);
    }
    for (index, chapter) in saga.chapter.iter().enumerate().skip(entry.first).take(entry.count) {
      let replaced = state.superseded.iter().find(|record| index_of(saga, &record.id, record.inner) == Some(index));
      if let Some(record) = replaced {
        let by = saga.entries.iter().find(|found| found.id == record.by).map_or(0, |found| found.first + found.count);
        println!("  superseded {}. {} (by {})", index + 1, chapter.goal, by);
        continue;
      }
      let label = if held.contains(&index) {
        "held"
      } else if state.complete || index < state.at {
        "passed"
      } else if index == state.at {
        "active"
      } else {
        "locked"
      };
      println!("  {:<7} {}. {}{}{}", label, index + 1, chapter.goal, round_suffix(saga, state, index, label), resolves_suffix(saga, state, entry, index));
      if label == "active" {
        print_steps(chapter, state);
      }
      for round in state.kept.iter().filter(|round| index_of(saga, &round.id, round.inner) == Some(index)) {
        print_round(round.round, &round.findings);
      }
      if label == "active" && !state.findings.is_empty() {
        print_round(state.rejected, &state.findings);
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

// The library `saga init` copies, in name order, each saga's file as this repository holds it.
const LIBRARY: [(&str, &str); 16] = [
  ("bugfix", include_str!("../sagas/bugfix.toml")),
  ("commit", include_str!("../sagas/commit.toml")),
  ("contract", include_str!("../sagas/contract.toml")),
  ("demo", include_str!("../sagas/demo.toml")),
  ("design", include_str!("../sagas/design.toml")),
  ("feature", include_str!("../sagas/feature.toml")),
  ("plan", include_str!("../sagas/plan.toml")),
  ("polish", include_str!("../sagas/polish.toml")),
  ("probe", include_str!("../sagas/probe.toml")),
  ("prove", include_str!("../sagas/prove.toml")),
  ("review", include_str!("../sagas/review.toml")),
  ("screens", include_str!("../sagas/screens.toml")),
  ("tdd", include_str!("../sagas/tdd.toml")),
  ("tweak", include_str!("../sagas/tweak.toml")),
  ("ui-feature", include_str!("../sagas/ui-feature.toml")),
  ("ui-tweak", include_str!("../sagas/ui-tweak.toml")),
];

fn init() -> Outcome {
  fs::create_dir_all("sagas").map_err(|error| format!("cannot create sagas: {}", error))?;
  for (name, text) in LIBRARY {
    let path = format!("sagas/{}.toml", name);
    if Path::new(&path).exists() {
      println!("kept {}", path);
      continue;
    }
    fs::write(&path, text).map_err(|error| format!("cannot write {}: {}", path, error))?;
    println!("wrote {}", path);
  }
  print_lines(hint_lines("saga start <name> begins one of the sagas in sagas/", &[]));
  Ok(0)
}

fn drop_saga(name: &str, force: bool) -> Outcome {
  let _lock = lock()?;
  check_started(name)?;
  if !force && lifecycle(&load(name)?.1) != Lifecycle::Complete {
    return Err(format!("{} is not complete; finish it or drop it with --force", name));
  }
  fs::remove_file(state_path(name)).map_err(|error| format!("cannot remove {}: {}", state_path(name), error))?;
  match fs::remove_file(history_path(name)) {
    Err(error) if error.kind() != std::io::ErrorKind::NotFound => warn(format!("cannot remove {}: {}", history_path(name), error)),
    _ => {}
  }
  println!("dropped {}", name);
  print_lines(hint_lines("saga current prints the active chapter's goal and next step", &[]));
  Ok(0)
}

fn add(chosen: Option<String>, side: &str, number: &str, table: &str) -> Outcome {
  let after = side_of(side)?;
  let parsed: toml_edit::DocumentMut = format!("entry = {}", table).parse().map_err(|error| format!("`{}` is not a TOML inline table: {}", table, error))?;
  let Some(inline) = parsed["entry"].as_inline_table() else {
    return Err(format!("`{}` is not a TOML inline table, such as '{{ goal = \"...\", check = {{ kind = \"verdict\" }} }}'", table));
  };
  let added = inline.clone().into_table();
  let code = reshape(chosen, |saga, state, tables| {
    let target = entry_of(saga, number)?;
    let position = if after { target + 1 } else { target };
    if position < first_open(state) {
      return Err(String::from("an entry can be added only after the active entry"));
    }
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
  let code = reshape(chosen, |saga, state, tables| {
    let source = entry_of(saga, number)?;
    let destination = entry_of(saga, target)?;
    if source < state.passed.len() {
      return Err(format!("chapter {} has passed, so its entry stays where it was worked", number));
    }
    if !state.complete && source == state.passed.len() {
      return Err(format!("chapter {} is in the active entry, which stays where the agent is working", number));
    }
    let beside = if after { destination + 1 } else { destination };
    // Taking the entry out first shifts every later place down by one.
    let position = if source < beside { beside - 1 } else { beside };
    if position < first_open(state) {
      return Err(String::from("an entry can be moved only after the active entry"));
    }
    let mut reshaped = tables;
    let moved = reshaped.remove(source);
    reshaped.insert(position, moved);
    Ok(reshaped)
  })?;
  print_lines(hint_lines(EDITED, &[String::from(NO_DODGE)]));
  Ok(code)
}

fn label(chosen: Option<String>, number: &str, text: &str) -> Outcome {
  let code = reshape(chosen, |saga, _, tables| {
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

// The first place a new or moved entry may stand: after the active entry, or after every passed one once complete.
// Records new fingerprints for passed or active work the saga files changed under, the user's command for a
// deliberate edit, listing the changed entries first and writing only with --yes.
fn accept(chosen: Option<String>, yes: bool) -> Outcome {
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
  let stored = read_state(&name)?;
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
  let mut worked = stored.worked.clone();
  if let Some(active_id) = &stored.entry {
    let Some(entry) = saga.entries.iter().position(|found| &found.id == active_id) else {
      return Err(format!("{} no longer holds the active entry {}; restore it", stored.saga, active_id));
    };
    let inner = stored.inner.unwrap_or_default();
    if inner >= saga.entries[entry].count {
      return Err(format!("{} now ends the active entry {} before its active chapter", stored.saga, active_id));
    }
    let now = fingerprint(&saga, entry, inner + 1);
    if worked.as_ref() != Some(&now) {
      changed.push(entry);
    }
    worked = Some(now);
  }
  let accepted = State { passed, worked, ..stored.clone() };
  settle(&saga, accepted.clone())?;

  let word = if yes { "accepted" } else { "changed" };
  if yes {
    write_state(&name, &accepted)?;
  }
  for entry in changed {
    let first = saga.entries[entry].first;
    println!("{} {}. {}", word, first + 1, saga.chapter[first].goal);
  }
  print_lines(hint_lines(ACCEPT_HINT, &[]));
  Ok(if yes { 0 } else { 1 })
}

// Marks one of the active chapter's findings resolved, the worker's own record of fixing it.
fn resolve_finding(chosen: Option<String>, number: &str) -> Outcome {
  let _lock = lock()?;
  let Some(name) = pick(chosen)? else {
    return Err(String::from("no saga is in progress"));
  };
  let (saga, state) = load(&name)?;
  let wanted: usize = number.parse().map_err(|_| format!("{} is not a finding number", number))?;
  let Some(place) = wanted.checked_sub(1).filter(|place| *place < state.findings.len()) else {
    return Err(format!("the active chapter holds no finding {}", wanted));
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

fn first_open(state: &State) -> usize {
  if state.complete { state.passed.len() } else { state.passed.len() + 1 }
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
  let wanted: usize = number.parse().map_err(|_| format!("{} is not a chapter number", number))?;
  let found = saga.entries.iter().position(|entry| wanted > entry.first && wanted <= entry.first + entry.count);
  found.ok_or(format!("{} has no chapter {}", saga.name, number))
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
fn reshape(chosen: Option<String>, edit: impl Fn(&Saga, &State, Vec<toml_edit::Table>) -> Result<Vec<toml_edit::Table>, String>) -> Outcome {
  let _lock = lock()?;
  let Some(name) = pick(chosen)? else {
    return Err(String::from("every started saga is complete; name one with --saga"));
  };
  let (saga, state) = load(&name)?;
  let text = fs::read_to_string(&state.saga).map_err(|error| format!("cannot read {}: {}", state.saga, error))?;
  let mut document: toml_edit::DocumentMut = text.parse().map_err(|error| format!("{} is not valid TOML: {}", state.saga, error))?;
  let Some(chapters) = document["chapter"].as_array_of_tables_mut() else {
    return Err(format!("{} holds no [[chapter]] tables", state.saga));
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
  saga_from(&state.saga, &written)?;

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
  let restamped = State {
    passed,
    held,
    rounds,
    kept,
    superseded,
    entry: state.entry.clone().map(renamed),
    ..state
  };
  write_file(&restamped.saga, &written)?;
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
      return Err(format!("{} now ends before chapter {}", state.saga, index + 1));
    }
    let converted = State {
      chapter: None,
      passed: passed_through(saga.entries.len()),
      ..state.clone()
    };
    return Ok(finish(converted));
  }
  let Some(entry) = saga.entries.iter().position(|found| index < found.first + found.count) else {
    return Err(format!("{} now ends before chapter {}", state.saga, index + 1));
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

fn run_check(check: &Check, state: &State, name: &str) -> Result<(), String> {
  match check {
    Check::Command { run, expect, output } => {
      let mut command = Command::new("sh");
      command.arg("-c").arg(run).env("SAGA_STATE", state_path(name));
      let ran = match output {
        Some(_) => command.stderr(Stdio::inherit()).output().map(|ran| (ran.status, Some(ran.stdout))),
        None => command.status().map(|status| (status, None)),
      };
      let (status, printed) = ran.map_err(|error| format!("could not run `{}`: {}", run, error))?;
      let met = match expect {
        Expect::Pass => status.success(),
        Expect::Fail => !status.success(),
      };
      let exited = format!("`{}` exited with {}, expected {}", run, status, describe_expect(expect));
      let (Some(wanted), Some(printed)) = (output, printed) else { return if met { Ok(()) } else { Err(exited) } };
      let actual = String::from_utf8_lossy(&printed);
      let actual = actual.trim_end();
      let compared = format!("expected output {}, got {}", wanted, actual);
      if !met {
        return Err(format!("{}\n{}", exited, compared));
      }
      if actual == wanted { Ok(()) } else { Err(format!("`{}` printed other output\n{}", run, compared)) }
    }
    Check::File { path } => {
      if Path::new(path).is_file() {
        Ok(())
      } else {
        Err(format!("{} is not a file", path))
      }
    }
    Check::Verdict {} => match &state.verdict {
      None => Err(String::from("no verdict is recorded; a reviewer runs `saga verdict`")),
      Some(verdict) if verdict.clean => Ok(()),
      Some(verdict) => Err(format!("the reviewer's verdict is dirty: {}", verdict.reason)),
    },
  }
}

fn print_chapter(saga: &Saga, state: &State, name: &str) -> Result<(), String> {
  let chapter = &saga.chapter[state.at];
  let place = format!("{}: chapter {} of {}", saga.name, state.at + 1, saga.chapter.len());
  let working = match state.fixing {
    Some(index) => {
      println!("{}, fix step {} of {}", place, index + 1, chapter.steps.len());
      &chapter.steps[index]
    }
    None => {
      println!("{}", place);
      chapter
    }
  };
  if state.rejected > 0 {
    println!("round: {}", state.rejected + 1);
  }
  println!("goal: {}", working.goal);
  println!("check: {}", describe_check(&working.check));
  for (index, finding) in state.findings.iter().enumerate() {
    println!("finding: {}. {} ({})", index + 1, finding.text, if finding.resolved { "resolved" } else { "open" });
  }
  if let Some(Verdict { clean: false, reason }) = &state.verdict {
    println!("dirty verdict: {}", reason);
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
  let dirty = Some(Verdict { clean: false, reason: String::new() });
  let (hint, donts, next) = match (&working.check, state.fixing, open) {
    (Check::Verdict {}, None, true) => (
      String::from("each finding is a subtask; fix it, then mark it with saga resolve <k>, and once all are resolved hand the work back to your reviewer"),
      vec![String::from("resolve a finding you have not fixed"), String::from(NO_SELF_VERDICT)],
      String::from("fix each open finding, then run saga resolve <k> for it"),
    ),
    (Check::Verdict {}, _, _) if !state.findings.is_empty() => (String::from(HAND_OFF), vec![String::from(NO_SELF_VERDICT)], next_action(working, &dirty)),
    (Check::Verdict {}, _, _) if matches!(state.verdict, Some(Verdict { clean: true, .. })) => (String::from(CLEAN_HINT), Vec::new(), next_action(working, &state.verdict)),
    (Check::Verdict {}, _, _) if working.by_user && state.verdict.is_none() => (
      String::from("this chapter waits on the user's own verdict, which no reviewer records"),
      vec![String::from(NO_SELF_VERDICT)],
      next_action(working, &state.verdict),
    ),
    (Check::Verdict {}, _, _) => (String::from(HAND_OFF), vec![String::from(NO_SELF_VERDICT)], next_action(working, &state.verdict)),
    (Check::Command { .. } | Check::File { .. }, _, _) => (
      format!("saga advance runs this check itself, so the chapter passes only once its check holds: {}", describe_check(&working.check)),
      vec![String::from("edit the saga file or its check to make it pass")],
      next_action(working, &state.verdict),
    ),
  };
  let mut lines = hint_lines(&hint, &donts);
  lines.push(format!("next: {}", next));
  print_named(lines, name)
}

// The chapter's own text for its state, or else saga's built-in one.
fn next_action(chapter: &Chapter, verdict: &Option<Verdict>) -> String {
  let texts = &chapter.texts;
  let (written, built_in) = match (&chapter.check, verdict) {
    (Check::Verdict {}, None) if chapter.by_user => (&texts.next_review, "show the user the work, then run saga advance, which holds this chapter for the user's verdict"),
    (Check::Verdict {}, None) => (&texts.next_review, "ask your reviewer to run saga verdict, never recording a verdict yourself, then run saga advance"),
    (Check::Verdict {}, Some(verdict)) if verdict.clean => (&texts.next_clean, "run saga advance"),
    (Check::Verdict {}, Some(_)) => (
      &texts.next_dirty,
      "address the reviewer's reason, then ask your reviewer to review again, never recording a verdict yourself, then run saga advance",
    ),
    (Check::Command { .. } | Check::File { .. }, _) => (&texts.next, "work toward the goal, then run saga advance"),
  };
  written.clone().unwrap_or_else(|| String::from(built_in))
}

// Names the saga in every `saga advance`, `saga verdict` and `saga resolve` a text gives that names none yet.
fn with_saga(text: &str, name: &str) -> String {
  let flag = format!(" --saga {}", shell_quoted(name));
  let mut named = String::from(text);
  for command in ["saga advance", "saga verdict", "saga resolve", "saga accept"] {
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
    Check::Verdict {} => String::from("verdict clean from a reviewer"),
  }
}

fn describe_expect(expect: &Expect) -> String {
  match expect {
    Expect::Pass => String::from("pass"),
    Expect::Fail => String::from("fail"),
  }
}

// A name with no slash and no .toml ending means sagas/<name>.toml; anything else is a path.
fn resolve(name: &str) -> String {
  if name.contains('/') || name.ends_with(".toml") { String::from(name) } else { format!("sagas/{}.toml", name) }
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
  for (index, (id, group, resolves, chapters)) in spliced.into_iter().enumerate() {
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
    entries.push(Entry {
      id,
      first: chapter.len(),
      count: chapters.len(),
      group,
      resolves,
    });
    chapter.extend(chapters);
  }
  Ok(Saga { name, chapter, entries })
}

// One top-level entry as spliced: its written id, the label of the group it starts, and its chapters.
type Spliced = (Option<String>, Option<String>, Option<String>, Vec<Chapter>);

// Returns a saga file's name and its top-level entries, each included saga spliced in.
// `open` holds the files being spliced right now, so a file meeting itself again is a cycle.
fn splice(path: &str, text: &str, open: Vec<PathBuf>) -> Result<(String, Vec<Spliced>), String> {
  let file: SagaFile = toml::from_str(text).map_err(|error| format!("{} is not a valid saga: {}", path, error))?;
  if file.chapter.is_empty() {
    return Err(format!("{} has no chapters", path));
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
    let by_user = match (entry.by.as_deref(), &entry.check) {
      (None, _) => false,
      (Some("user"), Some(Check::Verdict {})) => true,
      (Some("user"), _) => return Err(format!("chapter {} of {} holds by = \"user\", which only a verdict check takes", number, path)),
      (Some(other), _) => return Err(format!("chapter {} of {} holds by = \"{}\"; the only value is \"user\"", number, path, other)),
    };
    check_texts(&entry.texts, path)?;
    let written = [&entry.texts.next, &entry.texts.next_review, &entry.texts.next_clean, &entry.texts.next_dirty];
    let holds_text = written.iter().any(|text| text.is_some());
    match (entry.saga, entry.goal, entry.check) {
      (Some(included), None, None) => {
        if by_user || entry.on_dirty.is_some() || holds_text {
          return Err(format!("chapter {} of {} includes a saga, so it takes no by, on_dirty or next text", number, path));
        }
        let (_, chapters) = spliced_chapters(&included, inside.clone())?;
        entries.push((entry.id, entry.label, entry.resolves, chapters));
      }
      (None, Some(goal), Some(check)) => {
        let is_verdict = matches!(check, Check::Verdict {});
        let review_text = entry.texts.next_review.is_some() || entry.texts.next_clean.is_some() || entry.texts.next_dirty.is_some();
        if is_verdict && entry.texts.next.is_some() {
          return Err(format!("chapter {} of {} holds next, which a verdict chapter takes as next_review, next_clean and next_dirty", number, path));
        }
        if !is_verdict && review_text {
          return Err(format!("chapter {} of {} holds a next_review, next_clean or next_dirty, which only a verdict chapter takes", number, path));
        }
        let steps = match entry.on_dirty {
          None => Vec::new(),
          Some(_) if !is_verdict => return Err(format!("chapter {} of {} holds on_dirty, which only a verdict chapter takes", number, path)),
          Some(_) if by_user => return Err(format!("chapter {} of {} holds both by = \"user\" and on_dirty, and a chapter held at once never runs fix steps", number, path)),
          Some(gate) => fix_steps(&gate, inside.clone())?,
        };
        let texts = Texts {
          next: entry.texts.next.or(file.texts.next.clone()),
          next_review: entry.texts.next_review.or(file.texts.next_review.clone()),
          next_clean: entry.texts.next_clean.or(file.texts.next_clean.clone()),
          next_dirty: entry.texts.next_dirty.or(file.texts.next_dirty.clone()),
        };
        entries.push((entry.id, entry.label, entry.resolves, vec![Chapter { goal, check, by_user, steps, texts }]));
      }
      _ => return Err(format!("chapter {} of {} must hold either saga, or goal and check", number, path)),
    }
  }

  Ok((file.name, entries))
}

// Every chapter of an included saga, spliced.
fn spliced_chapters(included: &str, inside: Vec<PathBuf>) -> Result<(String, Vec<Chapter>), String> {
  let included_path = resolve(included);
  let included_text = fs::read_to_string(&included_path).map_err(|error| format!("cannot read {}: {}", included_path, error))?;
  let (name, included_entries) = splice(&included_path, &included_text, inside)?;
  let chapters = included_entries.into_iter().flat_map(|(_, _, _, chapters)| chapters).collect();
  Ok((name, chapters))
}

// A gate's fix steps, each a command or file check, so no step waits on a reviewer or the user.
fn fix_steps(gate: &str, inside: Vec<PathBuf>) -> Result<Vec<Chapter>, String> {
  let (_, steps) = spliced_chapters(gate, inside)?;
  for step in &steps {
    if matches!(step.check, Check::Verdict {}) {
      return Err(format!("the fix step `{}` in {} is a verdict check; a fix step is a command or file check", step.goal, resolve(gate)));
    }
  }
  Ok(steps)
}

// A text holding a newline would break every reader of the one-line `next:`.
fn check_texts(texts: &Texts, path: &str) -> Result<(), String> {
  let written = [&texts.next, &texts.next_review, &texts.next_clean, &texts.next_dirty];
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
  Ok(file)
}

fn write_state(name: &str, state: &State) -> Result<(), String> {
  let text = toml::to_string(state).map_err(|error| error.to_string())?;
  write_file(&state_path(name), &text)
}

// Reads a saga and its state and works out the active chapter from the state's ids and fingerprints,
// refusing any edit to passed or active work, so no unworked chapter ever counts as passed.
fn load(name: &str) -> Result<(Saga, State), String> {
  let stored = read_state(name)?;
  let saga = read_saga(&stored.saga)?;
  let state = settle(&saga, stored)?;
  Ok((saga, state))
}

// Works out the active chapter of a stored state against a saga, as `load` does.
fn settle(saga: &Saga, stored: State) -> Result<State, String> {
  if stored.chapter.is_some() {
    let converted = numbered_state(saga, &stored)?;
    return Ok(converted);
  }
  // The active entry must stand right after the passed ones, wherever else entries moved.
  let passed_count = stored.passed.len();
  let active = match stored.entry.clone() {
    Some(active_id) => match saga.entries.iter().position(|found| found.id == active_id) {
      None => return Err(format!("{} no longer holds the active entry {}; restore it", stored.saga, active_id)),
      Some(entry) if entry != passed_count => {
        return Err(format!("{} now holds an entry not yet passed before the active entry {}; move it after with saga move", stored.saga, active_id));
      }
      Some(entry) => Some((active_id, entry)),
    },
    None => None,
  };

  // A held chapter stands in an entry worked past, or in the active entry before its active chapter.
  for held in &stored.held {
    let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else {
      return Err(format!("{} no longer holds the held entry {}; restore it", stored.saga, held.id));
    };
    let before_active = matches!(&active, Some((_, place)) if entry == *place) && held.inner < stored.inner.unwrap_or_default();
    if !(entry < passed_count || before_active) || held.inner >= saga.entries[entry].count {
      return Err(format!("the held chapter {} of entry {} no longer stands in worked-past work in {}; restore it", held.inner + 1, held.id, stored.saga));
    }
  }

  for superseded in &stored.superseded {
    for id in [&superseded.id, &superseded.by] {
      if !saga.entries.iter().any(|found| &found.id == id) {
        return Err(format!("{} no longer holds the entry {} a superseded chapter names; restore it", stored.saga, id));
      }
    }
  }

  // The passed entries must be exactly the first ones, each still holding the chapters that passed.
  for (position, passed) in stored.passed.iter().enumerate() {
    let Some(entry) = saga.entries.iter().position(|found| found.id == passed.id) else {
      return Err(format!("{} no longer holds the passed entry {}; restore it in {}", stored.saga, passed.id, stored.saga));
    };
    if entry >= passed_count {
      return Err(format!("the passed entry {} now stands after work not yet passed; move it back with saga move or restore {}", passed.id, stored.saga));
    }
    if fingerprint(saga, entry, saga.entries[entry].count) == passed.fingerprint {
      continue;
    }
    // Chapters appended to the last passed entry, with nothing after it passed, reopen it at the first new one.
    let last = position + 1 == passed_count && entry + 1 == passed_count;
    let appended = last && saga.entries[entry].count > passed.chapters && fingerprint(saga, entry, passed.chapters) == passed.fingerprint;
    if !appended {
      return Err(format!("the passed entry {} changed in {}; restore it", passed.id, stored.saga));
    }
    // The entry that was active starts over when reached, so its holds go, while the reopened entry keeps its own.
    let displaced = stored.entry.clone();
    let reopened = State {
      passed: stored.passed[..position].to_vec(),
      held: stored.held.iter().filter(|held| Some(held.id.clone()) != displaced).cloned().collect(),
      rounds: stored.rounds.iter().filter(|record| Some(record.id.clone()) != displaced).cloned().collect(),
      kept: stored.kept.iter().filter(|round| Some(round.id.clone()) != displaced).cloned().collect(),
      verdict: None,
      failures: 0,
      rejected: 0,
      fixing: None,
      findings: Vec::new(),
      ..stored.clone()
    };
    let state = place(saga, reopened, entry, passed.chapters);
    return Ok(state);
  }

  let Some((active_id, entry)) = active else {
    // A complete saga gaining an entry after its last passed one becomes active at that entry's first chapter.
    let state = if passed_count < saga.entries.len() { place(saga, stored, passed_count, 0) } else { finish(stored) };
    return Ok(state);
  };
  let inner = stored.inner.unwrap_or_default();
  if inner >= saga.entries[entry].count {
    return Err(format!("{} now ends before chapter {}", stored.saga, saga.entries[entry].first + inner + 1));
  }
  if stored.worked != Some(fingerprint(saga, entry, inner + 1)) {
    return Err(format!("the active entry {} changed at or before its active chapter in {}; restore it", active_id, stored.saga));
  }
  let state = place(saga, stored, entry, inner);
  Ok(state)
}

// Makes the chapter at `inner` within the entry active.
fn place(saga: &Saga, state: State, entry: usize, inner: usize) -> State {
  State {
    complete: false,
    entry: Some(saga.entries[entry].id.clone()),
    inner: Some(inner),
    worked: Some(fingerprint(saga, entry, inner + 1)),
    at: saga.entries[entry].first + inner,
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

// Unlocks the chapter after the active one, clearing the verdict, the failure count, the round and any fix step, so none carries over.
fn step(saga: &Saga, state: State) -> State {
  let entry = state.passed.len();
  let inner = state.inner.unwrap_or_default() + 1;
  let cleared = State {
    verdict: None,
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
  let stepped = State { passed, ..cleared };
  if entry + 1 < saga.entries.len() { place(saga, stepped, entry + 1, 0) } else { finish(stepped) }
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

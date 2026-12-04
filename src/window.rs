use gpui::{AnyElement, App, AssetSource, Bounds, Context, FocusHandle, FontFeatures, Hsla, IntoElement, KeyBinding, Render, SharedString, Window, WindowBounds, WindowOptions, actions, div, prelude::*, px, rgb, size, white};
mod components {
  pub mod band;
  pub mod chapter_row;
  pub mod dialog;
  pub mod header;
  pub mod message;
  pub mod saga_view;
  pub mod scroll;
  pub mod shortcuts;
  pub mod sign_off;
  pub mod status_bar;
  pub mod switcher;
  pub mod tabs;
}

use components::band::{BandInput, band_view};
use components::chapter_row::{mark_glyph, mark_meaning, step_list};
use components::header::header;
use components::message::{centered, refused, refused_with_buttons};
use components::saga_view::saga_view;
use components::scroll::{FADE_SHARE, Scroll};
use components::shortcuts::{Shortcut, shortcuts_dialog};
use components::sign_off::{Pressed, SignOffButtons, SignOffDialog, sign_off_dialog};
use components::status_bar::status_bar;
use components::switcher::{SwitcherRow, switcher_dialog};
use components::tabs::{Picked, Tab, TabBarInput, TabState, tab_bar};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio, exit};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Duration;

actions!(
  saga,
  [
    PreviousTab,
    NextTab,
    MoveTabLeft,
    MoveTabRight,
    CloseTab,
    PageDown,
    PageUp,
    ToggleSwitcher,
    SwitcherUp,
    SwitcherDown,
    SwitcherPick,
    ShowShortcuts,
    CloseShortcuts,
    OpenSignOff,
    SignOffFocus
  ]
);

const USAGE: &str = "usage: saga-window [<project>...] | --license";

#[derive(Debug, PartialEq, Clone)]
enum Label {
  Passed,
  Active,
  Locked,
  Held,
  Superseded,
  // An entry waiting on held chapters it needs, its goal carrying the note `needs <m>, <k>`.
  Blocked,
}

#[derive(Debug, PartialEq, Clone)]
struct ChapterLine {
  label: Label,
  number: usize,
  goal: String,
  // The chapter this line starts, its number, label and state.
  group: Option<(usize, String, Label)>,
  // Its review rounds, 1 for a chapter worked in one round or not yet reviewed again.
  rounds: usize,
  steps: Vec<Step>,
  // Which gate the chapter waits behind, from `saga status --marks`, or none when that listing named no such chapter.
  mark: Option<Mark>,
}

// Who opens a chapter's gate: saga running its check, the saga's reviewer, or the user.
#[derive(Debug, PartialEq, Clone, Copy)]
enum Mark {
  Check,
  Review,
  User,
}

#[derive(Debug, PartialEq, Clone)]
enum StepLabel {
  Done,
  Active,
  Locked,
  // A finding of the review's last rejection, open or resolved.
  Open,
  Fixed,
  // The heading of one review round's findings, kept under its chapter.
  Round,
}

// One fix step `saga status` lists under the active chapter.
#[derive(Debug, PartialEq, Clone)]
struct Step {
  label: StepLabel,
  goal: String,
}

#[derive(Debug, PartialEq, Clone)]
struct Status {
  name: String,
  chapters: Vec<ChapterLine>,
}

#[derive(Debug, PartialEq, Default, Clone)]
struct Current {
  heading: String,
  goal: String,
  check: String,
  // The gate decided right now, `check` or `review`, from the `running: ` line.
  running: Option<String>,
  open: Vec<String>,
  held: Vec<String>,
  // Each `blocked:` line of a held saga, a blocked entry's first chapter and the holds it needs.
  blocked: Vec<String>,
  // Every active chapter after the first, as `<n>. <goal>`, from the blocks after the first.
  others: Vec<String>,
  next: String,
  // The review round once past the first, else 0.
  round: usize,
  // The running fix step's place and the step count, from the heading.
  step: Option<(usize, usize)>,
}

// What running one saga command gave: its exit code and output, a saga that would not run or
// ended on a signal, or no saga found at all.
#[derive(Debug, PartialEq)]
enum Run {
  Exited { code: i32, stdout: String, stderr: String },
  Failed(String),
  NotFound,
}

#[derive(Debug, PartialEq, Clone)]
enum View {
  NotFound,
  NoSaga,
  Refused(String),
  Saga { status: Status, current: Option<Box<Current>>, complete: bool, held: bool },
}

// The saga beside the window first, so one install keeps both the same version, then the PATH's.
fn candidates(executable: &Path) -> Vec<PathBuf> {
  let mut found = Vec::new();
  if let Some(folder) = executable.parent() {
    found.push(folder.join("saga"));
  }
  found.push(PathBuf::from("saga"));
  found
}

fn run(sagas: &[PathBuf], project: &Path, args: &[String]) -> Run {
  let command = args.join(" ");
  for saga in sagas {
    let output = match Command::new(saga).args(args).current_dir(project).output() {
      Ok(output) => output,
      Err(error) if error.kind() == ErrorKind::NotFound => continue,
      Err(error) => return Run::Failed(format!("cannot run {}: {}", saga.display(), error)),
    };
    let Some(code) = output.status.code() else {
      return Run::Failed(format!("{} {} ended on a signal", saga.display(), command));
    };
    return Run::Exited {
      code,
      stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
      stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    };
  }
  Run::NotFound
}

// A command's exit code and output, or the view to show in place of every other line.
enum Output {
  Printed(i32, String),
  Shown(View),
}

fn output(run: Run) -> Output {
  match run {
    Run::NotFound => Output::Shown(View::NotFound),
    Run::Failed(reason) => Output::Shown(View::Refused(reason)),
    Run::Exited { code: 2, stderr, .. } => Output::Shown(View::Refused(stderr.trim().to_string())),
    Run::Exited { code, stdout, .. } => Output::Printed(code, stdout),
  }
}

fn view(status: Run, current: Run, marks: Run) -> View {
  let (code, status) = match output(status) {
    Output::Printed(code, text) => (code, text),
    Output::Shown(view) => return view,
  };
  let current = match output(current) {
    Output::Printed(_, text) => text,
    Output::Shown(view) => return view,
  };
  let marks = match output(marks) {
    Output::Printed(_, text) => text,
    Output::Shown(view) => return view,
  };
  let parsed = parse_status(&status);
  let marked = parse_marks(&marks);
  let chapters = parsed
    .chapters
    .into_iter()
    .map(|chapter| ChapterLine {
      mark: marked.iter().find(|(number, _)| *number == chapter.number).map(|(_, mark)| *mark),
      ..chapter
    })
    .collect();
  View::Saga {
    status: Status { chapters, ..parsed },
    current: parse_current(&current).map(Box::new),
    complete: code == 0,
    held: code == 3,
  }
}

// Each line of `saga status --marks` is the saga's name, the chapter's number and its gate, `check`, `review` or `user`.
fn parse_marks(text: &str) -> Vec<(usize, Mark)> {
  let mut marks = Vec::new();
  for line in text.lines() {
    let mut words = line.rsplitn(3, ' ');
    let (Some(mark), Some(number)) = (words.next(), words.next()) else { continue };
    let mark = match mark {
      "command" => Mark::Check,
      "agent" => Mark::Review,
      "user" => Mark::User,
      _ => continue,
    };
    if let Ok(number) = number.parse() {
      marks.push((number, mark));
    }
  }
  marks
}

// Each chapter line is two spaces, a label padded to seven characters, a space, `<n>. ` and the goal,
// and a `chapter <k>: <label>` line labels the chapter right under it.
fn parse_status(text: &str) -> Status {
  let mut lines = text.lines();
  let name = lines.next().unwrap_or_default().to_string();
  let mut chapters: Vec<ChapterLine> = Vec::new();
  let mut group = None;
  for line in lines {
    if let Some(label) = chapter_heading(line) {
      group = Some(label);
    } else if let Some(step) = parse_step_line(line) {
      if let Some(chapter) = chapters.last_mut() {
        chapter.steps.push(step);
      }
    } else if let Some(mut chapter) = parse_chapter_line(line) {
      chapter.group = group.take().map(|(number, label)| (number, label, Label::Locked));
      chapters.push(chapter);
    }
  }
  let starts: Vec<usize> = chapters.iter().enumerate().filter(|(_, line)| line.group.is_some()).map(|(index, _)| index).collect();
  for (k, &start) in starts.iter().enumerate() {
    let end = starts.get(k + 1).copied().unwrap_or(chapters.len());
    let state = chapter_state(chapters[start..end].iter().map(|line| line.label.clone()));
    if let Some(group) = chapters[start].group.as_mut() {
      group.2 = state;
    }
  }
  Status { name, chapters }
}

// A chapter is held once any step in it is held, passed once all are, active while one is, and locked otherwise.
fn chapter_state(labels: impl Iterator<Item = Label> + Clone) -> Label {
  if labels.clone().any(|label| label == Label::Held) {
    return Label::Held;
  }
  if labels.clone().all(|label| label == Label::Passed) {
    return Label::Passed;
  }
  if labels.clone().any(|label| label == Label::Active) {
    return Label::Active;
  }
  Label::Locked
}

// The number and label of a `chapter <k>: <label>` heading.
fn chapter_heading(line: &str) -> Option<(usize, String)> {
  let (number, label) = line.strip_prefix("chapter ")?.split_once(": ")?;
  Some((number.parse().ok()?, String::from(label)))
}

fn parse_chapter_line(line: &str) -> Option<ChapterLine> {
  let rest = line.strip_prefix("  ")?;
  if let Some(rest) = rest.strip_prefix("superseded ") {
    return parse_superseded(rest);
  }
  let (label, rest) = rest.split_at_checked(8)?;
  let label = match label.trim_end() {
    "passed" => Label::Passed,
    "active" => Label::Active,
    "locked" => Label::Locked,
    "held" => Label::Held,
    "blocked" => Label::Blocked,
    _ => return None,
  };
  let (number, written) = rest.split_once(". ")?;
  if label == Label::Blocked {
    return parse_blocked(number, written);
  }
  let (goal, rounds) = split_rounds(written);
  Some(ChapterLine {
    label,
    number: number.parse().ok()?,
    goal,
    group: None,
    rounds,
    steps: Vec::new(),
    mark: None,
  })
}

// A superseded line ends ` (by <m>)`, which the window shows as the note `replaced by <m>`.
fn parse_superseded(rest: &str) -> Option<ChapterLine> {
  let (number, written) = rest.split_once(". ")?;
  let (goal, by) = written.rsplit_once(" (by ")?;
  let by = by.strip_suffix(')')?;
  Some(ChapterLine {
    label: Label::Superseded,
    number: number.parse().ok()?,
    goal: format!("{}  replaced by {}", goal, by),
    group: None,
    rounds: 1,
    steps: Vec::new(),
    mark: None,
  })
}

// A blocked line ends ` (needs <m>, <k>)`, which the window shows as the note `needs <m>, <k>`.
fn parse_blocked(number: &str, written: &str) -> Option<ChapterLine> {
  let (goal, needs) = written.rsplit_once(" (needs ")?;
  let needs = needs.strip_suffix(')')?;
  Some(ChapterLine {
    label: Label::Blocked,
    number: number.parse().ok()?,
    goal: format!("{}  needs {}", goal, needs),
    group: None,
    rounds: 1,
    steps: Vec::new(),
    mark: None,
  })
}

// Takes a ` (round <k>)` or ` (<k> rounds)` suffix off a goal, giving the goal and its rounds.
fn split_rounds(written: &str) -> (String, usize) {
  let Some((goal, suffix)) = written.rsplit_once(" (") else {
    return (String::from(written), 1);
  };
  let inside = suffix.strip_suffix(')').unwrap_or_default();
  let counted = inside.strip_prefix("round ").or_else(|| inside.strip_suffix(" rounds"));
  match counted.and_then(|count| count.parse().ok()) {
    Some(rounds) => (String::from(goal), rounds),
    None => (String::from(written), 1),
  }
}

// A step line is four spaces, a label padded to seven characters, a space and the step's goal.
fn parse_step_line(line: &str) -> Option<Step> {
  let rest = line.strip_prefix("    ")?;
  if rest.starts_with("round ") {
    return Some(Step {
      label: StepLabel::Round,
      goal: String::from(rest),
    });
  }
  let (label, goal) = rest.split_at_checked(8)?;
  let label = match label.trim_end() {
    "done" => StepLabel::Done,
    "active" => StepLabel::Active,
    "locked" => StepLabel::Locked,
    "open" => StepLabel::Open,
    "fixed" => StepLabel::Fixed,
    _ => return None,
  };
  Some(Step { label, goal: String::from(goal) })
}

fn parse_current(text: &str) -> Option<Current> {
  if text.trim() == "complete" {
    return None;
  }
  let mut lines = text.lines();
  let heading = lines.next().unwrap_or_default().to_string();
  // Each further active step's block opens with the same `<name>: step ` its first line does.
  let opening = heading.split_once(": step ").map(|(name, _)| format!("{}: step ", name));
  let mut current = Current {
    step: fix_step(&heading),
    heading,
    ..Current::default()
  };
  let mut further: Option<String> = None;
  for line in lines {
    if let Some(opening) = opening.as_ref().filter(|opening| line.starts_with(opening.as_str())) {
      let place = line.trim_start_matches(opening.as_str());
      further = place.split_once(" of ").map(|(number, _)| String::from(number));
      continue;
    }
    if let Some(number) = &further {
      if let Some(goal) = line.strip_prefix("goal: ") {
        current.others.push(format!("{}. {}", number, goal));
      }
      continue;
    }
    if let Some(round) = line.strip_prefix("round: ") {
      current.round = round.parse().unwrap_or_default();
    } else if let Some(goal) = line.strip_prefix("goal: ") {
      current.goal = goal.to_string();
    } else if let Some(check) = line.strip_prefix("check: ") {
      current.check = check.to_string();
    } else if let Some(finding) = line.strip_prefix("finding: ") {
      if let Some(open) = finding.strip_suffix(" (open)") {
        current.open.push(open.to_string());
      }
    } else if let Some(running) = line.strip_prefix("running: ") {
      current.running = Some(running.to_string());
    } else if let Some(held) = line.strip_prefix("held: ") {
      current.held.push(held.to_string());
    } else if let Some(blocked) = line.strip_prefix("blocked: ") {
      current.blocked.push(blocked.to_string());
    } else if let Some(next) = line.strip_prefix("next: ") {
      current.next = next.to_string();
    }
  }
  Some(current)
}

// The `fix <k> of <m>` a heading ends with while a fix runs.
fn fix_step(heading: &str) -> Option<(usize, usize)> {
  let (_, place) = heading.rsplit_once(", fix ")?;
  let (running, total) = place.split_once(" of ")?;
  Some((running.parse().ok()?, total.parse().ok()?))
}

// The active chapter's number, or one past the last once no chapter is active, complete or held only.
fn active_number(status: &Status, complete: bool) -> usize {
  let active = status.chapters.iter().find(|chapter| chapter.label == Label::Active);
  match active {
    Some(chapter) if !complete => chapter.number,
    _ => status.chapters.len() + 1,
  }
}

// Whether a poll shows the saga started over, under another name or with its active chapter falling, so the list jumps
// to the active chapter rather than gliding.
fn restarted(before: &View, after: &View) -> bool {
  let (View::Saga { status: was, complete: was_complete, .. }, View::Saga { status, complete, .. }) = (before, after) else {
    return false;
  };
  status.name != was.name || active_number(status, *complete) < active_number(was, *was_complete)
}

fn ago(seconds: u64) -> String {
  match seconds {
    0..60 => "just now".into(),
    60..3600 => format!("{}m ago", seconds / 60),
    3600..86400 => format!("{}h ago", seconds / 3600),
    _ => format!("{}d ago", seconds / 86400),
  }
}

// Chapters whose steps have all passed, the steps before the first label counting as one.
fn chapters_done(status: &Status) -> usize {
  let mut done = 0;
  let mut open = false;
  for (index, line) in status.chapters.iter().enumerate() {
    if index > 0 && line.group.is_some() {
      done += usize::from(!open);
      open = false;
    }
    open = open || line.label != Label::Passed;
  }
  done + usize::from(!status.chapters.is_empty() && !open)
}

fn active_rounds(status: &Status) -> Vec<(usize, usize)> {
  status.chapters.iter().filter(|line| line.label == Label::Active).map(|line| (line.number, line.rounds)).collect()
}

// Only the latest round counts, since an earlier round's findings are kept as they were left.
fn open_findings(status: &Status) -> Vec<(usize, usize)> {
  let latest = |line: &ChapterLine| {
    let start = line.steps.iter().rposition(|step| step.label == StepLabel::Round).unwrap_or(0);
    line.steps[start..].iter().filter(|step| step.label == StepLabel::Open).count()
  };
  status.chapters.iter().filter(|line| line.label == Label::Active).map(|line| (line.number, latest(line))).collect()
}

// Whether a step active in both polls had open findings and now has none.
fn findings_cleared(before: &[(usize, usize)], now: &[(usize, usize)]) -> bool {
  now.iter().any(|(number, open)| *open == 0 && before.iter().any(|(was, earlier)| was == number && *earlier > 0))
}

// Whether a step active in both polls is on a later review round now.
fn rounds_rose(before: &[(usize, usize)], now: &[(usize, usize)]) -> bool {
  now.iter().any(|(number, round)| before.iter().any(|(was, earlier)| was == number && round > earlier))
}

fn passed_count(status: &Status) -> usize {
  status.chapters.iter().filter(|chapter| chapter.label == Label::Passed).count()
}

fn eyebrow(status: &Status) -> String {
  format!("{} OF {} PASSED", passed_count(status), status.chapters.len())
}

// The gate the band names: the active chapter's, or the user's while only held chapters are left.
fn active_mark(status: &Status, complete: bool) -> Option<Mark> {
  let active = active_number(status, complete);
  let found = status.chapters.iter().find(|chapter| chapter.number == active).and_then(|chapter| chapter.mark);
  let held = status.chapters.iter().any(|chapter| chapter.label == Label::Held);
  if found.is_none() && held { Some(Mark::User) } else { found }
}

fn band(current: Option<&Current>, total: usize) -> Vec<(String, String)> {
  let Some(current) = current else {
    return vec![(String::from("state"), format!("complete: all {} chapters passed", total))];
  };
  let mut rows = Vec::new();
  for held in &current.held {
    rows.push((String::from("held"), held.clone()));
  }
  for blocked in &current.blocked {
    rows.push((String::from("blocked"), blocked.clone()));
  }
  // The gate row says what the gate waits on: the user's sign-off, a running review or check, or the check itself.
  let waiting = match current.running.as_deref() {
    _ if !current.held.is_empty() => String::from("held for your sign-off, accept or reject"),
    Some("review") => String::from("reviewing, the reviewer holds the unlock"),
    Some(_) => format!("checking: {}", current.check),
    None => current.check.clone(),
  };
  rows.push((String::from("gate"), waiting));
  for finding in &current.open {
    rows.push((String::from("finding"), finding.clone()));
  }
  rows.push((String::from("next"), current.next.clone()));
  for other in &current.others {
    rows.push((String::from("also active"), other.clone()));
  }
  rows
}

// What the sign-off buttons act on: chapters whose work changed, the first held chapter, or a complete saga.
#[derive(Debug, PartialEq, Clone)]
enum Waiting {
  Changed(Vec<String>),
  Held { number: usize, goal: String },
  Complete,
}

// The band's buttons for one saga, each the `saga` arguments its button runs, Reject absent where nothing can be refused.
#[derive(Debug, PartialEq, Clone)]
struct SignOff {
  waiting: Waiting,
  accept: Vec<String>,
  reject: Option<Vec<String>>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Focus {
  Reject,
  Accept,
}

// Changed work outranks the rest, since every other command refuses a changed saga, and an edit `saga accept` refuses
// shows no buttons at all.
fn sign_off(name: &str, run: u64, view: &View, preview: &Run, key: &dyn Fn(usize) -> Option<String>) -> Option<SignOff> {
  let run = run.to_string();
  let saga = |words: &[&str]| -> Vec<String> { words.iter().map(|word| String::from(*word)).collect() };
  match preview {
    Run::Exited { code: 1, stdout, .. } => {
      let changed = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("changed "))
        .filter_map(|line| line.split_once(". "))
        .map(|(_, goal)| goal.to_string())
        .collect();
      return Some(SignOff {
        waiting: Waiting::Changed(changed),
        accept: saga(&["accept", "--saga", name, "--yes", "--run", &run]),
        reject: None,
      });
    }
    Run::Exited { code: 0, .. } => {}
    _ => return None,
  }
  let View::Saga { status, complete, .. } = view else { return None };
  if let Some(held) = status.chapters.iter().find(|chapter| chapter.label == Label::Held) {
    let waiting = Waiting::Held {
      number: held.number,
      goal: held.goal.clone(),
    };
    // Without its key the hold has nothing to press with, so it shows no buttons until the key is there.
    let id = key(held.number)?;
    return Some(SignOff {
      waiting,
      accept: saga(&["unlock", &id, "approve"]),
      reject: Some(saga(&["unlock", &id, "reject", "rejected in the window"])),
    });
  }
  if !complete {
    return None;
  }
  Some(SignOff {
    waiting: Waiting::Complete,
    accept: saga(&["drop", "--run", &run, name]),
    reject: None,
  })
}

fn focus_moved(focus: Focus, sign_off: &SignOff) -> Focus {
  match (focus, &sign_off.reject) {
    (_, None) => Focus::Accept,
    (Focus::Accept, Some(_)) => Focus::Reject,
    (Focus::Reject, Some(_)) => Focus::Accept,
  }
}

fn opens_sign_off(sign_off: Option<&SignOff>, busy: bool) -> bool {
  sign_off.is_some() && !busy
}

fn button_failure(run: &Run) -> Option<String> {
  match run {
    Run::Exited { code: 0, .. } => None,
    Run::Exited { stdout, stderr, .. } => {
      let said = if stderr.trim().is_empty() { stdout } else { stderr };
      Some(said.lines().next().unwrap_or_default().to_string())
    }
    Run::Failed(reason) => Some(reason.clone()),
    Run::NotFound => Some(String::from("saga not found")),
  }
}

// The file standing at the window's executable path: its inode, and whether it is a regular file.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Standing {
  inode: u64,
  regular: bool,
}

// The inode of a newer build to replace the window with, if it should restart now.
fn replacement(started: Option<u64>, standing: Option<Standing>, busy: bool, failed: Option<u64>) -> Option<u64> {
  let (Some(started), Some(standing)) = (started, standing) else { return None };
  let stale = standing.regular && standing.inode != started && Some(standing.inode) != failed;
  if busy || !stale {
    return None;
  }
  Some(standing.inode)
}

// The arguments the replacement window starts with: every project the window watches, in order.
fn restart_arguments(projects: &[PathBuf]) -> Vec<std::ffi::OsString> {
  projects.iter().map(|project| project.as_os_str().to_owned()).collect()
}

// Saves the window's settings, then replaces the window with the build at `executable`, returning only when that
// fails, with the reason for the caller's warning line.
fn restart(executable: &Path, projects: &[PathBuf], save: &mut dyn FnMut()) -> String {
  use std::os::unix::process::CommandExt;
  save();
  let error = Command::new(executable).args(restart_arguments(projects)).exec();
  // An exec resets SIGPIPE to its default before trying, so a failed one would let a later write to a closed pipe kill
  // the window; Rust starts every program with it ignored, and this puts that back.
  // SAFETY: signal takes plain integers and changes only this process's handling of SIGPIPE.
  unsafe {
    libc::signal(libc::SIGPIPE, libc::SIG_IGN);
  }
  format!("cannot start the new build {}: {}", executable.display(), error)
}

// The file standing at a path, or none while the path holds nothing, as mid-install.
fn standing_at(path: &Path) -> Option<Standing> {
  use std::os::unix::fs::MetadataExt;
  let metadata = fs::metadata(path).ok()?;
  Some(Standing {
    inode: metadata.ino(),
    regular: metadata.is_file(),
  })
}

// A saga whose sign-off command runs: the run it was pressed on, and once it exits the last poll started by then.
#[derive(Debug, PartialEq, Clone)]
struct Pressing {
  run: u64,
  exited_at: Option<u64>,
}

type Busy = HashMap<SagaTab, Pressing>;

// The command a press runs and the saga marked busy, or nothing for a busy saga or a Reject not shown.
fn press(busy: &Busy, tab: &SagaTab, run: u64, sign_off: &SignOff, accept: bool) -> Option<(Busy, Vec<String>)> {
  if busy.contains_key(tab) {
    return None;
  }
  let command = if accept { sign_off.accept.clone() } else { sign_off.reject.clone()? };
  let mut pressed = busy.clone();
  pressed.insert(tab.clone(), Pressing { run, exited_at: None });
  Some((pressed, command))
}

fn finished(busy: &Busy, tab: &SagaTab, polls_started: u64) -> Busy {
  let mut after = busy.clone();
  if let Some(pressing) = after.get_mut(tab) {
    pressing.exited_at = Some(polls_started);
  }
  after
}

// A poll frees each saga whose command exited before that poll started, so the buttons act on what it shows.
fn released(busy: &Busy, started: u64) -> Busy {
  let mut after = busy.clone();
  after.retain(|_, pressing| pressing.exited_at.is_none_or(|at| at >= started));
  after
}

// A failure belongs to the saga and run it was pressed on, so a restart meanwhile shows none.
fn failure_for(busy: &Busy, tab: &SagaTab, run: u64, result: &Run) -> Option<String> {
  let pressing = busy.get(tab)?;
  if pressing.run != run {
    return None;
  }
  button_failure(result)
}

// A command's result, checked against the saga's run when it finished, so a restart meanwhile drops its failure.
fn completed(busy: &Busy, tab: &SagaTab, current_run: Option<u64>, polls_started: u64, result: &Run) -> (Busy, Option<String>) {
  let failure = current_run.and_then(|run| failure_for(busy, tab, run, result));
  (finished(busy, tab, polls_started), failure)
}

// Ctrl+P does nothing while the sign-off dialog is open, as no shortcut but its own acts there.
fn toggled_switcher(switcher: Option<usize>, signing: bool, first: usize) -> Option<usize> {
  match (switcher, signing) {
    (_, true) => switcher,
    (Some(_), false) => None,
    (None, false) => Some(first),
  }
}

// An accept preview refusing an edit made after the saga's other reads shows that refusal, as any exit 2 does.
fn previewed(view: View, preview: &Run) -> View {
  match preview {
    Run::Exited { code: 2, stderr, .. } => View::Refused(stderr.trim().to_string()),
    _ => view,
  }
}

// What a poll last read whole of one saga run.
#[derive(Debug, PartialEq, Clone)]
struct Seen {
  lifecycle: Lifecycle,
  passed: usize,
  held: usize,
  // Chapters whose steps have all passed, and each active step's number with its review round.
  chapters: usize,
  rounds: Vec<(usize, usize)>,
  // Each active step's number with the findings still open in its latest round.
  open: Vec<(usize, usize)>,
}

// One saga run, so a restart under the same name is a different run with its own memory and bell.
#[derive(Debug, PartialEq, Eq, Hash, Clone)]
struct RunKey {
  tab: SagaTab,
  run: u64,
}

#[derive(Debug, PartialEq, Default, Clone)]
struct Notices {
  seen: HashMap<RunKey, Seen>,
  bells: HashSet<RunKey>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Ding {
  Step,
  Chapter,
  Saga,
  Held,
}

// One project's poll: `None` when its `saga list` failed, else each listed run and what was read of it, `None` for a
// read that failed or exited 2.
type ProjectPoll = (PathBuf, Option<Vec<(RunKey, Option<Seen>)>>);

fn noticed(notices: &Notices, polls: &[ProjectPoll], shown: Option<&SagaTab>) -> (Notices, Vec<Ding>) {
  let mut found = notices.clone();
  let mut dings = Vec::new();
  for (project, runs) in polls {
    let Some(runs) = runs else { continue };
    let listed: HashSet<&RunKey> = runs.iter().map(|(key, _)| key).collect();
    found.seen.retain(|key, _| key.tab.project != *project || listed.contains(key));
    found.bells.retain(|key| key.tab.project != *project || listed.contains(key));
    for (key, read) in runs {
      let Some(now) = read else { continue };
      if let Some(before) = found.seen.get(key) {
        if before.lifecycle != Lifecycle::Complete && now.lifecycle == Lifecycle::Complete {
          dings.push(Ding::Saga);
          if shown != Some(&key.tab) {
            found.bells.insert(key.clone());
          }
        } else if now.lifecycle == Lifecycle::Complete {
        } else if now.chapters > before.chapters {
          dings.push(Ding::Chapter);
        } else if now.passed > before.passed || rounds_rose(&before.rounds, &now.rounds) || findings_cleared(&before.open, &now.open) {
          dings.push(Ding::Step);
        }
        if now.held > before.held {
          dings.push(Ding::Held);
        }
      }
      found.seen.insert(key.clone(), now.clone());
    }
  }
  (found, dings)
}

fn acknowledged(notices: &Notices, shown: &SagaTab) -> Notices {
  let mut found = notices.clone();
  found.bells.retain(|key| key.tab != *shown);
  found
}

fn rings(notices: &Notices, tab: &SagaTab) -> bool {
  notices.bells.iter().any(|key| key.tab == *tab)
}

fn held_count(status: &Status) -> usize {
  status.chapters.iter().filter(|chapter| chapter.label == Label::Held).count()
}

fn ding_command() -> Vec<String> {
  vec![String::from("paplay")]
}

fn sound(ding: Ding) -> &'static [u8] {
  match ding {
    Ding::Step => include_bytes!("../assets/sounds/step.wav"),
    Ding::Chapter => include_bytes!("../assets/sounds/chapter.wav"),
    Ding::Saga => include_bytes!("../assets/sounds/saga.wav"),
    Ding::Held => include_bytes!("../assets/sounds/held.wav"),
  }
}

fn sign_off_title(waiting: &Waiting) -> String {
  match waiting {
    Waiting::Changed(_) => String::from("CHANGED STEPS"),
    Waiting::Held { number, .. } => format!("HELD STEP {}", number),
    Waiting::Complete => String::from("COMPLETE"),
  }
}

// The socket the one window listens on, in the user's runtime folder, or none without one.
fn socket_path(runtime: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
  runtime.map(|folder| Path::new(folder).join("saga-window.sock"))
}

// Listens on the socket, replacing one a crashed window left, and refusing while another window answers on it.
// Starters hold a lock beside the socket while they look, so two never both take a stale socket for their own.
fn listen(path: &Path) -> std::io::Result<UnixListener> {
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
const RESEND_FOR: Duration = Duration::from_secs(30);

// Sends the projects to the window answering on the socket, false when none answers. A window answers with one byte once
// the projects joined its list, and one that closes the request unanswered is sent it again until RESEND_FOR passes.
fn send(path: &Path, projects: &[PathBuf]) -> bool {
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
fn answered(mut stream: UnixStream, bytes: &[u8]) -> bool {
  let written = stream.write_all(bytes).and_then(|_| stream.shutdown(std::net::Shutdown::Write));
  let timed = stream.set_read_timeout(Some(RESEND_FOR));
  let mut answer = [0u8; 1];
  written.is_ok() && timed.is_ok() && stream.read(&mut answer).is_ok_and(|count| count == 1)
}

// The projects one request names, each ended by a NUL byte.
fn requested(bytes: &[u8]) -> Vec<PathBuf> {
  bytes.split(|byte| *byte == 0).filter(|path| !path.is_empty()).map(|path| PathBuf::from(std::ffi::OsStr::from_bytes(path))).collect()
}

// The watched projects after a request: every watched one in its place, then each requested one not yet watched, once.
fn with_requested(watched: &[PathBuf], requested: Vec<PathBuf>) -> Vec<PathBuf> {
  let mut projects = watched.to_vec();
  for project in requested {
    if !projects.contains(&project) {
      projects.push(project);
    }
  }
  projects
}

// The registry of every project a saga was started in, under the user's state folder, or none without one.
fn registry_path(state_home: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
  match state_home.filter(|folder| !folder.is_empty()) {
    Some(folder) => Some(Path::new(folder).join("saga/projects")),
    None => home.filter(|folder| !folder.is_empty()).map(|home| Path::new(home).join(".local/state/saga/projects")),
  }
}

// A held chapter's key, read fresh from the file the CLI publishes it to in the user's unlock folder beside the registry,
// named `<entry>-<number>` for the chapter's number in the saga.
fn read_key(project: &Path, name: &str, number: usize) -> Option<String> {
  let registry = registry_path(std::env::var_os("XDG_STATE_HOME").as_deref(), std::env::var_os("HOME").as_deref())?;
  let relative = project.strip_prefix("/").unwrap_or(project);
  let folder = registry.with_file_name("unlock").join(relative).join(name);
  let suffix = format!("-{}", number);
  let found = fs::read_dir(folder).ok()?.flatten().find(|entry| entry.file_name().to_string_lossy().ends_with(&suffix))?;
  let id = fs::read_to_string(found.path()).ok()?;
  Some(id.trim().to_string())
}

// The projects to watch: every one given or sent, then each registered one holding a started saga, once.
fn watched(given: &[PathBuf], registered: Vec<PathBuf>) -> Vec<PathBuf> {
  let mut projects = given.to_vec();
  for project in registered {
    if !projects.contains(&project) && holds_started_saga(&project) {
      projects.push(project);
    }
  }
  projects
}

fn holds_started_saga(project: &Path) -> bool {
  let Ok(entries) = fs::read_dir(project.join(".saga/state")) else { return false };
  entries.flatten().any(|entry| entry.path().extension().is_some_and(|extension| extension == "toml"))
}

// Hands each request the socket receives to the window, reading each under a bound so a stuck sender never stops the rest.
fn receive(listener: UnixListener, requests: mpsc::Sender<(Vec<PathBuf>, UnixStream)>) {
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
fn answer(senders: Vec<UnixStream>) {
  for mut sender in senders {
    let _ = sender.write_all(b"\n");
  }
}

fn projects(args: &[String]) -> Result<Vec<PathBuf>, String> {
  if args.is_empty() {
    return Ok(vec![PathBuf::from(".")]);
  }
  let mut found = Vec::new();
  for arg in args {
    let project = PathBuf::from(arg);
    if !project.is_dir() {
      return Err(format!("{} is not a directory\n{}", arg, USAGE));
    }
    found.push(project);
  }
  Ok(found)
}

// Where a listed saga stands, as `saga list` prints it.
#[derive(Debug, PartialEq, Clone, Copy)]
enum Lifecycle {
  InProgress,
  Held,
  Complete,
}

// One saga `saga list` printed: its name and where it stands.
#[derive(Debug, PartialEq)]
struct Listed {
  name: String,
  lifecycle: Lifecycle,
  // The id `start` gave this run, new at every start, so a closed tab knows a restarted saga from the one it closed.
  run: u64,
}

// Each line is the saga's name, a space, `in progress`, `held` or `complete`, a space, and `run <id>`.
fn listed(text: &str) -> Vec<Listed> {
  let mut found = Vec::new();
  for line in text.lines() {
    let Some((head, run)) = line.rsplit_once(" run ") else { continue };
    let Ok(run) = run.parse() else { continue };
    let states = [(" in progress", Lifecycle::InProgress), (" complete", Lifecycle::Complete), (" held", Lifecycle::Held)];
    for (suffix, lifecycle) in states {
      if let Some(name) = head.strip_suffix(suffix) {
        found.push(Listed { name: String::from(name), lifecycle, run });
        break;
      }
    }
  }
  found
}

// A tab's name and the detail beside it: the saga's name, and its project's folder once several projects are watched.
fn saga_tab(saga: &str, project: &Path, watched: usize) -> (String, String) {
  let folder = if watched > 1 { tab_name(project) } else { String::new() };
  (String::from(saga), folder)
}

// The tab order and closed tabs the window keeps between runs, each closed tab with the run it closed.
#[derive(Debug, PartialEq, Default, Clone)]
struct Layout {
  order: Vec<SagaTab>,
  closed: Vec<(SagaTab, u64)>,
}

fn layout_path(config_home: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
  match config_home.filter(|folder| !folder.is_empty()) {
    Some(folder) => Some(Path::new(folder).join("saga/window.toml")),
    None => home.filter(|folder| !folder.is_empty()).map(|home| Path::new(home).join(".config/saga/window.toml")),
  }
}

#[derive(Serialize, Deserialize)]
struct SavedTab {
  project: PathBuf,
  saga: String,
}

#[derive(Serialize, Deserialize)]
struct SavedClosed {
  project: PathBuf,
  saga: String,
  run: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedLayout {
  #[serde(default)]
  order: Vec<SavedTab>,
  #[serde(default)]
  closed: Vec<SavedClosed>,
}

// An unreadable layout reads as the default, since a lost tab order costs nothing the window cannot rebuild.
fn parse_layout(text: &str) -> Option<Layout> {
  let saved = toml::from_str::<SavedLayout>(text).ok()?;
  Some(Layout {
    order: saved.order.into_iter().map(|tab| SagaTab { project: tab.project, saga: tab.saga }).collect(),
    closed: saved.closed.into_iter().map(|tab| (SagaTab { project: tab.project, saga: tab.saga }, tab.run)).collect(),
  })
}

// The layout a window starts from: none when the file holds one the window cannot read, so the window never saves over
// settings it did not load, and an empty one when there is no file yet.
fn loaded_layout(read: std::io::Result<String>) -> Option<Layout> {
  match read {
    Ok(text) => parse_layout(&text),
    Err(error) if error.kind() == ErrorKind::NotFound => Some(Layout::default()),
    Err(_) => None,
  }
}

fn saved_tab(tab: &SagaTab) -> SavedTab {
  let SagaTab { project, saga } = tab.clone();
  SavedTab { project, saga }
}

fn saved_closed(tab: &SagaTab, run: u64) -> SavedClosed {
  let SagaTab { project, saga } = tab.clone();
  SavedClosed { project, saga, run }
}

fn layout_text(layout: &Layout) -> String {
  let saved = SavedLayout {
    order: layout.order.iter().map(saved_tab).collect(),
    closed: layout.closed.iter().map(|(tab, run)| saved_closed(tab, *run)).collect(),
  };
  toml::to_string(&saved).unwrap_or_default()
}

// The tabs in their saved order, then each tab the save does not name in the order polled.
fn ordered(saved: &[SagaTab], tabs: Vec<SagaTab>) -> Vec<SagaTab> {
  let mut placed: Vec<SagaTab> = saved.iter().filter(|tab| tabs.contains(tab)).cloned().collect();
  for tab in tabs {
    if !placed.contains(&tab) {
      placed.push(tab);
    }
  }
  placed
}

// Where a page scroll lands: the part of the view below the top gradient further on, so the row that sat at the view's
// bottom stays in sight, held to the list's ends.
fn paged(scrolled: f32, height: f32, overflow: f32, direction: f32) -> f32 {
  (scrolled + direction * height * (1. - FADE_SHARE)).clamp(0., overflow)
}

// The saved order after the shown tabs changed: each saved tab not shown keeps its place, as a registered project's while
// it is unwatched, the shown tabs fill the other places in their new order, and any shown tab the save lacks goes last.
fn merged_order(saved: &[SagaTab], shown: &[SagaTab]) -> Vec<SagaTab> {
  let mut placing = shown.iter().filter(|tab| saved.contains(tab));
  let mut order: Vec<SagaTab> = saved.iter().map(|tab| if shown.contains(tab) { placing.next().unwrap_or(tab).clone() } else { tab.clone() }).collect();
  for tab in shown {
    if !order.contains(tab) {
      order.push(tab.clone());
    }
  }
  order
}

// The event to show after reading a history: its last line, none once the history is gone, or the one shown before when
// the read failed otherwise, so a passing fault never blanks it.
fn next_event(before: Option<(u64, String)>, read: std::io::Result<String>) -> Option<(u64, String)> {
  match read {
    Ok(text) => last_event(&text),
    Err(error) if error.kind() == ErrorKind::NotFound => None,
    Err(_) => before,
  }
}

// The closed tabs still closed: each whose project was not polled, or whose saga is listed with the run it closed.
fn still_closed(closed: &[(SagaTab, u64)], found: &[(PathBuf, Vec<Listed>)]) -> Vec<(SagaTab, u64)> {
  let kept = |(tab, run): &&(SagaTab, u64)| match found.iter().find(|(project, _)| *project == tab.project) {
    None => true,
    Some((_, sagas)) => sagas.iter().any(|saga| saga.name == tab.saga && saga.run == *run),
  };
  closed.iter().filter(kept).cloned().collect()
}

// The last event a history holds, with its time in epoch milliseconds.
fn last_event(history: &str) -> Option<(u64, String)> {
  let line = history.lines().rev().find(|line| !line.is_empty())?;
  let (time, event) = line.split_once(' ')?;
  Some((time.parse().ok()?, String::from(event)))
}

// A tab: one saga in one project.
#[derive(Debug, PartialEq, Eq, Hash, Clone)]
struct SagaTab {
  project: PathBuf,
  saga: String,
}

// The tabs shown, the tabs closed for this window, and the index of the shown tab.
#[derive(Debug, PartialEq, Clone)]
struct SagaTabs {
  tabs: Vec<SagaTab>,
  closed: Vec<SagaTab>,
  shown: usize,
}

// The tabs after a poll found each project's listed sagas: a saga gone from its list loses its tab,
// a newly listed one gains a tab after the others unless this window closed it, and a project left
// out of `found`, as one whose list failed, keeps its tabs.
fn reconciled(tabs: &SagaTabs, found: Vec<(PathBuf, Vec<Listed>)>) -> SagaTabs {
  let mut listed_tabs = Vec::new();
  let mut polled = Vec::new();
  for (project, sagas) in found {
    for saga in sagas {
      listed_tabs.push(SagaTab { project: project.clone(), saga: saga.name });
    }
    polled.push(project);
  }

  let mut kept = Vec::new();
  for tab in tabs.tabs.clone() {
    if !polled.contains(&tab.project) || listed_tabs.contains(&tab) {
      kept.push(tab);
    }
  }
  for tab in listed_tabs {
    if !kept.contains(&tab) && !tabs.closed.contains(&tab) {
      kept.push(tab);
    }
  }

  let shown = match tabs.tabs.get(tabs.shown) {
    Some(was) => match kept.iter().position(|tab| tab == was) {
      Some(index) => index,
      None => tabs.shown.min(kept.len().saturating_sub(1)),
    },
    None => 0,
  };
  let closed = tabs.closed.clone();
  SagaTabs { tabs: kept, closed, shown }
}

// An empty listing for each project with a tab that is no longer watched, as a registered one whose last saga was dropped,
// so its tabs go as a project listing no sagas does.
fn unwatched(tabs: &SagaTabs, open: &[PathBuf]) -> Vec<(PathBuf, Vec<Listed>)> {
  let mut gone: Vec<PathBuf> = Vec::new();
  for tab in &tabs.tabs {
    if !open.contains(&tab.project) && !gone.contains(&tab.project) {
      gone.push(tab.project.clone());
    }
  }
  gone.into_iter().map(|project| (project, Vec::new())).collect()
}

// A project whose `saga list` failed shows that failure on each of its tabs, so stale progress never stays up.
fn failed_views(tabs: &SagaTabs, project: &Path, problem: &View) -> Vec<(SagaTab, View)> {
  let mut views = Vec::new();
  for tab in tabs.tabs.clone() {
    if tab.project == project {
      views.push((tab, problem.clone()));
    }
  }
  views
}

// The saga commands one poll runs for one listed saga.
fn poll_commands(saga: &str) -> Vec<Vec<String>> {
  let status = vec![String::from("status"), String::from("--saga"), String::from(saga)];
  let current = vec![String::from("current"), String::from("--saga"), String::from(saga)];
  let marks = vec![String::from("status"), String::from("--saga"), String::from(saga), String::from("--marks")];
  let accept = vec![String::from("accept"), String::from("--saga"), String::from(saga)];
  vec![status, current, marks, accept]
}

fn tab_name(project: &Path) -> String {
  let real = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
  real.file_name().map_or_else(|| real.display().to_string(), |name| name.to_string_lossy().into_owned())
}

// Shows the tab `step` places from the shown one, staying put at either end.
fn stepped(tabs: &SagaTabs, step: isize) -> SagaTabs {
  let mut next = tabs.clone();
  let target = tabs.shown as isize + step;
  if target < 0 || target >= tabs.tabs.len() as isize {
    return next;
  }
  next.shown = target as usize;
  next
}

// Moves the shown tab `step` places, keeping it shown, staying put at either end.
fn moved(tabs: &SagaTabs, step: isize) -> SagaTabs {
  let mut next = tabs.clone();
  let target = tabs.shown as isize + step;
  if target < 0 || target >= tabs.tabs.len() as isize {
    return next;
  }
  next.tabs.swap(tabs.shown, target as usize);
  next.shown = target as usize;
  next
}

// The sagas the switcher lists: the in-progress ones, by project folder name, then saga name, then full path.
fn switcher_rows(listing: &[(SagaTab, Lifecycle)]) -> Vec<SagaTab> {
  let mut rows: Vec<SagaTab> = listing.iter().filter(|(_, lifecycle)| *lifecycle == Lifecycle::InProgress).map(|(tab, _)| tab.clone()).collect();
  rows.sort_by_cached_key(|row| (tab_name(&row.project), row.saga.clone(), row.project.clone()));
  rows
}

// The selection after a poll changed the rows: the same saga where it is still listed, otherwise the nearest row.
fn reselected(before: &[SagaTab], after: &[SagaTab], index: usize) -> usize {
  let kept = before.get(index).and_then(|tab| after.iter().position(|row| row == tab));
  kept.unwrap_or_else(|| index.min(after.len().saturating_sub(1)))
}

fn first_selected(rows: &[SagaTab], shown: Option<&SagaTab>) -> usize {
  shown.and_then(|shown| rows.iter().position(|row| row == shown)).unwrap_or(0)
}

// The selection `step` rows on, staying put at either end.
fn selection_moved(index: usize, count: usize, step: isize) -> usize {
  let target = index as isize + step;
  if target < 0 || target >= count as isize { index } else { target as usize }
}

// The tabs with `tab` shown, a closed one opened again after the others.
fn switched(tabs: &SagaTabs, tab: &SagaTab) -> SagaTabs {
  let mut next = tabs.clone();
  next.closed.retain(|closed| closed != tab);
  if !next.tabs.contains(tab) {
    next.tabs.push(tab.clone());
  }
  next.shown = next.tabs.iter().position(|each| each == tab).unwrap_or(next.shown);
  next
}

// The last tab never closes, closing the shown one shows the one before it, and a closed tab stays
// closed for this window while its saga stays listed.
fn closed(tabs: &SagaTabs, index: usize) -> SagaTabs {
  let mut left = tabs.clone();
  if left.tabs.len() == 1 {
    return left;
  }
  let gone = left.tabs.remove(index);
  left.closed.push(gone);
  if index <= left.shown {
    left.shown = left.shown.saturating_sub(1);
  }
  left
}

const BACKGROUND: u32 = 0x101315;
const TEXT: u32 = 0xdcdee0;
const MUTED: u32 = 0x9499a0;
const LINE: u32 = 0x22272b;
const SURFACE: u32 = 0x1c1f23;
const HOVERED: u32 = 0x16191c;
const BLUE: u32 = 0x0ea5e9;
const PULSE_LOW: u32 = 0x3c6071;
const GREEN: u32 = 0x34d399;
const RED: u32 = 0xf87171;
// A step held for the user, waiting on a verdict rather than failed.
const AMBER: u32 = 0xfbbf24;

// Every line's height over its font size, so wrapped text reads with the same spacing at any size.
const LINE_RATIO: f32 = 24. / 14.;
const ICON_SIZE: f32 = 24.;
const GLYPH_SIZE: f32 = 18.;
const SPINNER_LINE: f32 = 3.;
const SPINNER_PATH: &str = "spinner.svg";
const CHECKED_PATH: &str = "checked.svg";
const UNCHECKED_PATH: &str = "unchecked.svg";
const WARNING_PATH: &str = "warning.svg";
const SEARCH_PATH: &str = "search.svg";
const HELD_PATH: &str = "held.svg";
const LOCK_PATH: &str = "lock.svg";
const GATE_PATH: &str = "gate.svg";
const ROBOT_PATH: &str = "robot.svg";
const PERSON_PATH: &str = "person.svg";
const BELL_PATH: &str = "bell.svg";
const MARK_SIZE: f32 = 14.;
const MARK_COLUMN: f32 = 136.;
const INSET: f32 = 32.;
const LABEL_WIDTH: f32 = 200.;
const COLUMN_GAP: f32 = 12.;
const NUMBER_WIDTH: f32 = 20.;
const SEGMENT_GAP: f32 = 3.;
const GROUP_GAP: f32 = 10.;

// A comet from components' Spinner: a head at the right with a tail fading to clear over two half
// circles. GPUI draws an SVG as a mask in the text color, so the strokes are white.
fn spinner_svg() -> String {
  let center = ICON_SIZE / 2.;
  let radius = (ICON_SIZE - SPINNER_LINE) / 2.;
  let (left, right) = (center - radius, center + radius);
  let head = SPINNER_LINE / 2.;
  format!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 {ICON_SIZE} {ICON_SIZE}" width="{ICON_SIZE}" height="{ICON_SIZE}"><defs><linearGradient gradientUnits="userSpaceOnUse" id="lower" x1="{right}" x2="{left}" y1="{center}" y2="{center}"><stop offset="0" stop-color="white" stop-opacity="0"/><stop offset="1" stop-color="white" stop-opacity="0.5"/></linearGradient><linearGradient gradientUnits="userSpaceOnUse" id="upper" x1="{left}" x2="{right}" y1="{center}" y2="{center}"><stop offset="0" stop-color="white" stop-opacity="0.5"/><stop offset="1" stop-color="white" stop-opacity="1"/></linearGradient></defs><path d="M {right} {center} A {radius} {radius} 0 0 1 {left} {center}" stroke="url(#lower)" stroke-width="{SPINNER_LINE}"/><path d="M {left} {center} A {radius} {radius} 0 0 1 {right} {center}" stroke="url(#upper)" stroke-width="{SPINNER_LINE}"/><circle cx="{right}" cy="{center}" fill="white" r="{head}"/></svg>"#
  )
}

// The check from components' CheckboxIndicator on its 18-unit grid, in a circle at the icon size: a
// passed chapter's circle is filled with the check cut out, and a locked one's is an outline.
fn checkbox_svg(checked: bool) -> String {
  let body = if checked {
    r#"<mask id="check"><rect fill="white" height="18" width="18"/><path d="M5 9 L8 12 L13 6" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.75"/></mask><circle cx="9" cy="9" fill="white" mask="url(#check)" r="8.25"/>"#
  } else {
    r#"<circle cx="9" cy="9" r="8.25" stroke="white" stroke-width="1.5"/>"#
  };
  format!(r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="{ICON_SIZE}" height="{ICON_SIZE}">{body}</svg>"#)
}

const WARNING_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 32 32" width="32" height="32"><circle cx="16" cy="16" r="14" stroke="white" stroke-width="2"/><path d="M16 9 V18" stroke="white" stroke-linecap="round" stroke-width="2.5"/><circle cx="16" cy="23" fill="white" r="1.6"/></svg>"#;
// An X in a circle at the icon size, for a chapter held for the user.
const HELD_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><circle cx="9" cy="9" r="8.25" stroke="white" stroke-width="1.5"/><path d="M6.5 6.5 L11.5 11.5 M11.5 6.5 L6.5 11.5" stroke="white" stroke-linecap="round" stroke-width="1.75"/></svg>"#;
// A padlock, for a chapter of an entry blocked on held chapters it needs.
const LOCK_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><rect height="7.5" rx="1.5" stroke="white" stroke-width="1.5" width="10.5" x="3.75" y="8"/><path d="M6 8 V5.75 C6 4.1 7.35 2.75 9 2.75 C10.65 2.75 12 4.1 12 5.75 V8" stroke="white" stroke-linecap="round" stroke-width="1.5"/></svg>"#;
// A shield, for a chapter whose check saga runs itself.
const BELL_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><path d="M4.5 12.5 V8 C4.5 5.5 6.5 3.5 9 3.5 C11.5 3.5 13.5 5.5 13.5 8 V12.5 L15 14 H3 Z M7.5 15.5 C7.8 16.3 8.4 16.75 9 16.75 C9.6 16.75 10.2 16.3 10.5 15.5" stroke="white" stroke-linejoin="round" stroke-linecap="round" stroke-width="1.5"/></svg>"#;
const GATE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><path d="M9 1.75 L15 4 V8.5 C15 12.25 12.5 15 9 16.25 C5.5 15 3 12.25 3 8.5 V4 Z" stroke="white" stroke-linejoin="round" stroke-width="1.5"/></svg>"#;
// An outlined robot head, for an agent review gate its reviewer opens.
const ROBOT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><rect height="9.5" rx="2.25" stroke="white" stroke-width="1.5" width="12.5" x="2.75" y="5.5"/><path d="M9 5.5 V3" stroke="white" stroke-linecap="round" stroke-width="1.5"/><circle cx="9" cy="2.25" fill="white" r="1"/><circle cx="6.5" cy="10" fill="white" r="1.25"/><circle cx="11.5" cy="10" fill="white" r="1.25"/></svg>"#;
// An outlined person, for a user gate only the user opens.
const PERSON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><circle cx="9" cy="5.75" r="3" stroke="white" stroke-width="1.5"/><path d="M3.25 16 C3.5 12.5 6 10.75 9 10.75 C12 10.75 14.5 12.5 14.75 16" stroke="white" stroke-linecap="round" stroke-width="1.5"/></svg>"#;
const SEARCH_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 32 32" width="32" height="32"><circle cx="14" cy="14" r="9" stroke="white" stroke-width="2"/><path d="M21 21 L28 28" stroke="white" stroke-linecap="round" stroke-width="2.5"/></svg>"#;

// Inter's tabular figures give every digit one width, so chapter numbers line up without a monospace font.
fn tabular_figures() -> FontFeatures {
  FontFeatures(Arc::new(vec![(String::from("tnum"), 1)]))
}

const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.otf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.otf");
// The OFL requires its full text to travel with every copy of the fonts, and an installed binary travels alone.
const INTER_LICENSE: &str = include_str!("../assets/fonts/OFL.txt");

struct Assets;

impl AssetSource for Assets {
  fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
    let drawn = match path {
      SPINNER_PATH => spinner_svg(),
      CHECKED_PATH => checkbox_svg(true),
      UNCHECKED_PATH => checkbox_svg(false),
      WARNING_PATH => WARNING_SVG.into(),
      SEARCH_PATH => SEARCH_SVG.into(),
      HELD_PATH => HELD_SVG.into(),
      LOCK_PATH => LOCK_SVG.into(),
      GATE_PATH => GATE_SVG.into(),
      BELL_PATH => BELL_SVG.into(),
      ROBOT_PATH => ROBOT_SVG.into(),
      PERSON_PATH => PERSON_SVG.into(),
      _ => return Ok(None),
    };
    Ok(Some(Cow::Owned(drawn.into_bytes())))
  }

  fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
    Ok(vec![
      SPINNER_PATH.into(),
      CHECKED_PATH.into(),
      UNCHECKED_PATH.into(),
      WARNING_PATH.into(),
      SEARCH_PATH.into(),
      HELD_PATH.into(),
      LOCK_PATH.into(),
    ])
  }
}

pub(crate) fn locked() -> Hsla {
  white().opacity(0.5)
}

fn shortcuts() -> Vec<Shortcut> {
  let listed = [
    ("Ctrl+H", "Show the tab to the left"),
    ("Ctrl+L", "Show the tab to the right"),
    ("Ctrl+Shift+H", "Move the shown tab left"),
    ("Ctrl+Shift+L", "Move the shown tab right"),
    ("Ctrl+W", "Close the shown tab"),
    ("Ctrl+P", "Show a saga in progress"),
    ("Ctrl+Enter", "Sign off what waits on you"),
    ("Space", "Scroll the list down a page"),
    ("Shift+Space", "Scroll the list up a page"),
    ("Ctrl+?", "Show these shortcuts"),
    ("Esc", "Close this dialog"),
  ];
  let mut found = Vec::new();
  for (keys, action) in listed {
    let shortcut = Shortcut {
      keys: String::from(keys),
      action: String::from(action),
    };
    found.push(shortcut);
  }
  found
}

fn legend() -> Vec<(AnyElement, String)> {
  vec![
    (mark_glyph(Some(Mark::Check), MARK_SIZE), String::from(mark_meaning(Mark::Check))),
    (mark_glyph(Some(Mark::Review), MARK_SIZE), String::from(mark_meaning(Mark::Review))),
    (mark_glyph(Some(Mark::User), MARK_SIZE), String::from(mark_meaning(Mark::User))),
  ]
}

fn tab_state(view: &Option<View>) -> TabState {
  match view {
    Some(View::Saga { complete: true, .. }) => TabState::Complete,
    Some(View::Refused(_)) | Some(View::NotFound) => TabState::Problem,
    _ => TabState::Running,
  }
}

#[derive(Clone)]
struct Project {
  view: Option<View>,
  // The last line of the saga's history, with its time in epoch milliseconds.
  event: Option<(u64, String)>,
  sign_off: Option<SignOff>,
  // The first line a failed sign-off button printed, shown until the saga's next poll.
  failure: Option<String>,
}

struct SagaWindow {
  // The projects given on the command line or sent over the socket, which the window watches for as long as it runs.
  projects: Vec<PathBuf>,
  // Every project the last poll watched, the given ones and each registered one holding a started saga.
  watching: Vec<PathBuf>,
  // Where the tab order and closed tabs are saved, none with no config folder, and what was saved there.
  layout_file: Option<PathBuf>,
  layout: Layout,
  // Each listed saga's run, so a tab closed now is saved with the run it closed.
  runs: HashMap<SagaTab, u64>,
  tabs: SagaTabs,
  states: HashMap<SagaTab, Project>,
  // What to show with no tab: no saga started, or a project whose `saga list` failed.
  empty: View,
  list: Scroll,
  band: Scroll,
  place: Option<bool>,
  height: f32,
  focus: FocusHandle,
  showing_shortcuts: bool,
  // Each polled saga and where it stands, which the switcher lists from.
  listing: Vec<(SagaTab, Lifecycle)>,
  // The switcher's selected row while it is open.
  switcher: Option<usize>,
  // The sign-off dialog's focused button while it is open.
  signing: Option<Focus>,
  busy: Busy,
  polls_started: u64,
  // The saga executables to try, which the sign-off buttons run as the poll does.
  sagas: Vec<PathBuf>,
  notices: Notices,
  // The path the window started from and that file's inode, none when it could not be read, so it never restarts.
  executable: PathBuf,
  started_build: Option<u64>,
  // The inode of a build that failed to start, tried again only once another file stands at the path.
  failed_build: Option<u64>,
}

impl SagaWindow {
  fn toggle_switcher(&mut self, cx: &mut Context<Self>) {
    let first = first_selected(&switcher_rows(&self.listing), self.tabs.tabs.get(self.tabs.shown));
    self.switcher = toggled_switcher(self.switcher, self.signing.is_some(), first);
    self.showing_shortcuts = false;
    cx.notify();
  }

  fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
    let Some(index) = self.switcher else { return };
    self.switcher = Some(selection_moved(index, switcher_rows(&self.listing).len(), step));
    cx.notify();
  }

  fn pick_switched(&mut self, cx: &mut Context<Self>) {
    let Some(index) = self.switcher.take() else { return };
    if let Some(tab) = switcher_rows(&self.listing).get(index) {
      self.tabs = switched(&self.tabs, tab);
      self.layout.closed.retain(|(closed, _)| closed != tab);
      self.place = Some(false);
      self.save_layout();
    }
    cx.notify();
  }

  fn close_dialogs(&mut self, cx: &mut Context<Self>) {
    self.switcher = None;
    self.showing_shortcuts = false;
    self.signing = None;
    cx.notify();
  }

  fn shown_sign_off(&self) -> Option<(SagaTab, SignOff)> {
    let tab = self.tabs.tabs.get(self.tabs.shown)?.clone();
    let sign_off = self.states.get(&tab)?.sign_off.clone()?;
    Some((tab, sign_off))
  }

  fn open_sign_off(&mut self, cx: &mut Context<Self>) {
    let shown = self.shown_sign_off();
    let busy = shown.as_ref().is_some_and(|(tab, _)| self.busy.contains_key(tab));
    if opens_sign_off(shown.as_ref().map(|(_, sign_off)| sign_off), busy) {
      self.signing = Some(Focus::Accept);
      self.showing_shortcuts = false;
      cx.notify();
    }
  }

  fn move_sign_off_focus(&mut self, cx: &mut Context<Self>) {
    let (Some(focus), Some((_, sign_off))) = (self.signing, self.shown_sign_off()) else { return };
    self.signing = Some(focus_moved(focus, &sign_off));
    cx.notify();
  }

  // Enter runs the focused sign-off button while that dialog is open, and picks the switcher's row otherwise.
  fn confirm(&mut self, cx: &mut Context<Self>) {
    match self.signing.take() {
      Some(focus) => self.press_sign_off(focus == Focus::Accept, cx),
      None => self.pick_switched(cx),
    }
  }

  // The command runs off the window's thread, bound to the saga and run it was pressed on whatever is shown meanwhile.
  fn press_sign_off(&mut self, accept: bool, cx: &mut Context<Self>) {
    self.signing = None;
    let Some((tab, sign_off)) = self.shown_sign_off() else { return };
    let run_id = self.runs.get(&tab).copied().unwrap_or_default();
    let Some((busy, command)) = press(&self.busy, &tab, run_id, &sign_off, accept) else { return };
    self.busy = busy;
    let sagas = self.sagas.clone();
    let project = tab.project.clone();
    cx.spawn(async move |this, cx| {
      let result = cx.background_executor().spawn(async move { run(&sagas, &project, &command) }).await;
      let _ = this.update(cx, |window: &mut SagaWindow, cx| {
        let (busy, failure) = completed(&window.busy, &tab, window.runs.get(&tab).copied(), window.polls_started, &result);
        window.busy = busy;
        if let (Some(failure), Some(state)) = (failure, window.states.get_mut(&tab)) {
          state.failure = Some(failure);
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  fn show_shortcuts(&mut self, showing: bool, cx: &mut Context<Self>) {
    self.showing_shortcuts = showing;
    cx.notify();
  }

  fn show_tabs(&mut self, tabs: SagaTabs, cx: &mut Context<Self>) {
    self.tabs = tabs;
    self.place = Some(false);
    cx.notify();
  }

  fn page(&mut self, direction: f32, window: &mut Window) {
    let height = f32::from(self.list.view().size.height);
    self.list.glide(paged(self.list.scrolled(), height, self.list.overflow(), direction), window);
  }

  fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
    let was = self.tabs.clone();
    self.tabs = closed(&self.tabs, index);
    for tab in self.tabs.closed.iter().filter(|tab| !was.closed.contains(tab)) {
      if let Some(run) = self.runs.get(tab) {
        self.layout.closed.push((tab.clone(), *run));
      }
    }
    self.place = Some(false);
    self.save_layout();
    cx.notify();
  }

  fn move_tabs(&mut self, tabs: SagaTabs, cx: &mut Context<Self>) {
    self.show_tabs(tabs, cx);
    self.save_layout();
  }

  // Saves the tabs in their order, keeping each saved tab not shown now in its place, and writes the file whole; a failed
  // save keeps the window as it is.
  fn save_layout(&mut self) {
    self.layout.order = merged_order(&self.layout.order, &self.tabs.tabs);
    let Some(path) = &self.layout_file else { return };
    let Some(folder) = path.parent() else { return };
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = fs::create_dir_all(folder).and_then(|_| fs::write(&temporary, layout_text(&self.layout))).and_then(|_| fs::rename(&temporary, path));
    if written.is_err() {
      let _ = fs::remove_file(&temporary);
    }
  }

  // Replaces the window with a newer build standing at its executable's path, once no button command is pending.
  fn check_build(&mut self) {
    let standing = standing_at(&self.executable);
    let Some(inode) = replacement(self.started_build, standing, !self.busy.is_empty(), self.failed_build) else { return };
    let projects = self.projects.clone();
    let executable = self.executable.clone();
    let reason = restart(&executable, &projects, &mut || self.save_layout());
    eprintln!("warning: {}", reason);
    self.failed_build = Some(inode);
  }

  fn shown_state(&self) -> Option<Project> {
    let tab = self.tabs.tabs.get(self.tabs.shown)?.clone();
    self.states.get(&tab).cloned()
  }

  fn place_list(&self, smooth: bool, window: &mut Window) {
    let Some(Project { view: Some(View::Saga { status, .. }), .. }) = self.shown_state() else {
      return;
    };
    let Some(distance) = self.list.placing(centered_line(&status.chapters)) else { return };
    if smooth {
      self.list.glide(distance, window);
    } else {
      self.list.jump(distance);
      window.refresh();
    }
  }

  fn tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
    let mut tabs = Vec::new();
    for tab in self.tabs.tabs.clone() {
      let state = match self.states.get(&tab) {
        _ if rings(&self.notices, &tab) => TabState::Bell,
        Some(project) => tab_state(&project.view),
        None => TabState::Running,
      };
      let (name, detail) = saga_tab(&tab.saga, &tab.project, self.watching.len());
      tabs.push(Tab { name, detail, state });
    }
    let window = cx.entity();
    let shown_window = window.clone();
    let on_show: Picked = Rc::new(move |index, _, cx| {
      shown_window.update(cx, |this, cx| {
        this.tabs.shown = index;
        this.place = Some(false);
        cx.notify();
      })
    });
    let on_close: Picked = Rc::new(move |index, _, cx| window.update(cx, |this, cx| this.close_tab(index, cx)));
    tab_bar(TabBarInput {
      tabs,
      shown: self.tabs.shown,
      on_show,
      on_close,
    })
  }

  fn status_bar(&self) -> AnyElement {
    let shown = self.shown_state();
    let event = match &shown {
      Some(Project { event: Some(event), .. }) => Some(event),
      _ => None,
    };
    status_bar(event)
  }

  fn sign_off_buttons(&self, cx: &mut Context<Self>) -> Option<SignOffButtons> {
    let (tab, sign_off) = self.shown_sign_off()?;
    let window = cx.entity();
    let on_press: Pressed = Rc::new(move |accept, _, cx| window.update(cx, |this, cx| this.press_sign_off(accept, cx)));
    Some(SignOffButtons {
      rejectable: sign_off.reject.is_some(),
      busy: self.busy.contains_key(&tab),
      on_press,
    })
  }

  fn body(&self, cx: &mut Context<Self>) -> AnyElement {
    let (view, failure) = match self.shown_state() {
      Some(Project { view: Some(view), failure, .. }) => (view, failure),
      Some(_) => return div().flex_1().into_any_element(),
      None => (self.empty.clone(), None),
    };
    let buttons = self.sign_off_buttons(cx);
    let (status, current, complete, held) = match view {
      View::NotFound => return centered(SEARCH_PATH, MUTED, "saga not found".into()),
      View::NoSaga => return centered(SEARCH_PATH, MUTED, "no saga is started".into()),
      // Changed work refuses every read, so its Accept sits under the refusal rather than in a band.
      View::Refused(reason) => {
        let Some(buttons) = buttons else { return refused(&reason) };
        return refused_with_buttons(&reason, &buttons, failure);
      }
      View::Saga { status, current, complete, held } => (status, current, complete, held),
    };
    let list = step_list(&status.chapters);
    let area = self.list.area("list", list).flex_1();
    let band = BandInput {
      current: current.as_deref(),
      total: status.chapters.len(),
      active: active_number(&status, complete),
      mark: active_mark(&status, complete),
      buttons,
      failure,
    };
    saga_view(header(&status, complete, held), area, band_view(band, &self.band))
  }
}

impl Render for SagaWindow {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    // However a tab came to be shown, showing it acknowledges its bell.
    if let Some(shown) = self.tabs.tabs.get(self.tabs.shown) {
      self.notices = acknowledged(&self.notices, shown);
    }
    // A resized list places the active row again at once, as the view it was placed in is gone.
    let height = f32::from(self.list.view().size.height);
    if height != self.height {
      self.height = height;
      self.place = Some(false);
    }
    if let Some(smooth) = self.place.take() {
      cx.on_next_frame(window, move |this, window, _| this.place_list(smooth, window));
    }
    let mut shown = div()
      .size_full()
      .flex()
      .flex_col()
      .bg(rgb(BACKGROUND))
      .font_family("Inter")
      .font_features(tabular_figures())
      .text_color(rgb(TEXT))
      .text_size(px(14.))
      .line_height(px(14. * LINE_RATIO));
    if self.tabs.tabs.len() > 1 {
      shown = shown.child(self.tab_bar(cx));
    }
    shown = shown
      .track_focus(&self.focus)
      .on_action(cx.listener(|this, _: &ToggleSwitcher, _, cx| this.toggle_switcher(cx)))
      .on_action(cx.listener(|this, _: &SwitcherUp, _, cx| this.move_selection(-1, cx)))
      .on_action(cx.listener(|this, _: &SwitcherDown, _, cx| this.move_selection(1, cx)))
      .on_action(cx.listener(|this, _: &SwitcherPick, _, cx| this.confirm(cx)))
      .on_action(cx.listener(|this, _: &SignOffFocus, _, cx| this.move_sign_off_focus(cx)))
      .on_action(cx.listener(|this, _: &CloseShortcuts, _, cx| this.close_dialogs(cx)));
    // While the switcher or the sign-off dialog is open its own keys are the only ones that act.
    if self.switcher.is_none() && self.signing.is_none() {
      shown = shown
        .on_action(cx.listener(|this, _: &PreviousTab, _, cx| this.show_tabs(stepped(&this.tabs, -1), cx)))
        .on_action(cx.listener(|this, _: &NextTab, _, cx| this.show_tabs(stepped(&this.tabs, 1), cx)))
        .on_action(cx.listener(|this, _: &MoveTabLeft, _, cx| this.move_tabs(moved(&this.tabs, -1), cx)))
        .on_action(cx.listener(|this, _: &MoveTabRight, _, cx| this.move_tabs(moved(&this.tabs, 1), cx)))
        .on_action(cx.listener(|this, _: &CloseTab, _, cx| this.close_tab(this.tabs.shown, cx)))
        .on_action(cx.listener(|this, _: &PageDown, window, _| this.page(1., window)))
        .on_action(cx.listener(|this, _: &PageUp, window, _| this.page(-1., window)))
        .on_action(cx.listener(|this, _: &ShowShortcuts, _, cx| this.show_shortcuts(true, cx)))
        .on_action(cx.listener(|this, _: &OpenSignOff, _, cx| this.open_sign_off(cx)));
    }
    shown = shown.relative().child(self.body(cx)).child(self.status_bar());
    if self.showing_shortcuts {
      shown = shown.child(shortcuts_dialog(shortcuts(), legend()));
    }
    if let Some(selected) = self.switcher {
      let rows = switcher_rows(&self.listing)
        .into_iter()
        .map(|tab| SwitcherRow {
          folder: tab_name(&tab.project),
          name: tab.saga,
        })
        .collect();
      shown = shown.child(switcher_dialog(rows, selected));
    }
    if let (Some(focus), Some((_, sign_off)), Some(buttons)) = (self.signing, self.shown_sign_off(), self.sign_off_buttons(cx)) {
      let lines = match &sign_off.waiting {
        Waiting::Changed(goals) => goals.clone(),
        Waiting::Held { goal, .. } => vec![goal.clone()],
        Waiting::Complete => self.tabs.tabs.get(self.tabs.shown).map(|tab| vec![tab.saga.clone()]).unwrap_or_default(),
      };
      let dialog = SignOffDialog {
        title: sign_off_title(&sign_off.waiting),
        lines,
        accept_focused: focus == Focus::Accept,
        buttons,
      };
      shown = shown.child(sign_off_dialog(dialog));
    }
    shown
  }
}

// One project's poll: each listed saga with its view, or the view shown when `saga list` failed.
type Polled = (PathBuf, Result<Vec<(Listed, View, Option<SignOff>)>, View>);

// What each project's poll read whole, for the bell and the sounds.
fn notice_polls(results: &[Polled]) -> Vec<ProjectPoll> {
  let mut found = Vec::new();
  for (project, result) in results {
    let Ok(sagas) = result else {
      found.push((project.clone(), None));
      continue;
    };
    let mut runs = Vec::new();
    for (saga, view, _) in sagas {
      let tab = SagaTab {
        project: project.clone(),
        saga: saga.name.clone(),
      };
      let read = match view {
        // The lifecycle comes from the status read with the chapters, since `saga list` ran earlier and an append can
        // reopen a complete saga between the two.
        View::Saga { status, complete, held, .. } => Some(Seen {
          lifecycle: match (complete, held) {
            (true, _) => Lifecycle::Complete,
            (false, true) => Lifecycle::Held,
            (false, false) => Lifecycle::InProgress,
          },
          passed: passed_count(status),
          held: held_count(status),
          chapters: chapters_done(status),
          rounds: active_rounds(status),
          open: open_findings(status),
        }),
        _ => None,
      };
      runs.push((RunKey { tab, run: saga.run }, read));
    }
    found.push((project.clone(), Some(runs)));
  }
  found
}

// Runs `player` with the ding's sound on its standard input, returning how it exited.
fn played_through(player: &[String], ding: Ding) -> std::io::Result<std::process::ExitStatus> {
  let mut child = Command::new(&player[0]).args(&player[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
  // A player that exits without reading fails the write, which is ignored, so the child is reaped either way.
  if let Some(mut input) = child.stdin.take() {
    let _ = input.write_all(sound(ding));
  }
  child.wait()
}

// A sound plays off the window's thread, and a missing player plays nothing.
fn play(ding: Ding) {
  std::thread::spawn(move || {
    let _ = played_through(&ding_command(), ding);
  });
}

fn poll(sagas: &[PathBuf], projects: &[PathBuf]) -> Vec<Polled> {
  let mut results = Vec::new();
  for project in projects {
    let listing = match output(run(sagas, project, &[String::from("list")])) {
      Output::Printed(_, text) => text,
      Output::Shown(view) => {
        results.push((project.clone(), Err(view)));
        continue;
      }
    };
    let mut views = Vec::new();
    for saga in listed(&listing) {
      let commands = poll_commands(&saga.name);
      let saga_view = view(run(sagas, project, &commands[0]), run(sagas, project, &commands[1]), run(sagas, project, &commands[2]));
      let preview = run(sagas, project, &commands[3]);
      let key = |number: usize| read_key(project, &saga.name, number);
      let waiting = sign_off(&saga.name, saga.run, &saga_view, &preview, &key);
      views.push((saga, previewed(saga_view, &preview), waiting));
    }
    results.push((project.clone(), Ok(views)));
  }
  results
}

// The list child holding the row to center: the active chapter's, else the first held one's, else
// the last chapter's; the list's first child is its spacer, and each row's steps follow it as children of their own.
fn centered_line(chapters: &[ChapterLine]) -> usize {
  let active = chapters.iter().position(|chapter| chapter.label == Label::Active);
  let held = chapters.iter().position(|chapter| chapter.label == Label::Held);
  let target = active.or(held).unwrap_or(chapters.len().saturating_sub(1));
  1 + chapters[..target].iter().map(|chapter| 1 + chapter.steps.len()).sum::<usize>()
}

// Whether a poll moves the list: at once for a first draw, a restart or a saga back from an error,
// and smoothly when the active chapter, the chapter count or the row to center changed.
fn placement(before: &Option<View>, after: &View) -> Option<bool> {
  let Some(before) = before else { return Some(false) };
  if restarted(before, after) {
    return Some(false);
  }
  let View::Saga { status, complete, .. } = after else { return None };
  let View::Saga { status: was, complete: was_complete, .. } = before else { return Some(false) };
  if active_number(status, *complete) != active_number(was, *was_complete) {
    return Some(true);
  }
  if status.chapters.len() != was.chapters.len() || centered_line(&status.chapters) != centered_line(&was.chapters) {
    return Some(true);
  }
  None
}

impl SagaWindow {
  fn polled(&mut self, results: Vec<Polled>, open: Vec<PathBuf>, started: u64, cx: &mut Context<Self>) {
    let mut found = unwatched(&self.tabs, &open);
    self.watching = open;
    let notice_polls = notice_polls(&results);
    let mut views = Vec::new();
    let mut listing = Vec::new();
    let mut empty = View::NoSaga;
    for (project, result) in results {
      match result {
        Ok(sagas) => {
          let mut names = Vec::new();
          for (saga, saga_view, waiting) in sagas {
            let tab = SagaTab {
              project: project.clone(),
              saga: saga.name.clone(),
            };
            listing.push((tab.clone(), saga.lifecycle));
            views.push((tab, saga_view, waiting));
            names.push(saga);
          }
          found.push((project, names));
        }
        Err(problem) => {
          views.extend(failed_views(&self.tabs, &project, &problem).into_iter().map(|(tab, view)| (tab, view, None)));
          empty = problem;
        }
      }
    }
    self.empty = empty;
    for (project, sagas) in &found {
      for saga in sagas {
        let tab = SagaTab {
          project: project.clone(),
          saga: saga.name.clone(),
        };
        self.runs.insert(tab, saga.run);
      }
    }
    if let Some(index) = self.switcher {
      self.switcher = Some(reselected(&switcher_rows(&self.listing), &switcher_rows(&listing), index));
    }
    self.listing = listing;
    // A closed tab opens again once its run is gone, dropped or started over, whether the window saw it happen or not.
    let still = still_closed(&self.layout.closed, &found);
    let reopened = still != self.layout.closed;
    self.layout.closed = still;
    self.tabs.closed = self.layout.closed.iter().map(|(tab, _)| tab.clone()).collect();
    let was_shown = self.tabs.tabs.get(self.tabs.shown).cloned();
    self.tabs = reconciled(&self.tabs, found);
    self.tabs.tabs = ordered(&self.layout.order, self.tabs.tabs.clone());
    // A tab found since the last save takes its place now, so the first move of it is saved against it.
    self.layout.order = merged_order(&self.layout.order, &self.tabs.tabs);
    if let Some(index) = was_shown.as_ref().and_then(|was| self.tabs.tabs.iter().position(|tab| tab == was)) {
      self.tabs.shown = index;
    }
    if reopened {
      self.save_layout();
    }
    let shown = self.tabs.tabs.get(self.tabs.shown).cloned();
    if shown != was_shown {
      self.place = Some(false);
    }
    let (notices, dings) = noticed(&self.notices, &notice_polls, shown.as_ref());
    self.notices = notices;
    for ding in dings {
      play(ding);
    }

    self.busy = released(&self.busy, started);
    for (tab, view, waiting) in views {
      let state = self.states.entry(tab.clone()).or_insert(Project {
        view: None,
        event: None,
        sign_off: None,
        failure: None,
      });
      state.sign_off = waiting;
      if !self.busy.contains_key(&tab) {
        state.failure = None;
      }
      let moved = if Some(tab.clone()) == shown { placement(&state.view, &view) } else { None };
      if let Some(smooth) = moved {
        self.place = Some(smooth);
      }
      // Only a saga read whole speaks for its history, so a refusal or a missing saga keeps the last event.
      if matches!(view, View::Saga { .. }) {
        let history = tab.project.join(".saga/history").join(format!("{}.log", tab.saga));
        state.event = next_event(state.event.take(), fs::read_to_string(history));
      }
      state.view = Some(view);
    }
    cx.notify();
  }
}

fn main() {
  let args: Vec<String> = env::args().skip(1).collect();
  if args == ["--license"] {
    print!("{}", INTER_LICENSE);
    exit(0);
  }
  let projects = match projects(&args) {
    Ok(projects) => projects,
    Err(refused) => {
      eprintln!("{}", refused);
      exit(2);
    }
  };
  // A window resolves no relative path against another's directory, so every project travels absolute.
  let projects: Vec<PathBuf> = projects.iter().map(|project| fs::canonicalize(project).unwrap_or_else(|_| project.clone())).collect();
  let socket = socket_path(env::var_os("XDG_RUNTIME_DIR").as_deref());
  let listener = match &socket {
    Some(path) if send(path, &projects) => exit(0),
    Some(path) => match listen(path) {
      Ok(listener) => Some(listener),
      // Another window began listening since the send found none, so it takes the projects.
      Err(error) if error.kind() == ErrorKind::AddrInUse && send(path, &projects) => exit(0),
      Err(error) => {
        eprintln!("cannot share a window through {}: {}", path.display(), error);
        exit(2);
      }
    },
    None => None,
  };
  let (requests, received) = mpsc::channel();
  if let Some(listener) = listener {
    std::thread::spawn(move || receive(listener, requests));
  }
  let layout_file = layout_path(env::var_os("XDG_CONFIG_HOME").as_deref(), env::var_os("HOME").as_deref());
  let (layout_file, layout) = match layout_file {
    Some(path) => match loaded_layout(fs::read_to_string(&path)) {
      Some(layout) => (Some(path), layout),
      None => {
        eprintln!("cannot read {}; tab order and closed tabs are not saved this run", path.display());
        (None, Layout::default())
      }
    },
    None => (None, Layout::default()),
  };
  // Read once at start, since a replaced file reads back as deleted afterward.
  let executable = env::current_exe().unwrap_or_default();
  let started_build = standing_at(&executable).map(|standing| standing.inode);
  let sagas = match env::current_exe() {
    Ok(executable) => candidates(&executable),
    Err(_) => vec![PathBuf::from("saga")],
  };

  let application = gpui_platform::application().with_assets(Assets);
  application.run(move |cx: &mut App| {
    // Inter ships inside the window under its OFL license, so it draws the same whatever fonts the machine has.
    let inter = vec![Cow::Borrowed(INTER_REGULAR), Cow::Borrowed(INTER_SEMIBOLD)];
    if let Err(error) = cx.text_system().add_fonts(inter) {
      eprintln!("cannot load Inter: {}", error);
    }
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    cx.bind_keys([
      KeyBinding::new("ctrl-h", PreviousTab, None),
      KeyBinding::new("ctrl-l", NextTab, None),
      KeyBinding::new("ctrl-shift-h", MoveTabLeft, None),
      KeyBinding::new("ctrl-shift-l", MoveTabRight, None),
      // A desktop that turns Ctrl+H and Ctrl+L into tab keys for every app sends these instead, so both reach the tabs.
      KeyBinding::new("ctrl-pageup", PreviousTab, None),
      KeyBinding::new("ctrl-pagedown", NextTab, None),
      KeyBinding::new("ctrl-shift-pageup", MoveTabLeft, None),
      KeyBinding::new("ctrl-shift-pagedown", MoveTabRight, None),
      KeyBinding::new("ctrl-w", CloseTab, None),
      KeyBinding::new("ctrl-p", ToggleSwitcher, None),
      KeyBinding::new("up", SwitcherUp, None),
      KeyBinding::new("down", SwitcherDown, None),
      KeyBinding::new("enter", SwitcherPick, None),
      KeyBinding::new("space", PageDown, None),
      KeyBinding::new("shift-space", PageUp, None),
      KeyBinding::new("ctrl-?", ShowShortcuts, None),
      KeyBinding::new("ctrl-shift-/", ShowShortcuts, None),
      KeyBinding::new("escape", CloseShortcuts, None),
      KeyBinding::new("ctrl-enter", OpenSignOff, None),
      KeyBinding::new("tab", SignOffFocus, None),
      KeyBinding::new("shift-tab", SignOffFocus, None),
    ]);
    let options = WindowOptions {
      window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(720.), px(760.)), cx))),
      ..WindowOptions::default()
    };
    let opened = cx.open_window(options, |window, cx| {
      cx.new(|cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let polled_sagas = sagas.clone();
        // The commands run off the window's thread, so a slow saga never freezes it.
        cx.spawn(async move |this, cx| {
          loop {
            let (asked, senders): (Vec<Vec<PathBuf>>, Vec<UnixStream>) = received.try_iter().unzip();
            let added = |window: &mut SagaWindow, _: &mut Context<SagaWindow>| {
              window.projects = with_requested(&window.projects, asked.into_iter().flatten().collect());
              window.polls_started += 1;
              (window.projects.clone(), window.polls_started)
            };
            let Ok((given, started)) = this.update(cx, added) else { break };
            answer(senders);
            let registry = registry_path(env::var_os("XDG_STATE_HOME").as_deref(), env::var_os("HOME").as_deref());
            let registered = registry.and_then(|path| fs::read(path).ok()).map(|bytes| requested(&bytes)).unwrap_or_default();
            let open = watched(&given, registered);
            let sagas = polled_sagas.clone();
            let polling = open.clone();
            let results = cx.background_executor().spawn(async move { poll(&sagas, &polling) }).await;
            let settled = |window: &mut SagaWindow, cx: &mut Context<SagaWindow>| {
              window.polled(results, open, started, cx);
              // Projects sent during the poll join before any restart, so the new build is given them too; a request
              // arriving after this stays unanswered, and its sender sends it again to the new build.
              let (late, senders): (Vec<Vec<PathBuf>>, Vec<UnixStream>) = received.try_iter().unzip();
              window.projects = with_requested(&window.projects, late.into_iter().flatten().collect());
              answer(senders);
              window.check_build();
            };
            if this.update(cx, settled).is_err() {
              break;
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
          }
        })
        .detach();
        SagaWindow {
          projects,
          watching: Vec::new(),
          layout_file: layout_file.clone(),
          layout: layout.clone(),
          runs: HashMap::new(),
          tabs: SagaTabs {
            tabs: Vec::new(),
            closed: Vec::new(),
            shown: 0,
          },
          states: HashMap::new(),
          empty: View::NoSaga,
          list: Scroll::new(Some(rgb(BACKGROUND)), rgb(LINE)),
          band: Scroll::new(None, rgb(LINE)),
          place: None,
          height: 0.,
          focus,
          showing_shortcuts: false,
          listing: Vec::new(),
          switcher: None,
          signing: None,
          busy: Busy::new(),
          polls_started: 0,
          notices: Notices::default(),
          sagas: sagas.clone(),
          executable: executable.clone(),
          started_build,
          failed_build: None,
        }
      })
    });
    if let Err(error) = opened {
      eprintln!("cannot open a window: {}", error);
      exit(2);
    }
  });
}

#[cfg(test)]
mod tests {
  use crate::components::header::segment_gaps;
  use crate::components::message::printed_lines;

  fn tab(project: &str, saga: &str) -> super::SagaTab {
    super::SagaTab {
      project: std::path::PathBuf::from(project),
      saga: String::from(saga),
    }
  }

  fn tab_set(tabs: Vec<super::SagaTab>, closed: Vec<super::SagaTab>, shown: usize) -> super::SagaTabs {
    super::SagaTabs { tabs, closed, shown }
  }

  fn standing(inode: u64) -> Option<super::Standing> {
    Some(super::Standing { inode, regular: true })
  }

  #[test]
  fn a_new_regular_file_at_the_path_restarts_the_window_onto_it() {
    assert_eq!(super::replacement(Some(1), standing(2), false, None), Some(2));
  }

  #[test]
  fn the_file_the_window_started_from_restarts_nothing() {
    assert_eq!(super::replacement(Some(1), standing(1), false, None), None);
  }

  #[test]
  fn an_empty_path_mid_install_restarts_nothing() {
    assert_eq!(super::replacement(Some(1), None, false, None), None);
  }

  #[test]
  fn a_window_whose_own_file_was_unreadable_at_start_never_restarts() {
    assert_eq!(super::replacement(None, standing(2), false, None), None);
  }

  #[test]
  fn a_path_holding_no_regular_file_restarts_nothing() {
    assert_eq!(super::replacement(Some(1), Some(super::Standing { inode: 2, regular: false }), false, None), None);
  }

  #[test]
  fn a_running_button_command_holds_the_restart() {
    assert_eq!(super::replacement(Some(1), standing(2), true, None), None);
  }

  #[test]
  fn a_build_that_failed_to_start_is_not_tried_again() {
    assert_eq!(super::replacement(Some(1), standing(2), false, Some(2)), None);
  }

  #[test]
  fn yet_another_build_after_a_failed_one_is_tried() {
    assert_eq!(super::replacement(Some(1), standing(3), false, Some(2)), Some(3));
  }

  #[test]
  fn a_restart_holds_until_the_poll_after_the_last_button_command_exits() {
    let pressed = tab("/a", "plan");
    let sign_off = super::SignOff {
      waiting: super::Waiting::Complete,
      accept: vec![String::from("drop")],
      reject: None,
    };
    let (busy, _) = super::press(&super::Busy::new(), &pressed, 7, &sign_off, true).unwrap();
    let running = super::replacement(Some(1), standing(2), !busy.is_empty(), None);
    let exited = super::finished(&busy, &pressed, 5);
    let older_poll = super::released(&exited, 5);
    let held_by_older_poll = super::replacement(Some(1), standing(2), !older_poll.is_empty(), None);
    let next_poll = super::released(&exited, 6);

    let after_next_poll = super::replacement(Some(1), standing(2), !next_poll.is_empty(), None);

    assert_eq!(running, None);
    assert_eq!(held_by_older_poll, None);
    assert_eq!(after_next_poll, Some(2));
  }

  #[test]
  fn a_build_that_cannot_start_leaves_the_window_running_with_its_settings_saved_and_a_reason() {
    let folder = std::env::temp_dir().join(format!("saga-restart-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let build = folder.join("saga-window");
    std::fs::write(&build, "not a program").unwrap();
    let mut saved = 0;

    let reason = super::restart(&build, &[std::path::PathBuf::from("/a")], &mut || saved += 1);

    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(saved, 1);
    assert!(reason.contains(&build.display().to_string()), "{}", reason);
  }

  #[test]
  fn a_restart_saves_the_settings_before_it_starts_the_build() {
    let folder = std::env::temp_dir().join(format!("saga-restart-order-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let build = folder.join("saga-window");
    std::fs::write(&build, "not a program").unwrap();
    // The save removes the build, so only a start attempted after the save finds no file.
    let mut save = || std::fs::remove_file(&build).unwrap();

    let reason = super::restart(&build, &[], &mut save);

    std::fs::remove_dir_all(&folder).unwrap();
    assert!(reason.contains("No such file"), "{}", reason);
  }

  #[test]
  fn the_replacement_is_given_every_watched_project_in_order() {
    let projects = vec![std::path::PathBuf::from("/a"), std::path::PathBuf::from("/b c")];

    assert_eq!(super::restart_arguments(&projects), vec![std::ffi::OsString::from("/a"), std::ffi::OsString::from("/b c")]);
  }

  #[test]
  fn a_refusal_keeps_every_printed_line_with_its_leading_spaces() {
    let reason = "saga: bad saga: TOML parse error\n    |\n342 | [[chapter]]\n    | ^\n";

    assert_eq!(printed_lines(reason), vec!["saga: bad saga: TOML parse error", "    |", "342 | [[chapter]]", "    | ^"]);
  }

  #[test]
  fn the_switcher_lists_only_in_progress_sagas_by_folder_then_name() {
    let listing = vec![
      (tab("/a/zeta", "a"), super::Lifecycle::InProgress),
      (tab("/b/alpha", "y"), super::Lifecycle::InProgress),
      (tab("/b/alpha", "x"), super::Lifecycle::InProgress),
      (tab("/b/alpha", "held"), super::Lifecycle::Held),
      (tab("/b/alpha", "done"), super::Lifecycle::Complete),
    ];

    let rows = super::switcher_rows(&listing);

    assert_eq!(rows, vec![tab("/b/alpha", "x"), tab("/b/alpha", "y"), tab("/a/zeta", "a")]);
  }

  #[test]
  fn the_switcher_opens_on_the_shown_tab_s_saga_when_it_is_listed() {
    let rows = vec![tab("/a", "x"), tab("/a", "y")];

    assert_eq!(super::first_selected(&rows, Some(&tab("/a", "y"))), 1);
  }

  #[test]
  fn the_switcher_opens_on_the_first_row_when_the_shown_saga_is_not_listed() {
    let rows = vec![tab("/a", "x"), tab("/a", "y")];

    assert_eq!(super::first_selected(&rows, Some(&tab("/a", "done"))), 0);
  }

  #[test]
  fn the_selection_moves_one_row_and_stays_put_at_either_end() {
    assert_eq!(super::selection_moved(0, 3, 1), 1);
    assert_eq!(super::selection_moved(2, 3, 1), 2);
    assert_eq!(super::selection_moved(2, 3, -1), 1);
    assert_eq!(super::selection_moved(0, 3, -1), 0);
  }

  #[test]
  fn the_switcher_sorts_by_folder_name_then_saga_name_across_parents() {
    let listing = vec![(tab("/parent-a/shared", "z"), super::Lifecycle::InProgress), (tab("/parent-b/shared", "a"), super::Lifecycle::InProgress)];

    assert_eq!(super::switcher_rows(&listing), vec![tab("/parent-b/shared", "a"), tab("/parent-a/shared", "z")]);
  }

  #[test]
  fn a_poll_keeps_the_selected_saga_selected_where_it_moved() {
    let before = vec![tab("/a", "x"), tab("/a", "y"), tab("/a", "z")];
    let after = vec![tab("/a", "z")];

    assert_eq!(super::reselected(&before, &after, 2), 0);
  }

  #[test]
  fn a_poll_that_drops_the_selected_saga_selects_the_nearest_row() {
    let before = vec![tab("/a", "x"), tab("/a", "y"), tab("/a", "z")];
    let after = vec![tab("/a", "x")];

    assert_eq!(super::reselected(&before, &after, 2), 0);
  }

  #[test]
  fn a_poll_into_an_empty_list_and_back_selects_the_first_row() {
    assert_eq!(super::reselected(&[], &[tab("/a", "x")], 0), 0);
  }

  #[test]
  fn switching_to_an_open_tab_shows_it() {
    let tabs = tab_set(vec![tab("/a", "x"), tab("/a", "y")], Vec::new(), 0);

    assert_eq!(super::switched(&tabs, &tab("/a", "y")), tab_set(vec![tab("/a", "x"), tab("/a", "y")], Vec::new(), 1));
  }

  #[test]
  fn switching_to_a_closed_tab_opens_it_again_last_and_shows_it() {
    let tabs = tab_set(vec![tab("/a", "x")], vec![tab("/a", "y")], 0);

    assert_eq!(super::switched(&tabs, &tab("/a", "y")), tab_set(vec![tab("/a", "x"), tab("/a", "y")], Vec::new(), 1));
  }

  fn listed_saga(name: &str, complete: bool) -> super::Listed {
    super::Listed {
      name: String::from(name),
      lifecycle: if complete { super::Lifecycle::Complete } else { super::Lifecycle::InProgress },
      run: 1,
    }
  }

  fn listing(project: &str, sagas: &[(&str, bool)]) -> (std::path::PathBuf, Vec<super::Listed>) {
    let mut found = Vec::new();
    for (name, complete) in sagas {
      found.push(listed_saga(name, *complete));
    }
    (std::path::PathBuf::from(project), found)
  }

  #[test]
  fn a_newly_listed_saga_gains_a_tab_after_the_others() {
    let tabs = tab_set(vec![tab("/a", "plan")], Vec::new(), 0);

    let next = super::reconciled(&tabs, vec![listing("/a", &[("build", false), ("plan", false)])]);

    assert_eq!(next.tabs, vec![tab("/a", "plan"), tab("/a", "build")]);
    assert_eq!(next.shown, 0);
  }

  #[test]
  fn a_complete_saga_gains_a_tab_and_keeps_it() {
    let tabs = tab_set(Vec::new(), Vec::new(), 0);

    let next = super::reconciled(&tabs, vec![listing("/a", &[("done", true)])]);

    assert_eq!(next.tabs, vec![tab("/a", "done")]);
  }

  #[test]
  fn a_closed_tab_stays_closed_while_its_saga_is_listed() {
    let tabs = tab_set(vec![tab("/a", "plan")], vec![tab("/a", "build")], 0);

    let next = super::reconciled(&tabs, vec![listing("/a", &[("build", false), ("plan", false)])]);

    assert_eq!(next.tabs, vec![tab("/a", "plan")]);
  }

  #[test]
  fn a_dropped_saga_loses_its_tab_and_the_shown_tab_stays_in_range() {
    let tabs = tab_set(vec![tab("/a", "plan"), tab("/a", "build")], Vec::new(), 1);

    let next = super::reconciled(&tabs, vec![listing("/a", &[("plan", false)])]);

    assert_eq!(next.tabs, vec![tab("/a", "plan")]);
    assert_eq!(next.shown, 0);
  }

  #[test]
  fn an_empty_list_leaves_no_tabs() {
    let tabs = tab_set(vec![tab("/a", "plan")], Vec::new(), 0);

    let next = super::reconciled(&tabs, vec![listing("/a", &[])]);

    assert_eq!(next.tabs, Vec::new());
  }

  #[test]
  fn a_poll_runs_status_current_marks_and_the_accept_preview_for_each_listed_saga() {
    let status = vec![String::from("status"), String::from("--saga"), String::from("plan")];
    let current = vec![String::from("current"), String::from("--saga"), String::from("plan")];
    let marks = vec![String::from("status"), String::from("--saga"), String::from("plan"), String::from("--marks")];
    let accept = vec![String::from("accept"), String::from("--saga"), String::from("plan")];
    let expected = vec![status, current, marks, accept];

    assert_eq!(super::poll_commands("plan"), expected);
  }

  #[test]
  fn list_lines_read_as_each_saga_and_its_state() {
    let found = super::listed("one complete run 1\nplan in progress run 1\n");

    assert_eq!(found, vec![listed_saga("one", true), listed_saga("plan", false)]);
  }

  #[test]
  fn an_empty_list_reads_as_no_saga() {
    assert_eq!(super::listed(""), Vec::new());
  }

  #[test]
  fn a_tab_names_its_saga_alone_with_one_project_watched() {
    assert_eq!(super::saga_tab("plan", std::path::Path::new("/work/saga"), 1), (String::from("plan"), String::new()));
  }

  #[test]
  fn a_tab_adds_its_project_folder_with_several_projects_watched() {
    assert_eq!(super::saga_tab("plan", std::path::Path::new("/work/saga"), 2), (String::from("plan"), String::from("saga")));
  }

  use super::*;

  // A marks listing naming no chapter, so a view under test shows no marks.
  fn unmarked() -> Run {
    Run::Exited {
      code: 1,
      stdout: String::new(),
      stderr: String::new(),
    }
  }

  #[test]
  fn a_passed_chapter_keeps_its_rounds_findings_under_their_heading() {
    let chapters = parse_status("Saga\n  passed  1. Review it (2 rounds)\n    round 1\n    fixed   1. one\n  active  2. Write it\n").chapters;

    let found: Vec<(StepLabel, String)> = chapters[0].steps.iter().map(|step| (step.label.clone(), step.goal.clone())).collect();
    assert_eq!(found, vec![(StepLabel::Round, String::from("round 1")), (StepLabel::Fixed, String::from("1. one"))]);
  }

  #[test]
  fn finding_lines_sit_under_the_active_chapter_as_open_or_fixed() {
    let chapters = parse_status("Saga\n  active  1. Review it (round 2)\n    fixed   1. one\n    open    2. two\n").chapters;

    let found: Vec<(StepLabel, String)> = chapters[0].steps.iter().map(|step| (step.label.clone(), step.goal.clone())).collect();
    assert_eq!(found, vec![(StepLabel::Fixed, String::from("1. one")), (StepLabel::Open, String::from("2. two"))]);
  }

  #[test]
  fn marks_lines_read_each_gate_by_chapter_number() {
    let marks = parse_marks("my saga 1 command\nmy saga 2 agent\nmy saga 3 user\nmy saga 4 other\n");

    assert_eq!(marks, vec![(1, Mark::Check), (2, Mark::Review), (3, Mark::User)]);
  }

  #[test]
  fn a_view_gives_each_chapter_the_mark_its_number_has() {
    let status = Run::Exited {
      code: 1,
      stdout: String::from("Saga\n  passed  1. Build\n  active  2. Review\n"),
      stderr: String::new(),
    };
    let current = Run::Exited {
      code: 0,
      stdout: String::from("Saga: step 2 of 2\ngoal: Review\n"),
      stderr: String::new(),
    };
    let marks = Run::Exited {
      code: 1,
      stdout: String::from("saga 1 command\nsaga 2 agent\n"),
      stderr: String::new(),
    };

    let View::Saga { status, complete, .. } = view(status, current, marks) else { panic!("no saga view") };

    let found: Vec<Option<Mark>> = status.chapters.iter().map(|chapter| chapter.mark).collect();
    assert_eq!(found, vec![Some(Mark::Check), Some(Mark::Review)]);
    assert_eq!(active_mark(&status, complete), Some(Mark::Review));
  }

  const STATUS: &str = "GPUI window\n  passed  1. Fold the plan\n  active  2. Review the plan\n  locked  10. Commit the work\n";

  #[test]
  fn status_reads_the_name_from_the_first_line() {
    assert_eq!(parse_status(STATUS).name, "GPUI window");
  }

  #[test]
  fn status_reads_each_chapter_label_number_and_goal() {
    let chapters = parse_status(STATUS).chapters;

    assert_eq!(
      chapters,
      vec![
        ChapterLine {
          label: Label::Passed,
          number: 1,
          goal: "Fold the plan".into(),
          group: None,
          rounds: 1,
          steps: Vec::new(),
          mark: None,
        },
        ChapterLine {
          label: Label::Active,
          number: 2,
          goal: "Review the plan".into(),
          group: None,
          rounds: 1,
          steps: Vec::new(),
          mark: None,
        },
        ChapterLine {
          label: Label::Locked,
          number: 10,
          goal: "Commit the work".into(),
          group: None,
          rounds: 1,
          steps: Vec::new(),
          mark: None,
        },
      ]
    );
  }

  #[test]
  fn status_skips_the_closing_complete_line() {
    let text = "Done\n  passed  1. Only\ncomplete\n";

    assert_eq!(parse_status(text).chapters.len(), 1);
  }

  const GROUPED: &str = "Epic\n  passed  1. Fold the plan\nchapter 1: tests\n  active  2. Write the tests\n  locked  3. Review the tests\n";

  const HELD_CURRENT: &str = "Shown: held\nheld: 2. Show the user (by user)\nnext: tell the user these chapters wait on them, then stop\n";

  #[test]
  fn a_held_chapter_line_keeps_its_held_label_number_and_goal() {
    let chapters = parse_status("Shown\n  passed  1. Write the done file\n  held    2. Show the user\n").chapters;

    assert_eq!(chapters.len(), 2);
    assert_eq!(format!("{:?}", chapters[1].label), "Held");
    assert_eq!(chapters[1].number, 2);
    assert_eq!(chapters[1].goal, "Show the user");
  }

  #[test]
  fn a_blocked_chapter_line_keeps_its_label_and_shows_its_needs_as_a_note() {
    let chapters = parse_status("Deps\n  held    1. Work a\n  blocked 2. Work b (needs 1, 3)\n").chapters;

    assert_eq!(chapters[1].label, Label::Blocked);
    assert_eq!(chapters[1].number, 2);
    assert_eq!(chapters[1].goal, "Work b  needs 1, 3");
  }

  #[test]
  fn a_held_band_lists_each_blocked_line_after_the_held_ones() {
    let rows = band(parse_current("Deps: held\nheld: 1. Work a (by user)\nblocked: 2. Work b (needs 1)\nnext: stop\n").as_ref(), 2);

    let labels: Vec<&str> = rows.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels[..2], ["held", "blocked"], "{:?}", rows);
    assert_eq!(rows[1].1, "2. Work b (needs 1)");
  }

  #[test]
  fn a_current_with_two_blocks_reads_the_first_and_lists_the_others_goal() {
    let text = "Deps: step 1 of 2\nrunning: review\ngoal: Work a\ncheck: an approving unlock from its opener\n\nhint: wait\nnext: wait for it\n\nDeps: step 2 of 2\ngoal: Work b\ncheck: file b.txt must exist\n\nhint: work\nnext: work b\n";

    let current = parse_current(text).unwrap_or_default();

    assert_eq!(current.goal, "Work a");
    assert_eq!(current.next, "wait for it");
    assert_eq!(current.others, vec![String::from("2. Work b")]);
    assert_eq!(band(Some(&current), 2).last(), Some(&(String::from("also active"), String::from("2. Work b"))));
  }

  #[test]
  fn a_held_list_line_is_read_as_held_rather_than_in_progress() {
    let found = listed("shown held run 4\nother in progress run 5\n");

    assert!(format!("{:?}", found[0]).to_lowercase().contains("held"), "{:?}", found[0]);
    assert!(!format!("{:?}", found[1]).to_lowercase().contains("held"), "{:?}", found[1]);
  }

  const ROUNDS_STATUS: &str = "Saga\n  passed  1. Write it (2 rounds)\n  active  2. Review it (round 3)\n    done    Reproduce it\n    active  Fix it\n    locked  Ship the fix\n  locked  3. Ship it\n  held    4. Show it (3 rounds)\n";

  #[test]
  fn a_round_suffix_is_read_apart_from_the_goal() {
    let chapters = parse_status(ROUNDS_STATUS).chapters;

    assert_eq!(chapters[0].goal, "Write it");
    assert_eq!(chapters[1].goal, "Review it");
    assert_eq!(chapters[3].goal, "Show it");
    assert!(format!("{:?}", chapters[0]).contains("rounds: 2"), "{:?}", chapters[0]);
    assert!(format!("{:?}", chapters[1]).contains("rounds: 3"), "{:?}", chapters[1]);
    assert!(format!("{:?}", chapters[3]).contains("rounds: 3"), "{:?}", chapters[3]);
    assert!(format!("{:?}", chapters[2]).contains("rounds: 1"), "{:?}", chapters[2]);
  }

  #[test]
  fn a_goal_ending_like_a_suffix_keeps_it_under_the_real_suffix() {
    let chapters = parse_status("Saga\n  passed  1. Deliver (2 rounds) (1 rounds)\n  active  2. Ship (round 4) (round 1)\n").chapters;

    assert_eq!(chapters[0].goal, "Deliver (2 rounds)");
    assert_eq!(chapters[0].rounds, 1);
    assert_eq!(chapters[1].goal, "Ship (round 4)");
    assert_eq!(chapters[1].rounds, 1);
  }

  #[test]
  fn step_lines_belong_in_order_to_the_chapter_above_them() {
    let chapters = parse_status(ROUNDS_STATUS).chapters;
    let shown = format!("{:?}", chapters[1]);
    let at = |needle: &str| shown.find(needle).unwrap_or_else(|| panic!("{} missing from {}", needle, shown));

    assert_eq!(chapters.len(), 4);
    assert!(at("Done, goal: \"Reproduce it\"") < at("Active, goal: \"Fix it\""), "{}", shown);
    assert!(at("Active, goal: \"Fix it\"") < at("Locked, goal: \"Ship the fix\""), "{}", shown);
    assert!(format!("{:?}", chapters[2]).contains("steps: []"), "{:?}", chapters[2]);
  }

  #[test]
  fn a_current_on_a_fix_step_keeps_its_heading_round_and_step_place() {
    let current = parse_current("Saga: step 2 of 3, fix 2 of 3\nround: 3\ngoal: Fix it\ncheck: file fixed.txt must exist\nnext: work\n");
    let shown = format!("{:?}", current);

    assert!(shown.contains("heading: \"Saga: step 2 of 3, fix 2 of 3\""), "{}", shown);
    assert!(shown.contains("round: 3"), "{}", shown);
    assert!(shown.contains("step: Some((2, 3))"), "{}", shown);
    assert!(shown.contains("goal: \"Fix it\""), "{}", shown);
  }

  #[test]
  fn a_held_current_block_keeps_each_held_line() {
    let current = parse_current(HELD_CURRENT);

    assert!(format!("{:?}", current).contains("2. Show the user (by user)"), "{:?}", current);
  }

  #[test]
  fn a_held_band_shows_the_held_lines_and_the_next_line() {
    let rows = band(parse_current(HELD_CURRENT).as_ref(), 2);

    assert!(rows.iter().any(|(_, value)| value.contains("Show the user (by user)")), "{:?}", rows);
    assert!(rows.iter().any(|(_, value)| value == "tell the user these chapters wait on them, then stop"), "{:?}", rows);
  }

  #[test]
  fn a_status_exiting_3_gives_a_view_apart_from_exit_1_over_the_same_held_rows() {
    let exited = |code: i32| Run::Exited {
      code,
      stdout: String::from("Shown\n  passed  1. Write the done file\n  held    2. Show the user\n"),
      stderr: String::new(),
    };
    let current = || Run::Exited {
      code: 0,
      stdout: String::from(HELD_CURRENT),
      stderr: String::new(),
    };

    let held = view(exited(3), current(), unmarked());
    let in_progress = view(exited(1), current(), unmarked());

    assert_ne!(held, in_progress);
  }

  #[test]
  fn a_chapter_heading_labels_the_step_under_it_with_its_number() {
    let chapters = parse_status(GROUPED).chapters;

    assert_eq!(chapters[1].group.clone().map(|(number, label, _)| (number, label)), Some((1, String::from("tests"))));
  }

  #[test]
  fn a_chapter_with_a_held_step_is_held() {
    assert_eq!(chapter_state([Label::Passed, Label::Held, Label::Locked].into_iter()), Label::Held);
  }

  #[test]
  fn a_chapter_whose_steps_all_passed_is_passed() {
    assert_eq!(chapter_state([Label::Passed, Label::Passed].into_iter()), Label::Passed);
  }

  #[test]
  fn a_chapter_with_an_active_step_is_active() {
    assert_eq!(chapter_state([Label::Passed, Label::Active, Label::Locked].into_iter()), Label::Active);
  }

  #[test]
  fn a_chapter_not_yet_started_is_locked() {
    assert_eq!(chapter_state([Label::Locked, Label::Locked].into_iter()), Label::Locked);
  }

  #[test]
  fn a_chapter_under_no_group_line_has_no_label() {
    let chapters = parse_status(GROUPED).chapters;

    assert_eq!(chapters[0].group, None);
    assert_eq!(chapters[2].group, None);
  }

  #[test]
  fn a_group_line_is_not_read_as_a_chapter() {
    assert_eq!(parse_status(GROUPED).chapters.len(), 3);
  }

  #[test]
  fn segments_of_one_group_sit_closer_than_segments_across_groups() {
    let mut status = parse_status(GROUPED);
    status.chapters[1].group = Some((1, String::from("tests"), Label::Locked));

    let gaps = segment_gaps(&status);

    assert!(gaps[0] > gaps[1], "{:?}", gaps);
  }

  #[test]
  fn current_reads_every_prefixed_line() {
    let text = "Saga: step 2 of 3\nrunning: review\ngoal: Review it\ncheck: an approving unlock from its opener\nfinding: 1. too vague (open)\nnext: address it\n";

    assert_eq!(
      parse_current(text),
      Some(Current {
        heading: "Saga: step 2 of 3".into(),
        goal: "Review it".into(),
        check: "an approving unlock from its opener".into(),
        running: Some("review".into()),
        open: vec!["1. too vague".into()],
        held: Vec::new(),
        blocked: Vec::new(),
        others: Vec::new(),
        round: 0,
        step: None,
        next: "address it".into(),
      })
    );
  }

  #[test]
  fn current_with_nothing_running_has_no_running_gate() {
    let text = "Saga: step 1 of 3\ngoal: Write it\ncheck: file a.txt\nnext: work\n";

    assert_eq!(
      parse_current(text),
      Some(Current {
        heading: "Saga: step 1 of 3".into(),
        goal: "Write it".into(),
        check: "file a.txt".into(),
        running: None,
        open: Vec::new(),
        held: Vec::new(),
        blocked: Vec::new(),
        others: Vec::new(),
        round: 0,
        step: None,
        next: "work".into(),
      })
    );
  }

  #[test]
  fn current_reading_complete_has_no_chapter() {
    assert_eq!(parse_current("complete\n"), None);
  }

  fn exited(code: i32, stdout: &str) -> Run {
    Run::Exited {
      code,
      stdout: stdout.into(),
      stderr: String::new(),
    }
  }

  const CURRENT: &str = "Saga: step 1 of 1\ngoal: Only\ncheck: file a.txt\nnext: work\n";

  #[test]
  fn candidates_try_the_saga_beside_the_window_then_the_path() {
    let found = candidates(Path::new("/opt/bin/saga-window"));

    assert_eq!(found, vec![PathBuf::from("/opt/bin/saga"), PathBuf::from("saga")]);
  }

  #[test]
  fn a_status_exiting_1_is_in_progress() {
    let shown = view(exited(1, "Saga\n  active  1. Only\n"), exited(0, CURRENT), unmarked());

    assert!(matches!(shown, View::Saga { complete: false, current: Some(_), .. }));
  }

  #[test]
  fn a_current_exiting_2_shows_its_stderr() {
    let broken = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: "sagas/two.toml is not a valid saga\n".into(),
    };

    assert_eq!(view(exited(1, "Saga\n  active  1. Only\n"), broken, unmarked()), View::Refused("sagas/two.toml is not a valid saga".into()));
  }

  #[test]
  fn a_status_exiting_0_is_complete() {
    let shown = view(exited(0, "Saga\n  passed  1. Only\ncomplete\n"), exited(0, "complete\n"), unmarked());

    assert!(matches!(shown, View::Saga { complete: true, current: None, .. }));
  }

  #[test]
  fn a_status_exiting_2_shows_its_stderr() {
    let refused = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: "no saga is started\n".into(),
    };

    assert_eq!(view(refused, exited(2, ""), unmarked()), View::Refused("no saga is started".into()));
  }

  #[test]
  fn a_saga_that_failed_to_run_shows_why() {
    let failed = Run::Failed("cannot run /opt/bin/saga: permission denied".into());

    assert_eq!(view(failed, Run::NotFound, unmarked()), View::Refused("cannot run /opt/bin/saga: permission denied".into()));
  }

  #[test]
  fn run_reports_a_saga_that_exists_but_will_not_run() {
    let folder = env::temp_dir().join(format!("saga-window-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let saga = folder.join("saga");
    std::fs::write(&saga, "not a program").unwrap();

    let ran = run(&[saga.clone(), PathBuf::from("saga")], &folder, &[String::from("status")]);

    std::fs::remove_dir_all(&folder).unwrap();
    assert!(matches!(ran, Run::Failed(reason) if reason.starts_with("cannot run")));
  }

  #[test]
  fn the_spinner_svg_fades_its_tail_into_a_head() {
    let drawn = spinner_svg();

    assert!(drawn.contains(r#"stop-opacity="0""#));
    assert!(drawn.contains(r#"<circle cx="22.5" cy="12" fill="white" r="1.5"/>"#));
  }

  #[test]
  fn a_checked_box_cuts_the_check_out_of_its_fill() {
    let drawn = checkbox_svg(true);

    assert!(drawn.contains(r#"mask="url(#check)""#));
    assert!(drawn.contains(r#"width="24" height="24""#));
  }

  #[test]
  fn an_unchecked_box_is_an_outline() {
    let drawn = checkbox_svg(false);

    assert!(drawn.contains(r#"stroke="white""#));
    assert!(!drawn.contains("mask"));
  }

  #[test]
  fn a_saga_that_will_not_run_is_not_found() {
    assert_eq!(view(Run::NotFound, Run::NotFound, unmarked()), View::NotFound);
  }

  fn polled(status: &str, current: &str) -> View {
    let code = if status.ends_with("complete\n") { 0 } else { 1 };
    view(exited(code, status), exited(0, current), unmarked())
  }

  const AT_2: &str = "Saga\n  passed  1. Write it\n  active  2. Review it\n  locked  3. Ship it\n";
  const AT_3: &str = "Saga\n  passed  1. Write it\n  passed  2. Review it\n  active  3. Ship it\n";
  const ON_2: &str = "Saga: step 2 of 3\ngoal: Review it\ncheck: an approving unlock from its opener\nnext: ask\n";
  const ON_3: &str = "Saga: step 3 of 3\ngoal: Ship it\ncheck: file a.txt\nnext: work\n";

  #[test]
  fn a_rising_active_chapter_is_no_restart() {
    assert!(!restarted(&polled(AT_2, ON_2), &polled(AT_3, ON_3)));
  }

  #[test]
  fn an_unchanged_poll_is_no_restart() {
    assert!(!restarted(&polled(AT_2, ON_2), &polled(AT_2, ON_2)));
  }

  #[test]
  fn the_last_active_chapter_held_is_no_restart() {
    let held_only = "Saga\n  passed  1. Write it\n  passed  2. Review it\n  held    3. Ship it\n";
    let on_held = "Saga: held\nheld: 3. Ship it (by user)\nnext: tell the user these chapters wait on them, then stop\n";

    assert!(!restarted(&polled(AT_3, ON_3), &view(exited(3, held_only), exited(0, on_held), unmarked())));
  }

  #[test]
  fn a_falling_active_chapter_is_a_restart() {
    assert!(restarted(&polled(AT_3, ON_3), &polled(AT_2, ON_2)));
  }

  #[test]
  fn a_new_saga_name_is_a_restart() {
    let other = AT_2.replacen("Saga", "Other", 1);

    assert!(restarted(&polled(AT_2, ON_2), &polled(&other, ON_2)));
  }

  #[test]
  fn a_refused_poll_on_either_side_is_no_restart() {
    let refused = View::Refused("no saga is started".into());

    assert!(!restarted(&polled(AT_2, ON_2), &refused));
    assert!(!restarted(&refused, &polled(AT_2, ON_2)));
  }

  #[test]
  fn a_complete_saga_reopened_by_a_new_chapter_is_no_restart() {
    let done = "Saga\n  passed  1. Write it\n  passed  2. Review it\ncomplete\n";

    assert!(!restarted(&polled(done, "complete\n"), &polled(AT_3, ON_3)));
  }

  #[test]
  fn under_a_minute_is_just_now() {
    assert_eq!(ago(59), "just now");
  }

  #[test]
  fn a_minute_reads_in_minutes() {
    assert_eq!(ago(60), "1m ago");
  }

  #[test]
  fn under_an_hour_reads_in_minutes() {
    assert_eq!(ago(3599), "59m ago");
  }

  #[test]
  fn an_hour_reads_in_hours() {
    assert_eq!(ago(3600), "1h ago");
  }

  #[test]
  fn under_a_day_reads_in_hours() {
    assert_eq!(ago(86399), "23h ago");
  }

  #[test]
  fn a_day_reads_in_days() {
    assert_eq!(ago(86400), "1d ago");
  }

  #[test]
  fn a_list_line_ends_with_its_runs_id() {
    let found = listed("one complete run 17\nmy plan in progress run 9\n");

    assert_eq!(found.iter().map(|saga| (saga.name.as_str(), saga.run)).collect::<Vec<_>>(), vec![("one", 17), ("my plan", 9)]);
    assert_eq!(found[0].lifecycle, Lifecycle::Complete);
  }

  #[test]
  fn the_last_event_is_the_historys_last_line_with_its_time() {
    let history = "100 Chapter 1 passed: Write it\n200 Saga complete\n";

    assert_eq!(last_event(history), Some((200, String::from("Saga complete"))));
  }

  #[test]
  fn an_empty_history_has_no_event() {
    assert_eq!(last_event(""), None);
  }

  #[test]
  fn the_layout_lives_under_the_config_folder() {
    let config = std::ffi::OsString::from("/config");
    let home = std::ffi::OsString::from("/home/user");

    assert_eq!(layout_path(Some(&config), Some(&home)), Some(PathBuf::from("/config/saga/window.toml")));
    assert_eq!(layout_path(None, Some(&home)), Some(PathBuf::from("/home/user/.config/saga/window.toml")));
    assert_eq!(layout_path(None, None), None);
  }

  #[test]
  fn a_layout_reads_back_as_it_was_written() {
    let layout = super::Layout {
      order: vec![tab("/a b", "plan"), tab("/q\"uote", "build")],
      closed: vec![(tab("/a b", "old"), 42)],
    };

    assert_eq!(parse_layout(&layout_text(&layout)), Some(layout));
  }

  const LAYOUT_TOML: &str = r#"
[[order]]
project = "/a b"
saga = "plan"

[[order]]
project = "/q\"uote"
saga = "build"

[[closed]]
project = "/a b"
saga = "old"
run = 42
"#;

  #[test]
  fn a_written_layout_file_reads_as_its_tabs() {
    let expected = super::Layout {
      order: vec![tab("/a b", "plan"), tab("/q\"uote", "build")],
      closed: vec![(tab("/a b", "old"), 42)],
    };

    assert_eq!(parse_layout(LAYOUT_TOML), Some(expected));
  }

  #[test]
  fn a_layout_is_written_as_the_toml_it_is_read_from() {
    let Some(layout) = parse_layout(LAYOUT_TOML) else { panic!("the layout does not parse") };

    let written: toml::Table = toml::from_str(&layout_text(&layout)).unwrap();

    assert_eq!(written, toml::from_str::<toml::Table>(LAYOUT_TOML).unwrap());
  }

  #[test]
  fn an_invalid_layout_is_refused_so_it_is_never_overwritten() {
    assert_eq!(loaded_layout(Ok(String::from("order = 5"))), None);
  }

  #[test]
  fn a_missing_layout_starts_empty() {
    assert_eq!(loaded_layout(Err(std::io::Error::from(ErrorKind::NotFound))), Some(super::Layout::default()));
  }

  #[test]
  fn an_unreadable_layout_is_refused_so_it_is_never_overwritten() {
    assert_eq!(loaded_layout(Err(std::io::Error::from(ErrorKind::PermissionDenied))), None);
  }

  #[test]
  fn a_valid_layout_loads_as_written() {
    assert_eq!(loaded_layout(Ok(String::from(LAYOUT_TOML))), parse_layout(LAYOUT_TOML));
  }

  #[test]
  fn saved_tabs_come_first_in_their_order_then_new_ones_as_polled() {
    let saved = vec![tab("/b", "two"), tab("/gone", "x"), tab("/a", "one")];

    assert_eq!(ordered(&saved, vec![tab("/a", "one"), tab("/b", "two"), tab("/c", "three")]), vec![tab("/b", "two"), tab("/a", "one"), tab("/c", "three")]);
  }

  #[test]
  fn a_page_down_moves_the_view_less_its_top_gradient() {
    assert_eq!(paged(100., 400., 1000., 1.), 400.);
  }

  #[test]
  fn a_page_up_moves_back_the_same_distance() {
    assert_eq!(paged(400., 400., 1000., -1.), 100.);
  }

  #[test]
  fn a_page_stops_at_the_list_s_ends() {
    assert_eq!(paged(900., 400., 1000., 1.), 1000.);
    assert_eq!(paged(100., 400., 1000., -1.), 0.);
  }

  #[test]
  fn a_tab_unshown_while_others_move_keeps_its_saved_place() {
    let saved = vec![tab("/a", "a"), tab("/b", "b"), tab("/c", "c")];

    let order = merged_order(&saved, &[tab("/c", "c"), tab("/a", "a")]);

    assert_eq!(order, vec![tab("/c", "c"), tab("/b", "b"), tab("/a", "a")]);
    assert_eq!(ordered(&order, vec![tab("/a", "a"), tab("/b", "b"), tab("/c", "c")]), order);
  }

  #[test]
  fn a_new_tab_moved_ahead_of_an_old_one_stays_there_through_a_poll_and_a_reload() {
    let saved = vec![tab("/a", "a")];
    let polled = ordered(&saved, vec![tab("/a", "a"), tab("/b", "b")]);
    let known = merged_order(&saved, &polled);

    let saved = merged_order(&known, &[tab("/b", "b"), tab("/a", "a")]);
    let written = layout_text(&super::Layout { order: saved.clone(), closed: Vec::new() });
    let Some(reloaded) = parse_layout(&written) else { panic!("the layout does not parse") };

    assert_eq!(ordered(&saved, vec![tab("/a", "a"), tab("/b", "b")]), vec![tab("/b", "b"), tab("/a", "a")]);
    assert_eq!(ordered(&reloaded.order, vec![tab("/a", "a"), tab("/b", "b")]), vec![tab("/b", "b"), tab("/a", "a")]);
  }

  #[test]
  fn a_shown_tab_the_save_lacks_goes_last() {
    let saved = vec![tab("/a", "a")];

    assert_eq!(merged_order(&saved, &[tab("/n", "new"), tab("/a", "a")]), vec![tab("/a", "a"), tab("/n", "new")]);
  }

  #[test]
  fn a_history_read_gives_its_last_event() {
    assert_eq!(next_event(None, Ok(String::from("5 Saga complete\n"))), Some((5, String::from("Saga complete"))));
  }

  #[test]
  fn a_history_gone_shows_no_event() {
    let gone = std::io::Error::from(ErrorKind::NotFound);

    assert_eq!(next_event(Some((5, String::from("old"))), Err(gone)), None);
  }

  #[test]
  fn a_failed_history_read_keeps_the_last_event() {
    let failed = std::io::Error::from(ErrorKind::PermissionDenied);

    assert_eq!(next_event(Some((5, String::from("old"))), Err(failed)), Some((5, String::from("old"))));
  }

  #[test]
  fn a_closed_tab_stays_closed_only_while_its_run_is_listed_or_its_project_unpolled() {
    let closed = vec![(tab("/a", "same"), 5), (tab("/a", "restarted"), 5), (tab("/a", "dropped"), 5), (tab("/b", "unpolled"), 5)];
    let mut same = listed_saga("same", false);
    same.run = 5;
    let mut restarted = listed_saga("restarted", false);
    restarted.run = 6;
    let found = vec![(PathBuf::from("/a"), vec![same, restarted])];

    assert_eq!(still_closed(&closed, &found), vec![(tab("/a", "same"), 5), (tab("/b", "unpolled"), 5)]);
  }

  #[test]
  fn the_eyebrow_counts_passed_of_total() {
    assert_eq!(eyebrow(&parse_status(AT_3)), "2 OF 3 PASSED");
  }

  #[test]
  fn the_band_shows_the_gate_then_next() {
    let current = parse_current(ON_2);

    let expected = vec![(String::from("gate"), "an approving unlock from its opener".to_string()), (String::from("next"), "ask".to_string())];
    assert_eq!(band(current.as_ref(), 3), expected);
  }

  #[test]
  fn the_band_lists_only_the_open_findings_between_gate_and_next() {
    let findings = ["finding: 1. No comma test (resolved)", "finding: 2. Exit code only (open)", "finding: 3. Index order (open)"];
    let current = parse_current(&format!("{}{}\n", ON_2, findings.join("\n")));

    assert_eq!(
      band(current.as_ref(), 3),
      vec![
        (String::from("gate"), "an approving unlock from its opener".to_string()),
        (String::from("finding"), "2. Exit code only".to_string()),
        (String::from("finding"), "3. Index order".to_string()),
        (String::from("next"), "ask".to_string()),
      ]
    );
  }

  #[test]
  fn the_band_names_a_running_review_as_held_by_the_reviewer() {
    let current = parse_current(&ON_2.replace("goal: ", "running: review\ngoal: "));

    let expected = vec![(String::from("gate"), "reviewing, the reviewer holds the unlock".to_string()), (String::from("next"), "ask".to_string())];
    assert_eq!(band(current.as_ref(), 3), expected);
  }

  #[test]
  fn the_band_names_a_running_check_as_checking() {
    let current = parse_current(&ON_3.replace("goal: ", "running: check\ngoal: "));

    let expected = vec![(String::from("gate"), "checking: file a.txt".to_string()), (String::from("next"), "work".to_string())];
    assert_eq!(band(current.as_ref(), 3), expected);
  }

  #[test]
  fn the_band_names_a_held_saga_as_waiting_on_the_users_sign_off() {
    let current = parse_current("Saga: held\nheld: 2. Review it (by user)\nnext: tell the user\n");

    let expected = vec![
      (String::from("held"), "2. Review it (by user)".to_string()),
      (String::from("gate"), "held for your sign-off, accept or reject".to_string()),
      (String::from("next"), "tell the user".to_string()),
    ];
    assert_eq!(band(current.as_ref(), 3), expected);
  }

  #[test]
  fn the_band_once_complete_states_it() {
    assert_eq!(band(None, 12), vec![(String::from("state"), "complete: all 12 chapters passed".to_string())]);
  }

  #[test]
  fn the_socket_lives_in_the_runtime_folder() {
    let runtime = std::ffi::OsString::from("/run/user/1000");

    assert_eq!(socket_path(Some(&runtime)), Some(PathBuf::from("/run/user/1000/saga-window.sock")));
  }

  #[test]
  fn with_no_runtime_folder_no_window_is_shared() {
    assert_eq!(socket_path(None), None);
  }

  fn socket_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("saga-window-unit-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
  }

  #[test]
  fn a_stale_socket_is_replaced_by_a_listening_one() {
    let folder = socket_folder("stale");
    let path = folder.join("saga-window.sock");
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());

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
  fn the_registry_lives_under_the_state_folder() {
    let state = std::ffi::OsString::from("/state");
    let home = std::ffi::OsString::from("/home/user");

    assert_eq!(registry_path(Some(&state), Some(&home)), Some(PathBuf::from("/state/saga/projects")));
  }

  #[test]
  fn with_no_state_folder_the_registry_lives_under_home() {
    let home = std::ffi::OsString::from("/home/user");

    assert_eq!(registry_path(None, Some(&home)), Some(PathBuf::from("/home/user/.local/state/saga/projects")));
  }

  #[test]
  fn with_neither_folder_there_is_no_registry() {
    assert_eq!(registry_path(None, None), None);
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
  fn a_registered_project_with_no_started_saga_left_is_skipped() {
    let folder = socket_folder("finished");
    let dropped = folder.join("dropped");
    std::fs::create_dir_all(dropped.join(".saga/state")).unwrap();
    let gone = folder.join("gone");

    let found = watched(&[], vec![dropped, gone]);
    let _ = std::fs::remove_dir_all(&folder);

    assert!(found.is_empty(), "{:?}", found);
  }

  #[test]
  fn a_project_no_longer_watched_loses_its_tabs_while_a_watched_one_keeps_them() {
    let tabs = super::SagaTabs {
      tabs: vec![tab("/given", "plan"), tab("/registered", "build")],
      closed: Vec::new(),
      shown: 0,
    };

    let next = super::reconciled(&tabs, unwatched(&tabs, &[PathBuf::from("/given")]));

    assert_eq!(next.tabs, vec![tab("/given", "plan")]);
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

  #[test]
  fn no_projects_means_the_current_directory() {
    assert_eq!(projects(&[]), Ok(vec![PathBuf::from(".")]));
  }

  #[test]
  fn every_directory_given_is_a_project() {
    let args = vec!["src".to_string(), "tests".to_string()];

    assert_eq!(projects(&args), Ok(vec![PathBuf::from("src"), PathBuf::from("tests")]));
  }

  #[test]
  fn a_project_that_is_not_a_directory_is_refused_with_the_usage() {
    let args = vec!["src".to_string(), "Cargo.toml".to_string()];

    let refused = projects(&args).unwrap_err();

    assert!(refused.contains("Cargo.toml is not a directory"));
    assert!(refused.contains("usage: saga-window [<project>...]"));
  }

  #[test]
  fn a_tab_is_named_for_its_folder() {
    assert_eq!(tab_name(Path::new("/home/me/work/parity")), "parity");
  }

  #[test]
  fn the_current_directory_tab_is_named_for_the_real_folder() {
    let folder = env::current_dir().unwrap();

    assert_eq!(tab_name(Path::new(".")), folder.file_name().unwrap().to_string_lossy());
  }

  fn tabs(names: &[&str], shown: usize) -> SagaTabs {
    let mut found = Vec::new();
    for name in names {
      found.push(SagaTab {
        project: PathBuf::from("."),
        saga: String::from(*name),
      });
    }
    SagaTabs { tabs: found, closed: Vec::new(), shown }
  }

  // The names left and the shown index, so closing compares apart from the closed list.
  fn left(tabs: SagaTabs) -> (Vec<String>, usize) {
    let mut names = Vec::new();
    for tab in tabs.tabs {
      names.push(tab.saga);
    }
    (names, tabs.shown)
  }

  fn names(list: &[&str], shown: usize) -> (Vec<String>, usize) {
    let mut found = Vec::new();
    for name in list {
      found.push(String::from(*name));
    }
    (found, shown)
  }

  #[test]
  fn stepping_right_shows_the_next_tab() {
    assert_eq!(stepped(&tabs(&["a", "b", "c"], 1), 1), tabs(&["a", "b", "c"], 2));
  }

  #[test]
  fn stepping_left_shows_the_tab_before() {
    assert_eq!(stepped(&tabs(&["a", "b", "c"], 1), -1), tabs(&["a", "b", "c"], 0));
  }

  #[test]
  fn stepping_past_the_last_tab_stays_put() {
    assert_eq!(stepped(&tabs(&["a", "b"], 1), 1), tabs(&["a", "b"], 1));
  }

  #[test]
  fn stepping_before_the_first_tab_stays_put() {
    assert_eq!(stepped(&tabs(&["a", "b"], 0), -1), tabs(&["a", "b"], 0));
  }

  #[test]
  fn moving_the_shown_tab_right_keeps_it_shown() {
    assert_eq!(moved(&tabs(&["a", "b", "c"], 0), 1), tabs(&["b", "a", "c"], 1));
  }

  #[test]
  fn moving_the_shown_tab_left_keeps_it_shown() {
    assert_eq!(moved(&tabs(&["a", "b", "c"], 2), -1), tabs(&["a", "c", "b"], 1));
  }

  #[test]
  fn moving_the_last_tab_right_stays_put() {
    assert_eq!(moved(&tabs(&["a", "b"], 1), 1), tabs(&["a", "b"], 1));
  }

  #[test]
  fn moving_the_first_tab_left_stays_put() {
    assert_eq!(moved(&tabs(&["a", "b"], 0), -1), tabs(&["a", "b"], 0));
  }

  #[test]
  fn closing_the_last_tab_keeps_it() {
    assert_eq!(left(closed(&tabs(&["a"], 0), 0)), names(&["a"], 0));
  }

  #[test]
  fn closing_a_tab_before_the_shown_one_keeps_showing_it() {
    assert_eq!(left(closed(&tabs(&["a", "b", "c"], 2), 0)), names(&["b", "c"], 1));
  }

  #[test]
  fn closing_a_tab_after_the_shown_one_keeps_showing_it() {
    assert_eq!(left(closed(&tabs(&["a", "b", "c"], 0), 2)), names(&["a", "b"], 0));
  }

  #[test]
  fn closing_the_shown_tab_shows_the_one_before_it() {
    assert_eq!(left(closed(&tabs(&["a", "b", "c"], 2), 2)), names(&["a", "b"], 1));
  }

  #[test]
  fn a_failed_listing_shows_its_failure_on_only_that_projects_tabs() {
    let mut shown = tabs(&["one", "two"], 0);
    shown.tabs[1].project = PathBuf::from("elsewhere");

    let views = failed_views(&shown, Path::new("."), &View::NotFound);

    assert_eq!(views, vec![(shown.tabs[0].clone(), View::NotFound)]);
  }

  #[test]
  fn a_closed_tab_is_remembered_as_closed() {
    let after = closed(&tabs(&["a", "b"], 0), 1);

    let mut closed_names = Vec::new();
    for tab in after.closed {
      closed_names.push(tab.saga);
    }
    assert_eq!(closed_names, vec![String::from("b")]);
  }

  #[test]
  fn closing_the_shown_first_tab_shows_the_next() {
    assert_eq!(left(closed(&tabs(&["a", "b"], 0), 0)), names(&["b"], 0));
  }

  const HOLDING_STATUS: &str = "Saga\n  passed  1. Write it\n  held    2. Show it\n  active  3. Ship it\n  held    4. Demo it\n";

  const NOTHING_CHANGED: &str = "nothing to accept\n";

  fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| String::from(*word)).collect()
  }

  fn holding(marks: &str) -> View {
    view(exited(1, HOLDING_STATUS), exited(0, ON_3), exited(1, marks))
  }

  fn key(number: usize) -> Option<String> {
    Some(format!("key{}", number))
  }

  fn no_key(_: usize) -> Option<String> {
    None
  }

  #[test]
  fn a_held_chapter_in_a_running_saga_is_accepted_or_rejected_with_its_unlock_key() {
    let shown = holding("Saga 1 command\nSaga 2 user\nSaga 3 command\nSaga 4 user\n");

    let found = sign_off("plan", 7, &shown, &exited(0, NOTHING_CHANGED), &key);

    let expected = SignOff {
      waiting: Waiting::Held { number: 2, goal: String::from("Show it") },
      accept: args(&["unlock", "key2", "approve"]),
      reject: Some(args(&["unlock", "key2", "reject", "rejected in the window"])),
    };
    assert_eq!(found, Some(expected));
  }

  #[test]
  fn a_held_chapter_without_its_key_file_shows_no_buttons() {
    let shown = holding("Saga 2 user\n");

    assert_eq!(sign_off("plan", 7, &shown, &exited(0, NOTHING_CHANGED), &no_key), None);
  }

  #[test]
  fn changed_work_a_refusing_saga_holds_is_accepted_and_cannot_be_rejected() {
    let shown = View::Refused(String::from("saga: step 2 changed"));

    assert_eq!(sign_off("plan", 7, &shown, &exited(1, CHANGED_PREVIEW), &key), Some(accepting_changes()));
  }

  const HELD_ONLY_STATUS: &str = "Saga\n  passed  1. Write it\n  held    2. Show it\n  passed  3. Ship it\n";

  fn held_only(marks: &str) -> View {
    view(exited(3, HELD_ONLY_STATUS), exited(0, HELD_CURRENT), exited(3, marks))
  }

  #[test]
  fn a_held_chapter_in_a_held_saga_is_accepted_or_rejected_with_its_unlock_key() {
    let found = sign_off("plan", 7, &held_only("Saga 2 user\n"), &exited(0, NOTHING_CHANGED), &key);

    let expected = SignOff {
      waiting: Waiting::Held { number: 2, goal: String::from("Show it") },
      accept: args(&["unlock", "key2", "approve"]),
      reject: Some(args(&["unlock", "key2", "reject", "rejected in the window"])),
    };
    assert_eq!(found, Some(expected));
  }

  const CHANGED_PREVIEW: &str = "changed 2. Show it\nchanged 4. Demo it\n\nhint: accept is the user's command\n";

  fn accepting_changes() -> SignOff {
    SignOff {
      waiting: Waiting::Changed(vec![String::from("Show it"), String::from("Demo it")]),
      accept: args(&["accept", "--saga", "plan", "--yes", "--run", "7"]),
      reject: None,
    }
  }

  #[test]
  fn changed_work_outranks_a_held_chapter_in_a_saga_still_read_whole() {
    let shown = holding("Saga 2 user\nSaga 4 user\n");

    assert_eq!(sign_off("plan", 7, &shown, &exited(1, CHANGED_PREVIEW), &key), Some(accepting_changes()));
  }

  #[test]
  fn changed_work_outranks_a_complete_saga() {
    let shown = view(exited(0, "Saga\n  passed  1. Write it\ncomplete\n"), exited(0, "complete\n"), exited(0, "Saga 1 command\n"));

    assert_eq!(sign_off("plan", 7, &shown, &exited(1, CHANGED_PREVIEW), &key), Some(accepting_changes()));
  }

  fn pressed_tab() -> SagaTab {
    tab("/a", "plan")
  }

  #[test]
  fn a_press_runs_its_button_s_command_and_marks_the_saga_busy() {
    let found = press(&Busy::new(), &pressed_tab(), 7, &review_sign_off(), true);

    let mut busy = Busy::new();
    busy.insert(pressed_tab(), Pressing { run: 7, exited_at: None });
    assert_eq!(found, Some((busy, args(&["unlock", "key2", "approve"]))));
  }

  #[test]
  fn a_reject_press_runs_reject_s_command() {
    let Some((_, command)) = press(&Busy::new(), &pressed_tab(), 7, &review_sign_off(), false) else {
      panic!("the reject press ran nothing")
    };

    assert_eq!(command, args(&["unlock", "key2", "reject"]));
  }

  #[test]
  fn a_second_press_while_the_first_command_runs_does_nothing() {
    let Some((busy, _)) = press(&Busy::new(), &pressed_tab(), 7, &review_sign_off(), true) else {
      panic!("the first press ran nothing")
    };

    assert_eq!(press(&busy, &pressed_tab(), 7, &review_sign_off(), false), None);
  }

  #[test]
  fn a_press_on_another_saga_runs_while_one_saga_is_busy() {
    let Some((busy, _)) = press(&Busy::new(), &pressed_tab(), 7, &review_sign_off(), true) else {
      panic!("the first press ran nothing")
    };

    assert!(press(&busy, &tab("/a", "other"), 3, &review_sign_off(), true).is_some());
  }

  #[test]
  fn reject_runs_nothing_where_no_reject_is_shown() {
    let shown = SignOff { reject: None, ..review_sign_off() };

    assert_eq!(press(&Busy::new(), &pressed_tab(), 7, &shown, false), None);
  }

  fn plan_run(run: u64) -> RunKey {
    RunKey { tab: pressed_tab(), run }
  }

  fn seen(lifecycle: Lifecycle, passed: usize, held: usize) -> Option<Seen> {
    Some(Seen {
      lifecycle,
      passed,
      held,
      chapters: 0,
      rounds: Vec::new(),
      open: Vec::new(),
    })
  }

  fn listing_of(runs: Vec<(RunKey, Option<Seen>)>) -> Vec<ProjectPoll> {
    vec![(PathBuf::from("/a"), Some(runs))]
  }

  // The notices after a first poll reading `first` and a second reading `second`, with no tab shown.
  fn two_polls(first: Option<Seen>, second: Option<Seen>) -> (Notices, Vec<Ding>) {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), first)]), None);
    noticed(&known, &listing_of(vec![(plan_run(7), second)]), None)
  }

  #[test]
  fn a_run_first_seen_complete_plays_nothing_and_shows_no_bell() {
    let (found, dings) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::Complete, 0, 0))]), None);

    assert_eq!(dings, Vec::new());
    assert!(!rings(&found, &pressed_tab()));
  }

  #[test]
  fn a_run_seen_in_progress_then_complete_dings_and_rings() {
    let (found, dings) = two_polls(seen(Lifecycle::InProgress, 0, 0), seen(Lifecycle::Complete, 0, 0));

    assert_eq!(dings, vec![Ding::Saga]);
    assert!(rings(&found, &pressed_tab()));
  }

  #[test]
  fn a_run_seen_held_then_complete_dings() {
    assert_eq!(two_polls(seen(Lifecycle::Held, 0, 1), seen(Lifecycle::Complete, 0, 1)).1, vec![Ding::Saga]);
  }

  #[test]
  fn a_run_complete_on_both_polls_plays_nothing() {
    let (known, _) = two_polls(seen(Lifecycle::InProgress, 0, 0), seen(Lifecycle::Complete, 0, 0));

    let (_, dings) = noticed(&known, &listing_of(vec![(plan_run(7), seen(Lifecycle::Complete, 0, 0))]), None);

    assert_eq!(dings, Vec::new());
  }

  #[test]
  fn a_run_completing_on_its_shown_tab_dings_without_a_bell() {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::InProgress, 0, 0))]), None);

    let (found, dings) = noticed(&known, &listing_of(vec![(plan_run(7), seen(Lifecycle::Complete, 0, 0))]), Some(&pressed_tab()));

    assert_eq!(dings, vec![Ding::Saga]);
    assert!(!rings(&found, &pressed_tab()));
  }

  #[test]
  fn showing_a_ringing_tab_clears_its_bell() {
    let (ringing, _) = two_polls(seen(Lifecycle::InProgress, 0, 0), seen(Lifecycle::Complete, 0, 0));

    assert!(!rings(&acknowledged(&ringing, &pressed_tab()), &pressed_tab()));
  }

  #[test]
  fn a_rising_held_count_dings_held() {
    assert_eq!(two_polls(seen(Lifecycle::InProgress, 0, 1), seen(Lifecycle::InProgress, 0, 2)).1, vec![Ding::Held]);
  }

  #[test]
  fn a_rising_passed_count_dings_step() {
    assert_eq!(two_polls(seen(Lifecycle::InProgress, 1, 0), seen(Lifecycle::InProgress, 2, 0)).1, vec![Ding::Step]);
  }

  #[test]
  fn an_unchanged_passed_count_plays_nothing() {
    assert_eq!(two_polls(seen(Lifecycle::InProgress, 2, 0), seen(Lifecycle::InProgress, 2, 0)).1, Vec::new());
  }

  #[test]
  fn several_steps_passing_in_one_poll_ding_step_once() {
    assert_eq!(two_polls(seen(Lifecycle::InProgress, 1, 0), seen(Lifecycle::InProgress, 4, 0)).1, vec![Ding::Step]);
  }

  #[test]
  fn a_saga_completing_plays_the_saga_sound_alone() {
    assert_eq!(two_polls(seen(Lifecycle::InProgress, 3, 0), seen(Lifecycle::Complete, 4, 0)).1, vec![Ding::Saga]);
  }

  #[test]
  fn a_saga_complete_on_both_polls_with_more_passed_plays_nothing() {
    assert_eq!(two_polls(seen(Lifecycle::Complete, 1, 0), seen(Lifecycle::Complete, 2, 0)).1, Vec::new());
  }

  #[test]
  fn a_step_passing_as_another_is_held_plays_both() {
    assert_eq!(two_polls(seen(Lifecycle::InProgress, 1, 0), seen(Lifecycle::InProgress, 2, 1)).1, vec![Ding::Step, Ding::Held]);
  }

  #[test]
  fn a_chapter_passing_plays_the_bundled_chapter_sound() {
    assert_eq!(sound(Ding::Chapter), bundled("chapter.wav").as_slice());
  }

  #[test]
  fn a_chapter_passing_pipes_the_whole_chapter_sound_to_the_player() {
    assert_eq!(heard(Ding::Chapter), bundled("chapter.wav"));
  }

  #[test]
  fn an_unchanged_held_count_plays_nothing() {
    assert_eq!(two_polls(seen(Lifecycle::Held, 0, 2), seen(Lifecycle::Held, 0, 2)).1, Vec::new());
  }

  #[test]
  fn a_falling_held_count_plays_nothing() {
    assert_eq!(two_polls(seen(Lifecycle::Held, 0, 2), seen(Lifecycle::InProgress, 0, 1)).1, Vec::new());
  }

  #[test]
  fn a_restarted_run_already_complete_is_a_first_sighting() {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::InProgress, 0, 0))]), None);

    let (_, dings) = noticed(&known, &listing_of(vec![(plan_run(8), seen(Lifecycle::Complete, 0, 0))]), None);

    assert_eq!(dings, Vec::new());
  }

  #[test]
  fn a_run_gone_from_the_list_is_forgotten_with_its_bell() {
    let (ringing, _) = two_polls(seen(Lifecycle::InProgress, 0, 0), seen(Lifecycle::Complete, 0, 0));

    let (found, _) = noticed(&ringing, &listing_of(Vec::new()), None);

    assert_eq!(found, Notices::default());
  }

  #[test]
  fn a_failed_list_keeps_what_its_project_s_runs_remembered() {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::Held, 0, 2))]), None);

    let (found, _) = noticed(&known, &[(PathBuf::from("/a"), None)], None);

    assert_eq!(found, known);
  }

  #[test]
  fn a_failed_read_keeps_what_its_run_remembered() {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::Held, 0, 2))]), None);

    let (found, dings) = noticed(&known, &listing_of(vec![(plan_run(7), None)]), None);

    assert_eq!((found, dings), (known, Vec::new()));
  }

  #[test]
  fn a_bell_stays_through_later_polls_until_its_tab_is_shown() {
    let (ringing, _) = two_polls(seen(Lifecycle::InProgress, 0, 0), seen(Lifecycle::Complete, 0, 0));

    let (found, _) = noticed(&ringing, &listing_of(vec![(plan_run(7), seen(Lifecycle::Complete, 0, 0))]), None);

    assert!(rings(&found, &pressed_tab()));
  }

  #[test]
  fn showing_one_tab_leaves_another_tab_s_bell() {
    let other = RunKey { tab: tab("/a", "other"), run: 3 };
    let both = listing_of(vec![(plan_run(7), seen(Lifecycle::InProgress, 0, 0)), (other.clone(), seen(Lifecycle::InProgress, 0, 0))]);
    let (known, _) = noticed(&Notices::default(), &both, None);
    let (ringing, _) = noticed(&known, &listing_of(vec![(plan_run(7), seen(Lifecycle::Complete, 0, 0)), (other, seen(Lifecycle::Complete, 0, 0))]), None);

    let found = acknowledged(&ringing, &pressed_tab());

    assert!(rings(&found, &tab("/a", "other")));
  }

  #[test]
  fn a_first_held_chapter_dings_held() {
    assert_eq!(two_polls(seen(Lifecycle::InProgress, 0, 0), seen(Lifecycle::InProgress, 0, 1)).1, vec![Ding::Held]);
  }

  #[test]
  fn a_held_count_read_later_is_the_one_the_next_poll_compares_against() {
    let (known, _) = two_polls(seen(Lifecycle::InProgress, 0, 0), seen(Lifecycle::InProgress, 0, 1));

    let (_, dings) = noticed(&known, &listing_of(vec![(plan_run(7), seen(Lifecycle::InProgress, 0, 1))]), None);

    assert_eq!(dings, Vec::new());
  }

  #[test]
  fn a_saga_listed_complete_but_read_in_progress_is_seen_in_progress() {
    let listed = Listed {
      name: String::from("plan"),
      lifecycle: Lifecycle::Complete,
      run: 7,
    };
    let reopened = View::Saga {
      status: parse_status(HOLDING_STATUS),
      current: None,
      complete: false,
      held: false,
    };

    let found = notice_polls(&[(PathBuf::from("/a"), Ok(vec![(listed, reopened, None)]))]);

    let expected = Seen {
      rounds: vec![(3, 1)],
      open: vec![(3, 0)],
      ..seen(Lifecycle::InProgress, 1, 2).unwrap_or_else(|| unreachable!())
    };
    assert_eq!(found, listing_of(vec![(plan_run(7), Some(expected))]));
  }

  // One poll of the plan saga reading `status` as in progress.
  fn poll_of(status: &str) -> Vec<ProjectPoll> {
    poll_reading(status, false)
  }

  // A poll whose status reads `status`, the saga complete when `complete` holds.
  fn poll_reading(status: &str, complete: bool) -> Vec<ProjectPoll> {
    let listed = Listed {
      name: String::from("plan"),
      lifecycle: Lifecycle::InProgress,
      run: 7,
    };
    let view = View::Saga {
      status: parse_status(status),
      current: None,
      complete,
      held: false,
    };
    notice_polls(&[(PathBuf::from("/a"), Ok(vec![(listed, view, None)]))])
  }

  #[test]
  fn a_step_passing_inside_a_chapter_between_two_polls_dings_step() {
    let (known, _) = noticed(&Notices::default(), &poll_of("Saga\n  passed  1. Write it\n  active  2. Show it\n  locked  3. Ship it\n"), None);

    let (_, dings) = noticed(&known, &poll_of("Saga\n  passed  1. Write it\n  passed  2. Show it\n  active  3. Ship it\n"), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  // Step 59's real status reads while its round 3 findings were resolved one at a time.
  const ROUND_OPEN: &str = r#"Tweaks
  active  59. Reproduce and fix: the user heard no step ding when a review round ended, then heard one once the next step began; find from the window's real polls which read saw which state, prove the cause in a failing test, then fix it (round 4)
    round 1
    fixed   1. .saga/refactor-saga-run.toml:109: The requested investigation and fix are not present to review. The working tree is clean, the latest commit changes only round-text sizing, and the sound tests already existed before this step. Provide the real poll sequence showing the delayed transition, a regression that fails on the diagnosed behavior, and the corresponding fix before requesting approval.
    round 2
    fixed   1. .saga/refactor-saga-run.toml:109: The previous finding remains unresolved: no poll evidence, new regression or sound fix is present. The working tree is still clean and HEAD remains the round-text sizing commit. Complete the investigation and provide the failing-first test and fix before requesting another review.
    round 3
    open    1. src/window.rs:4049: The regression uses invented status strings rather than the requested real poll evidence. It tests resolving findings, which is distinct from a review ending; its active step also lacks the round-2 suffix expected after the first rejection. Capture which actual reads preceded and followed the missed sound, then reproduce that sequence before concluding this new trigger fixes the reported delay.
    open    2. src/window.rs:502: `open_findings` counts every open finding under every active step, including immutable kept rounds. An old kept open finding can prevent the count reaching zero forever; with two active reviews, resolving one review’s last finding also produces no sound while the other has findings. Track live findings per step and round, and test both boundaries instead of using a saga-wide zero transition.
"#;
  const ROUND_ONE_FIXED: &str = r#"Tweaks
  active  59. Reproduce and fix: the user heard no step ding when a review round ended, then heard one once the next step began; find from the window's real polls which read saw which state, prove the cause in a failing test, then fix it (round 4)
    round 1
    fixed   1. .saga/refactor-saga-run.toml:109: The requested investigation and fix are not present to review. The working tree is clean, the latest commit changes only round-text sizing, and the sound tests already existed before this step. Provide the real poll sequence showing the delayed transition, a regression that fails on the diagnosed behavior, and the corresponding fix before requesting approval.
    round 2
    fixed   1. .saga/refactor-saga-run.toml:109: The previous finding remains unresolved: no poll evidence, new regression or sound fix is present. The working tree is still clean and HEAD remains the round-text sizing commit. Complete the investigation and provide the failing-first test and fix before requesting another review.
    round 3
    open    1. src/window.rs:4049: The regression uses invented status strings rather than the requested real poll evidence. It tests resolving findings, which is distinct from a review ending; its active step also lacks the round-2 suffix expected after the first rejection. Capture which actual reads preceded and followed the missed sound, then reproduce that sequence before concluding this new trigger fixes the reported delay.
    fixed   2. src/window.rs:502: `open_findings` counts every open finding under every active step, including immutable kept rounds. An old kept open finding can prevent the count reaching zero forever; with two active reviews, resolving one review’s last finding also produces no sound while the other has findings. Track live findings per step and round, and test both boundaries instead of using a saga-wide zero transition.
"#;
  const ROUND_FIXED: &str = r#"Tweaks
  active  59. Reproduce and fix: the user heard no step ding when a review round ended, then heard one once the next step began; find from the window's real polls which read saw which state, prove the cause in a failing test, then fix it (round 4)
    round 1
    fixed   1. .saga/refactor-saga-run.toml:109: The requested investigation and fix are not present to review. The working tree is clean, the latest commit changes only round-text sizing, and the sound tests already existed before this step. Provide the real poll sequence showing the delayed transition, a regression that fails on the diagnosed behavior, and the corresponding fix before requesting approval.
    round 2
    fixed   1. .saga/refactor-saga-run.toml:109: The previous finding remains unresolved: no poll evidence, new regression or sound fix is present. The working tree is still clean and HEAD remains the round-text sizing commit. Complete the investigation and provide the failing-first test and fix before requesting another review.
    round 3
    fixed   1. src/window.rs:4049: The regression uses invented status strings rather than the requested real poll evidence. It tests resolving findings, which is distinct from a review ending; its active step also lacks the round-2 suffix expected after the first rejection. Capture which actual reads preceded and followed the missed sound, then reproduce that sequence before concluding this new trigger fixes the reported delay.
    fixed   2. src/window.rs:502: `open_findings` counts every open finding under every active step, including immutable kept rounds. An old kept open finding can prevent the count reaching zero forever; with two active reviews, resolving one review’s last finding also produces no sound while the other has findings. Track live findings per step and round, and test both boundaries instead of using a saga-wide zero transition.
"#;

  #[test]
  fn resolving_a_rounds_last_open_finding_dings_step() {
    let (known, _) = noticed(&Notices::default(), &poll_of(ROUND_ONE_FIXED), None);

    let (_, dings) = noticed(&known, &poll_of(ROUND_FIXED), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn resolving_a_finding_while_others_stay_open_plays_nothing() {
    let (known, _) = noticed(&Notices::default(), &poll_of(ROUND_OPEN), None);

    let (_, dings) = noticed(&known, &poll_of(ROUND_ONE_FIXED), None);

    assert_eq!(dings, Vec::new());
  }

  #[test]
  fn an_earlier_rounds_open_finding_does_not_hold_back_the_ding() {
    let before = "Saga\n  active  1. Review it  round 2\n    round 1\n    open    1. a.rs:1: kept\n    round 2\n    open    1. a.rs:2: live\n";
    let after = "Saga\n  active  1. Review it  round 2\n    round 1\n    open    1. a.rs:1: kept\n    round 2\n    fixed   1. a.rs:2: live\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn one_of_two_active_steps_clearing_its_findings_dings_while_the_other_has_some() {
    let before = "Saga\n  active  1. Review one\n    round 1\n    open    1. a.rs:1: first\n  active  2. Review two\n    round 1\n    open    1. b.rs:1: second\n";
    let after = "Saga\n  active  1. Review one\n    round 1\n    fixed   1. a.rs:1: first\n  active  2. Review two\n    round 1\n    open    1. b.rs:1: second\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn the_last_step_of_a_chapter_passing_dings_chapter_alone() {
    let before = "Saga\nchapter 1: first\n  passed  1. Write it\n  active  2. Show it\nchapter 2: second\n  locked  3. Ship it\n";
    let after = "Saga\nchapter 1: first\n  passed  1. Write it\n  passed  2. Show it\nchapter 2: second\n  active  3. Ship it\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Chapter]);
  }

  #[test]
  fn the_unlabeled_steps_before_a_label_finishing_ding_chapter() {
    let before = "Saga\n  active  1. Write it\nchapter 1: later\n  locked  2. Ship it\n";
    let after = "Saga\n  passed  1. Write it\nchapter 1: later\n  active  2. Ship it\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Chapter]);
  }

  #[test]
  fn the_last_step_finishing_its_chapter_and_the_saga_dings_saga_alone() {
    let before = "Saga\nchapter 1: first\n  passed  1. Write it\nchapter 2: second\n  active  2. Ship it\n";
    let after = "Saga\nchapter 1: first\n  passed  1. Write it\nchapter 2: second\n  passed  2. Ship it\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_reading(after, true), None);

    assert_eq!(dings, vec![Ding::Saga]);
  }

  #[test]
  fn a_round_ending_on_the_second_of_two_active_steps_dings_step() {
    let before = "Saga\n  active  1. Review this (round 2)\n  active  2. Review that (round 2)\n";
    let after = "Saga\n  active  1. Review this (round 2)\n  active  2. Review that (round 3)\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn a_held_step_superseded_finishes_no_chapter() {
    let before = "Saga\nchapter 1: first\n  passed  1. Write it\n  held    2. Show it\nchapter 2: second\n  active  3. Fix it\n  locked  4. Ship it\n";
    let after = "Saga\nchapter 1: first\n  passed  1. Write it\n  superseded 2. Show it (by 3)\nchapter 2: second\n  passed  3. Fix it\n  locked  4. Ship it\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn a_review_round_ending_on_the_active_step_dings_step() {
    let (known, _) = noticed(&Notices::default(), &poll_of("Saga\n  passed  1. Write it\n  active  2. Review it (round 2)\n"), None);

    let (_, dings) = noticed(&known, &poll_of("Saga\n  passed  1. Write it\n  active  2. Review it (round 3)\n"), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn a_round_count_reset_by_another_step_becoming_active_plays_nothing_for_the_round() {
    let (known, _) = noticed(&Notices::default(), &poll_of("Saga\n  active  1. Review it (round 2)\n  locked  2. Review that\n"), None);

    let (_, dings) = noticed(&known, &poll_of("Saga\n  held    1. Review it (2 rounds)\n  active  2. Review that (round 3)\n"), None);

    assert_eq!(dings, vec![Ding::Held]);
  }

  #[test]
  fn a_step_passing_plays_the_bundled_step_sound() {
    assert_eq!(sound(Ding::Step), bundled("step.wav").as_slice());
  }

  #[test]
  fn held_chapters_are_counted_from_status() {
    assert_eq!(held_count(&parse_status(HOLDING_STATUS)), 2);
  }

  fn bundled(name: &str) -> Vec<u8> {
    let Ok(bytes) = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/sounds").join(name)) else {
      panic!("assets/sounds/{name} is missing")
    };
    assert!(!bytes.is_empty(), "assets/sounds/{name} is empty");
    bytes
  }

  #[test]
  fn a_completion_plays_the_bundled_complete_sound() {
    assert_eq!(sound(Ding::Saga), bundled("saga.wav").as_slice());
  }

  #[test]
  fn a_held_chapter_plays_the_bundled_held_sound() {
    assert_eq!(sound(Ding::Held), bundled("held.wav").as_slice());
  }

  // What `played_through` handed a player that saves its standard input, removing the saved file after.
  fn chapter(label: Label, steps: usize) -> ChapterLine {
    let step = Step {
      label: StepLabel::Open,
      goal: "a finding".into(),
    };
    ChapterLine {
      label,
      number: 1,
      goal: "a goal".into(),
      group: None,
      rounds: 1,
      steps: vec![step; steps],
      mark: None,
    }
  }

  #[test]
  fn the_list_centers_the_active_row_past_earlier_rows_steps() {
    let chapters = [chapter(Label::Passed, 2), chapter(Label::Active, 1), chapter(Label::Locked, 0)];

    assert_eq!(centered_line(&chapters), 4);
  }

  fn held_view(chapters: Vec<ChapterLine>) -> View {
    let status = Status { name: "release".into(), chapters };
    View::Saga {
      status,
      current: None,
      complete: false,
      held: true,
    }
  }

  #[test]
  fn a_held_row_passing_glides_to_the_next_held_row() {
    let before = held_view(vec![chapter(Label::Held, 0), chapter(Label::Held, 0)]);
    let after = held_view(vec![chapter(Label::Passed, 0), chapter(Label::Held, 0)]);

    assert_eq!(placement(&Some(before), &after), Some(true));
  }

  #[test]
  fn an_active_row_outranks_an_earlier_held_one() {
    let chapters = [chapter(Label::Held, 0), chapter(Label::Active, 0), chapter(Label::Locked, 0)];

    assert_eq!(centered_line(&chapters), 2);
  }

  #[test]
  fn a_held_saga_centers_its_first_held_row() {
    let chapters = [chapter(Label::Passed, 0), chapter(Label::Held, 0), chapter(Label::Held, 0), chapter(Label::Locked, 0)];

    assert_eq!(centered_line(&chapters), 2);
  }

  #[test]
  fn a_complete_saga_centers_its_last_row() {
    let chapters = [chapter(Label::Passed, 3), chapter(Label::Passed, 0)];

    assert_eq!(centered_line(&chapters), 5);
  }

  #[test]
  fn a_player_that_exits_without_reading_is_still_waited_on() {
    let played = played_through(&args(&["sh", "-c", "exit 3"]), Ding::Saga);

    assert_eq!(played.ok().and_then(|status| status.code()), Some(3));
  }

  fn heard(ding: Ding) -> Vec<u8> {
    let heard = env::temp_dir().join(format!("saga-heard-{}-{:?}.wav", std::process::id(), ding));
    let player = args(&["sh", "-c", &format!("cat > '{}'", heard.display())]);
    let played = played_through(&player, ding);
    let got = fs::read(&heard).unwrap_or_default();
    let _ = fs::remove_file(&heard);
    assert!(played.is_ok());
    got
  }

  #[test]
  fn a_completion_pipes_the_whole_complete_sound_to_the_player() {
    assert_eq!(heard(Ding::Saga), bundled("saga.wav"));
  }

  #[test]
  fn a_held_chapter_pipes_the_whole_held_sound_to_the_player() {
    assert_eq!(heard(Ding::Held), bundled("held.wav"));
  }

  #[test]
  fn a_sound_plays_through_paplay_reading_standard_input() {
    assert_eq!(ding_command(), args(&["paplay"]));
  }

  fn exited_busy(at: u64) -> Busy {
    let mut busy = Busy::new();
    busy.insert(pressed_tab(), Pressing { run: 7, exited_at: Some(at) });
    busy
  }

  #[test]
  fn the_buttons_stay_dimmed_through_a_poll_started_before_the_command_exited() {
    assert_eq!(released(&exited_busy(5), 5), exited_busy(5));
  }

  #[test]
  fn the_buttons_return_once_a_poll_started_after_the_command_exited_finishes() {
    assert_eq!(released(&exited_busy(5), 6), Busy::new());
  }

  #[test]
  fn a_command_still_running_keeps_its_saga_busy_through_any_poll() {
    let mut busy = Busy::new();
    busy.insert(pressed_tab(), Pressing { run: 7, exited_at: None });

    assert_eq!(released(&busy, 9), busy);
  }

  #[test]
  fn an_exited_command_is_stamped_with_the_last_poll_started() {
    let mut busy = Busy::new();
    busy.insert(pressed_tab(), Pressing { run: 7, exited_at: None });

    assert_eq!(finished(&busy, &pressed_tab(), 5), exited_busy(5));
  }

  #[test]
  fn a_failure_shows_on_the_saga_and_run_it_was_pressed_for() {
    let failed = Run::Exited {
      code: 1,
      stdout: String::new(),
      stderr: String::from("not yet: tests fail\n"),
    };

    assert_eq!(failure_for(&exited_busy(5), &pressed_tab(), 7, &failed), Some(String::from("not yet: tests fail")));
    assert_eq!(failure_for(&exited_busy(5), &pressed_tab(), 8, &failed), None);
    assert_eq!(failure_for(&exited_busy(5), &tab("/a", "other"), 7, &failed), None);
  }

  fn failed_run() -> Run {
    Run::Exited {
      code: 1,
      stdout: String::new(),
      stderr: String::from("not yet: tests fail\n"),
    }
  }

  #[test]
  fn a_command_finishing_after_its_saga_restarted_shows_no_failure() {
    let mut busy = Busy::new();
    busy.insert(pressed_tab(), Pressing { run: 7, exited_at: None });

    assert_eq!(completed(&busy, &pressed_tab(), Some(8), 5, &failed_run()), (exited_busy(5), None));
  }

  #[test]
  fn a_command_finishing_on_the_run_it_was_pressed_on_shows_its_failure() {
    let mut busy = Busy::new();
    busy.insert(pressed_tab(), Pressing { run: 7, exited_at: None });

    assert_eq!(completed(&busy, &pressed_tab(), Some(7), 5, &failed_run()), (exited_busy(5), Some(String::from("not yet: tests fail"))));
  }

  #[test]
  fn ctrl_p_opens_no_switcher_while_the_sign_off_dialog_is_open() {
    assert_eq!(toggled_switcher(None, true, 0), None);
  }

  #[test]
  fn ctrl_p_opens_the_switcher_on_its_first_selection_otherwise() {
    assert_eq!(toggled_switcher(None, false, 2), Some(2));
  }

  #[test]
  fn ctrl_p_closes_an_open_switcher() {
    assert_eq!(toggled_switcher(Some(1), false, 0), None);
  }

  #[test]
  fn an_accept_preview_refusing_after_the_saga_read_whole_shows_its_refusal() {
    let shown = holding("Saga 2 user\n");
    let refused = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: String::from("saga: step 2 is missing\n"),
    };

    assert_eq!(previewed(shown, &refused), View::Refused(String::from("saga: step 2 is missing")));
  }

  #[test]
  fn an_accept_preview_that_refuses_nothing_keeps_the_view() {
    let shown = holding("Saga 2 user\n");

    assert_eq!(previewed(shown.clone(), &exited(1, CHANGED_PREVIEW)), shown);
  }

  #[test]
  fn an_edit_saga_accept_refuses_shows_no_buttons() {
    let shown = holding("Saga 2 user\n");
    let refused = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: String::from("saga: step 2 is missing"),
    };

    assert_eq!(sign_off("plan", 7, &shown, &refused, &key), None);
  }

  #[test]
  fn a_complete_saga_is_accepted_by_dropping_it_and_cannot_be_rejected() {
    let shown = view(exited(0, "Saga\n  passed  1. Write it\ncomplete\n"), exited(0, "complete\n"), exited(0, "Saga 1 command\n"));

    let found = sign_off("plan", 7, &shown, &exited(0, NOTHING_CHANGED), &key);

    let expected = SignOff {
      waiting: Waiting::Complete,
      accept: args(&["drop", "--run", "7", "plan"]),
      reject: None,
    };
    assert_eq!(found, Some(expected));
  }

  #[test]
  fn a_running_saga_with_nothing_held_or_changed_waits_on_no_one() {
    let shown = view(exited(1, "Saga\n  active  1. Write it\n"), exited(0, CURRENT), exited(1, "Saga 1 command\n"));

    assert_eq!(sign_off("plan", 7, &shown, &exited(0, NOTHING_CHANGED), &key), None);
  }

  fn review_sign_off() -> SignOff {
    SignOff {
      waiting: Waiting::Held { number: 2, goal: String::from("Show it") },
      accept: args(&["unlock", "key2", "approve"]),
      reject: Some(args(&["unlock", "key2", "reject"])),
    }
  }

  #[test]
  fn tab_moves_the_focus_to_the_other_button_and_wraps() {
    let shown = review_sign_off();

    assert_eq!(focus_moved(Focus::Accept, &shown), Focus::Reject);
    assert_eq!(focus_moved(Focus::Reject, &shown), Focus::Accept);
  }

  #[test]
  fn the_focus_stays_on_accept_when_no_reject_is_shown() {
    let shown = SignOff { reject: None, ..review_sign_off() };

    assert_eq!(focus_moved(Focus::Accept, &shown), Focus::Accept);
  }

  #[test]
  fn ctrl_enter_opens_the_sign_off_dialog_only_while_accept_shows_and_no_command_runs() {
    let shown = review_sign_off();

    assert!(opens_sign_off(Some(&shown), false));
    assert!(!opens_sign_off(Some(&shown), true));
    assert!(!opens_sign_off(None, false));
  }

  #[test]
  fn a_failed_button_shows_its_first_line_of_stderr() {
    let failed = Run::Exited {
      code: 1,
      stdout: String::from("ignored\n"),
      stderr: String::from("not yet: tests fail\nmore\n"),
    };

    assert_eq!(button_failure(&failed), Some(String::from("not yet: tests fail")));
  }

  #[test]
  fn a_failed_button_with_no_stderr_shows_its_first_line_of_output() {
    assert_eq!(button_failure(&exited(1, "not yet: 2 findings open\nnext: fix\n")), Some(String::from("not yet: 2 findings open")));
  }

  #[test]
  fn a_button_whose_command_succeeds_shows_no_failure() {
    assert_eq!(button_failure(&exited(0, "passed step 2\n")), None);
  }

  #[test]
  fn the_sign_off_dialog_names_what_waits() {
    assert_eq!(sign_off_title(&Waiting::Held { number: 17, goal: String::from("Push") }), "HELD STEP 17");
    assert_eq!(sign_off_title(&Waiting::Changed(vec![String::from("Push")])), "CHANGED STEPS");
    assert_eq!(sign_off_title(&Waiting::Complete), "COMPLETE");
  }

  #[test]
  fn the_shortcuts_dialog_lists_ctrl_enter() {
    assert!(shortcuts().iter().any(|shortcut| shortcut.keys == "Ctrl+Enter"));
  }
}

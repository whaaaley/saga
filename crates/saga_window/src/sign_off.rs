use crate::parse;
use crate::parse::{Current, Label, Mark, Run, StepLabel, View};
use crate::socket::Filed;
use crate::tabs::SagaTab;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn band<'a>(current: Option<&'a Current>, total: usize, mark: Option<Mark>) -> Vec<(String, String)> {
  let Some(current) = current else {
    return vec![(String::from("state"), format!("complete: all {} steps passed", total))];
  };
  if current.waiting {
    return vec![
      (String::from("begin"), String::from("the saga waits for you to begin it; nothing runs until then")),
      (String::from("next"), String::from("press Begin once the plan is settled; edits until then need no accept")),
    ];
  }
  let labelled = |label: &'static str, lines: &'a [String]| lines.iter().map(move |line| (String::from(label), line.clone()));
  let mut rows: Vec<(String, String)> = labelled("held", &current.held).collect();
  rows.extend(labelled("blocked", &current.blocked));
  let check = current.check.strip_prefix("command ").unwrap_or(&current.check);
  let waiting = match current.running.as_deref() {
    _ if !current.held.is_empty() => String::from("held for your sign-off, accept or reject"),
    Some("review") => String::from("reviewing, the reviewer holds the unlock"),
    Some("build") => String::from("building, the builder writes the change"),
    Some(_) => format!("checking: {}", check),
    None if mark == Some(Mark::Review) && !current.open.is_empty() => {
      format!("round {} rejected, {} findings open", current.round.saturating_sub(1).max(1), current.open.len())
    }
    None if mark == Some(Mark::Review) => String::from("waiting, the run hands it to the reviewer"),
    None if mark == Some(Mark::Build) => String::from("waiting, the run hands it to the builder"),
    None => String::from(check),
  };
  rows.push((String::from(mark.map_or("gate", parse::mark_word)), waiting));
  rows.extend(labelled("finding", &current.open));
  rows.push((String::from("next"), current.next.clone()));
  rows.extend(labelled("also active", &current.others));
  rows
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) struct ConfigChange {
  pub(crate) key: String,
  pub(crate) was: String,
  pub(crate) now: String,
}

fn config_changes(stdout: &str) -> Vec<ConfigChange> {
  let mut changes: Vec<ConfigChange> = Vec::new();
  for line in stdout.lines() {
    if let Some(key) = line.strip_prefix("changed config: ") {
      changes.push(ConfigChange {
        key: String::from(key),
        was: String::new(),
        now: String::new(),
      });
    } else if let (Some(change), Some(was)) = (changes.last_mut(), line.strip_prefix("was: ")) {
      change.was = String::from(was);
    } else if let (Some(change), Some(now)) = (changes.last_mut(), line.strip_prefix("now: ")) {
      change.now = String::from(now);
    }
  }
  changes
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) enum Waiting {
  Changed(Vec<String>),
  ChangedConfig(Vec<ConfigChange>),
  Drop(String),
  DropChapter { numbers: Vec<usize>, reason: String },
  Held { number: usize, goal: String },
  Failed { number: usize, goal: String },
  Complete,
  Begin,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct SignOff {
  pub(crate) waiting: Waiting,
  pub(crate) accept: Vec<String>,
  pub(crate) reject: Option<Vec<String>>,
}

#[derive(Debug, PartialEq, Clone, Default)]
pub(crate) struct SignOffs {
  pub(crate) target: Option<SignOff>,
  pub(crate) rows: Vec<(usize, SignOff)>,
  pub(crate) agent: Option<Result<crate::tabs::AgentRead, String>>,
  pub(crate) agent_step: Option<usize>,
  pub(crate) screens: Vec<(usize, Vec<crate::screens::Screen>)>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Focus {
  Reject,
  Accept,
}

fn decide(id: &str, accept: &str, reject: &str) -> (Vec<String>, Option<Vec<String>>) {
  let press = |answer: &str| vec![String::from("decide"), String::from(id), String::from(answer)];
  (press(accept), Some(press(reject)))
}

pub(crate) fn sign_off(name: &str, run: u64, view: &View, preview: &Run, key: &dyn Fn(usize) -> Option<String>, request: Option<&str>) -> Option<SignOff> {
  let run = run.to_string();
  let saga = |words: &[&str]| -> Vec<String> { words.iter().map(|word| String::from(*word)).collect() };
  match preview {
    Run::Exited { code: 1, stdout, .. } => {
      let asked = |prefix: &str| stdout.lines().find_map(|line| line.strip_prefix(prefix));
      let changed_steps = stdout.lines().any(|line| line.starts_with("changed ") && !line.starts_with("changed config"));
      let waiting = if let Some(asked) = asked("chapter drop requested: ") {
        let (number, reason) = asked.split_once(": ")?;
        Waiting::DropChapter {
          numbers: number.split(", ").map(str::parse).collect::<Result<_, _>>().ok()?,
          reason: String::from(reason),
        }
      } else if let Some(reason) = asked("drop requested: ") {
        Waiting::Drop(String::from(reason))
      } else if !changed_steps && asked("changed config: ").is_some() {
        Waiting::ChangedConfig(config_changes(stdout))
      } else {
        let changed = stdout.lines().filter_map(|line| line.strip_prefix("changed "));
        Waiting::Changed(changed.map(|line| line.split_once(". ").map_or(line, |(_, goal)| goal).to_string()).collect())
      };
      let (accept, reject) = decide(request?, "accept", "reject");
      return Some(SignOff { waiting, accept, reject });
    }
    Run::Exited { code: 0, .. } => {}
    _ => return None,
  }
  let View::Saga { status, complete, current, .. } = view else { return None };
  if current.as_ref().is_some_and(|current| current.waiting) {
    let (accept, reject) = decide(request?, "accept", "reject");
    return Some(SignOff { waiting: Waiting::Begin, accept, reject });
  }
  if status.chapters.iter().any(|chapter| chapter.label == Label::Held) {
    return held_sign_offs(view, key).into_iter().next().map(|(_, sign_off)| sign_off);
  }
  if !complete {
    return None;
  }
  Some(SignOff {
    waiting: Waiting::Complete,
    accept: saga(&["drop", "--reason", "complete", "--run", &run, name]),
    reject: None,
  })
}

pub(crate) fn row_sign_offs(view: &View, preview: &Run, key: &dyn Fn(usize) -> Option<String>) -> Vec<(usize, SignOff)> {
  let signable = match preview {
    Run::Exited { code: 0, .. } => true,
    Run::Exited { code: 1, stdout, .. } => stdout.lines().next().is_some_and(|line| line.starts_with("drop requested: ") || line.starts_with("chapter drop requested: ")),
    _ => false,
  };
  if !signable {
    return Vec::new();
  }
  held_sign_offs(view, key)
}

fn held_sign_offs(view: &View, key: &dyn Fn(usize) -> Option<String>) -> Vec<(usize, SignOff)> {
  let View::Saga { status, .. } = view else { return Vec::new() };
  let held = status.chapters.iter().filter(|chapter| chapter.label == Label::Held);
  held
    .filter_map(|chapter| {
      let id = key(chapter.number)?;
      let (number, goal) = (chapter.number, chapter.goal.clone());
      let failed = chapter.steps.iter().any(|step| step.label == StepLabel::Failed);
      let (waiting, (accept, reject)) = match failed {
        true => (Waiting::Failed { number, goal }, decide(&id, "send-back", "accept")),
        false => (Waiting::Held { number, goal }, decide(&id, "accept", "reject")),
      };
      let sign_off = SignOff { waiting, accept, reject };
      Some((chapter.number, sign_off))
    })
    .collect()
}

pub(crate) fn unheld(sign_off: &SignOff) -> bool {
  !matches!(sign_off.waiting, Waiting::Held { .. } | Waiting::Failed { .. })
}

pub(crate) fn focus_moved(focus: Focus, rejectable: bool) -> Focus {
  match (focus, rejectable) {
    (_, false) => Focus::Accept,
    (Focus::Accept, true) => Focus::Reject,
    (Focus::Reject, true) => Focus::Accept,
  }
}

pub(crate) fn button_failure(run: &Run) -> Option<String> {
  match run {
    Run::Exited { code: 0, .. } => None,
    Run::Exited { stdout, stderr, .. } => {
      let lines = || stderr.lines().chain(stdout.lines()).filter(|line| !line.trim().is_empty());
      let failure = lines().find(|line| !line.starts_with("warning: ")).or_else(|| lines().next());
      Some(failure.unwrap_or_default().to_string())
    }
    Run::Failed(reason) => Some(reason.clone()),
    Run::NotFound => Some(String::from("saga not found")),
  }
}

pub(crate) fn tool_failure(run: &Run, tool: &str) -> Option<String> {
  match run {
    Run::NotFound => Some(format!("{} not found on the window's PATH", tool)),
    _ => button_failure(run),
  }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) struct Standing {
  pub(crate) inode: u64,
  pub(crate) regular: bool,
}

pub(crate) fn replacement(started: Option<u64>, standing: Option<Standing>, busy: bool, failed: Option<u64>) -> Option<u64> {
  let (Some(started), Some(standing)) = (started, standing) else { return None };
  let stale = standing.regular && standing.inode != started && Some(standing.inode) != failed;
  if busy || !stale {
    return None;
  }
  Some(standing.inode)
}

pub(crate) fn restart_arguments(projects: &[PathBuf]) -> Vec<std::ffi::OsString> {
  projects.iter().map(|project| project.as_os_str().to_owned()).collect()
}

pub(crate) fn restart(executable: &Path, projects: &[PathBuf], save: &mut dyn FnMut()) -> String {
  use std::os::unix::process::CommandExt;
  save();
  let error = Command::new(executable).args(restart_arguments(projects)).exec();
  unsafe {
    libc::signal(libc::SIGPIPE, libc::SIG_IGN);
  }
  format!("cannot start the new build {}: {}", executable.display(), error)
}

pub(crate) fn standing_at(path: &Path) -> Option<Standing> {
  use std::os::unix::fs::MetadataExt;
  let metadata = fs::metadata(path).ok()?;
  Some(Standing {
    inode: metadata.ino(),
    regular: metadata.is_file(),
  })
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Pressing {
  pub(crate) run: u64,
  pub(crate) exited_at: Option<u64>,
}

pub(crate) type Busy = HashMap<SagaTab, Pressing>;

pub(crate) fn press(busy: &Busy, tab: &SagaTab, run: u64, sign_off: &SignOff, accept: bool) -> Option<(Busy, Vec<String>)> {
  if busy.contains_key(tab) {
    return None;
  }
  let command = if accept { sign_off.accept.clone() } else { sign_off.reject.clone()? };
  let mut pressed = busy.clone();
  pressed.insert(tab.clone(), Pressing { run, exited_at: None });
  Some((pressed, command))
}

pub(crate) fn finished(busy: &Busy, tab: &SagaTab, polls_started: u64) -> Busy {
  let mut after = busy.clone();
  if let Some(pressing) = after.get_mut(tab) {
    pressing.exited_at = Some(polls_started);
  }
  after
}

pub(crate) fn released(busy: &Busy, started: u64) -> Busy {
  let mut after = busy.clone();
  after.retain(|_, pressing| pressing.exited_at.is_none_or(|at| at >= started));
  after
}

pub(crate) fn failure_for(busy: &Busy, tab: &SagaTab, run: u64, result: &Run) -> Option<String> {
  let pressing = busy.get(tab)?;
  if pressing.run != run {
    return None;
  }
  button_failure(result)
}

pub(crate) fn completed(busy: &Busy, tab: &SagaTab, current_run: Option<u64>, polls_started: u64, result: &Run) -> (Busy, Option<String>) {
  let failure = current_run.and_then(|run| failure_for(busy, tab, run, result));
  (finished(busy, tab, polls_started), failure)
}

pub(crate) fn toggled_switcher(switcher: Option<usize>, signing: bool, first: usize) -> Option<usize> {
  match (switcher, signing) {
    (_, true) => switcher,
    (Some(_), false) => None,
    (None, false) => Some(first),
  }
}

pub(crate) fn previewed(view: View, preview: &Run) -> View {
  match preview {
    Run::Exited { code: 2, stderr, .. } if !stderr.lines().any(|line| line.ends_with(RUNNING_REFUSAL)) => View::Refused(stderr.trim().to_string()),
    _ => view,
  }
}

pub(crate) const RUNNING_REFUSAL: &str = "is running; wait for it to finish";

pub(crate) fn waiting(requests: &[Filed], name: &str) -> bool {
  refused_drop(requests, name).is_some()
}

pub(crate) fn refused_drop(requests: &[Filed], name: &str) -> Option<SignOff> {
  let filed = requests.iter().find(|filed| filed.tool == "saga" && filed.saga == name && filed.kind == "drop")?;
  let (accept, reject) = decide(&filed.id, "accept", "reject");
  Some(SignOff {
    waiting: Waiting::Drop(filed.detail.clone()),
    accept,
    reject,
  })
}

pub(crate) fn header_line(waiting: &Waiting) -> Option<String> {
  match waiting {
    Waiting::Complete => Some(String::from("Saga complete: Accept closes it")),
    Waiting::Changed(changed) => Some(format!("{} changed outside saga: Accept takes the change", changed.join(", "))),
    Waiting::ChangedConfig(_) => Some(String::from("the saga config changed outside saga: Accept takes the change")),
    _ => None,
  }
}

pub(crate) fn shown(view: &View, preview: &Run, waiting: bool) -> bool {
  let changed = matches!(preview, Run::Exited { code: 1, stdout, .. } if stdout.lines().any(|line| line.starts_with("changed ")));
  changed || waiting || !matches!(view, View::Refused(_))
}

pub(crate) fn button_labels(waiting: &Waiting) -> (&'static str, &'static str) {
  match waiting {
    Waiting::Drop(_) | Waiting::DropChapter { .. } => ("Keep", "Drop"),
    Waiting::Begin => ("Reject", "Begin"),
    Waiting::Failed { .. } => ("Retry", "Send back"),
    _ => ("Reject", "Accept"),
  }
}

pub(crate) fn pressed_label(waiting: &Waiting, accept: bool) -> &'static str {
  let (reject, accepted) = button_labels(waiting);
  if accept { accepted } else { reject }
}

pub(crate) fn band_rows(listed: Vec<(String, String)>, active: Option<usize>) -> Vec<(String, String, String)> {
  let numbered = |(index, (label, value)): (usize, (String, String))| {
    let number = active.filter(|_| index == 0).map(|active| active.to_string()).unwrap_or_default();
    (label, number, value)
  };
  listed.into_iter().enumerate().map(numbered).collect()
}

pub(crate) fn waiting_lines(waiting: &Waiting, saga: &str) -> Vec<String> {
  match waiting {
    Waiting::Changed(goals) => goals.clone(),
    Waiting::ChangedConfig(changes) => changes.iter().flat_map(|change| [format!("{} was: {}", change.key, change.was), format!("{} now: {}", change.key, change.now)]).collect(),
    Waiting::Drop(reason) | Waiting::DropChapter { reason, .. } => vec![reason.clone()],
    Waiting::Held { goal, .. } | Waiting::Failed { goal, .. } => vec![goal.clone()],
    Waiting::Complete | Waiting::Begin => vec![String::from(saga)],
  }
}

pub(crate) fn dialog_lines(sign_off: &SignOff, saga: &str, view: Option<&View>) -> Vec<String> {
  let mut lines = waiting_lines(&sign_off.waiting, saga);
  let (Waiting::Held { number, goal } | Waiting::Failed { number, goal }) = &sign_off.waiting else { return lines };
  let Some(View::Saga { current: Some(current), .. }) = view else { return lines };
  let opening = format!("{}. {} (", number, goal);
  let reason = current.held.iter().find_map(|line| line.strip_prefix(&opening)?.strip_suffix(')'));
  lines.extend(reason.filter(|reason| *reason != "by user").map(String::from));
  lines
}

pub(crate) fn sign_off_title(waiting: &Waiting) -> String {
  match waiting {
    Waiting::Changed(_) => String::from("CHANGED STEPS"),
    Waiting::ChangedConfig(_) => String::from("CHANGED CONFIG"),
    Waiting::Drop(_) => String::from("DROP SAGA"),
    Waiting::DropChapter { numbers, .. } => format!("DROP {}", chapters_named(numbers).to_uppercase()),
    Waiting::Held { number, .. } => format!("HELD STEP {}", number),
    Waiting::Failed { number, .. } => format!("FAILED STEP {}", number),
    Waiting::Complete => String::from("COMPLETE"),
    Waiting::Begin => String::from("WAITING"),
  }
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) enum DialogTarget {
  Header,
  Row(usize),
  Request { project: PathBuf, tool: String, id: String },
}

pub(crate) fn source(project: &std::path::Path, name: &str) -> String {
  crate::tabs::named(project, name, " / ")
}

pub(crate) fn dialog_source(target: &DialogTarget, tab: Option<&crate::tabs::SagaTab>, filed: Option<&Filed>) -> Option<String> {
  match (target, filed) {
    (DialogTarget::Request { project, .. }, Some(filed)) if filed.tool == "saga" && !filed.saga.is_empty() => Some(source(project, &filed.saga)),
    (DialogTarget::Request { project, tool, .. }, _) => Some(source(project, tool)),
    _ => tab.map(|tab| source(&tab.project, &tab.saga)),
  }
}

pub(crate) fn dismissal(open: Option<&DialogTarget>) -> Option<DialogTarget> {
  open.cloned()
}

pub(crate) fn requested<'a>(requests: &'a HashMap<PathBuf, Vec<Filed>>, target: &DialogTarget) -> Option<(&'a PathBuf, &'a Filed)> {
  let DialogTarget::Request { project, tool, id } = target else { return None };
  let (folder, filed) = requests.get_key_value(project)?;
  let found = filed.iter().find(|filed| &filed.tool == tool && &filed.id == id)?;
  Some((folder, found))
}

pub(crate) fn first_ask(asked: &mut std::collections::HashSet<Vec<String>>, accept: &[String]) -> bool {
  asked.insert(accept.to_vec())
}

fn config_only(preview: &Run) -> bool {
  let Run::Exited { code: 1, stdout, .. } = preview else { return false };
  let changed: Vec<&str> = stdout.lines().filter(|line| line.starts_with("changed ")).collect();
  !changed.is_empty() && changed.iter().all(|line| line.starts_with("changed config"))
}

pub(crate) fn request_kinds(preview: &Run, view: &View) -> &'static [&'static str] {
  let Run::Exited { stdout, .. } = preview else { return &[] };
  if stdout.lines().any(|line| line.starts_with("chapter drop requested: ")) {
    return &["drop-chapter"];
  }
  if stdout.lines().any(|line| line.starts_with("drop requested: ")) {
    return &["drop"];
  }
  if matches!(view, View::Saga { current: Some(current), .. } if current.waiting) {
    return &["begin"];
  }
  match config_only(preview) {
    true => &["accept", crate::socket::SHARED_ACCEPT],
    false => &["accept"],
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Opened {
  pub(crate) tab: SagaTab,
  pub(crate) run: u64,
  pub(crate) sign_off: SignOff,
}

pub(crate) fn still_bound(opened: &Opened, tab: &SagaTab, run: u64, sign_off: &SignOff) -> bool {
  &opened.tab == tab && opened.run == run && &opened.sign_off == sign_off
}

pub(crate) fn strip_click_opens_dialog(fold: &[Filed]) -> bool {
  fold.len() > 1
}

pub(crate) fn dialog_opens(found: bool, busy: bool) -> bool {
  found && !busy
}

pub(crate) fn keyboard_target(sign_offs: &SignOffs) -> Option<DialogTarget> {
  let header = sign_offs.target.as_ref();
  if header.is_some_and(|sign_off| matches!(sign_off.waiting, Waiting::Changed(_) | Waiting::ChangedConfig(_) | Waiting::Drop(_) | Waiting::DropChapter { .. })) {
    return Some(DialogTarget::Header);
  }
  if let Some((number, _)) = sign_offs.rows.first() {
    return Some(DialogTarget::Row(*number));
  }
  header.map(|_| DialogTarget::Header)
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) struct Waited {
  pub(crate) tab: Option<SagaTab>,
  pub(crate) run: u64,
  pub(crate) target: DialogTarget,
  pub(crate) waiting: Option<Waiting>,
  pub(crate) request: String,
}

pub(crate) fn newly_waiting(seen: Option<&HashSet<Waited>>, now: &[Waited]) -> (HashSet<Waited>, Option<Waited>) {
  let Some(seen) = seen else { return (now.iter().cloned().collect(), None) };
  let replaced = |waited: &Waited| now.iter().any(|shown| place(shown) == place(waited));
  let missed = seen.iter().filter(|waited| !replaced(waited)).cloned();
  let known = |waited: &Waited| seen.iter().any(|old| identity(old) == identity(waited));
  let kept = now.iter().filter(|waited| known(waited)).cloned().chain(missed).collect();
  (kept, now.iter().find(|waited| !known(waited)).cloned())
}

pub(crate) fn row_waits(tab: &SagaTab, run: u64, rows: &[(usize, SignOff)], pressed_by_window: &dyn Fn(&SignOff) -> bool) -> Vec<Waited> {
  let unpressed = rows.iter().filter(|(_, sign_off)| !pressed_by_window(sign_off));
  unpressed
    .map(|(number, sign_off)| Waited {
      tab: Some(tab.clone()),
      run,
      target: DialogTarget::Row(*number),
      waiting: Some(sign_off.waiting.clone()),
      request: String::new(),
    })
    .collect()
}

pub(crate) fn request_waits(others: &[(PathBuf, Vec<Filed>)], tabs: &crate::tabs::SagaTabs, pending: &HashSet<String>) -> Vec<Waited> {
  let asked = crate::socket::asked_requests(others, &crate::tabs::known(tabs));
  let mut now = Vec::new();
  for (project, filed) in others {
    let shown = |request: &&Filed| asked.contains(&(project.clone(), request.tool.clone(), request.id.clone())) && !pending.contains(&request.id);
    for request in filed.iter().filter(shown) {
      let target = DialogTarget::Request {
        project: project.clone(),
        tool: request.tool.clone(),
        id: request.id.clone(),
      };
      let identity = format!("{}\t{}\t{}\t{}", project.display(), request.tool, request.kind, request.title);
      now.push(Waited {
        tab: None,
        run: 0,
        target,
        waiting: None,
        request: identity,
      });
    }
  }
  now
}

type Place<'a> = (Option<&'a SagaTab>, u64, Option<&'a DialogTarget>, &'a str);

pub(crate) fn header_waited(tab: &SagaTab, run: u64, sign_off: &SignOff) -> Waited {
  let shared = matches!(sign_off.waiting, Waiting::ChangedConfig(_)).then(|| crate::socket::pressed(&sign_off.accept).map(|(id, _)| id.to_string())).flatten();
  Waited {
    tab: Some(tab.clone()),
    run,
    target: DialogTarget::Header,
    waiting: Some(sign_off.waiting.clone()),
    request: shared.unwrap_or_default(),
  }
}

fn place(waited: &Waited) -> Place<'_> {
  match &waited.target {
    DialogTarget::Request { .. } => (waited.tab.as_ref(), waited.run, None, &waited.request),
    DialogTarget::Header if !waited.request.is_empty() => (None, 0, Some(&waited.target), &waited.request),
    target => (waited.tab.as_ref(), waited.run, Some(target), ""),
  }
}

fn identity(waited: &Waited) -> (Place<'_>, Option<&Waiting>) {
  let shared = matches!(waited.target, DialogTarget::Header) && !waited.request.is_empty();
  (place(waited), waited.waiting.as_ref().filter(|_| !shared))
}

pub(crate) fn header_own(waiting: &Waiting) -> bool {
  !matches!(waiting, Waiting::Held { .. } | Waiting::Failed { .. })
}

pub(crate) const OPENING_FOCUS: Focus = Focus::Accept;

pub(crate) fn dialog_hint(labels: (&str, &str), focus: Focus) -> String {
  let focused = match focus {
    Focus::Accept => labels.1,
    Focus::Reject => labels.0,
  };
  format!("Tab and Shift+Tab choose, Enter presses {}, Esc closes", focused)
}

pub(crate) fn request_title(tool: &str) -> String {
  format!("REQUEST FROM {}", tool.to_uppercase())
}

pub(crate) fn chapters_named(numbers: &[usize]) -> String {
  let listed: Vec<String> = numbers.iter().map(usize::to_string).collect();
  match numbers {
    [_] => format!("chapter {}", listed.join("")),
    _ => format!("chapters {}", listed.join(", ")),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_dialog_names_its_source_by_project_folder_and_saga_or_tool() {
    assert_eq!(source(std::path::Path::new("/w/tooling/saga"), "work"), "saga / work");
    assert_eq!(source(std::path::Path::new("/w/tooling/canon"), "canon"), "canon");
  }

  #[test]
  fn a_request_dialog_names_its_tool_and_a_saga_dialog_its_tab_s_saga() {
    let request = DialogTarget::Request {
      project: PathBuf::from("/w/review-loop"),
      tool: String::from("canon"),
      id: String::from("r-1"),
    };
    let tab = crate::fixtures::tab("/w/tooling/saga", "work");

    assert_eq!(dialog_source(&request, None, None), Some(String::from("review-loop / canon")));
    assert_eq!(dialog_source(&DialogTarget::Row(3), Some(&tab), None), Some(String::from("saga / work")));
    assert_eq!(dialog_source(&DialogTarget::Header, None, None), None);
  }

  #[test]
  fn a_saga_drop_or_restore_request_dialog_names_the_saga_it_concerns() {
    let request = DialogTarget::Request {
      project: PathBuf::from("/w/tooling/saga"),
      tool: String::from("saga"),
      id: String::from("r-2"),
    };
    let filed = Filed {
      id: String::from("r-2"),
      tool: String::from("saga"),
      kind: String::from("restore"),
      title: String::from("restore plan run 3"),
      detail: String::new(),
      saga: String::from("plan"),
    };
    let unnamed = Filed { saga: String::new(), ..filed.clone() };

    assert_eq!(dialog_source(&request, None, Some(&filed)), Some(String::from("saga / plan")));
    assert_eq!(dialog_source(&request, None, Some(&unnamed)), Some(String::from("saga")));
    let own = DialogTarget::Request {
      project: PathBuf::from("/w/tooling/plan"),
      tool: String::from("saga"),
      id: String::from("r-3"),
    };
    assert_eq!(dialog_source(&own, None, Some(&filed)), Some(String::from("plan")));
  }
  use crate::fixtures::{CHANGED_PREVIEW, HELD_CURRENT, NOTHING_CHANGED};
  use crate::{fixtures, parse, socket};

  fn pair(waiting: Waiting) -> SignOff {
    SignOff {
      waiting,
      accept: vec![String::from("accept")],
      reject: Some(vec![String::from("reject")]),
    }
  }

  #[test]
  fn a_sign_off_dialog_closed_without_a_press_is_dismissed() {
    assert_eq!(dismissal(Some(&DialogTarget::Row(3))), Some(DialogTarget::Row(3)));
  }

  #[test]
  fn closing_with_no_sign_off_dialog_open_dismisses_nothing() {
    assert_eq!(dismissal(None), None);
  }
  #[test]
  fn ctrl_enter_takes_changed_work_before_any_held_row() {
    let changed = SignOffs {
      target: Some(pair(Waiting::Changed(vec![String::from("Plan")]))),
      rows: vec![(4, pair(Waiting::Held { number: 4, goal: String::from("g") }))],
      agent: None,
      agent_step: None,
      screens: Vec::new(),
    };

    assert_eq!(keyboard_target(&changed), Some(DialogTarget::Header));
  }

  #[test]
  fn ctrl_enter_takes_a_drop_before_any_held_row() {
    let drop = SignOffs {
      target: Some(pair(Waiting::DropChapter { numbers: vec![3], reason: String::from("r") })),
      rows: vec![(4, pair(Waiting::Held { number: 4, goal: String::from("g") }))],
      agent: None,
      agent_step: None,
      screens: Vec::new(),
    };

    assert_eq!(keyboard_target(&drop), Some(DialogTarget::Header));
  }

  #[test]
  fn ctrl_enter_takes_the_first_held_or_failed_row_before_begin_or_complete() {
    let rows = vec![(7, pair(Waiting::Failed { number: 7, goal: String::from("g") })), (9, pair(Waiting::Held { number: 9, goal: String::from("h") }))];
    let held = SignOffs {
      target: Some(pair(Waiting::Complete)),
      rows,
      agent: None,
      agent_step: None,
      screens: Vec::new(),
    };

    assert_eq!(keyboard_target(&held), Some(DialogTarget::Row(7)));
  }

  #[test]
  fn ctrl_enter_takes_the_header_with_no_row_to_sign() {
    let begin = SignOffs {
      target: Some(pair(Waiting::Begin)),
      rows: Vec::new(),
      agent: None,
      agent_step: None,
      screens: Vec::new(),
    };

    assert_eq!(keyboard_target(&begin), Some(DialogTarget::Header));
    assert_eq!(keyboard_target(&SignOffs::default()), None);
  }

  #[test]
  fn every_dialog_opens_on_its_affirmative_button() {
    assert_eq!(OPENING_FOCUS, Focus::Accept);
  }

  #[test]
  fn the_hint_names_the_focused_label() {
    let failed = Waiting::Failed { number: 2, goal: String::from("g") };

    assert_eq!(dialog_hint(button_labels(&failed), Focus::Accept), "Tab and Shift+Tab choose, Enter presses Send back, Esc closes");
    assert_eq!(dialog_hint(button_labels(&Waiting::Begin), Focus::Reject), "Tab and Shift+Tab choose, Enter presses Reject, Esc closes");
  }

  #[test]
  fn an_open_dialog_acts_only_on_the_saga_run_and_request_it_was_opened_on() {
    let sign_off = pair(Waiting::Held { number: 4, goal: String::from("g") });
    let opened = Opened {
      tab: fixtures::tab("/p", "plan"),
      run: 7,
      sign_off: sign_off.clone(),
    };
    let replaced = SignOff {
      accept: vec![String::from("other request")],
      ..sign_off.clone()
    };
    let rejection_changed = SignOff {
      reject: Some(vec![String::from("other reject")]),
      ..sign_off.clone()
    };
    let details_changed = SignOff {
      waiting: Waiting::Held {
        number: 4,
        goal: String::from("another goal"),
      },
      ..sign_off.clone()
    };

    assert!(still_bound(&opened, &fixtures::tab("/p", "plan"), 7, &sign_off));
    assert!(!still_bound(&opened, &fixtures::tab("/p", "other"), 7, &sign_off));
    assert!(!still_bound(&opened, &fixtures::tab("/q", "plan"), 7, &sign_off));
    assert!(!still_bound(&opened, &fixtures::tab("/p", "plan"), 8, &sign_off));
    assert!(!still_bound(&opened, &fixtures::tab("/p", "plan"), 7, &replaced));
    assert!(!still_bound(&opened, &fixtures::tab("/p", "plan"), 7, &rejection_changed));
    assert!(!still_bound(&opened, &fixtures::tab("/p", "plan"), 7, &details_changed));
  }

  #[test]
  fn a_dialog_opens_only_on_a_target_that_stands_and_takes_presses() {
    assert!(dialog_opens(true, false));
    assert!(!dialog_opens(true, true));
    assert!(!dialog_opens(false, false));
  }

  #[test]
  fn a_strip_dialog_finds_its_request_by_project_tool_and_id_together() {
    let filed = |tool: &str, title: &str| Filed {
      id: String::from("r1"),
      tool: String::from(tool),
      kind: String::from("accept"),
      title: String::from(title),
      detail: String::new(),
      saga: String::new(),
    };
    let requests = HashMap::from([(PathBuf::from("/a"), vec![filed("other", "an other"), filed("another", "an another")]), (PathBuf::from("/b"), vec![filed("other", "b other")])]);
    let target = |project: &str, tool: &str| DialogTarget::Request {
      project: PathBuf::from(project),
      tool: String::from(tool),
      id: String::from("r1"),
    };

    assert_eq!(requested(&requests, &target("/a", "another")).map(|(_, filed)| filed.title.as_str()), Some("an another"));
    assert_eq!(requested(&requests, &target("/b", "other")).map(|(_, filed)| filed.title.as_str()), Some("b other"));
    assert_eq!(requested(&requests, &target("/b", "another")), None);
  }

  #[test]
  fn a_saga_drop_is_titled_drop_saga_and_a_request_by_its_tool() {
    assert_eq!(sign_off_title(&Waiting::Drop(String::from("why"))), "DROP SAGA");
    assert_eq!(request_title("other"), "REQUEST FROM OTHER");
  }

  #[test]
  fn a_new_regular_file_at_the_path_restarts_the_window_onto_it() {
    assert_eq!(super::replacement(Some(1), fixtures::standing(2), false, None), Some(2));
  }

  #[test]
  fn the_file_the_window_started_from_restarts_nothing() {
    assert_eq!(super::replacement(Some(1), fixtures::standing(1), false, None), None);
  }

  #[test]
  fn an_empty_path_mid_install_restarts_nothing() {
    assert_eq!(super::replacement(Some(1), None, false, None), None);
  }

  #[test]
  fn a_window_whose_own_file_was_unreadable_at_start_never_restarts() {
    assert_eq!(super::replacement(None, fixtures::standing(2), false, None), None);
  }

  #[test]
  fn a_path_holding_no_regular_file_restarts_nothing() {
    assert_eq!(super::replacement(Some(1), Some(super::Standing { inode: 2, regular: false }), false, None), None);
  }

  #[test]
  fn a_running_button_command_holds_the_restart() {
    assert_eq!(super::replacement(Some(1), fixtures::standing(2), true, None), None);
  }

  #[test]
  fn a_build_that_failed_to_start_is_not_tried_again() {
    assert_eq!(super::replacement(Some(1), fixtures::standing(2), false, Some(2)), None);
  }

  #[test]
  fn yet_another_build_after_a_failed_one_is_tried() {
    assert_eq!(super::replacement(Some(1), fixtures::standing(3), false, Some(2)), Some(3));
  }

  #[test]
  fn a_restart_holds_until_the_poll_after_the_last_button_command_exits() {
    let pressed = fixtures::tab("/a", "plan");
    let sign_off = super::SignOff {
      waiting: super::Waiting::Complete,
      accept: vec![String::from("drop")],
      reject: None,
    };
    let (busy, _) = super::press(&super::Busy::new(), &pressed, 7, &sign_off, true).unwrap();
    let running = super::replacement(Some(1), fixtures::standing(2), !busy.is_empty(), None);
    let exited = super::finished(&busy, &pressed, 5);
    let older_poll = super::released(&exited, 5);
    let held_by_older_poll = super::replacement(Some(1), fixtures::standing(2), !older_poll.is_empty(), None);
    let next_poll = super::released(&exited, 6);

    let after_next_poll = super::replacement(Some(1), fixtures::standing(2), !next_poll.is_empty(), None);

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
    let mut save = || std::fs::remove_file(&build).unwrap();

    let reason = super::restart(&build, &[], &mut save);

    std::fs::remove_dir_all(&folder).unwrap();
    assert!(reason.contains("No such file"), "{}", reason);
  }

  #[test]
  fn a_held_band_lists_each_blocked_line_after_the_held_ones() {
    let rows = band(parse::parse_current("Deps: held\nheld: 1. Work a (by user)\nblocked: 2. Work b (needs 1)\nnext: stop\n").as_ref(), 2, Some(Mark::User));

    let labels: Vec<&str> = rows.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels[..2], ["held", "blocked"], "{:?}", rows);
    assert_eq!(rows[1].1, "2. Work b (needs 1)");
  }

  #[test]
  fn a_held_band_shows_the_held_lines_and_the_next_line() {
    let rows = band(parse::parse_current(HELD_CURRENT).as_ref(), 2, Some(Mark::User));

    assert!(rows.iter().any(|(_, value)| value.contains("Show the user (by user)")), "{:?}", rows);
    assert!(rows.iter().any(|(_, value)| value == "tell the user these chapters wait on them, then stop"), "{:?}", rows);
  }

  #[test]
  fn the_gate_row_carries_the_active_number() {
    let listed = vec![(String::from("gate"), String::from("checking")), (String::from("next"), String::from("work"))];

    let rows = band_rows(listed, Some(10));

    let expected = vec![(String::from("gate"), String::from("10"), String::from("checking")), (String::from("next"), String::new(), String::from("work"))];
    assert_eq!(rows, expected);
  }

  #[test]
  fn a_drop_request_reads_keep_and_drop() {
    let waiting = Waiting::Drop(String::from("done with it"));

    assert_eq!(button_labels(&waiting), ("Keep", "Drop"));
  }

  #[test]
  fn a_complete_saga_names_what_its_header_accept_does() {
    assert_eq!(header_line(&Waiting::Complete), Some(String::from("Saga complete: Accept closes it")));
  }

  #[test]
  fn changed_work_names_what_its_header_accept_takes() {
    let line = header_line(&Waiting::Changed(vec![String::from("config")]));

    assert_eq!(line, Some(String::from("config changed outside saga: Accept takes the change")));
  }

  #[test]
  fn a_changed_config_names_the_saga_config_in_its_header() {
    let line = header_line(&Waiting::ChangedConfig(Vec::new()));

    assert_eq!(line, Some(String::from("the saga config changed outside saga: Accept takes the change")));
  }

  #[test]
  fn a_refused_saga_with_changes_to_accept_is_shown() {
    let refused = View::Refused(String::from("the saga config changed since saga start"));

    assert!(shown(&refused, &fixtures::exited(1, "changed config\n"), false));
  }

  #[test]
  fn a_refused_saga_with_nothing_to_accept_is_left_out() {
    let refused = View::Refused(String::from("state for plan is broken"));

    assert!(!shown(&refused, &fixtures::exited(0, "nothing to accept\n"), false));
  }

  #[test]
  fn a_refused_saga_waiting_on_a_drop_is_shown() {
    let drop = Filed {
      id: String::from("d1"),
      tool: String::from("saga"),
      kind: String::from("drop"),
      title: String::from("demo: drop"),
      detail: String::from("superseded"),
      saga: String::from("demo"),
    };
    let refused = View::Refused(String::from("sagas/demo.toml is not a valid saga"));

    assert!(shown(&refused, &fixtures::exited(2, ""), waiting(&[drop], "demo")));
  }

  #[test]
  fn a_refused_saga_waiting_only_on_a_begin_is_left_out() {
    let begin = Filed {
      id: String::from("b1"),
      tool: String::from("saga"),
      kind: String::from("begin"),
      title: String::from("demo: begin"),
      detail: String::new(),
      saga: String::from("demo"),
    };
    let refused = View::Refused(String::from("sagas/demo.toml is not a valid saga"));

    assert!(!shown(&refused, &fixtures::exited(2, ""), waiting(&[begin], "demo")));
  }

  #[test]
  fn a_refused_saga_takes_its_waiting_drop_from_the_request() {
    let filed = Filed {
      id: String::from("d1"),
      tool: String::from("saga"),
      kind: String::from("drop"),
      title: String::from("exp: drop"),
      detail: String::from("superseded"),
      saga: String::from("exp"),
    };

    let found = refused_drop(&[filed], "exp").map(|sign_off| sign_off.waiting);

    assert_eq!(found, Some(Waiting::Drop(String::from("superseded"))));
  }

  #[test]
  fn a_refused_saga_with_a_request_waiting_is_shown() {
    let refused = View::Refused(String::from("cannot read chapters/exp-witness.toml: No such file or directory (os error 2)"));

    assert!(shown(&refused, &fixtures::exited(2, ""), true));
  }

  fn waiting_view() -> View {
    let status = "Plan: waits for the user to begin it\n  locked  1. Only\n";
    let current = "Plan: waits for the user to begin it\n\nhint: the user begins it with the window's Begin, which holds the only key\nnext: tell the user\n";
    parse::view(fixtures::exited(3, status), fixtures::exited(0, current), fixtures::exited(3, "plan 1 command_succeed\n"))
  }

  #[test]
  fn a_waiting_saga_is_named_without_its_waiting_line_and_is_not_held() {
    let View::Saga { status, held, .. } = waiting_view() else { panic!("no saga view") };

    assert_eq!(status.name, "Plan");
    assert!(!held);
  }

  #[test]
  fn a_waiting_sagas_band_says_it_waits_for_begin_with_no_gate() {
    let View::Saga { current, .. } = waiting_view() else { panic!("no saga view") };

    let rows = band(current.as_deref(), 1, None);

    let expected = vec![
      (String::from("begin"), String::from("the saga waits for you to begin it; nothing runs until then")),
      (String::from("next"), String::from("press Begin once the plan is settled; edits until then need no accept")),
    ];
    assert_eq!(rows, expected);
  }

  #[test]
  fn a_waiting_saga_is_begun_or_not_through_its_begin_request() {
    let found = sign_off("plan", 7, &waiting_view(), &fixtures::exited(0, NOTHING_CHANGED), &fixtures::key, Some("b"));

    let expected = SignOff {
      waiting: Waiting::Begin,
      accept: fixtures::args(&["decide", "b", "accept"]),
      reject: Some(fixtures::args(&["decide", "b", "reject"])),
    };
    assert_eq!(found, Some(expected));
  }

  #[test]
  fn a_waiting_saga_without_its_begin_request_shows_no_button() {
    assert_eq!(sign_off("plan", 7, &waiting_view(), &fixtures::exited(0, NOTHING_CHANGED), &fixtures::key, None), None);
  }

  #[test]
  fn a_tool_the_window_cannot_run_is_named_in_its_failure() {
    assert_eq!(tool_failure(&Run::NotFound, "other"), Some(String::from("other not found on the window's PATH")));
  }

  #[test]
  fn a_pressed_drop_is_named_drop() {
    assert_eq!(pressed_label(&Waiting::Drop(String::from("old")), true), "Drop");
  }

  #[test]
  fn a_pressed_send_back_is_named_send_back() {
    let failed = Waiting::Failed { goal: String::from("Write it"), number: 3 };

    assert_eq!(pressed_label(&failed, true), "Send back");
  }

  #[test]
  fn begin_names_its_button_and_header_line() {
    assert_eq!(button_labels(&Waiting::Begin).1, "Begin");
    assert_eq!(header_line(&Waiting::Begin), None);
  }

  #[test]
  fn the_band_once_complete_states_it() {
    assert_eq!(band(None, 12, None), vec![(String::from("state"), "complete: all 12 steps passed".to_string())]);
  }

  #[test]
  fn a_registered_project_with_no_started_saga_left_is_still_watched_for_its_requests() {
    let folder = fixtures::socket_folder("finished");
    let dropped = folder.join("dropped");
    std::fs::create_dir_all(dropped.join(".saga/state")).unwrap();

    let found = socket::watched(&[], vec![dropped.clone()]);
    let _ = std::fs::remove_dir_all(&folder);

    assert_eq!(found, vec![dropped]);
  }

  #[test]
  fn a_registered_project_whose_folder_is_gone_is_skipped() {
    let folder = fixtures::socket_folder("gone");

    let found = socket::watched(&[], vec![folder.join("gone")]);

    assert!(found.is_empty(), "{:?}", found);
  }

  #[test]
  fn a_held_chapter_in_a_running_saga_is_accepted_or_rejected_through_its_request() {
    let shown = fixtures::holding("Saga 1 command_succeed\nSaga 2 user_review\nSaga 3 command_succeed\nSaga 4 user_review\n");

    let found = sign_off("plan", 7, &shown, &fixtures::exited(0, NOTHING_CHANGED), &fixtures::key, Some("k"));

    let expected = SignOff {
      waiting: Waiting::Held { number: 2, goal: String::from("Show it") },
      accept: fixtures::args(&["decide", "key2", "accept"]),
      reject: Some(fixtures::args(&["decide", "key2", "reject"])),
    };
    assert_eq!(found, Some(expected));
  }

  #[test]
  fn a_held_chapter_without_its_request_shows_no_buttons() {
    let shown = fixtures::holding("Saga 2 user_review\n");

    assert_eq!(sign_off("plan", 7, &shown, &fixtures::exited(0, NOTHING_CHANGED), &fixtures::no_key, Some("k")), None);
  }

  #[test]
  fn a_held_chapter_in_a_held_saga_is_accepted_or_rejected_through_its_request() {
    let found = sign_off("plan", 7, &fixtures::held_only("Saga 2 user_review\n"), &fixtures::exited(0, NOTHING_CHANGED), &fixtures::key, Some("k"));

    let expected = SignOff {
      waiting: Waiting::Held { number: 2, goal: String::from("Show it") },
      accept: fixtures::args(&["decide", "key2", "accept"]),
      reject: Some(fixtures::args(&["decide", "key2", "reject"])),
    };
    assert_eq!(found, Some(expected));
  }

  #[test]
  fn a_check_held_by_its_failures_is_retried_or_sent_back() {
    let status = "Saga\n  passed  1. Write it\n  held    2. Show it\n    failed  `exit 1` exited with 1\n  passed  3. Ship it\n";
    let shown = parse::view(fixtures::exited(3, status), fixtures::exited(0, HELD_CURRENT), fixtures::exited(3, "Saga 2 command_succeed\n"));

    let found = sign_off("plan", 7, &shown, &fixtures::exited(0, NOTHING_CHANGED), &fixtures::key, Some("k"));

    let expected = SignOff {
      waiting: Waiting::Failed { number: 2, goal: String::from("Show it") },
      accept: fixtures::args(&["decide", "key2", "send-back"]),
      reject: Some(fixtures::args(&["decide", "key2", "accept"])),
    };
    assert_eq!(found, Some(expected));
  }

  fn held_sign_off(number: usize, goal: &str) -> SignOff {
    let key = format!("key{}", number);
    SignOff {
      waiting: Waiting::Held { number, goal: String::from(goal) },
      accept: fixtures::args(&["decide", &key, "accept"]),
      reject: Some(fixtures::args(&["decide", &key, "reject"])),
    }
  }

  #[test]
  fn every_held_step_carries_its_own_sign_off_on_its_row() {
    let shown = fixtures::holding("Saga 1 command_succeed\nSaga 2 user_review\nSaga 3 command_succeed\nSaga 4 user_review\n");

    let rows = row_sign_offs(&shown, &fixtures::exited(0, NOTHING_CHANGED), &fixtures::key);

    assert_eq!(rows, vec![(2, held_sign_off(2, "Show it")), (4, held_sign_off(4, "Demo it"))]);
  }

  #[test]
  fn a_held_step_without_its_request_has_no_row_buttons() {
    let shown = fixtures::holding("Saga 2 user_review\nSaga 4 user_review\n");
    let only_4 = |number: usize| if number == 4 { fixtures::key(number) } else { None };

    let rows = row_sign_offs(&shown, &fixtures::exited(0, NOTHING_CHANGED), &only_4);

    assert_eq!(rows, vec![(4, held_sign_off(4, "Demo it"))]);
  }

  #[test]
  fn changed_work_leaves_no_row_buttons() {
    let shown = fixtures::holding("Saga 2 user_review\n");

    assert_eq!(row_sign_offs(&shown, &fixtures::exited(1, CHANGED_PREVIEW), &fixtures::key), Vec::new());
  }

  #[test]
  fn a_waiting_chapter_drop_keeps_every_held_steps_own_row_buttons() {
    let shown = fixtures::holding("Saga 2 user_review\nSaga 4 user_review\n");

    let rows = row_sign_offs(&shown, &fixtures::exited(1, "chapter drop requested: 52: tests running\n"), &fixtures::key);

    assert_eq!(rows, vec![(2, held_sign_off(2, "Show it")), (4, held_sign_off(4, "Demo it"))]);
  }

  #[test]
  fn a_waiting_saga_drop_keeps_every_held_steps_own_row_buttons() {
    let shown = fixtures::holding("Saga 2 user_review\nSaga 4 user_review\n");

    let rows = row_sign_offs(&shown, &fixtures::exited(1, "drop requested: done with it\n"), &fixtures::key);

    assert_eq!(rows, vec![(2, held_sign_off(2, "Show it")), (4, held_sign_off(4, "Demo it"))]);
  }

  #[test]
  fn the_dialog_targets_the_first_held_step_whose_row_shows_accept() {
    let shown = fixtures::holding("Saga 2 user_review\nSaga 4 user_review\n");
    let only_4 = |number: usize| if number == 4 { fixtures::key(number) } else { None };

    assert_eq!(sign_off("plan", 7, &shown, &fixtures::exited(0, NOTHING_CHANGED), &only_4, Some("k")), Some(held_sign_off(4, "Demo it")));
  }

  #[test]
  fn a_held_sign_off_is_not_unheld() {
    assert!(!unheld(&held_sign_off(2, "Show it")));
  }

  #[test]
  fn changed_work_and_a_complete_saga_are_unheld() {
    assert!(unheld(&fixtures::accepting_changes()));
    let complete = SignOff {
      waiting: Waiting::Complete,
      accept: fixtures::args(&["drop", "--reason", "complete", "--run", "7", "plan"]),
      reject: None,
    };
    assert!(unheld(&complete));
  }

  #[test]
  fn changed_work_outranks_a_held_chapter_in_a_saga_still_read_whole() {
    let shown = fixtures::holding("Saga 2 user_review\nSaga 4 user_review\n");

    assert_eq!(sign_off("plan", 7, &shown, &fixtures::exited(1, CHANGED_PREVIEW), &fixtures::key, Some("k")), Some(fixtures::accepting_changes()));
  }

  #[test]
  fn changed_work_without_its_accept_key_shows_no_buttons() {
    let shown = fixtures::holding("Saga 2 user_review\n");

    assert_eq!(sign_off("plan", 7, &shown, &fixtures::exited(1, CHANGED_PREVIEW), &fixtures::key, None), None);
  }

  #[test]
  fn a_changed_reviewer_beside_changed_steps_lists_both() {
    let shown = fixtures::holding("Saga 2 user_review\n");
    let preview = "changed 1. Plan\nchanged config: saga.agent_review\nwas: a\nnow: b\n";

    let found = sign_off("plan", 7, &shown, &fixtures::exited(1, preview), &fixtures::key, Some("k"));

    let expected = Waiting::Changed(vec![String::from("Plan"), String::from("config: saga.agent_review")]);
    assert_eq!(found.map(|sign_off| sign_off.waiting), Some(expected));
  }

  #[test]
  fn a_changed_reviewer_shows_its_old_and_new_command() {
    let shown = fixtures::holding("Saga 2 user_review\n");
    let preview = "changed config: saga.agent_review\nwas: codex exec resume 4f1c -\nnow: scripts/review\n";

    let found = sign_off("plan", 7, &shown, &fixtures::exited(1, preview), &fixtures::key, Some("k"));

    let expected = Waiting::ChangedConfig(vec![ConfigChange {
      key: String::from("saga.agent_review"),
      was: String::from("codex exec resume 4f1c -"),
      now: String::from("scripts/review"),
    }]);
    assert_eq!(found.map(|sign_off| sign_off.waiting), Some(expected));
  }

  #[test]
  fn a_changed_config_names_each_changed_key_with_its_values() {
    let shown = fixtures::holding("Saga 2 user_review\n");
    let preview = "changed config: saga-window.auto_accept\nwas: none\nnow: saga:accept always\nchanged config: saga.agent_review\nwas: sh a\nnow: sh b\n";

    let found = sign_off("plan", 7, &shown, &fixtures::exited(1, preview), &fixtures::key, Some("k"));

    let keys: Vec<String> = match found.map(|sign_off| sign_off.waiting) {
      Some(Waiting::ChangedConfig(changes)) => changes.into_iter().map(|change| format!("{} {} {}", change.key, change.was, change.now)).collect(),
      _ => Vec::new(),
    };
    assert_eq!(keys, vec!["saga-window.auto_accept none saga:accept always", "saga.agent_review sh a sh b"]);
  }

  #[test]
  fn a_drop_request_drops_with_its_key_and_reason_or_keeps_the_saga() {
    let shown = fixtures::holding("Saga 2 user_review\n");

    let found = sign_off("plan", 7, &shown, &fixtures::exited(1, "drop requested: done with it\n"), &fixtures::key, Some("k"));

    let expected = (Waiting::Drop(String::from("done with it")), fixtures::args(&["decide", "k", "accept"]), Some(fixtures::args(&["decide", "k", "reject"])));
    assert_eq!(found.map(|sign_off| (sign_off.waiting, sign_off.accept, sign_off.reject)), Some(expected));
  }

  #[test]
  fn a_chapter_drop_request_drops_that_chapter_with_its_key_or_keeps_it() {
    let shown = fixtures::holding("Saga 2 user_review\n");

    let found = sign_off("plan", 7, &shown, &fixtures::exited(1, "chapter drop requested: 3: no longer wanted\n"), &fixtures::key, Some("k"));

    let expected = (
      Waiting::DropChapter {
        numbers: vec![3],
        reason: String::from("no longer wanted"),
      },
      fixtures::args(&["decide", "k", "accept"]),
      Some(fixtures::args(&["decide", "k", "reject"])),
    );
    assert_eq!(found.map(|sign_off| (sign_off.waiting, sign_off.accept, sign_off.reject)), Some(expected));
  }

  #[test]
  fn a_press_runs_its_button_s_command_and_marks_the_saga_busy() {
    let found = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), true);

    let mut busy = Busy::new();
    busy.insert(fixtures::pressed_tab(), Pressing { run: 7, exited_at: None });
    assert_eq!(found, Some((busy, fixtures::args(&["decide", "key2", "accept"]))));
  }

  #[test]
  fn a_reject_press_runs_reject_s_command() {
    let Some((_, command)) = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), false) else {
      panic!("the reject press ran nothing")
    };

    assert_eq!(command, fixtures::args(&["decide", "key2", "reject"]));
  }

  #[test]
  fn a_second_press_while_the_first_command_runs_does_nothing() {
    let Some((busy, _)) = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), true) else {
      panic!("the first press ran nothing")
    };

    assert_eq!(press(&busy, &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), false), None);
  }

  #[test]
  fn a_press_on_another_saga_runs_while_one_saga_is_busy() {
    let Some((busy, _)) = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), true) else {
      panic!("the first press ran nothing")
    };

    assert!(press(&busy, &fixtures::tab("/a", "other"), 3, &fixtures::review_sign_off(), true).is_some());
  }

  #[test]
  fn reject_runs_nothing_where_no_reject_is_shown() {
    let shown = SignOff { reject: None, ..fixtures::review_sign_off() };

    assert_eq!(press(&Busy::new(), &fixtures::pressed_tab(), 7, &shown, false), None);
  }

  #[test]
  fn the_buttons_stay_dimmed_through_a_poll_started_before_the_command_exited() {
    assert_eq!(released(&fixtures::exited_busy(5), 5), fixtures::exited_busy(5));
  }

  #[test]
  fn the_buttons_return_once_a_poll_started_after_the_command_exited_finishes() {
    assert_eq!(released(&fixtures::exited_busy(5), 6), Busy::new());
  }

  #[test]
  fn a_command_still_running_keeps_its_saga_busy_through_any_poll() {
    let mut busy = Busy::new();
    busy.insert(fixtures::pressed_tab(), Pressing { run: 7, exited_at: None });

    assert_eq!(released(&busy, 9), busy);
  }

  #[test]
  fn an_exited_command_is_stamped_with_the_last_poll_started() {
    let mut busy = Busy::new();
    busy.insert(fixtures::pressed_tab(), Pressing { run: 7, exited_at: None });

    assert_eq!(finished(&busy, &fixtures::pressed_tab(), 5), fixtures::exited_busy(5));
  }

  #[test]
  fn a_failure_shows_on_the_saga_and_run_it_was_pressed_for() {
    let failed = Run::Exited {
      code: 1,
      stdout: String::new(),
      stderr: String::from("not yet: tests fail\n"),
    };

    assert_eq!(failure_for(&fixtures::exited_busy(5), &fixtures::pressed_tab(), 7, &failed), Some(String::from("not yet: tests fail")));
    assert_eq!(failure_for(&fixtures::exited_busy(5), &fixtures::pressed_tab(), 8, &failed), None);
    assert_eq!(failure_for(&fixtures::exited_busy(5), &fixtures::tab("/a", "other"), 7, &failed), None);
  }

  #[test]
  fn a_command_finishing_after_its_saga_restarted_shows_no_failure() {
    let mut busy = Busy::new();
    busy.insert(fixtures::pressed_tab(), Pressing { run: 7, exited_at: None });

    assert_eq!(completed(&busy, &fixtures::pressed_tab(), Some(8), 5, &fixtures::failed_run()), (fixtures::exited_busy(5), None));
  }

  #[test]
  fn a_command_finishing_on_the_run_it_was_pressed_on_shows_its_failure() {
    let mut busy = Busy::new();
    busy.insert(fixtures::pressed_tab(), Pressing { run: 7, exited_at: None });

    assert_eq!(
      completed(&busy, &fixtures::pressed_tab(), Some(7), 5, &fixtures::failed_run()),
      (fixtures::exited_busy(5), Some(String::from("not yet: tests fail")))
    );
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
  fn a_changed_config_beside_a_stale_drop_request_presses_the_accept_request() {
    let preview = fixtures::exited(1, "changed config: saga-window.auto_accept\nwas: none\nnow: saga:accept always\n");

    assert_eq!(request_kinds(&preview, &fixtures::holding("Saga 2 user_review\n")), &["accept", crate::socket::SHARED_ACCEPT]);
  }

  #[test]
  fn a_chapter_drop_the_preview_names_presses_the_chapter_drop_request() {
    let preview = fixtures::exited(1, "chapter drop requested: 11: stale\n");

    assert_eq!(request_kinds(&preview, &fixtures::holding("Saga 2 user_review\n")), &["drop-chapter"]);
  }

  #[test]
  fn an_accept_preview_refused_while_a_review_runs_keeps_the_view() {
    let shown = fixtures::holding("Saga 2 user_review\n");
    let refusal = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: String::from("saga: a review of step 66 of .saga/sagas/main.toml is running; wait for it to finish\n"),
    };

    assert_eq!(previewed(shown.clone(), &refusal), shown);
  }

  #[test]
  fn an_accept_preview_refused_for_any_other_reason_shows_the_refusal() {
    let refusal = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: String::from("saga: entry c2 needs c1, which is not done yet\n"),
    };

    assert_eq!(previewed(fixtures::holding("Saga 2 user_review\n"), &refusal), View::Refused(String::from("saga: entry c2 needs c1, which is not done yet")));
  }

  #[test]
  fn an_accept_preview_that_refuses_nothing_keeps_the_view() {
    let shown = fixtures::holding("Saga 2 user_review\n");

    assert_eq!(previewed(shown.clone(), &fixtures::exited(1, CHANGED_PREVIEW)), shown);
  }

  #[test]
  fn a_complete_saga_is_accepted_by_dropping_it_and_cannot_be_rejected() {
    let status = fixtures::exited(0, "Saga\n  passed  1. Write it\ncomplete\n");
    let shown = parse::view(status, fixtures::exited(0, "complete\n"), fixtures::exited(0, "Saga 1 command_succeed\n"));

    let found = sign_off("plan", 7, &shown, &fixtures::exited(0, NOTHING_CHANGED), &fixtures::key, Some("k"));

    let expected = SignOff {
      waiting: Waiting::Complete,
      accept: fixtures::args(&["drop", "--reason", "complete", "--run", "7", "plan"]),
      reject: None,
    };
    assert_eq!(found, Some(expected));
  }

  #[test]
  fn a_dialog_s_lines_name_what_each_sign_off_waits_on() {
    let change = ConfigChange {
      key: String::from("hooks.review"),
      was: String::from("sh old"),
      now: String::from("sh new"),
    };
    let held = Waiting::Held { number: 2, goal: String::from("Show it") };
    let waits = [
      Waiting::Changed(vec![String::from("Build it")]),
      Waiting::ChangedConfig(vec![change]),
      Waiting::Drop(String::from("replaced")),
      held,
      Waiting::Begin,
    ];

    let lines = waits.map(|waiting| waiting_lines(&waiting, "plan").join("; "));

    assert_eq!(lines, ["Build it", "hooks.review was: sh old; hooks.review now: sh new", "replaced", "Show it", "plan"]);
  }

  #[test]
  fn a_failed_press_names_the_failure_past_any_warning_lines() {
    let run = Run::Exited {
      code: 1,
      stdout: String::new(),
      stderr: String::from("warning: registry not updated\nnot yet: check failed\n"),
    };

    assert_eq!(button_failure(&run), Some(String::from("not yet: check failed")));
  }

  #[test]
  fn a_failed_press_with_only_warnings_on_stderr_names_its_failure_on_stdout() {
    let run = Run::Exited {
      code: 1,
      stdout: String::from("not yet: check failed\n"),
      stderr: String::from("warning: registry not updated\n"),
    };

    assert_eq!(button_failure(&run), Some(String::from("not yet: check failed")));
  }

  #[test]
  fn a_failed_press_that_printed_only_warnings_names_the_first() {
    let run = Run::Exited {
      code: 1,
      stdout: String::new(),
      stderr: String::from("warning: a\nwarning: b\n"),
    };

    assert_eq!(button_failure(&run), Some(String::from("warning: a")));
  }

  #[test]
  fn tab_moves_the_focus_to_the_other_button_and_wraps() {
    assert_eq!(focus_moved(Focus::Accept, true), Focus::Reject);
    assert_eq!(focus_moved(Focus::Reject, true), Focus::Accept);
  }

  #[test]
  fn the_focus_stays_on_accept_when_no_reject_is_shown() {
    assert_eq!(focus_moved(Focus::Accept, false), Focus::Accept);
  }

  #[test]
  fn a_failed_button_with_no_stderr_shows_its_first_line_of_output() {
    assert_eq!(button_failure(&fixtures::exited(1, "not yet: 2 findings open\nnext: fix\n")), Some(String::from("not yet: 2 findings open")));
  }

  #[test]
  fn a_button_whose_command_succeeds_shows_no_failure() {
    assert_eq!(button_failure(&fixtures::exited(0, "passed step 2\n")), None);
  }

  #[test]
  fn the_sign_off_dialog_names_what_waits() {
    assert_eq!(sign_off_title(&Waiting::Held { number: 17, goal: String::from("Push") }), "HELD STEP 17");
    assert_eq!(sign_off_title(&Waiting::Changed(vec![String::from("Push")])), "CHANGED STEPS");
    let config = Waiting::ChangedConfig(Vec::new());
    assert_eq!(sign_off_title(&config), "CHANGED CONFIG");
    assert_eq!(sign_off_title(&Waiting::Complete), "COMPLETE");
  }

  fn held(tab: &str, number: usize) -> Waited {
    let tab = SagaTab {
      project: PathBuf::from("/p"),
      saga: String::from(tab),
    };
    Waited {
      tab: Some(tab),
      run: 1,
      target: DialogTarget::Row(number),
      waiting: Some(Waiting::Held { number, goal: String::from("g") }),
      request: String::new(),
    }
  }

  fn restore(id: &str) -> Waited {
    let target = DialogTarget::Request {
      project: PathBuf::from("/p"),
      tool: String::from("saga"),
      id: String::from(id),
    };
    Waited {
      tab: None,
      run: 0,
      target,
      waiting: None,
      request: format!("/p\tsaga\trestore\t{}", id),
    }
  }

  #[test]
  fn a_saga_passing_its_gates_up_to_a_user_step_asks_nothing_until_the_step_is_held_then_asks_once_on_its_row() {
    let project = PathBuf::from("/p");
    let tabs = crate::tabs::SagaTabs {
      tabs: vec![SagaTab {
        project: project.clone(),
        saga: String::from("a"),
      }],
      closed: Vec::new(),
      shown: 0,
    };
    let filed = |tool: &str, kind: &str, id: &str| crate::socket::Filed {
      id: String::from(id),
      tool: String::from(tool),
      kind: String::from(kind),
      title: format!("a: step 6. Show the user {}", kind),
      detail: String::new(),
      saga: String::from("a"),
    };
    let marks = "a 1 command_succeed\na 2 command_succeed\na 3 command_succeed\na 4 command_succeed\na 5 command_succeed\na 6 user_review\na 7 command_succeed\n";
    let goals = ["First check", "Second check", "Third check", "Fourth check", "Fifth check", "Show the user", "After"];
    let status = |passed: usize, held: bool| {
      let label = |number: usize| match number {
        _ if number <= passed => "passed",
        _ if number == passed + 1 && held => "held",
        _ if number == passed + 1 => "active",
        _ => "locked",
      };
      let lines: String = goals.iter().enumerate().map(|(at, goal)| format!("  {:<7} {}. {}\n", label(at + 1), at + 1, goal)).collect();
      format!("a\n{}", lines)
    };
    let current = |passed: usize, held: bool| match held {
      true => format!("a: held\nheld: {}. {} (by user)\nnext: tell the user these steps wait on them, then stop\n", passed + 1, goals[passed]),
      false => format!("a: step {} of 7\ngoal: {}\nnext: work toward the goal, then stop\n", passed + 1, goals[passed]),
    };
    let poll = |passed: usize, held: bool, requests: Vec<crate::socket::Filed>| {
      let code = if held { 3 } else { 1 };
      let view = crate::parse::view(fixtures::exited(code, &status(passed, held)), fixtures::exited(0, &current(passed, held)), fixtures::exited(code, marks));
      let rows = row_sign_offs(&view, &fixtures::exited(0, fixtures::NOTHING_CHANGED), &fixtures::key);
      let mut now = row_waits(&tabs.tabs[0], 1, &rows, &|_| false);
      now.extend(request_waits(&[(project.clone(), requests)], &tabs, &HashSet::new()));
      now
    };
    let polls = [
      poll(1, false, vec![]),
      poll(2, false, vec![]),
      poll(3, false, vec![]),
      poll(4, false, vec![]),
      poll(4, false, vec![filed("saga", "sign-off", "s1")]),
      poll(5, true, vec![filed("saga", "sign-off", "s1")]),
      poll(5, true, vec![filed("saga", "sign-off", "s1")]),
      poll(5, true, vec![filed("saga", "sign-off", "s2")]),
      poll(5, true, vec![filed("saga", "sign-off", "s3")]),
    ];
    let mut seen = None;
    let mut asks = Vec::new();
    for (at, now) in polls.iter().enumerate() {
      let (mut kept, opened) = newly_waiting(seen.as_ref(), now);
      if let Some(opened) = opened {
        asks.push((at, opened.target.clone()));
        kept.insert(opened);
      }
      seen = Some(kept);
    }

    assert_eq!(asks, vec![(5, DialogTarget::Row(6))]);
  }

  #[test]
  fn another_tool_s_request_waits_as_a_request_named_by_its_tool_kind_and_title_unless_the_window_presses_it() {
    let project = PathBuf::from("/p");
    let filed = |id: &str| crate::socket::Filed {
      id: String::from(id),
      tool: String::from("other"),
      kind: String::from("changed"),
      title: format!("{} changed", id),
      detail: String::new(),
      saga: String::new(),
    };

    let tabs = crate::tabs::SagaTabs {
      tabs: Vec::new(),
      closed: Vec::new(),
      shown: 0,
    };
    let waits = request_waits(&[(project.clone(), vec![filed("o1"), filed("o2")])], &tabs, &HashSet::from([String::from("o2")]));

    let target = DialogTarget::Request {
      project,
      tool: String::from("other"),
      id: String::from("o1"),
    };
    let expected = Waited {
      tab: None,
      run: 0,
      target,
      waiting: None,
      request: String::from("/p\tother\tchanged\to1 changed"),
    };
    assert_eq!(waits, vec![expected]);
  }

  #[test]
  fn a_drop_of_a_started_saga_whose_tab_is_closed_waits_on_no_dialog_as_the_strip_hides_it() {
    let project = fixtures::socket_folder("closed-drop");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/old.toml"), "").unwrap();
    let drop = crate::socket::Filed {
      id: String::from("d1"),
      tool: String::from("saga"),
      kind: String::from("drop"),
      title: String::from("old: drop"),
      detail: String::new(),
      saga: String::from("old"),
    };
    let tab = SagaTab {
      project: project.clone(),
      saga: String::from("old"),
    };
    let closed = crate::tabs::SagaTabs {
      tabs: Vec::new(),
      closed: vec![tab],
      shown: 0,
    };
    let none = crate::tabs::SagaTabs {
      tabs: Vec::new(),
      closed: Vec::new(),
      shown: 0,
    };
    let others = [(project.clone(), vec![drop])];

    let (with_closed, with_none) = (request_waits(&others, &closed, &HashSet::new()).len(), request_waits(&others, &none, &HashSet::new()).len());
    let _ = std::fs::remove_dir_all(&project);

    assert_eq!((with_closed, with_none), (0, 1));
  }

  #[test]
  fn a_row_the_window_presses_by_itself_waits_on_no_dialog() {
    let tab = SagaTab {
      project: PathBuf::from("/p"),
      saga: String::from("a"),
    };
    let rows = [(3, held_sign_off(3, "g")), (5, held_sign_off(5, "g"))];

    let waits = row_waits(&tab, 1, &rows, &|sign_off| sign_off.accept.iter().any(|word| word == "key3"));

    let targets: Vec<DialogTarget> = waits.into_iter().map(|waited| waited.target).collect();
    assert_eq!(targets, vec![DialogTarget::Row(5)]);
  }

  #[test]
  fn the_dialog_of_a_review_held_by_its_failing_fix_names_the_fix_and_why_it_was_held() {
    let status = "Gated\n  held    1. Review it\n  locked  2. Write the last file\n";
    let current = "Gated: held\nheld: 1. Review it (fix 1, Reproduce it: repro.txt is not a file)\nnext: tell the user these steps wait on them, then stop\n";
    let marks = "gated 1 agent_review\ngated 2 file_exists\n";
    let view = crate::parse::view(fixtures::exited(3, status), fixtures::exited(0, current), fixtures::exited(3, marks));
    let rows = row_sign_offs(&view, &fixtures::exited(0, NOTHING_CHANGED), &fixtures::key);

    let lines = dialog_lines(&rows[0].1, "gated", Some(&view));

    assert_eq!(lines, vec![String::from("Review it"), String::from("fix 1, Reproduce it: repro.txt is not a file")]);
  }

  #[test]
  fn a_request_reissued_under_a_new_id_opens_no_second_dialog() {
    let mut reissued = restore("r2");
    reissued.request = restore("r1").request;

    assert_eq!(newly_waiting(Some(&HashSet::from([restore("r1")])), &[reissued]).1, None);
  }

  #[test]
  fn a_sign_off_new_since_the_last_read_opens_its_dialog() {
    let before = HashSet::from([held("a", 3)]);

    let (_, opened) = newly_waiting(Some(&before), &[held("a", 3), held("a", 5)]);

    assert_eq!(opened, Some(held("a", 5)));
  }

  #[test]
  fn a_sign_off_the_last_read_showed_opens_no_dialog() {
    let before = HashSet::from([held("a", 3)]);

    let (_, opened) = newly_waiting(Some(&before), &[held("a", 3)]);

    assert_eq!(opened, None);
  }

  #[test]
  fn the_first_read_opens_no_dialog_but_remembers_what_waits() {
    let (seen, opened) = newly_waiting(None, &[held("a", 3)]);

    assert_eq!((seen, opened), (HashSet::from([held("a", 3)]), None));
  }

  #[test]
  fn a_sign_off_whose_dialog_opened_opens_no_dialog_on_the_next_read() {
    let (mut seen, opened) = newly_waiting(Some(&HashSet::new()), &[held("a", 5)]);
    seen.extend(opened);

    let (_, opened) = newly_waiting(Some(&seen), &[held("a", 5)]);

    assert_eq!(opened, None);
  }

  #[test]
  fn a_sign_off_whose_dialog_did_not_open_opens_on_the_next_read() {
    let (seen, _) = newly_waiting(Some(&HashSet::new()), &[held("a", 5)]);

    let (_, opened) = newly_waiting(Some(&seen), &[held("a", 5)]);

    assert_eq!(opened, Some(held("a", 5)));
  }

  #[test]
  fn two_sign_offs_arriving_together_open_one_after_the_other() {
    let (mut seen, first) = newly_waiting(Some(&HashSet::new()), &[held("a", 3), held("a", 5)]);
    seen.extend(first);

    let (_, second) = newly_waiting(Some(&seen), &[held("a", 3), held("a", 5)]);

    assert_eq!(second, Some(held("a", 5)));
  }

  #[test]
  fn a_held_step_on_the_header_is_its_row_not_a_second_sign_off() {
    let held = Waiting::Held { number: 4, goal: String::from("g") };

    assert_eq!((header_own(&held), header_own(&Waiting::Begin)), (false, true));
  }

  #[test]
  fn a_new_strip_request_opens_its_dialog() {
    let before = HashSet::from([held("a", 3)]);

    let (_, opened) = newly_waiting(Some(&before), &[held("a", 3), restore("r1")]);

    assert_eq!(opened, Some(restore("r1")));
  }

  fn begin(run: u64) -> Waited {
    Waited {
      waiting: Some(Waiting::Begin),
      target: DialogTarget::Header,
      run,
      ..held("a", 1)
    }
  }

  #[test]
  fn a_sign_off_whose_dialog_opened_opens_no_second_dialog_after_a_read_without_it() {
    let (mut seen, opened) = newly_waiting(Some(&HashSet::new()), &[held("a", 5)]);
    seen.extend(opened);
    let (seen, _) = newly_waiting(Some(&seen), &[]);

    assert_eq!(newly_waiting(Some(&seen), &[held("a", 5)]).1, None);
  }

  #[test]
  fn a_begin_whose_dialog_opened_opens_no_second_dialog_after_a_read_without_it() {
    let (mut seen, opened) = newly_waiting(Some(&HashSet::new()), &[begin(1)]);
    seen.extend(opened);
    let (gone, _) = newly_waiting(Some(&seen), &[]);

    let (_, opened) = newly_waiting(Some(&gone), &[begin(1)]);

    assert_eq!(opened, None);
  }

  #[test]
  fn a_new_run_s_begin_opens_its_dialog() {
    let (_, opened) = newly_waiting(Some(&HashSet::from([begin(1)])), &[begin(2)]);

    assert_eq!(opened, Some(begin(2)));
  }

  fn accept_filed(id: &str, saga: &str) -> Filed {
    Filed {
      id: String::from(id),
      tool: String::from("saga"),
      kind: String::from("accept"),
      title: format!("{}: accept changes", saga),
      detail: String::from("work already done changed outside saga; covers work"),
      saga: String::from(saga),
    }
  }

  #[test]
  fn a_saga_moved_by_a_shared_config_change_presses_the_request_another_saga_filed() {
    let preview = fixtures::exited(1, "changed config: saga.agent_review\nwas: a\nnow: b\n");
    let requests = [accept_filed("r-1", "alpha")];

    let shared = crate::socket::saga_request(&requests, "work", request_kinds(&preview, &View::NoSaga));

    assert_eq!(shared, Some(String::from("r-1")));
  }

  #[test]
  fn a_saga_whose_own_steps_changed_presses_only_its_own_request() {
    let preview = fixtures::exited(1, "changed 1. Plan\n");
    let requests = [accept_filed("r-1", "alpha")];

    assert_eq!(crate::socket::saga_request(&requests, "work", request_kinds(&preview, &View::NoSaga)), None);
    assert_eq!(
      crate::socket::saga_request(&[accept_filed("r-1", "alpha"), accept_filed("r-2", "work")], "work", request_kinds(&preview, &View::NoSaga)),
      Some(String::from("r-2"))
    );
  }

  #[test]
  fn one_request_shown_on_several_tabs_asks_once() {
    let mut asked = std::collections::HashSet::new();
    let press = [String::from("decide"), String::from("r-1"), String::from("accept")];

    let asks = [first_ask(&mut asked, &press), first_ask(&mut asked, &press)];

    assert_eq!(asks, [true, false]);
  }

  #[test]
  fn a_shared_config_accept_beside_an_unrelated_accept_presses_only_the_one_covering_the_saga() {
    let preview = fixtures::exited(1, "changed config: saga.agent_review\nwas: a\nnow: b\n");
    let mut unrelated = accept_filed("r-0", "aaa");
    unrelated.detail = String::from("work already done changed outside saga");
    let requests = [unrelated, accept_filed("r-1", "alpha")];

    assert_eq!(crate::socket::saga_request(&requests, "work", request_kinds(&preview, &View::NoSaga)), Some(String::from("r-1")));
    assert_eq!(crate::socket::saga_request(&requests, "other", request_kinds(&preview, &View::NoSaga)), None);
  }

  #[test]
  fn a_shared_config_dialog_dismissed_on_one_tab_stays_closed_when_another_tab_comes_first() {
    let sign_off = SignOff {
      waiting: Waiting::ChangedConfig(Vec::new()),
      accept: vec![String::from("decide"), String::from("r-1"), String::from("accept")],
      reject: Some(vec![String::from("decide"), String::from("r-1"), String::from("reject")]),
    };
    let tab = |saga: &str| SagaTab {
      project: PathBuf::from("/p"),
      saga: String::from(saga),
    };
    let (mut seen, first) = newly_waiting(Some(&HashSet::new()), &[header_waited(&tab("alpha"), 1, &sign_off)]);
    seen.extend(first.clone());

    let other = SignOff {
      waiting: Waiting::ChangedConfig(config_changes("changed config: saga.agent_review\nwas: older\nnow: b\n")),
      ..sign_off.clone()
    };
    let (_, again) = newly_waiting(Some(&seen), &[header_waited(&tab("work"), 2, &other), header_waited(&tab("alpha"), 1, &sign_off)]);

    assert!(first.is_some());
    assert_eq!(again, None);
  }
}

use crate::parse;
use crate::parse::{Current, Kind, Mark, Question, Run, View};
use crate::reason::Reason;
use crate::socket::Filed;
use crate::tabs::{Lifecycle, SagaTab};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type BandRow = (String, String);

pub(crate) fn band(current: Option<&Current>, total: usize, mark: Option<Mark>) -> Vec<BandRow> {
  let row = |label: &str, value: String| (String::from(label), value);
  let Some(current) = current else {
    return vec![row("state", format!("complete: all {} steps passed", total))];
  };
  if current.question.as_ref().is_some_and(|question| question.kind == Kind::End) {
    return vec![
      row("gate", String::from("end requested; the saga waits for your press")),
      row("next", String::from("press End to finish the run for good, or Keep to carry on")),
    ];
  }
  if current.waiting {
    return vec![
      row("begin", String::from("the saga waits for you to begin it; nothing runs until then")),
      row("next", String::from("press Begin once the plan is settled; edits until then need no accept")),
    ];
  }
  if matches!(current.state, Lifecycle::User | Lifecycle::Paused) {
    let stop = current.stop.clone().unwrap_or_else(|| String::from("paused until saga go takes it up again"));
    return vec![row("stop", stop)];
  }
  let mut rows = vec![row(mark.map_or("gate", parse::mark_word), gate_text(current, mark))];
  rows.extend(current.open.iter().map(|finding| row("finding", finding.clone())));
  rows.push(row("next", current.next.clone()));
  rows
}

fn gate_text(current: &Current, mark: Option<Mark>) -> String {
  let check = current.check.strip_prefix("command ").unwrap_or(&current.check);
  match current.running.as_deref().and_then(|running| running.split(' ').next()) {
    Some("review") => String::from("reviewing"),
    Some("build") => String::from("building, the builder writes the change"),
    Some(_) => format!("checking: {}", check),
    None if matches!(mark, Some(Mark::Review | Mark::User)) && !current.open.is_empty() => {
      format!("round {} rejected, {} findings open", current.round.saturating_sub(1).max(1), current.open.len())
    }
    None if mark == Some(Mark::Review) => String::from("waiting, the run hands it to the reviewer"),
    None if mark == Some(Mark::Build) => String::from("waiting, the run hands it to the builder"),
    None if mark == Some(Mark::User) => String::from("waits for your sign-off, accept or reject"),
    None => String::from(check),
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Waiting {
  Changed(Vec<String>),
  End(String),
  Step { number: usize, goal: String, reason: Option<String> },
  Failed { number: usize, goal: String, failure: String },
  Complete,
  Begin,
}

impl Waiting {
  pub(crate) fn step(&self) -> Option<usize> {
    match self {
      Waiting::Step { number, .. } | Waiting::Failed { number, .. } => Some(*number),
      _ => None,
    }
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Answer {
  Accept,
  Reject(String),
}

impl Answer {
  pub(crate) fn accepts(&self) -> bool {
    *self == Answer::Accept
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct SignOff {
  pub(crate) waiting: Waiting,
  pub(crate) accept: Vec<String>,
  pub(crate) reject: Option<String>,
}

#[derive(Debug, PartialEq, Clone, Default)]
pub(crate) struct SignOffs {
  pub(crate) sign_off: Option<SignOff>,
  pub(crate) agent: Option<Result<crate::tabs::AgentRead, String>>,
  pub(crate) agent_step: Option<usize>,
  pub(crate) screens: Vec<(usize, Vec<crate::screens::Screen>)>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Focus {
  Reject,
  Accept,
  Reason,
}

pub(crate) fn answer_command(id: &str, answer: &Answer) -> Vec<String> {
  let words = |verb: &str| vec![String::from(verb), String::from("--id"), String::from(id)];
  match answer {
    Answer::Accept => words("accept"),
    Answer::Reject(reason) => words("reject").into_iter().chain([reason.clone()]).collect(),
  }
}

fn asking(id: &str, waiting: Waiting) -> SignOff {
  SignOff {
    waiting,
    accept: answer_command(id, &Answer::Accept),
    reject: Some(String::from(id)),
  }
}

pub(crate) fn sign_off(name: &str, run: u64, view: &View, requests: &[Filed]) -> Option<SignOff> {
  match view {
    View::Saga { current: Some(current), .. } => {
      let question = current.question.as_ref()?;
      Some(asking(&question.id, asked(question, current)?))
    }
    View::Saga { state: Lifecycle::Complete, .. } => {
      let close = ["end", "--reason", "complete", "--run", &run.to_string(), name].map(String::from);
      Some(SignOff {
        waiting: Waiting::Complete,
        accept: close.to_vec(),
        reject: None,
      })
    }
    View::Refused(_) => {
      let filed = requests.iter().filter(|filed| filed.tool == "saga" && filed.saga == name);
      filed.filter_map(|filed| Some(asking(&filed.id, filed_waiting(filed)?))).next()
    }
    _ => None,
  }
}

fn asked(question: &Question, current: &Current) -> Option<Waiting> {
  let (goal, title) = (current.goal.clone(), question.title.clone());
  Some(match question.kind {
    Kind::Begin => Waiting::Begin,
    Kind::Edit => Waiting::Changed(question.detail.clone()),
    Kind::End => Waiting::End(title),
    Kind::SignOff => Waiting::Step { number: current.number?, goal, reason: None },
    Kind::Escalated => Waiting::Step {
      number: current.number?,
      goal,
      reason: Some(title),
    },
    Kind::Capped => Waiting::Failed {
      number: current.number?,
      goal,
      failure: title,
    },
    Kind::Restore => return None,
  })
}

fn filed_waiting(filed: &Filed) -> Option<Waiting> {
  let detail = filed.detail.clone();
  let step = || {
    let (number, goal) = filed.title.split_once(": step ")?.1.split_once(". ")?;
    Some((number.parse().ok()?, String::from(goal)))
  };
  Some(match parse::kind_named(&filed.kind)? {
    Kind::Begin => Waiting::Begin,
    Kind::Edit => Waiting::Changed(detail.lines().map(String::from).collect()),
    Kind::End => Waiting::End(detail),
    Kind::SignOff | Kind::Escalated => {
      let (number, goal) = step()?;
      let reason = Some(detail).filter(|reason| !reason.is_empty());
      Waiting::Step { number, goal, reason }
    }
    Kind::Capped => {
      let (number, goal) = step()?;
      Waiting::Failed { number, goal, failure: detail }
    }
    Kind::Restore => return None,
  })
}

pub(crate) fn focus_moved(focus: Focus, rejectable: bool, back: bool) -> Focus {
  match (focus, back) {
    _ if !rejectable => Focus::Accept,
    (Focus::Accept, _) | (Focus::Reason, true) => Focus::Reject,
    (Focus::Reject, _) | (Focus::Reason, false) => Focus::Accept,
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

pub(crate) fn press(busy: &Busy, tab: &SagaTab, run: u64, sign_off: &SignOff, answer: &Answer) -> Option<(Busy, Vec<String>)> {
  if busy.contains_key(tab) {
    return None;
  }
  let command = match answer {
    Answer::Accept => sign_off.accept.clone(),
    reject => answer_command(sign_off.reject.as_ref()?, reject),
  };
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

pub(crate) fn header_line(waiting: &Waiting) -> Option<String> {
  match waiting {
    Waiting::Complete => Some(String::from("Saga complete: Accept closes it")),
    Waiting::Changed(losses) => {
      let opening = "the saga changed: Accept takes the change";
      Some(std::iter::once(opening).chain(losses.iter().map(String::as_str)).collect::<Vec<_>>().join("\n"))
    }
    _ => None,
  }
}

pub(crate) fn button_labels(waiting: &Waiting) -> (&'static str, &'static str) {
  match waiting {
    Waiting::End(_) => ("Keep", "End"),
    Waiting::Begin => ("Reject", "Begin"),
    _ => ("Reject", "Accept"),
  }
}

pub(crate) fn request_labels(kind: &str) -> (&'static str, &'static str) {
  match kind {
    "end" => ("Keep", "End"),
    "restore" => ("Leave", "Restore"),
    _ => ("Reject", "Accept"),
  }
}

pub(crate) fn dialog_answer(accept: bool, reason: &Reason) -> Option<Answer> {
  if accept { Some(Answer::Accept) } else { reason.sent().map(Answer::Reject) }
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

const CAPPED_ANSWERS: &str = "Accept runs the check again; Reject hands it to the agent";

pub(crate) fn dialog_lines(waiting: &Waiting, saga: &str) -> Vec<String> {
  match waiting {
    Waiting::End(reason) => vec![reason.clone()],
    Waiting::Step { goal, reason, .. } => std::iter::once(goal).chain(reason).cloned().collect(),
    Waiting::Failed { goal, failure, .. } => vec![goal.clone(), failure.clone(), String::from(CAPPED_ANSWERS)],
    Waiting::Changed(losses) => std::iter::once(String::from(saga)).chain(losses.iter().cloned()).collect(),
    Waiting::Complete | Waiting::Begin => vec![String::from(saga)],
  }
}

pub(crate) fn sign_off_title(waiting: &Waiting) -> String {
  match waiting {
    Waiting::Changed(_) => String::from("CHANGED SAGA"),
    Waiting::End(_) => String::from("END SAGA"),
    Waiting::Step { number, .. } => format!("STEP {}", number),
    Waiting::Failed { number, .. } => format!("FAILED STEP {}", number),
    Waiting::Complete => String::from("COMPLETE"),
    Waiting::Begin => String::from("WAITING"),
  }
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) enum DialogTarget {
  Saga,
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

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) struct Waited {
  pub(crate) tab: Option<SagaTab>,
  pub(crate) target: DialogTarget,
  pub(crate) asked: String,
}

fn same_ask(one: &Waited, other: &Waited) -> bool {
  one.tab == other.tab && one.asked == other.asked
}

pub(crate) fn newly_waiting(seen: Option<&HashSet<Waited>>, now: &[Waited]) -> (HashSet<Waited>, Option<Waited>) {
  let Some(seen) = seen else { return (now.iter().cloned().collect(), None) };
  let new = now.iter().find(|waited| !seen.iter().any(|old| same_ask(old, waited)));
  (seen.clone(), new.cloned())
}

pub(crate) fn saga_waited(tab: &SagaTab, sign_off: &SignOff) -> Waited {
  Waited {
    tab: Some(tab.clone()),
    target: DialogTarget::Saga,
    asked: sign_off.accept.join(" "),
  }
}

pub(crate) fn request_waits(others: &[(PathBuf, Vec<Filed>)], tabs: &crate::tabs::SagaTabs, pending: &HashSet<String>) -> Vec<Waited> {
  let shown = crate::socket::asked_requests(others, &crate::tabs::known(tabs));
  let mut now = Vec::new();
  for (project, filed) in others {
    let waits = |request: &&Filed| shown.contains(&(project.clone(), request.tool.clone(), request.id.clone())) && !pending.contains(&request.id);
    for request in filed.iter().filter(waits) {
      let target = DialogTarget::Request {
        project: project.clone(),
        tool: request.tool.clone(),
        id: request.id.clone(),
      };
      let named = if request.tool == "saga" { &request.id } else { &request.title };
      let asked = [&project.display().to_string(), &request.tool, &request.kind, named].map(String::as_str).join("\t");
      now.push(Waited { tab: None, target, asked });
    }
  }
  now
}

pub(crate) const OPENING_FOCUS: Focus = Focus::Accept;

pub(crate) fn dialog_hint(labels: (&str, &str), focus: Focus) -> String {
  let focused = match focus {
    Focus::Accept => labels.1,
    Focus::Reject | Focus::Reason => labels.0,
  };
  format!("Tab and Shift+Tab choose, Enter presses {}, Esc closes", focused)
}

pub(crate) fn request_title(tool: &str) -> String {
  format!("REQUEST FROM {}", tool.to_uppercase())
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
    assert_eq!(dialog_source(&DialogTarget::Saga, Some(&tab), None), Some(String::from("saga / work")));
    assert_eq!(dialog_source(&DialogTarget::Saga, None, None), None);
  }

  #[test]
  fn a_saga_end_or_restore_request_dialog_names_the_saga_it_concerns() {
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
  use crate::fixtures::{asking, asks};
  use crate::{fixtures, parse, socket};

  fn pair(waiting: Waiting) -> SignOff {
    SignOff {
      waiting,
      accept: vec![String::from("accept")],
      reject: Some(String::from("id")),
    }
  }

  #[test]
  fn a_sign_off_dialog_closed_without_a_press_is_dismissed() {
    assert_eq!(dismissal(Some(&DialogTarget::Saga)), Some(DialogTarget::Saga));
  }

  #[test]
  fn closing_with_no_sign_off_dialog_open_dismisses_nothing() {
    assert_eq!(dismissal(None), None);
  }

  #[test]
  fn every_dialog_opens_on_its_affirmative_button() {
    assert_eq!(OPENING_FOCUS, Focus::Accept);
  }

  #[test]
  fn an_open_dialog_acts_only_on_the_saga_run_and_request_it_was_opened_on() {
    let sign_off = pair(Waiting::Begin);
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
      reject: Some(String::from("other id")),
      ..sign_off.clone()
    };
    let details_changed = SignOff {
      waiting: Waiting::End(String::from("another reason")),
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
  fn a_saga_end_is_titled_end_saga_and_a_request_by_its_tool() {
    assert_eq!(sign_off_title(&Waiting::End(String::from("why"))), "END SAGA");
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
      accept: vec![String::from("end")],
      reject: None,
    };
    let (busy, _) = super::press(&super::Busy::new(), &pressed, 7, &sign_off, &Answer::Accept).unwrap();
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
  fn the_gate_row_carries_the_active_number() {
    let listed = vec![(String::from("gate"), String::from("checking")), (String::from("next"), String::from("work"))];

    let rows = band_rows(listed, Some(10));

    let expected = vec![(String::from("gate"), String::from("10"), String::from("checking")), (String::from("next"), String::new(), String::from("work"))];
    assert_eq!(rows, expected);
  }

  #[test]
  fn a_dialog_accepts_with_no_reason_and_rejects_only_with_a_written_one() {
    let mut reason = Reason::default();
    assert_eq!([dialog_answer(true, &reason), dialog_answer(false, &reason)], [Some(Answer::Accept), None]);

    reason.insert("too wide");
    assert_eq!(dialog_answer(false, &reason), Some(Answer::Reject(String::from("too wide"))));
  }

  #[test]
  fn a_request_s_labels_say_what_its_kind_decides() {
    assert_eq!(["end", "restore", "changed"].map(request_labels), [("Keep", "End"), ("Leave", "Restore"), ("Reject", "Accept")]);
  }

  #[test]
  fn an_end_request_reads_keep_and_end() {
    let waiting = Waiting::End(String::from("done with it"));

    assert_eq!(button_labels(&waiting), ("Keep", "End"));
  }

  #[test]
  fn a_complete_saga_names_what_its_header_accept_does() {
    assert_eq!(header_line(&Waiting::Complete), Some(String::from("Saga complete: Accept closes it")));
  }

  #[test]
  fn changed_work_names_what_its_header_accept_takes() {
    let line = header_line(&Waiting::Changed(Vec::new()));

    assert_eq!(line, Some(String::from("the saga changed: Accept takes the change")));
  }

  #[test]
  fn a_tool_the_window_cannot_run_is_named_in_its_failure() {
    assert_eq!(tool_failure(&Run::NotFound, "other"), Some(String::from("other not found on the window's PATH")));
  }

  #[test]
  fn a_pressed_end_is_named_end() {
    assert_eq!(pressed_label(&Waiting::End(String::from("old")), true), "End");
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
  fn a_press_runs_its_button_s_command_and_marks_the_saga_busy() {
    let found = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), &Answer::Accept);

    let mut busy = Busy::new();
    busy.insert(fixtures::pressed_tab(), Pressing { run: 7, exited_at: None });
    assert_eq!(found, Some((busy, fixtures::args(&["accept", "--id", "91b7"]))));
  }

  #[test]
  fn a_reject_press_runs_reject_s_command() {
    let (_, command) = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), &Answer::Reject(String::from("not yet"))).expect("the reject press runs");

    assert_eq!(command, fixtures::args(&["reject", "--id", "91b7", "not yet"]));
  }

  #[test]
  fn a_second_press_while_the_first_command_runs_does_nothing() {
    let (busy, _) = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), &Answer::Accept).expect("the first press runs");

    assert_eq!(press(&busy, &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), &Answer::Reject(String::from("not yet"))), None);
  }

  #[test]
  fn a_press_on_another_saga_runs_while_one_saga_is_busy() {
    let (busy, _) = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), &Answer::Accept).expect("the first press runs");

    assert!(press(&busy, &fixtures::tab("/a", "other"), 3, &fixtures::review_sign_off(), &Answer::Accept).is_some());
  }

  #[test]
  fn reject_runs_nothing_where_no_reject_is_shown() {
    let shown = SignOff { reject: None, ..fixtures::review_sign_off() };

    assert_eq!(press(&Busy::new(), &fixtures::pressed_tab(), 7, &shown, &Answer::Reject(String::from("not yet"))), None);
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
  fn a_failed_button_with_no_stderr_shows_its_first_line_of_output() {
    assert_eq!(button_failure(&fixtures::exited(1, "not yet: 2 findings open\nnext: fix\n")), Some(String::from("not yet: 2 findings open")));
  }

  #[test]
  fn a_button_whose_command_succeeds_shows_no_failure() {
    assert_eq!(button_failure(&fixtures::exited(0, "passed step 2\n")), None);
  }

  #[test]
  fn a_drop_of_a_started_saga_whose_tab_is_closed_waits_on_no_dialog_as_the_strip_hides_it() {
    let project = fixtures::socket_folder("closed-drop");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/old.toml"), "").unwrap();
    let drop = crate::socket::Filed {
      id: String::from("d1"),
      tool: String::from("saga"),
      kind: String::from("end"),
      title: String::from("old: end"),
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
  fn a_sign_off_new_since_the_last_read_opens_its_dialog() {
    let before = HashSet::from([asked_on("a", 3)]);

    let (_, opened) = newly_waiting(Some(&before), &[asked_on("a", 3), asked_on("a", 5)]);

    assert_eq!(opened, Some(asked_on("a", 5)));
  }

  #[test]
  fn a_sign_off_the_last_read_showed_opens_no_dialog() {
    let before = HashSet::from([asked_on("a", 3)]);

    let (_, opened) = newly_waiting(Some(&before), &[asked_on("a", 3)]);

    assert_eq!(opened, None);
  }

  #[test]
  fn the_first_read_opens_no_dialog_but_remembers_what_waits() {
    let (seen, opened) = newly_waiting(None, &[asked_on("a", 3)]);

    assert_eq!((seen, opened), (HashSet::from([asked_on("a", 3)]), None));
  }

  #[test]
  fn a_sign_off_whose_dialog_opened_opens_no_dialog_on_the_next_read() {
    let (mut seen, opened) = newly_waiting(Some(&HashSet::new()), &[asked_on("a", 5)]);
    seen.extend(opened);

    let (_, opened) = newly_waiting(Some(&seen), &[asked_on("a", 5)]);

    assert_eq!(opened, None);
  }

  #[test]
  fn a_sign_off_whose_dialog_did_not_open_opens_on_the_next_read() {
    let (seen, _) = newly_waiting(Some(&HashSet::new()), &[asked_on("a", 5)]);

    let (_, opened) = newly_waiting(Some(&seen), &[asked_on("a", 5)]);

    assert_eq!(opened, Some(asked_on("a", 5)));
  }

  #[test]
  fn two_sign_offs_arriving_together_open_one_after_the_other() {
    let (mut seen, first) = newly_waiting(Some(&HashSet::new()), &[asked_on("a", 3), asked_on("a", 5)]);
    seen.extend(first);

    let (_, second) = newly_waiting(Some(&seen), &[asked_on("a", 3), asked_on("a", 5)]);

    assert_eq!(second, Some(asked_on("a", 5)));
  }

  #[test]
  fn a_new_strip_request_opens_its_dialog() {
    let before = HashSet::from([asked_on("a", 3)]);

    let (_, opened) = newly_waiting(Some(&before), &[asked_on("a", 3), restore("r1")]);

    assert_eq!(opened, Some(restore("r1")));
  }

  #[test]
  fn a_sign_off_whose_dialog_opened_opens_no_second_dialog_after_a_read_without_it() {
    let (mut seen, opened) = newly_waiting(Some(&HashSet::new()), &[asked_on("a", 5)]);
    seen.extend(opened);
    let (seen, _) = newly_waiting(Some(&seen), &[]);

    assert_eq!(newly_waiting(Some(&seen), &[asked_on("a", 5)]).1, None);
  }

  fn asked_on(tab: &str, question: usize) -> Waited {
    Waited {
      tab: Some(fixtures::tab("/p", tab)),
      target: DialogTarget::Saga,
      asked: format!("accept --id {}", question),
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
      target,
      asked: format!("/p\tsaga\trestore\t{}", id),
    }
  }

  fn step(reason: Option<&str>) -> Waiting {
    Waiting::Step {
      number: 2,
      goal: String::from("Show it"),
      reason: reason.map(String::from),
    }
  }

  fn failed() -> Waiting {
    Waiting::Failed {
      number: 2,
      goal: String::from("Show it"),
      failure: String::from("failed 3 times: `exit 1` exited with 1"),
    }
  }

  fn waits(view: &View) -> Option<Waiting> {
    sign_off("plan", 7, view, &[]).map(|found| found.waiting)
  }

  fn refused() -> View {
    View::Refused(String::from("sagas/demo.toml is not a valid saga"))
  }

  fn filed(kind: &str, title: &str, detail: &str) -> Filed {
    Filed {
      id: String::from("d1"),
      tool: String::from("saga"),
      kind: String::from(kind),
      title: String::from(title),
      detail: String::from(detail),
      saga: String::from("demo"),
    }
  }

  #[test]
  fn each_question_waits_as_what_its_buttons_decide() {
    let found = [
      "sign-off: Show it",
      "escalated: which key wins",
      "capped: failed 3 times: `exit 1` exited with 1",
      "end: superseded",
      "edit: plan: changed saga",
      "begin: plan",
    ]
    .map(|stop| waits(&asking(stop)));

    let expected = [step(None), step(Some("which key wins")), failed(), Waiting::End(String::from("superseded")), Waiting::Changed(Vec::new()), Waiting::Begin];
    assert_eq!(found, expected.map(Some));
  }

  #[test]
  fn a_question_s_buttons_answer_the_id_the_read_printed() {
    assert_eq!(sign_off("plan", 7, &asking("sign-off: Show it"), &[]), Some(fixtures::review_sign_off()));
    assert_eq!(answer_command("91b7", &Answer::Reject(String::from("too wide"))), ["reject", "--id", "91b7", "too wide"]);
  }

  #[test]
  fn a_running_saga_and_a_paused_one_wait_on_no_one() {
    let running = fixtures::polled(fixtures::AT_2, fixtures::ON_2);
    let paused = fixtures::polled(fixtures::AT_2, "Saga: paused at step 2 of 3\ngoal: Review it\nnext: tell the user the saga is paused, then stop\n");

    assert_eq!([waits(&running), waits(&paused)], [None, None]);
  }

  #[test]
  fn a_complete_saga_is_closed_by_ending_its_run_and_cannot_be_rejected() {
    let shown = fixtures::polled("Saga\n  passed  1. Write it\ncomplete\n", "Saga: complete\n");

    let expected = SignOff {
      waiting: Waiting::Complete,
      accept: fixtures::args(&["end", "--reason", "complete", "--run", "7", "plan"]),
      reject: None,
    };
    assert_eq!(sign_off("plan", 7, &shown, &[]), Some(expected));
  }

  #[test]
  fn a_refused_saga_takes_its_question_from_the_request_it_filed() {
    let requests = [
      filed("end", "demo: end", "superseded"),
      filed("edit", "demo: changed saga", "removes First: passed"),
      filed("begin", "demo: begin", "begins sagas/demo.toml"),
      filed("escalated", "demo: step 2. Show it", "which key wins"),
      filed("capped", "demo: step 2. Show it", "failed 3 times: `exit 1` exited with 1"),
    ];

    let found = requests.map(|request| sign_off("demo", 7, &refused(), &[request]).map(|found| found.waiting));

    let edit = Waiting::Changed(vec![String::from("removes First: passed")]);
    let expected = [Waiting::End(String::from("superseded")), edit, Waiting::Begin, step(Some("which key wins")), failed()];
    assert_eq!(found, expected.map(Some));
  }

  #[test]
  fn a_refused_saga_is_never_answered_by_another_saga_s_or_tool_s_request() {
    let other = Filed {
      tool: String::from("other"),
      ..filed("end", "demo: end", "")
    };
    let restore = filed("restore", "restore demo run 3", "");

    assert_eq!(sign_off("plan", 7, &refused(), &[filed("end", "demo: end", "")]), None);
    assert_eq!(sign_off("demo", 7, &refused(), &[other, restore]), None);
  }

  #[test]
  fn an_edit_losing_begun_work_names_each_loss_in_the_header_and_the_dialog() {
    let block = asks("edit: plan: changed saga", &["removes First: passed", "shortens Body: 1 step, was 3"]);
    let found = waits(&fixtures::polled(fixtures::AT_2, &block)).expect("a question");

    assert_eq!(header_line(&found).as_deref(), Some("the saga changed: Accept takes the change\nremoves First: passed\nshortens Body: 1 step, was 3"));
    assert_eq!(
      (sign_off_title(&found).as_str(), dialog_lines(&found, "plan")),
      ("CHANGED SAGA", fixtures::args(&["plan", "removes First: passed", "shortens Body: 1 step, was 3"]))
    );
  }

  #[test]
  fn each_dialog_names_what_it_waits_on_and_what_a_capped_one_s_buttons_do() {
    let lines = [step(None), step(Some("which key wins")), failed(), Waiting::End(String::from("replaced")), Waiting::Begin].map(|waiting| dialog_lines(&waiting, "plan").join("; "));

    let capped = "Show it; failed 3 times: `exit 1` exited with 1; Accept runs the check again; Reject hands it to the agent";
    assert_eq!(lines, ["Show it", "Show it; which key wins", capped, "replaced", "plan"]);
  }

  #[test]
  fn each_dialog_s_title_names_its_kind_and_step() {
    let titles = [step(None), failed(), Waiting::Changed(Vec::new()), Waiting::Complete, Waiting::Begin].map(|waiting| sign_off_title(&waiting));

    assert_eq!(titles, ["STEP 2", "FAILED STEP 2", "CHANGED SAGA", "COMPLETE", "WAITING"]);
  }

  #[test]
  fn tab_steps_between_the_two_buttons_and_out_of_the_reason_field() {
    let stepped = |focus, back| focus_moved(focus, true, back);

    assert_eq!([stepped(Focus::Accept, false), stepped(Focus::Reject, false)], [Focus::Reject, Focus::Accept]);
    assert_eq!([stepped(Focus::Accept, true), stepped(Focus::Reject, true)], [Focus::Reject, Focus::Accept]);
    assert_eq!([stepped(Focus::Reason, false), stepped(Focus::Reason, true)], [Focus::Accept, Focus::Reject]);
    assert_eq!(focus_moved(Focus::Accept, false, false), Focus::Accept);
  }

  #[test]
  fn the_hint_names_what_enter_presses_from_a_button_or_the_reason_field() {
    let hints = [Focus::Accept, Focus::Reject, Focus::Reason].map(|focus| dialog_hint(button_labels(&Waiting::End(String::new())), focus));

    assert_eq!(hints, ["End", "Keep", "Keep"].map(|label| format!("Tab and Shift+Tab choose, Enter presses {}, Esc closes", label)));
  }

  #[test]
  fn the_band_says_what_stopped_a_saga_waiting_on_the_user_or_paused() {
    let rows = |text: &str| band(parse::parse_current(text).as_ref(), 3, Some(Mark::User));

    assert_eq!(rows(&asks("sign-off: Show it", &[])), vec![(String::from("stop"), String::from("sign-off: Show it"))]);
    assert_eq!(rows("Saga: paused at step 2 of 3\ngoal: Show it\n"), vec![(String::from("stop"), String::from("paused until saga go takes it up again"))]);
  }

  #[test]
  fn the_band_of_an_asked_end_tells_the_user_to_press_end_or_keep() {
    let rows = band(parse::parse_current(&asks("end: superseded", &[])).as_ref(), 3, Some(Mark::Check));

    let values: Vec<&str> = rows.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(values, ["end requested; the saga waits for your press", "press End to finish the run for good, or Keep to carry on"]);
  }

  #[test]
  fn the_band_of_a_saga_waiting_to_begin_shows_no_gate() {
    let rows = band(parse::parse_current("Plan: waits for the user to begin it\nstop: begin: Plan\nid: b1\n").as_ref(), 1, None);

    let labels: Vec<&str> = rows.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, ["begin", "next"]);
  }

  #[test]
  fn a_step_the_user_rejected_shows_its_reason_as_the_open_finding() {
    let rows = band(
      parse::parse_current("Saga: stopped at step 2 of 3, for the agent, round 2\nstop: rejected by the user\ngoal: Show it\nfinding: 1. too wide\n\nnext: fix each finding, then run saga go\n").as_ref(),
      3,
      Some(Mark::User),
    );

    let expected = [("user gate", "round 1 rejected, 1 findings open"), ("finding", "1. too wide"), ("next", "fix each finding, then run saga go")];
    assert_eq!(rows, expected.map(|(label, value)| (String::from(label), String::from(value))));
  }

  #[test]
  fn another_tool_s_request_waits_by_its_title_and_saga_s_own_by_its_id() {
    let project = PathBuf::from("/p");
    let request = |tool: &str, kind: &str, id: &str| Filed {
      id: String::from(id),
      tool: String::from(tool),
      kind: String::from(kind),
      title: String::from("restore old run 3"),
      detail: String::new(),
      saga: String::from("old"),
    };
    let requests = vec![request("other", "changed", "o1"), request("other", "changed", "o2"), request("saga", "restore", "r1")];

    let waits = request_waits(&[(project, requests)], &fixtures::tabs(&[], 0), &HashSet::from([String::from("o2")]));

    let asked: Vec<&str> = waits.iter().map(|waited| waited.asked.as_str()).collect();
    assert_eq!(asked, ["/p\tother\tchanged\trestore old run 3", "/p\tsaga\trestore\tr1"]);
  }

  #[test]
  fn a_question_asked_again_under_a_new_id_opens_its_dialog_again() {
    let tab = fixtures::tab("/p", "plan");
    let first = saga_waited(&tab, &asking_id("a1"));

    let (_, opened) = newly_waiting(Some(&HashSet::from([first])), &[saga_waited(&tab, &asking_id("a2"))]);

    assert_eq!(opened, Some(saga_waited(&tab, &asking_id("a2"))));
  }

  fn asking_id(id: &str) -> SignOff {
    super::asking(id, Waiting::Begin)
  }

  #[test]
  fn a_question_about_a_step_names_its_number_and_one_about_the_saga_names_none() {
    let failed = Waiting::Failed {
      number: 4,
      goal: String::new(),
      failure: String::new(),
    };

    assert_eq!((crate::fixtures::review_sign_off().waiting.step(), failed.step(), Waiting::Begin.step()), (Some(2), Some(4), None));
  }

  #[test]
  fn only_an_accept_accepts() {
    assert!(Answer::Accept.accepts());
    assert!(!Answer::Reject(String::from("too wide")).accepts());
  }

  #[test]
  fn a_view_that_could_not_be_read_and_a_restore_offer_no_sign_off() {
    let offered = [View::NotFound, crate::fixtures::asking("restore: plan run 3")].map(|view| sign_off("saga", 1, &view, &[]));

    assert_eq!(offered, [None, None]);
  }
}

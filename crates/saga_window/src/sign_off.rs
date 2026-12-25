use crate::parse;
use crate::parse::{ChapterLine, Current, Label, Mark, Run, View};
use crate::socket::Filed;
use crate::system;
use crate::tabs::{Lifecycle, SagaTab};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type BandRow = (String, String);

pub(crate) fn band(current: Option<&Current>, chapters: &[ChapterLine], mark: Option<Mark>) -> Vec<BandRow> {
  let row = |label: &str, value: String| (String::from(label), value);
  let Some(current) = current else {
    let (passed, skipped) = (parse::labeled(chapters, &Label::Passed), parse::labeled(chapters, &Label::Skipped));
    let told = match skipped {
      0 => format!("complete: all {} steps passed", passed),
      _ => format!("complete: {} steps passed, {} skipped", passed, skipped),
    };
    return vec![row("state", told)];
  };
  if let Some(why) = current.stop.as_deref().and_then(|stop| stop.strip_prefix("stuck: ")) {
    return vec![row("stuck", String::from(why)), row("next", current.next.clone())];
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
    Some("review") if mark == Some(Mark::User) => String::from("reviewing for you"),
    Some("review") => String::from("reviewing"),
    Some("when") => String::from("asking whether the step is needed"),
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
  Step { number: usize, title: String },
  Complete,
}

impl Waiting {
  pub(crate) fn step(&self) -> Option<usize> {
    match self {
      Waiting::Step { number, .. } => Some(*number),
      Waiting::Complete => None,
    }
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Answer {
  Accept,
  Reject,
}

const REJECTED: &str = "ask the user in the chat what to change";

impl Answer {
  pub(crate) fn pressed(accept: bool) -> Answer {
    if accept { Answer::Accept } else { Answer::Reject }
  }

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
}

impl Focus {
  pub(crate) fn on(accept: bool) -> Focus {
    if accept { Focus::Accept } else { Focus::Reject }
  }
}

pub(crate) fn answer_command(id: &str, answer: &Answer) -> Vec<String> {
  let words = |verb: &str| vec![String::from(verb), String::from("--id"), String::from(id)];
  match answer {
    Answer::Accept => words("accept"),
    Answer::Reject => words("reject").into_iter().chain([String::from(REJECTED)]).collect(),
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
      let (id, number) = (current.question.as_ref()?, current.number?);
      Some(asking(
        id,
        Waiting::Step {
          number,
          title: current.prompt.split_whitespace().collect::<Vec<&str>>().join(" "),
        },
      ))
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
      filed.filter_map(|filed| Some(asking(&filed.id, filed_step(filed)?))).next()
    }
    _ => None,
  }
}

fn filed_step(filed: &Filed) -> Option<Waiting> {
  let (number, title) = filed.title.split_once(": step ")?.1.split_once(". ").filter(|_| filed.kind == "sign-off")?;
  Some(Waiting::Step {
    number: number.parse().ok()?,
    title: String::from(title),
  })
}

pub(crate) fn focus_moved(focus: Focus, rejectable: bool) -> Focus {
  Focus::on(!rejectable || focus == Focus::Reject)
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

pub(crate) fn restart_arguments(all: bool, projects: &[PathBuf]) -> Vec<std::ffi::OsString> {
  let every = all.then(|| std::ffi::OsString::from("--all"));
  every.into_iter().chain(projects.iter().map(|project| project.as_os_str().to_owned())).collect()
}

pub(crate) fn restart(executable: &Path, all: bool, projects: &[PathBuf], save: &mut dyn FnMut()) -> String {
  save();
  let mut command = Command::new(executable);
  command.args(restart_arguments(all, projects));
  let error = system::replaced_by(command);
  format!("cannot start the new build {}: {}", executable.display(), error)
}

pub(crate) fn standing_at(path: &Path) -> Option<Standing> {
  let metadata = fs::metadata(path).ok()?;
  Some(Standing {
    inode: system::build_of(&metadata)?,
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

pub(crate) fn carrying_on(saga: &str, command: &[String], result: &Run) -> Option<Vec<String>> {
  let accepted = matches!(crate::socket::pressed(command), Some((_, "accept"))) && button_failure(result).is_none();
  accepted.then(|| ["go", "--saga", saga, "--carry-on"].map(String::from).to_vec())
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
    _ => None,
  }
}

pub(crate) const LABELS: (&str, &str) = ("Reject", "Accept");

pub(crate) fn pressed_label(accept: bool) -> &'static str {
  if accept { LABELS.1 } else { LABELS.0 }
}

pub(crate) fn band_rows(listed: Vec<(String, String)>, active: Option<usize>) -> Vec<(String, String, String)> {
  let numbered = |(index, (label, value)): (usize, (String, String))| {
    let number = active.filter(|_| index == 0).map(|active| active.to_string()).unwrap_or_default();
    (label, number, value)
  };
  listed.into_iter().enumerate().map(numbered).collect()
}

pub(crate) fn dialog_line(waiting: &Waiting, saga: &str) -> String {
  match waiting {
    Waiting::Step { title, .. } => title.clone(),
    Waiting::Complete => String::from(saga),
  }
}

pub(crate) fn sign_off_title(waiting: &Waiting) -> String {
  match waiting {
    Waiting::Step { number, .. } => format!("STEP {}", number),
    Waiting::Complete => String::from("COMPLETE"),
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

pub(crate) fn dialog_source(target: &DialogTarget, tab: Option<&crate::tabs::SagaTab>) -> Option<String> {
  match target {
    DialogTarget::Request { project, tool, .. } => Some(source(project, tool)),
    DialogTarget::Saga => tab.map(|tab| source(&tab.project, &tab.saga)),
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

    assert_eq!(dialog_source(&request, None), Some(String::from("review-loop / canon")));
    assert_eq!(dialog_source(&DialogTarget::Saga, Some(&tab)), Some(String::from("saga / work")));
    assert_eq!(dialog_source(&DialogTarget::Saga, None), None);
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
    let sign_off = pair(step(2));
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
    let details_changed = SignOff { waiting: step(3), ..sign_off.clone() };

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
  fn a_request_dialog_is_titled_by_its_tool() {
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

    let reason = super::restart(&build, false, &[std::path::PathBuf::from("/a")], &mut || saved += 1);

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

    let reason = super::restart(&build, false, &[], &mut save);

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
  fn each_button_answers_and_takes_the_focus_as_its_side_says() {
    assert_eq!([true, false].map(Answer::pressed), [Answer::Accept, Answer::Reject]);
    assert_eq!([true, false].map(Focus::on), [Focus::Accept, Focus::Reject]);
  }

  #[test]
  fn a_complete_saga_names_what_its_header_accept_does() {
    assert_eq!(header_line(&Waiting::Complete), Some(String::from("Saga complete: Accept closes it")));
  }

  #[test]
  fn a_tool_the_window_cannot_run_is_named_in_its_failure() {
    assert_eq!(tool_failure(&Run::NotFound, "other"), Some(String::from("other not found on the window's PATH")));
  }

  #[test]
  fn the_band_once_complete_states_it() {
    let told = |status: &str| band(None, &parse::parse_status(status).chapters, None);

    assert_eq!(told("S\n  passed  1. One\n  passed  2. Two\n"), [(String::from("state"), String::from("complete: all 2 steps passed"))]);
    assert_eq!(told("S\n  passed  1. One\n  skipped 2. Two\n"), [(String::from("state"), String::from("complete: 1 steps passed, 1 skipped"))]);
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
  fn a_reject_press_tells_the_agent_to_ask_the_user_in_the_chat() {
    let (_, command) = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), &Answer::Reject).expect("the reject press runs");

    assert_eq!(command, fixtures::args(&["reject", "--id", "91b7", "ask the user in the chat what to change"]));
  }

  #[test]
  fn a_second_press_while_the_first_command_runs_does_nothing() {
    let (busy, _) = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), &Answer::Accept).expect("the first press runs");

    assert_eq!(press(&busy, &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), &Answer::Reject), None);
  }

  #[test]
  fn a_press_on_another_saga_runs_while_one_saga_is_busy() {
    let (busy, _) = press(&Busy::new(), &fixtures::pressed_tab(), 7, &fixtures::review_sign_off(), &Answer::Accept).expect("the first press runs");

    assert!(press(&busy, &fixtures::tab("/a", "other"), 3, &fixtures::review_sign_off(), &Answer::Accept).is_some());
  }

  #[test]
  fn reject_runs_nothing_where_no_reject_is_shown() {
    let shown = SignOff { reject: None, ..fixtures::review_sign_off() };

    assert_eq!(press(&Busy::new(), &fixtures::pressed_tab(), 7, &shown, &Answer::Reject), None);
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

  fn step(number: usize) -> Waiting {
    Waiting::Step { number, title: String::from("Show it") }
  }

  fn waits(view: &View) -> Option<Waiting> {
    sign_off("plan", 7, view, &[]).map(|found| found.waiting)
  }

  fn refused() -> View {
    View::Refused(String::from("sagas/demo.toml is not a valid saga"))
  }

  fn filed(kind: &str, title: &str) -> Filed {
    Filed {
      id: String::from("d1"),
      tool: String::from("saga"),
      kind: String::from(kind),
      title: String::from(title),
      detail: String::new(),
      saga: String::from("demo"),
    }
  }

  #[test]
  fn only_a_sign_off_waits_on_the_user() {
    let stops = ["sign-off: Show it", "stuck: which key wins", "end: superseded", "begin: plan", "edit: plan: changed saga"];

    assert_eq!(stops.map(|stop| waits(&asking(stop))), [Some(step(2)), None, None, None, None]);
  }

  #[test]
  fn a_question_s_buttons_answer_the_id_the_read_printed() {
    assert_eq!(sign_off("plan", 7, &asking("sign-off: Show it"), &[]), Some(fixtures::review_sign_off()));
    assert_eq!(answer_command("91b7", &Answer::Reject), ["reject", "--id", "91b7", REJECTED]);
  }

  #[test]
  fn a_running_saga_and_a_paused_one_wait_on_no_one() {
    let running = fixtures::polled(fixtures::AT_2, fixtures::ON_2);
    let paused = fixtures::polled(fixtures::AT_2, "Saga: paused at step 2 of 3\nprompt: Review it\nnext: tell the user the saga is paused, then stop\n");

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
  fn a_refused_saga_takes_its_sign_off_from_the_request_it_filed_and_no_older_kind() {
    let requests = [
      filed("sign-off", "demo: step 2. Show it"),
      filed("end", "demo: end"),
      filed("begin", "demo: begin"),
      filed("escalated", "demo: step 2. Show it"),
    ];

    let found = requests.map(|request| sign_off("demo", 7, &refused(), &[request]).map(|found| found.waiting));

    assert_eq!(found, [Some(step(2)), None, None, None]);
  }

  #[test]
  fn a_refused_saga_is_never_answered_by_another_saga_s_or_tool_s_request() {
    let sign = || filed("sign-off", "demo: step 2. Show it");
    let other = Filed { tool: String::from("other"), ..sign() };

    assert_eq!(sign_off("plan", 7, &refused(), &[sign()]), None);
    assert_eq!(sign_off("demo", 7, &refused(), &[other]), None);
  }

  #[test]
  fn each_dialog_names_what_it_waits_on() {
    assert_eq!([step(2), Waiting::Complete].map(|waiting| dialog_line(&waiting, "plan")), ["Show it", "plan"]);
  }

  #[test]
  fn each_dialog_s_title_names_its_kind_and_step() {
    assert_eq!([step(2), Waiting::Complete].map(|waiting| sign_off_title(&waiting)), ["STEP 2", "COMPLETE"]);
  }

  #[test]
  fn tab_steps_between_the_two_buttons_and_stays_on_a_lone_one() {
    assert_eq!([Focus::Accept, Focus::Reject].map(|focus| focus_moved(focus, true)), [Focus::Reject, Focus::Accept]);
    assert_eq!(focus_moved(Focus::Accept, false), Focus::Accept);
  }

  #[test]
  fn the_hint_names_what_enter_presses() {
    let hints = [Focus::Accept, Focus::Reject].map(|focus| dialog_hint(LABELS, focus));

    assert_eq!(hints, ["Accept", "Reject"].map(|label| format!("Tab and Shift+Tab choose, Enter presses {}, Esc closes", label)));
  }

  #[test]
  fn the_band_says_what_stopped_a_saga_waiting_on_the_user_or_paused() {
    let rows = |text: &str| band(parse::parse_current(text).as_ref(), &[], Some(Mark::User));

    assert_eq!(rows(&asks("sign-off: Show it", &[])), vec![(String::from("stop"), String::from("sign-off: Show it"))]);
    assert_eq!(rows("Saga: paused at step 2 of 3\nprompt: Show it\n"), vec![(String::from("stop"), String::from("paused until saga go takes it up again"))]);
  }

  #[test]
  fn a_step_the_user_rejected_shows_its_reason_as_the_open_finding() {
    let rows = band(
      parse::parse_current("Saga: stopped at step 2 of 3, for the agent, round 2\nstop: rejected by the user\nprompt: Show it\nfinding: 1. too wide\n\nnext: fix each finding, then run saga go\n").as_ref(),
      &[],
      Some(Mark::User),
    );

    let expected = [("user gate", "round 1 rejected, 1 findings open"), ("finding", "1. too wide"), ("next", "fix each finding, then run saga go")];
    assert_eq!(rows, expected.map(|(label, value)| (String::from(label), String::from(value))));
  }

  #[test]
  fn a_sign_off_names_its_step_and_a_complete_saga_names_none() {
    assert_eq!((step(4).step(), Waiting::Complete.step()), (Some(4), None));
  }

  #[test]
  fn the_band_of_a_stuck_step_says_why_it_is_stuck() {
    let text = "Saga: stopped at step 2 of 3, for the agent\nstop: stuck: which key wins\nprompt: Show it\n\nnext: tell the user why it is stuck\n";
    let rows = band(parse::parse_current(text).as_ref(), &[], Some(Mark::Review));

    let expected = [("stuck", "which key wins"), ("next", "tell the user why it is stuck")];
    assert_eq!(rows, expected.map(|(label, value)| (String::from(label), String::from(value))));
  }

  #[test]
  fn only_an_accept_accepts() {
    assert!(Answer::Accept.accepts());
    assert!(!Answer::Reject.accepts());
  }

  #[test]
  fn a_view_that_could_not_be_read_offers_no_sign_off() {
    assert_eq!(sign_off("saga", 1, &View::NotFound, &[]), None);
  }

  #[test]
  fn the_band_of_a_step_whose_when_runs_says_what_is_asked() {
    let text = "Saga: running step 2 of 3\nrunning: when\nprompt: Run it\ncheck: command true must pass\nnext: stop\n";

    let rows = band(parse::parse_current(text).as_ref(), &[], Some(Mark::Check));

    assert_eq!(rows[0].1, "asking whether the step is needed");
  }
}

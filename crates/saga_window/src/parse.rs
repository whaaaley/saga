use crate::system;
use crate::tabs::Lifecycle;
pub(crate) use lib::counts::compact;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Label {
  Passed,
  Active,
  Locked,
  Waiting,
  Skipped,
}

impl Label {
  pub(crate) fn past(&self) -> bool {
    matches!(self, Label::Passed | Label::Skipped)
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct ChapterLine {
  pub(crate) label: Label,
  pub(crate) number: usize,
  pub(crate) title: String,
  pub(crate) group: Option<(usize, String, Label)>,
  pub(crate) needs: Vec<String>,
  pub(crate) began: Option<u64>,
  pub(crate) rounds: usize,
  pub(crate) steps: Vec<Step>,
  pub(crate) mark: Option<Mark>,
  pub(crate) running: bool,
  pub(crate) runs: Vec<Ran>,
  pub(crate) milestone: Option<(usize, String)>,
}

/// What one agent did in one round of a step, as `saga status --tokens` prints it.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Ran {
  pub(crate) round: usize,
  pub(crate) agent: String,
  pub(crate) tokens: (u64, u64),
  pub(crate) model: Option<String>,
}

impl Ran {
  pub(crate) fn second(&self) -> bool {
    self.agent == "second-opinion"
  }

  pub(crate) fn who(&self) -> Option<&str> {
    let reviews = self.second() || self.agent == "reviewer";
    self.model.as_deref().or(reviews.then_some("unknown reviewer"))
  }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Mark {
  Check,
  File,
  Review,
  Build,
  User,
}

pub(crate) fn mark_word(mark: Mark) -> &'static str {
  match mark {
    Mark::Check | Mark::File => "command gate",
    Mark::Review => "agent review gate",
    Mark::Build => "agent builder gate",
    Mark::User => "user gate",
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum StepLabel {
  Done,
  Active,
  Locked,
  Open,
  Answered,
  Round,
  Stopped,
  Skipped,
  Reason,
  NoOpinion,
  Stuck,
  Warned,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Step {
  pub(crate) label: StepLabel,
  pub(crate) title: String,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Status {
  pub(crate) name: String,
  pub(crate) chapters: Vec<ChapterLine>,
  pub(crate) milestones: Vec<usize>,
  pub(crate) kinds: Vec<(usize, (String, String))>,
}

#[derive(Debug, PartialEq, Default, Clone)]
pub(crate) struct Current {
  pub(crate) printed: String,
  pub(crate) state: Lifecycle,
  pub(crate) number: Option<usize>,
  pub(crate) round: usize,
  pub(crate) running: Option<String>,
  pub(crate) stop: Option<String>,
  pub(crate) question: Option<String>,
  pub(crate) meanwhile: Option<String>,
  pub(crate) detail: Vec<String>,
  pub(crate) prompt: String,
  pub(crate) check: String,
  pub(crate) open: Vec<String>,
  pub(crate) next: String,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Run {
  Exited { code: i32, stdout: String, stderr: String },
  Failed(String),
  NotFound,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum View {
  NotFound,
  NoSaga,
  Refused(String),
  Saga { status: Arc<Status>, current: Option<Box<Current>>, state: Lifecycle },
}

pub(crate) fn list_command() -> [String; 2] {
  [String::from("status"), String::from("--list")]
}

#[cfg(unix)]
pub(crate) fn candidates(executable: &Path) -> Vec<PathBuf> {
  let mut found = Vec::new();
  if let Some(folder) = executable.parent() {
    found.push(folder.join("saga"));
  }
  found.push(PathBuf::from("saga"));
  found
}

pub(crate) fn run(sagas: &[PathBuf], project: &Path, args: &[String]) -> Run {
  run_with_input(sagas, project, args, None)
}

pub(crate) fn run_with_input(sagas: &[PathBuf], project: &Path, args: &[String], input: Option<String>) -> Run {
  let command = args.join(" ");
  for saga in sagas {
    let Some(mut program) = system::command(saga, project) else { continue };
    let started = program.args(args).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let output = match started.and_then(|mut child| {
      if let (Some(text), Some(mut stdin)) = (&input, child.stdin.take()) {
        use std::io::Write;
        let _ = stdin.write_all(text.as_bytes());
      }
      child.wait_with_output()
    }) {
      Ok(output) if system::missing(&output) => continue,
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

pub(crate) fn start(sagas: &[PathBuf], project: &Path, args: &[String]) {
  let programs = sagas.iter().filter_map(|saga| system::command(saga, project));
  let mut quiet = programs.map(|mut program| program.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn());
  let started = quiet.find_map(Result::ok);
  started.map(|mut child| std::thread::spawn(move || child.wait()));
}

pub(crate) fn output(run: Run) -> Result<(i32, String), View> {
  match run {
    Run::NotFound => Err(View::NotFound),
    Run::Failed(reason) => Err(View::Refused(reason)),
    Run::Exited { code: 2, stderr, .. } => Err(View::Refused(stderr.trim().to_string())),
    Run::Exited { code, stdout, .. } => Ok((code, stdout)),
  }
}

pub(crate) fn view(status: Run, current: Run, marks: Run) -> View {
  let printed = || Ok((output(status)?, output(current)?.1, output(marks)?.1));
  let ((_, status), current, marks) = match printed() {
    Ok(printed) => printed,
    Err(view) => return view,
  };
  let parsed = parse_status(&status);
  let marked = parse_marks(&marks);
  let current = parse_current(&current).map(Box::new);
  let running = current
    .as_ref()
    .filter(|current| current.running.as_deref().is_some_and(|running| !running.starts_with("when")))
    .and_then(|current| current.number);
  let chapters = parsed
    .chapters
    .into_iter()
    .map(|chapter| ChapterLine {
      mark: marked.iter().find(|(number, _)| *number == chapter.number).map(|(_, mark)| *mark),
      running: running == Some(chapter.number),
      ..chapter
    })
    .collect();
  let state = current.as_ref().map_or(Lifecycle::Complete, |current| current.state);
  View::Saga {
    status: Arc::new(Status { chapters, ..parsed }),
    current,
    state,
  }
}

pub(crate) fn parse_runs(text: &str) -> Vec<(usize, Ran)> {
  let read = |line: &str| {
    let words: Vec<&str> = line.splitn(6, ' ').collect();
    let [step, round, agent, new, cached, model] = words[..] else { return None };
    let ran = Ran {
      round: round.parse().ok()?,
      agent: String::from(agent),
      tokens: (new.parse().ok()?, cached.parse().ok()?),
      model: (model != "unknown").then(|| String::from(model)),
    };
    Some((step.parse().ok()?, ran))
  };
  text.lines().filter_map(read).collect()
}

pub(crate) fn with_tokens(view: View, tokens: Run) -> View {
  let View::Saga { mut status, current, state } = view else { return view };
  if let Ok((_, text)) = output(tokens) {
    let runs = parse_runs(&text);
    for chapter in &mut Arc::make_mut(&mut status).chapters {
      chapter.runs = runs.iter().filter(|(number, _)| *number == chapter.number).map(|(_, ran)| ran.clone()).collect();
      chapter.runs.sort_by_key(|ran| ran.round);
    }
  }
  View::Saga { status, current, state }
}

pub(crate) fn parse_marks(text: &str) -> Vec<(usize, Mark)> {
  let mut marks = Vec::new();
  for line in text.lines() {
    let mut words = line.rsplitn(3, ' ');
    let (Some(mark), Some(number)) = (words.next(), words.next()) else { continue };
    let mark = match mark {
      "command_succeed" => Mark::Check,
      "file_exists" | "file_updated" | "file_sections" => Mark::File,
      "agent_review" => Mark::Review,
      "agent_build" => Mark::Build,
      "user_review" => Mark::User,
      _ => continue,
    };
    if let Ok(number) = number.parse() {
      marks.push((number, mark));
    }
  }
  marks
}

pub(crate) fn parse_status(text: &str) -> Status {
  let mut lines = text.lines();
  let name = lines.next().unwrap_or_default().to_string();
  let mut chapters: Vec<ChapterLine> = Vec::new();
  let mut group = None;
  let mut milestones = Vec::new();
  let mut open: Option<usize> = None;
  let mut needs = Vec::new();
  let mut began = None;
  let mut kinds = Vec::new();
  let mut milestone = None;
  for line in lines {
    if line.starts_with("milestone ") {
      milestone = milestone_heading(line);
      if open.is_some_and(|start| start < chapters.len()) {
        milestones.push(chapters.len() - 1);
      }
      open = Some(chapters.len());
    } else if let Some(label) = chapter_heading(line) {
      if let Some(kind) = chapter_kind(line) {
        kinds.push((label.0, kind));
      }
      group = Some(label);
    } else if let Some(at) = line.strip_prefix("    began ") {
      began = at.parse().ok();
    } else if let Some(named) = line.strip_prefix("    needs ") {
      needs = named.split(", ").map(String::from).collect();
    } else if let Some(what) = line.strip_prefix("    stop     ") {
      if let (Some(chapter), Some(why)) = (chapters.last_mut(), what.strip_prefix("stuck: ")) {
        chapter.steps.push(Step {
          label: StepLabel::Stuck,
          title: String::from(why),
        });
      }
    } else if line.starts_with("    asks     ") {
      if let Some(chapter) = chapters.last_mut() {
        chapter.label = Label::Waiting;
      }
    } else if let Some(step) = parse_step_line(line) {
      if let Some(chapter) = chapters.last_mut() {
        chapter.steps.push(step);
      }
    } else if let Some(mut chapter) = parse_chapter_line(line) {
      chapter.group = group.take().map(|(number, label)| (number, label, Label::Locked));
      chapter.needs = std::mem::take(&mut needs);
      chapter.began = began.take();
      chapter.milestone = milestone.take();
      chapters.push(chapter);
    }
  }
  if open.is_some_and(|start| start < chapters.len()) {
    milestones.push(chapters.len() - 1);
  }
  let starts: Vec<usize> = chapters.iter().enumerate().filter(|(_, line)| line.group.is_some()).map(|(index, _)| index).collect();
  for (k, &start) in starts.iter().enumerate() {
    let end = starts.get(k + 1).copied().unwrap_or(chapters.len());
    let state = chapter_state(chapters[start..end].iter().map(|line| line.label.clone()));
    if let Some(group) = chapters[start].group.as_mut() {
      group.2 = state;
    }
  }
  Status { name, chapters, milestones, kinds }
}

pub(crate) fn chapter_state(labels: impl Iterator<Item = Label> + Clone) -> Label {
  if labels.clone().any(|label| label == Label::Waiting) {
    return Label::Waiting;
  }
  if labels.clone().all(|label| label == Label::Skipped) {
    return Label::Skipped;
  }
  if labels.clone().all(|label| label.past()) {
    return Label::Passed;
  }
  if labels.clone().any(|label| label == Label::Active) {
    return Label::Active;
  }
  Label::Locked
}

pub(crate) fn milestone_heading(line: &str) -> Option<(usize, String)> {
  let (number, label) = line.strip_prefix("milestone ")?.split_once(": ")?;
  Some((number.parse().ok()?, String::from(label)))
}

pub(crate) fn chapter_kind(line: &str) -> Option<(String, String)> {
  let (head, _) = line.strip_prefix("chapter ")?.split_once(": ")?;
  let (_, kind) = head.split_once(" / ")?;
  let (kind, color) = kind.split_once(' ')?;
  Some((String::from(kind), String::from(color)))
}

pub(crate) fn chapter_heading(line: &str) -> Option<(usize, String)> {
  let rest = line.strip_prefix("chapter ")?;
  let (head, label) = rest.split_once(": ")?;
  let number = head.split_once(" / ").map_or(head, |(number, _)| number);
  Some((number.parse().ok()?, String::from(label)))
}

pub(crate) fn parse_chapter_line(line: &str) -> Option<ChapterLine> {
  let rest = line.strip_prefix("  ")?;
  let (label, rest) = rest.split_at_checked(8)?;
  let label = match label.trim_end() {
    "passed" => Label::Passed,
    "active" => Label::Active,
    "locked" => Label::Locked,
    "waiting" => Label::Waiting,
    "skipped" => Label::Skipped,
    _ => return None,
  };
  let (number, written) = rest.split_once(". ")?;
  let (title, rounds) = split_rounds(written);
  chapter_line(label, number, title, rounds)
}

pub(crate) fn need_state(chapters: &[ChapterLine], need: &str) -> Label {
  let first = chapters.iter().position(|chapter| chapter.group.is_some()).unwrap_or(chapters.len());
  let steps = match need.strip_prefix("id:") {
    Some(_) => &chapters[..first],
    None => {
      let start = chapters.iter().position(|chapter| chapter.group.as_ref().is_some_and(|(number, _, _)| need.parse() == Ok(*number))).unwrap_or(chapters.len());
      let end = chapters[start..].iter().skip(1).position(|chapter| chapter.group.is_some()).map_or(chapters.len(), |after| start + 1 + after);
      &chapters[start..end]
    }
  };
  if steps.iter().any(|step| step.label == Label::Waiting) {
    return Label::Waiting;
  }
  if steps.iter().all(|step| step.label.past()) {
    return Label::Passed;
  }
  Label::Locked
}

pub(crate) fn chapter_line(label: Label, number: &str, title: String, rounds: usize) -> Option<ChapterLine> {
  Some(ChapterLine {
    label,
    number: number.parse().ok()?,
    title,
    group: None,
    needs: Vec::new(),
    began: None,
    rounds,
    steps: Vec::new(),
    mark: None,
    running: false,
    runs: Vec::new(),
    milestone: None,
  })
}

pub(crate) fn split_rounds(written: &str) -> (String, usize) {
  let Some((title, suffix)) = written.rsplit_once(" (") else {
    return (String::from(written), 1);
  };
  let inside = suffix.strip_suffix(')').unwrap_or_default();
  let counted = inside.strip_prefix("round ").or_else(|| inside.strip_suffix(" rounds"));
  match counted.and_then(|count| count.parse().ok()) {
    Some(rounds) => (String::from(title), rounds),
    None => (String::from(written), 1),
  }
}

pub(crate) fn parse_step_line(line: &str) -> Option<Step> {
  let rest = line.strip_prefix("    ")?;
  let rest = rest.strip_prefix("  ").unwrap_or(rest);
  if rest.starts_with("round ") {
    return Some(Step {
      label: StepLabel::Round,
      title: String::from(rest),
    });
  }
  let (label, title) = rest.split_at_checked(8)?;
  let label = match label.trim_end() {
    "done" => StepLabel::Done,
    "active" => StepLabel::Active,
    "locked" => StepLabel::Locked,
    "open" => StepLabel::Open,
    "answered" => StepLabel::Answered,
    "stopped" => StepLabel::Stopped,
    "skipped" => StepLabel::Skipped,
    "reason" => StepLabel::Reason,
    "failed" => StepLabel::NoOpinion,
    _ => return None,
  };
  Some(Step {
    label,
    title: String::from(title.strip_prefix(' ').unwrap_or(title)),
  })
}

pub(crate) fn parse_current(text: &str) -> Option<Current> {
  let mut lines = text.lines();
  let heading = lines.next().unwrap_or_default();
  let (_, place) = heading.rsplit_once(": ").unwrap_or(("", heading));
  if place == "complete" {
    return None;
  }
  let mut current = Current {
    printed: String::from(text),
    state: heading_state(place),
    number: place_number(place, "step "),
    round: place_number(place, ", round ").unwrap_or(1),
    ..Current::default()
  };
  let mut id = None;
  let mut in_prompt = false;
  let mut in_id = false;
  for line in lines {
    if let Some(more) = line.strip_prefix("  ").filter(|_| in_prompt) {
      current.prompt.push_str(&format!("\n{}", more));
      continue;
    }
    if let Some(more) = line.strip_prefix("  ").filter(|_| in_id) {
      current.detail.push(String::from(more));
      continue;
    }
    in_id = line.starts_with("id: ");
    in_prompt = line.starts_with("prompt: ");
    let Some((field, value)) = line.split_once(": ") else { continue };
    let value = String::from(value);
    match field {
      "running" => current.running = Some(value),
      "stop" => current.stop = Some(value),
      "id" => id = Some(value),
      "prompt" => current.prompt = value,
      "check" => current.check = value,
      "meanwhile" => current.meanwhile = Some(value),
      "finding" => current.open.push(value),
      "next" => current.next = value,
      _ => {}
    }
  }
  current.question = id.filter(|_| current.stop.as_deref().is_some_and(|stop| stop.starts_with("sign-off: ")));
  Some(current)
}

fn heading_state(place: &str) -> Lifecycle {
  match place {
    _ if place.contains(", for the user") => Lifecycle::User,
    _ if place.contains(", for the agent") => Lifecycle::Agent,
    _ if place.starts_with("paused at ") => Lifecycle::Paused,
    _ if place.starts_with("stopped by the user at ") => Lifecycle::Held,
    _ => Lifecycle::Running,
  }
}

fn place_number(place: &str, after: &str) -> Option<usize> {
  let (_, rest) = place.split_once(after)?;
  let digits = rest.find(|letter: char| !letter.is_ascii_digit()).unwrap_or(rest.len());
  rest[..digits].parse().ok()
}

/// The step the saga stands at. One that waits for the user while the saga goes on past it is not that step.
pub(crate) fn active_place(chapters: &[ChapterLine]) -> Option<usize> {
  let first = |label: Label| chapters.iter().position(|chapter| chapter.label == label);
  first(Label::Active).or_else(|| first(Label::Waiting))
}

pub(crate) fn active_number(status: &Status, complete: bool) -> usize {
  let active = active_place(&status.chapters).map(|place| &status.chapters[place]);
  match active {
    Some(chapter) if !complete => chapter.number,
    _ => status.chapters.len() + 1,
  }
}

pub(crate) fn restarted(before: &View, after: &View) -> bool {
  let (View::Saga { status: was, .. }, View::Saga { status, .. }) = (before, after) else {
    return false;
  };
  let past = |status: &Status| status.chapters.iter().filter(|chapter| chapter.label.past()).count();
  status.name != was.name || past(status) < past(was)
}

pub(crate) fn ago(seconds: u64) -> String {
  if seconds < 60 { "just now".into() } else { format!("{} ago", span(seconds)) }
}

pub(crate) fn span(seconds: u64) -> String {
  match seconds {
    0..3600 => format!("{}m", seconds / 60),
    3600..86400 => format!("{}h", seconds / 3600),
    _ => format!("{}d", seconds / 86400),
  }
}

pub(crate) fn last_done(status: &Status) -> String {
  let last = done(status).filter_map(|steps| steps[0].group.as_ref()).last();
  last.map(|(number, label, _)| format!("{} {}", number, label)).unwrap_or_default()
}

fn done(status: &Status) -> impl Iterator<Item = &[ChapterLine]> {
  let chapters = status.chapters.chunk_by(|_, next| next.group.is_none());
  chapters.filter(|steps| chapter_state(steps.iter().map(|step| step.label.clone())) == Label::Passed)
}

pub(crate) fn chapters_done(status: &Status) -> usize {
  done(status).count()
}

pub(crate) fn passed_count(status: &Status) -> usize {
  labeled(&status.chapters, &Label::Passed)
}

pub(crate) fn labeled(chapters: &[ChapterLine], label: &Label) -> usize {
  chapters.iter().filter(|chapter| chapter.label == *label).count()
}

pub(crate) fn eyebrow(status: &Status) -> String {
  let counted = status.chapters.len() - labeled(&status.chapters, &Label::Skipped);
  format!("{} OF {} PASSED", passed_count(status), counted)
}

pub(crate) fn active_mark(status: &Status, complete: bool) -> Option<Mark> {
  let active = active_number(status, complete);
  status.chapters.iter().find(|chapter| chapter.number == active).and_then(|chapter| chapter.mark)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures::ran;
  use crate::fixtures::{AT_2, AT_3, CURRENT, GROUPED, ON_2, ON_3, ROUNDS_STATUS, STATUS};
  use crate::go_to::{Move, placement, work};
  use crate::tabs::Lifecycle;
  use crate::{fixtures, layout, sign_off, socket, tabs};
  use std::env;

  #[test]
  fn a_chapter_heading_with_a_kind_names_its_number_label_kind_and_color() {
    let line = "chapter 36 / bugfix red: The window never showed the other project's saga";

    assert_eq!(chapter_heading(line), Some((36, String::from("The window never showed the other project's saga"))));
    assert_eq!(chapter_kind(line), Some((String::from("bugfix"), String::from("red"))));
  }

  #[test]
  fn a_chapter_heading_without_a_kind_names_none() {
    assert_eq!(chapter_kind("chapter 37: No knowledge of external tools"), None);
  }

  #[test]
  fn list_lines_read_as_each_saga_and_its_state() {
    let found = tabs::listed("one complete run 1\nplan running run 1\n");

    assert_eq!(found, vec![fixtures::listed_saga("one", true), fixtures::listed_saga("plan", false)]);
  }

  #[test]
  fn a_kept_rounds_fix_lines_read_as_done_or_stopped() {
    let chapters = parse_status("Saga\n  passed  1. Review it (2 rounds)\n    round 1\n      answered 1. one\n      done     Fix it\n      stopped  Prove it\n  active  2. Write it\n").chapters;

    let found: Vec<(StepLabel, String)> = chapters[0].steps.iter().map(|step| (step.label.clone(), step.title.clone())).collect();
    assert_eq!(found[2..], [(StepLabel::Done, String::from("Fix it")), (StepLabel::Stopped, String::from("Prove it"))]);
  }

  #[test]
  fn a_passed_chapter_keeps_its_rounds_findings_under_their_heading() {
    let chapters = parse_status("Saga\n  passed  1. Review it (2 rounds)\n    round 1\n      answered 1. one\n  active  2. Write it\n").chapters;

    let found: Vec<(StepLabel, String)> = chapters[0].steps.iter().map(|step| (step.label.clone(), step.title.clone())).collect();
    assert_eq!(found, vec![(StepLabel::Round, String::from("round 1")), (StepLabel::Answered, String::from("1. one"))]);
  }

  #[test]
  fn finding_lines_sit_under_the_active_chapter_as_open_or_answered() {
    let chapters = parse_status("Saga\n  active  1. Review it (round 2)\n    round 1\n      answered 1. one\n      open     2. two\n").chapters;

    let found: Vec<(StepLabel, String)> = chapters[0].steps.iter().map(|step| (step.label.clone(), step.title.clone())).collect();
    assert_eq!(found[1..], [(StepLabel::Answered, String::from("1. one")), (StepLabel::Open, String::from("2. two"))]);
  }

  #[test]
  fn token_counts_read_as_thousands_and_millions() {
    let written = [999_u64, 84_000, 1_200_000, 3_100_000_000].map(compact);
    assert_eq!(written, [String::from("999"), String::from("84k"), String::from("1.2M"), String::from("3.1B")]);
  }

  #[test]
  fn token_lines_read_each_count_by_step_and_round() {
    let text = "2 1 reviewer 4000 100000 a model\nbad\n2 1 4000 100000\n5 2 second-opinion 1 2 unknown\n";

    let named = vec![(2, ran(1, "reviewer", (4000, 100000), Some("a model"))), (5, ran(2, "second-opinion", (1, 2), None))];
    assert_eq!(parse_runs(text), named);
  }

  #[test]
  fn a_view_gives_each_chapter_its_rounds_counts_in_round_order() {
    let status = Run::Exited {
      code: 1,
      stdout: String::from("Saga\n  passed  1. Review (2 rounds)\n  active  2. Build\n"),
      stderr: String::new(),
    };
    let current = Run::Exited {
      code: 0,
      stdout: String::from("Saga: running step 2 of 2\nprompt: Build\n"),
      stderr: String::new(),
    };
    let marks = Run::Exited {
      code: 1,
      stdout: String::new(),
      stderr: String::new(),
    };
    let runs = Run::Exited {
      code: 1,
      stdout: String::from("1 2 reviewer 20 200 two\n1 1 reviewer 10 100 one\n"),
      stderr: String::new(),
    };

    let View::Saga { status, .. } = with_tokens(view(status, current, marks), runs) else { panic!("no saga view") };

    assert_eq!(status.chapters[0].runs, vec![ran(1, "reviewer", (10, 100), Some("one")), ran(2, "reviewer", (20, 200), Some("two"))]);
    assert_eq!(status.chapters[1].runs, vec![]);
  }

  #[test]
  fn only_a_reviewer_that_names_no_model_is_an_unknown_one() {
    let who = |agent: &str, model: Option<&str>| ran(1, agent, (0, 0), model).who().map(String::from);

    assert_eq!([who("reviewer", Some("m")), who("builder", Some("m"))], [(); 2].map(|()| Some(String::from("m"))));
    assert_eq!([who("reviewer", None), who("second-opinion", None)], [(); 2].map(|()| Some(String::from("unknown reviewer"))));
    assert_eq!(who("builder", None), None);
  }

  #[test]
  fn marks_lines_read_each_gate_by_chapter_number() {
    let marks = parse_marks("my saga 1 command_succeed\nmy saga 2 agent_review\nmy saga 3 agent_build\nmy saga 4 user_review\nmy saga 5 other\nmy saga 6 file_updated\n");

    assert_eq!(marks, vec![(1, Mark::Check), (2, Mark::Review), (3, Mark::Build), (4, Mark::User), (6, Mark::File)]);
  }

  #[test]
  fn a_sections_gate_reads_as_a_command_gate_that_keeps_no_run() {
    let marks = parse_marks("my saga 1 file_sections\n");

    assert_eq!(marks, vec![(1, Mark::File)]);
    assert_eq!(mark_word(Mark::File), "command gate");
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
      stdout: String::from("Saga: running step 2 of 2\nprompt: Review\n"),
      stderr: String::new(),
    };
    let marks = Run::Exited {
      code: 1,
      stdout: String::from("saga 1 command_succeed\nsaga 2 agent_review\n"),
      stderr: String::new(),
    };

    let View::Saga { status, state, .. } = view(status, current, marks) else { panic!("no saga view") };

    let found: Vec<Option<Mark>> = status.chapters.iter().map(|chapter| chapter.mark).collect();
    assert_eq!(found, vec![Some(Mark::Check), Some(Mark::Review)]);
    assert_eq!(active_mark(&status, state.complete()), Some(Mark::Review));
  }

  #[test]
  fn status_reads_the_name_from_the_first_line() {
    assert_eq!(parse_status(STATUS).name, "GPUI window");
  }

  #[test]
  fn a_milestone_of_unlabeled_steps_ends_at_its_own_last_step() {
    let status = parse_status("Plan\nmilestone 1: Release\n  passed  1. Build it\n  active  2. Ship it\nmilestone 2: Next\n  locked  3. Grow it\n");

    assert_eq!(status.milestones, vec![1, 2]);
  }

  #[test]
  fn a_milestone_heading_ends_at_the_last_chapter_before_the_next_milestone() {
    let status = parse_status("Plan\nmilestone 1: Release\nchapter 1: Build\n  passed  1. Build it\nchapter 2: Ship\n  active  2. Ship it\nmilestone 2: Next\nchapter 3: Grow\n  locked  3. Grow it\n");

    assert_eq!(status.chapters[1].group, Some((2, String::from("Ship"), Label::Active)));
    assert_eq!(status.milestones, vec![1, 2]);
  }

  #[test]
  fn a_milestone_line_names_the_first_step_after_it_with_its_number_and_label() {
    let status = parse_status("Plan\nmilestone 1: Release\nchapter 1: Build\n  passed  1. Build it\nchapter 2: Ship\n  active  2. Ship it\nmilestone 2: Next steps\nchapter 3: Grow\n  locked  3. Grow it\n");

    let milestones: Vec<Option<(usize, String)>> = status.chapters.iter().map(|line| line.milestone.clone()).collect();
    assert_eq!(milestones, vec![Some((1, String::from("Release"))), None, Some((2, String::from("Next steps")))]);
  }

  #[test]
  fn milestone_heading_pattern_reads_a_number_and_label() {
    assert_eq!(milestone_heading("milestone 10: Headers, panels and text"), Some((10, String::from("Headers, panels and text"))));
    assert_eq!(milestone_heading("milestone x: Release"), None);
  }

  #[test]
  fn status_reads_each_chapter_label_number_and_title() {
    let chapters = parse_status(STATUS).chapters;

    assert_eq!(
      chapters,
      vec![
        ChapterLine {
          label: Label::Passed,
          number: 1,
          title: "Fold the plan".into(),
          group: None,
          needs: Vec::new(),
          began: None,
          rounds: 1,
          steps: Vec::new(),
          mark: None,
          running: false,
          runs: Vec::new(),
          milestone: None,
        },
        ChapterLine {
          label: Label::Active,
          number: 2,
          title: "Review the plan".into(),
          group: None,
          needs: Vec::new(),
          began: None,
          rounds: 1,
          steps: Vec::new(),
          mark: None,
          running: false,
          runs: Vec::new(),
          milestone: None,
        },
        ChapterLine {
          label: Label::Locked,
          number: 10,
          title: "Commit the work".into(),
          group: None,
          needs: Vec::new(),
          began: None,
          rounds: 1,
          steps: Vec::new(),
          mark: None,
          running: false,
          runs: Vec::new(),
          milestone: None,
        },
      ]
    );
  }

  #[test]
  fn status_skips_the_closing_complete_line() {
    let text = "Done\n  passed  1. Only\ncomplete\n";

    assert_eq!(parse_status(text).chapters.len(), 1);
  }

  #[test]
  fn a_chapter_takes_the_start_time_saga_status_prints_under_its_chapter_line() {
    let chapters = parse_status("Plan\nchapter 1: Build\n    began 1796909281756\n  passed  1. Build it\n  active  2. Test it\n").chapters;

    assert_eq!(chapters[0].began, Some(1796909281756));
  }

  #[test]
  fn each_start_time_stays_on_its_own_chapter_s_first_step() {
    let status = "Plan\nchapter 1: Build\n    began 100\n  passed  1. Build it\n  passed  2. Test it\nchapter 2: Ship\n    began 200\n  active  3. Ship it\nchapter 3: Land\n  locked  4. Land it\n";

    let began: Vec<Option<u64>> = parse_status(status).chapters.iter().map(|chapter| chapter.began).collect();

    assert_eq!(began, vec![Some(100), None, Some(200), None]);
  }

  #[test]
  fn a_round_suffix_is_read_apart_from_the_title() {
    let chapters = parse_status(ROUNDS_STATUS).chapters;

    assert_eq!(chapters[0].title, "Write it");
    assert_eq!(chapters[1].title, "Review it");
    assert_eq!(chapters[3].title, "Show it");
    assert!(format!("{:?}", chapters[0]).contains("rounds: 2"), "{:?}", chapters[0]);
    assert!(format!("{:?}", chapters[1]).contains("rounds: 3"), "{:?}", chapters[1]);
    assert!(format!("{:?}", chapters[3]).contains("rounds: 3"), "{:?}", chapters[3]);
    assert!(format!("{:?}", chapters[2]).contains("rounds: 1"), "{:?}", chapters[2]);
  }

  #[test]
  fn a_title_ending_like_a_suffix_keeps_it_under_the_real_suffix() {
    let chapters = parse_status("Saga\n  passed  1. Deliver (2 rounds) (1 rounds)\n  active  2. Ship (round 4) (round 1)\n").chapters;

    assert_eq!(chapters[0].title, "Deliver (2 rounds)");
    assert_eq!(chapters[0].rounds, 1);
    assert_eq!(chapters[1].title, "Ship (round 4)");
    assert_eq!(chapters[1].rounds, 1);
  }

  #[test]
  fn step_lines_belong_in_order_to_the_chapter_above_them() {
    let chapters = parse_status(ROUNDS_STATUS).chapters;
    let shown = format!("{:?}", chapters[1]);
    let at = |needle: &str| shown.find(needle).unwrap_or_else(|| panic!("{} missing from {}", needle, shown));

    assert_eq!(chapters.len(), 4);
    assert!(at("Done, title: \"Reproduce it\"") < at("Active, title: \"Fix it\""), "{}", shown);
    assert!(at("Active, title: \"Fix it\"") < at("Locked, title: \"Ship the fix\""), "{}", shown);
    assert!(format!("{:?}", chapters[2]).contains("steps: []"), "{:?}", chapters[2]);
  }

  #[test]
  fn a_chapter_heading_labels_the_step_under_it_with_its_number() {
    let chapters = parse_status(GROUPED).chapters;

    assert_eq!(chapters[1].group.clone().map(|(number, label, _)| (number, label)), Some((1, String::from("tests"))));
  }

  #[test]
  fn a_chapter_with_a_step_waiting_on_the_user_waits() {
    assert_eq!(chapter_state([Label::Passed, Label::Waiting, Label::Locked].into_iter()), Label::Waiting);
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
  fn current_reading_complete_has_no_chapter() {
    assert_eq!(parse_current("complete\n"), None);
  }

  #[test]
  fn candidates_try_the_saga_beside_the_window_then_the_path() {
    let found = candidates(Path::new("/opt/bin/saga-window"));

    assert_eq!(found, vec![PathBuf::from("/opt/bin/saga"), PathBuf::from("saga")]);
  }

  #[test]
  fn a_status_exiting_1_is_in_progress() {
    let shown = view(fixtures::exited(1, "Saga\n  active  1. Only\n"), fixtures::exited(0, CURRENT), fixtures::unmarked());

    assert!(matches!(
      shown,
      View::Saga {
        state: Lifecycle::Running,
        current: Some(_),
        ..
      }
    ));
  }

  #[test]
  fn a_current_exiting_2_shows_its_stderr() {
    let broken = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: "sagas/two.toml is not a valid saga\n".into(),
    };

    assert_eq!(view(fixtures::exited(1, "Saga\n  active  1. Only\n"), broken, fixtures::unmarked()), View::Refused("sagas/two.toml is not a valid saga".into()));
  }

  #[test]
  fn a_status_exiting_0_is_complete() {
    let shown = view(fixtures::exited(0, "Saga\n  passed  1. Only\ncomplete\n"), fixtures::exited(0, "Saga: complete\n"), fixtures::unmarked());

    assert!(matches!(
      shown,
      View::Saga {
        state: Lifecycle::Complete,
        current: None,
        ..
      }
    ));
  }

  #[test]
  fn a_status_exiting_2_shows_its_stderr() {
    let refused = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: "no saga is started\n".into(),
    };

    assert_eq!(view(refused, fixtures::exited(2, ""), fixtures::unmarked()), View::Refused("no saga is started".into()));
  }

  #[test]
  fn a_saga_that_failed_to_run_shows_why() {
    let failed = Run::Failed("cannot run /opt/bin/saga: permission denied".into());

    assert_eq!(view(failed, Run::NotFound, fixtures::unmarked()), View::Refused("cannot run /opt/bin/saga: permission denied".into()));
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
  fn a_saga_that_will_not_run_is_not_found() {
    assert_eq!(view(Run::NotFound, Run::NotFound, fixtures::unmarked()), View::NotFound);
  }

  #[test]
  fn a_rising_active_chapter_is_no_restart() {
    assert!(!restarted(&fixtures::polled(AT_2, ON_2), &fixtures::polled(AT_3, ON_3)));
  }

  #[test]
  fn an_unchanged_poll_is_no_restart() {
    assert!(!restarted(&fixtures::polled(AT_2, ON_2), &fixtures::polled(AT_2, ON_2)));
  }

  #[test]
  fn a_falling_active_chapter_is_a_restart() {
    assert!(restarted(&fixtures::polled(AT_3, ON_3), &fixtures::polled(AT_2, ON_2)));
  }

  #[test]
  fn a_new_saga_name_is_a_restart() {
    let other = AT_2.replacen("Saga", "Other", 1);

    assert!(restarted(&fixtures::polled(AT_2, ON_2), &fixtures::polled(&other, ON_2)));
  }

  #[test]
  fn a_refused_poll_on_either_side_is_no_restart() {
    let refused = View::Refused("no saga is started".into());

    assert!(!restarted(&fixtures::polled(AT_2, ON_2), &refused));
    assert!(!restarted(&refused, &fixtures::polled(AT_2, ON_2)));
  }

  #[test]
  fn a_complete_saga_reopened_by_a_new_chapter_is_no_restart() {
    let done = "Saga\n  passed  1. Write it\n  passed  2. Review it\ncomplete\n";

    assert!(!restarted(&fixtures::polled(done, "complete\n"), &fixtures::polled(AT_3, ON_3)));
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
    let found = tabs::listed("one complete run 17\nmy plan running run 9\n");

    assert_eq!(found.iter().map(|saga| (saga.name.as_str(), saga.run)).collect::<Vec<_>>(), vec![("one", 17), ("my plan", 9)]);
    assert_eq!(found[0].lifecycle, Lifecycle::Complete);
  }

  #[test]
  fn a_closed_tab_stays_closed_only_while_its_run_is_listed_or_its_project_unpolled() {
    let closed = vec![
      (fixtures::tab("/a", "same"), 5),
      (fixtures::tab("/a", "restarted"), 5),
      (fixtures::tab("/a", "dropped"), 5),
      (fixtures::tab("/b", "unpolled"), 5),
    ];
    let mut same = fixtures::listed_saga("same", false);
    same.run = 5;
    let mut restarted = fixtures::listed_saga("restarted", false);
    restarted.run = 6;
    let found = vec![(PathBuf::from("/a"), vec![same, restarted])];

    assert_eq!(layout::still_closed(&closed, &found), vec![(fixtures::tab("/a", "same"), 5), (fixtures::tab("/b", "unpolled"), 5)]);
  }

  #[test]
  fn the_eyebrow_counts_passed_of_total() {
    assert_eq!(eyebrow(&parse_status(AT_3)), "2 OF 3 PASSED");
  }

  #[test]
  fn the_band_keys_a_review_gate_by_its_kind_and_waits_before_any_review() {
    let current = parse_current(ON_2);

    let expected = vec![(String::from("agent review gate"), "waiting, the run hands it to the reviewer".to_string()), (String::from("next"), "ask".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), &[], Some(Mark::Review)), expected);
  }

  #[test]
  fn the_band_keys_a_command_gate_by_its_kind_and_names_only_its_check() {
    let current = parse_current(&ON_3.replace("check: file a.txt", "check: command `scripts/check lint` must pass"));

    let expected = vec![(String::from("command gate"), "`scripts/check lint` must pass".to_string()), (String::from("next"), "work".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), &[], Some(Mark::Check)), expected);
  }

  #[test]
  fn the_band_names_a_running_check_as_checking() {
    let current = parse_current(&ON_3.replace("prompt: ", "running: check\nprompt: "));

    let expected = vec![(String::from("command gate"), "checking: file a.txt".to_string()), (String::from("next"), "work".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), &[], Some(Mark::Check)), expected);
  }

  #[test]
  fn the_socket_lives_in_the_runtime_folder() {
    let runtime = std::ffi::OsString::from("/run/user/1000");

    assert_eq!(socket::socket_path(Some(&runtime), true, &[]), Some(PathBuf::from("/run/user/1000/saga-window.sock")));
  }

  #[test]
  fn a_failed_listing_shows_its_failure_on_only_that_projects_tabs() {
    let mut shown = fixtures::tabs(&["one", "two"], 0);
    shown.tabs[1].project = PathBuf::from("elsewhere");

    let views = tabs::failed_views(&shown, Path::new("."), &View::NotFound);

    assert_eq!(views, vec![(shown.tabs[0].clone(), View::NotFound)]);
  }

  fn worked_row(chapters: &[ChapterLine]) -> Option<usize> {
    work(chapters, &crate::list_rows::list_rows(chapters, None)).map(|work| work.row)
  }

  #[test]
  fn the_list_centers_the_last_row_of_the_active_step() {
    let chapters = [fixtures::chapter(Label::Passed, 2), fixtures::chapter(Label::Active, 3), fixtures::chapter(Label::Locked, 0)];

    assert_eq!(worked_row(&chapters), Some(6));
  }

  #[test]
  fn a_list_moves_on_a_new_active_step_jumps_on_a_restart_and_stays_otherwise() {
    let view = |status: &str| view(fixtures::exited(1, status), fixtures::exited(0, "Plan: running step 1 of 2\n"), fixtures::exited(0, ""));
    let first = view("Plan\n  active  1. Build it\n  locked  2. Ship it\n");
    let second = view("Plan\n  passed  1. Build it\n  active  2. Ship it\n");

    let moves = [(None, &first), (Some(&first), &first), (Some(&first), &second), (Some(&second), &first)].map(|(before, after)| placement(before, after));

    assert_eq!(moves, [Some(Move::Jump), None, Some(Move::Glide), Some(Move::Jump)]);
  }

  #[test]
  fn a_saga_waiting_to_begin_centers_its_first_row() {
    let chapters = [fixtures::chapter(Label::Locked, 0), fixtures::chapter(Label::Locked, 0), fixtures::chapter(Label::Locked, 0)];

    assert_eq!(worked_row(&chapters), Some(0));
  }

  #[test]
  fn a_complete_saga_centers_its_last_row() {
    let chapters = [fixtures::chapter(Label::Passed, 3), fixtures::chapter(Label::Passed, 0)];

    assert_eq!(worked_row(&chapters), Some(4));
  }

  #[test]
  fn a_failed_button_shows_its_first_line_of_stderr() {
    let failed = Run::Exited {
      code: 1,
      stdout: String::from("ignored\n"),
      stderr: String::from("not yet: tests fail\nmore\n"),
    };

    assert_eq!(sign_off::button_failure(&failed), Some(String::from("not yet: tests fail")));
  }

  const NEEDING: &str = "Plan\n  passed  1. Set up\n  passed  2. Set up more\nchapter 1: Build\n  passed  3. Build it\n  passed  4. Test it\nchapter 2: Ship\n    needs id:setup, 1\n  passed  5. Ship it\n  active  6. Announce it\nchapter 3: Check\n  passed  7. Check it\n  active  8. Ask about it\n    stop     sign-off: Ask about it\n    asks     sign-off 1\n  locked  9. Note it\nchapter 4: Land\n    needs 3, 2\n  locked  10. Land it\n";

  #[test]
  fn a_needs_line_names_what_the_chapter_above_it_needs_in_the_order_written() {
    let status = parse_status(NEEDING);

    assert_eq!(status.chapters[4].needs, vec![String::from("id:setup"), String::from("1")]);
  }

  #[test]
  fn a_chapter_with_no_needs_line_needs_nothing_written() {
    let status = parse_status(NEEDING);

    assert_eq!(status.chapters[2].needs, Vec::<String>::new());
  }

  #[test]
  fn a_need_on_a_chapter_whose_steps_all_passed_is_met() {
    let status = parse_status(NEEDING);

    assert_eq!(need_state(&status.chapters, "1"), Label::Passed);
  }

  #[test]
  fn a_need_on_a_chapter_with_a_step_waiting_on_the_user_waits() {
    let status = parse_status(NEEDING);

    assert_eq!(need_state(&status.chapters, "3"), Label::Waiting);
  }

  #[test]
  fn a_need_on_a_chapter_with_a_step_still_to_pass_is_locked() {
    let status = parse_status(NEEDING);

    assert_eq!(need_state(&status.chapters, "2"), Label::Locked);
  }

  #[test]
  fn an_id_need_is_met_once_every_step_before_the_first_chapter_passed() {
    let status = parse_status(NEEDING);

    assert_eq!(need_state(&status.chapters, "id:setup"), Label::Passed);
  }

  #[test]
  fn an_id_need_on_a_step_waiting_on_the_user_before_the_first_chapter_waits() {
    let status = parse_status("Plan\n  passed  1. Set up\n  active  2. Ask\n    stop     sign-off: Ask\n    asks     sign-off 1\nchapter 1: Build\n    needs id:setup\n  locked  3. Build it\n");

    assert_eq!(need_state(&status.chapters, "id:setup"), Label::Waiting);
  }

  #[test]
  fn list_lines_read_as_each_state() {
    let found = tabs::listed("a running run 1\nb agent run 2\nc user run 3\nd paused run 4\ne held run 5\nf complete run 6\n");

    let states: Vec<Lifecycle> = found.iter().map(|saga| saga.lifecycle).collect();
    assert_eq!(states, [Lifecycle::Running, Lifecycle::Agent, Lifecycle::User, Lifecycle::Paused, Lifecycle::Held, Lifecycle::Complete]);
  }

  #[test]
  fn a_step_that_asks_the_user_waits_and_a_stuck_one_stays_active_with_its_reason() {
    let first = |rows: &str| parse_status(&format!("Plan\n  active  1. Try it\n{}  locked  2. Next\n", rows)).chapters.remove(0);
    let found = [
      first("    stop     sign-off: Try it\n    asks     sign-off 91b7\n"),
      first("    stop     stuck: which key wins\n"),
      first("    stop     check failed: exit 1\n"),
    ];

    let said = found.map(|chapter| (chapter.label, chapter.steps));
    let stuck = Step {
      label: StepLabel::Stuck,
      title: String::from("which key wins"),
    };
    assert_eq!(said, [(Label::Waiting, vec![]), (Label::Active, vec![stuck]), (Label::Active, vec![])]);
  }

  #[test]
  fn a_stop_for_the_user_reads_its_question_with_its_id() {
    let text = "Saga: stopped at step 2 of 3, for the user\nstop: sign-off: Show it\nid: 91b7\nprompt: Show it\ncheck: user sign-off\n\nhint: the user answers this in the window\nnext: tell the user what waits on them, then stop\n";

    let expected = Current {
      printed: String::from(text),
      state: Lifecycle::User,
      number: Some(2),
      round: 1,
      stop: Some(String::from("sign-off: Show it")),
      question: Some(String::from("91b7")),
      prompt: String::from("Show it"),
      check: String::from("user sign-off"),
      next: String::from("tell the user what waits on them, then stop"),
      ..Current::default()
    };
    assert_eq!(parse_current(text), Some(expected));
  }

  #[test]
  fn a_stop_for_the_agent_reads_its_round_and_findings_and_asks_no_one() {
    let text = "Saga: stopped at step 2 of 3, fix 2 of 3, for the agent, round 3\nstop: review rejected\nprompt: Fix it\nfinding: 1. too vague\nfinding: 2. too: wide\nnext: fix each finding, then run saga go\n";

    let current = parse_current(text).expect("a block");

    assert_eq!((current.state, current.number, current.round), (Lifecycle::Agent, Some(2), 3));
    assert_eq!((current.question, current.open), (None, fixtures::args(&["1. too vague", "2. too: wide"])));
  }

  #[test]
  fn a_prompt_of_several_lines_keeps_them_and_ends_at_the_check() {
    let current = parse_current("Saga: running step 1 of 1\nstop: check failed\n  goal: no\nprompt: Write it\n  \n  next: to the list\ncheck: file a.txt\nnext: work\n").expect("a block");

    assert_eq!((current.prompt.as_str(), current.check.as_str(), current.next.as_str()), ("Write it\n\nnext: to the list", "file a.txt", "work"));
  }

  #[test]
  fn a_heading_reads_as_running_or_paused() {
    let states = ["running step 1 of 2", "paused at step 1 of 2"].map(|place| parse_current(&format!("Plan: the export: {}\n", place)).expect("a block").state);

    assert_eq!(states, [Lifecycle::Running, Lifecycle::Paused]);
  }

  #[test]
  fn a_running_line_marks_its_own_step_as_running() {
    let current = ON_2.replace("prompt: ", "running: check (pauses after it)\nprompt: ");
    let View::Saga { status, .. } = fixtures::polled(AT_2, &current) else { panic!("no saga view") };

    let running: Vec<bool> = status.chapters.iter().map(|chapter| chapter.running).collect();
    assert_eq!(running, [false, true, false]);
  }

  #[test]
  fn a_step_starting_to_wait_on_the_user_is_no_restart() {
    assert!(!restarted(&fixtures::polled(AT_2, ON_2), &fixtures::asking("sign-off: Show it")));
  }

  const ASIDE: &str = "Plan\n  passed  1. Build it\n  waiting 2. Show it\n  locked  3. Ship it\n  active  4. Write the docs\n";

  #[test]
  fn the_active_step_is_the_one_worked_on_while_an_earlier_one_waits_for_the_user() {
    let status = parse_status(ASIDE);

    assert_eq!((active_number(&status, false), status.chapters[1].label.clone()), (4, Label::Waiting));
  }

  #[test]
  fn a_question_taken_up_again_is_no_restart_and_a_saga_begun_again_is_one() {
    let current = |step: usize| format!("Plan: stopped at step {step} of 4, for the agent\nprompt: Go on\ncheck: file a.txt\nnext: work\n");
    let ahead = fixtures::polled(ASIDE, &current(4));
    let taken_up = fixtures::polled("Plan\n  passed  1. Build it\n  active  2. Show it\n  locked  3. Ship it\n  passed  4. Write the docs\n", &current(2));
    let again = fixtures::polled("Plan\n  active  1. Build it\n  locked  2. Show it\n  locked  3. Ship it\n  locked  4. Write the docs\n", &current(1));

    assert_eq!((restarted(&ahead, &taken_up), restarted(&taken_up, &again)), (false, true));
  }

  #[test]
  fn a_question_the_saga_went_on_past_is_still_asked_and_the_band_names_it() {
    let current = |said: &str| format!("Plan: stopped at step 4 of 4, for the agent\nmeanwhile: {said}\nprompt: Write the docs\ncheck: file a.txt\nnext: work\n");
    let open = current("step 2 waits for the user: Show it (to them) (91b7)");
    let answered = current("step 2 was accepted, taken up once this chapter ends");

    let asked = sign_off::sign_off("plan", &fixtures::polled(ASIDE, &open), &[]).map(|asked| (asked.number, asked.title, asked.id));
    assert_eq!(asked, Some((2, String::from("Show it (to them)"), String::from("91b7"))));
    assert_eq!(sign_off::sign_off("plan", &fixtures::polled(ASIDE, &answered), &[]), None);
    let rows = |text: &str| sign_off::band(parse_current(text).as_ref(), &[], Some(Mark::File));
    assert_eq!(rows(&answered)[2], (String::from("meanwhile"), String::from("step 2 was accepted, taken up once this chapter ends")));
    assert_eq!(rows(&open)[2], (String::from("meanwhile"), String::from("step 2 waits for the user: Show it (to them)")));
  }

  #[test]
  fn the_band_names_a_rejected_round_and_lists_its_findings() {
    let current = parse_current("Saga: stopped at step 2 of 3, for the agent, round 2\nprompt: Review it\nfinding: 1. Exit code only\nfinding: 2. Index order\nnext: fix\n");

    let expected = [("agent review gate", "round 1 rejected, 2 findings open"), ("finding", "1. Exit code only"), ("finding", "2. Index order"), ("next", "fix")];
    assert_eq!(sign_off::band(current.as_ref(), &[], Some(Mark::Review)), expected.map(|(key, value)| (String::from(key), String::from(value))));
  }

  #[test]
  fn the_band_names_a_running_review_and_build() {
    let first = |running: &str, mark| sign_off::band(parse_current(&ON_2.replace("prompt: ", &format!("running: {}\nprompt: ", running))).as_ref(), &[], Some(mark))[0].1.clone();

    let said = [first("review", Mark::Review), first("review", Mark::User), first("build", Mark::Build)];
    assert_eq!(said, ["reviewing", "reviewing for you", "building, the builder writes the change"]);
  }

  #[test]
  fn the_list_centers_the_row_waiting_on_the_user() {
    let chapters = [fixtures::chapter(Label::Passed, 0), fixtures::chapter(Label::Waiting, 0), fixtures::chapter(Label::Locked, 0)];

    assert_eq!(worked_row(&chapters), Some(1));
  }

  #[test]
  fn a_step_the_user_accepts_glides_to_the_next_one() {
    let view = |first: Label, second: Label| {
      let mut chapters = vec![fixtures::chapter(first, 0), fixtures::chapter(second, 0)];
      chapters[1].number = 2;
      fixtures::asked_view(chapters)
    };

    assert_eq!(placement(Some(&view(Label::Waiting, Label::Locked)), &view(Label::Passed, Label::Waiting)), Some(Move::Glide));
  }

  #[test]
  fn a_question_above_every_step_is_asked_on_none() {
    let status = parse_status("Saga\n    stop     sign-off\n    asks     sign-off 91b7\n  active  1. Show it\n");

    assert_eq!(status.chapters.iter().map(|line| line.label.clone()).collect::<Vec<_>>(), [Label::Active]);
  }

  #[test]
  fn a_skipped_step_is_in_neither_number_of_the_count() {
    let status = parse_status("Saga\n  passed  1. One\n  skipped 2. Two\n    reason   nothing from: true\n  locked  3. Three\n");

    assert_eq!((status.chapters.len(), eyebrow(&status)), (3, String::from("1 OF 2 PASSED")));
  }

  #[test]
  fn a_chapter_with_a_skipped_step_is_done_and_one_skipped_whole_is_not() {
    let status = parse_status("Saga\nchapter 1: Build\n  passed  1. One\n  skipped 2. Two\nchapter 2: Benchmarks\n  skipped 3. Three\nchapter 3: Next\n  active  4. Four\n");

    assert_eq!((chapters_done(&status), last_done(&status)), (1, String::from("1 Build")));
  }

  #[test]
  fn a_need_on_a_chapter_skipped_whole_is_met() {
    let status = parse_status("Saga\nchapter 1: Benchmarks\n  skipped 1. Run them\nchapter 2: Next\n    needs 1\n  active  2. Write it\n");

    assert_eq!(need_state(&status.chapters, "1"), Label::Passed);
  }

  #[test]
  fn a_step_whose_when_runs_does_not_shine() {
    let asking = ON_2.replace("prompt: ", "running: when (pauses after it)\nprompt: ");
    let View::Saga { status, .. } = fixtures::polled(AT_2, &asking) else { panic!("a saga is shown") };

    assert!(!status.chapters.iter().any(|chapter| chapter.running));
  }
}

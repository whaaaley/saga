use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Label {
  Passed,
  Active,
  Locked,
  Held,
  // A step of a chapter the user dropped, its goal carrying the note `(dropped: <reason>)`.
  Dropped,
  // An entry waiting on held chapters it needs, its goal carrying the note `needs <m>, <k>`.
  Blocked,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct ChapterLine {
  pub(crate) label: Label,
  pub(crate) number: usize,
  pub(crate) goal: String,
  // The chapter this line starts, its number, label and state.
  pub(crate) group: Option<(usize, String, Label)>,
  // The entries the chapter this line starts needs, each as its `needs` line names it: a chapter number, or `id:` and
  // the written id of an entry before any labeled chapter.
  pub(crate) needs: Vec<String>,
  // When the chapter this line starts began, from the `began` line `saga status` prints under its chapter line.
  pub(crate) began: Option<u64>,
  // Its review rounds, 1 for a chapter worked in one round or not yet reviewed again.
  pub(crate) rounds: usize,
  pub(crate) steps: Vec<Step>,
  // Which gate the chapter waits behind, from `saga status --marks`, or none when that listing named no such chapter.
  pub(crate) mark: Option<Mark>,
  // Whether its check or reviewer runs right now, from `saga current`'s `running:` line for the active step.
  pub(crate) running: bool,
  // Each review round's token counts, its round then new and cached, from `saga status --tokens`, in round order.
  pub(crate) tokens: Vec<(usize, (u64, u64))>,
  // The milestone this line starts, its number and label, from the `milestone <k>: <label>` line above it.
  pub(crate) milestone: Option<(usize, String)>,
}

// Who opens a chapter's gate: saga running its check, the saga's reviewer, or the user.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Mark {
  Check,
  Review,
  Build,
  User,
}

pub(crate) fn mark_word(mark: Mark) -> &'static str {
  match mark {
    Mark::Check => "command gate",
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
  // A finding of the review's last rejection, open or resolved.
  Open,
  Fixed,
  Declined,
  // The heading of one review round's findings, kept under its chapter.
  Round,
  // Why a held step waits: the user's rejection, or the failure that held it.
  Rejected,
  Failed,
  // The drop a held sign-off asks the user to decide, named under its buttons.
  Asked,
  // A chapter's need that holds a step for the user.
  Waiting,
}

// One fix step `saga status` lists under the active chapter.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Step {
  pub(crate) label: StepLabel,
  pub(crate) goal: String,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Status {
  pub(crate) name: String,
  pub(crate) chapters: Vec<ChapterLine>,
  // The index of the last step line of each milestone `status` heads, in order.
  pub(crate) milestones: Vec<usize>,
  // Each chapter with a kind, its number mapped to the kind and the color its `chapter` line names.
  pub(crate) kinds: Vec<(usize, (String, String))>,
}

#[derive(Debug, PartialEq, Default, Clone)]
pub(crate) struct Current {
  // What `saga current` printed, whole and as printed, for raw mode.
  pub(crate) printed: String,
  pub(crate) heading: String,
  // Whether the saga waits for the user's Begin, its heading then the whole of what `current` says beside its hint.
  pub(crate) waiting: bool,
  pub(crate) hint: String,
  pub(crate) goal: String,
  pub(crate) check: String,
  // The gate decided right now, `check` or `review`, from the `running: ` line.
  pub(crate) running: Option<String>,
  pub(crate) open: Vec<String>,
  pub(crate) held: Vec<String>,
  // Each `blocked:` line of a held saga, a blocked entry's first chapter and the holds it needs.
  pub(crate) blocked: Vec<String>,
  // Every active chapter after the first, as `<n>. <goal>`, from the blocks after the first.
  pub(crate) others: Vec<String>,
  // Each active step whose check or review runs now, by number, from a `running:` line in its block.
  pub(crate) running_steps: Vec<usize>,
  pub(crate) next: String,
  // The review round once past the first, else 0.
  pub(crate) round: usize,
  // The running fix step's place and the step count, from the heading.
  pub(crate) step: Option<(usize, usize)>,
}

// What running one saga command gave: its exit code and output, a saga that would not run or
// ended on a signal, or no saga found at all.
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
  Saga { status: Status, current: Option<Box<Current>>, complete: bool, held: bool },
}

// The saga beside the window first, so one install keeps both the same version, then the PATH's.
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

// Runs a command with `input` written to its standard input, as a press passes its window code, or none at all.
pub(crate) fn run_with_input(sagas: &[PathBuf], project: &Path, args: &[String], input: Option<String>) -> Run {
  let command = args.join(" ");
  for saga in sagas {
    let started = Command::new(saga)
      .args(args)
      .current_dir(project)
      .env("SAGA_WINDOW", "1")
      .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn();
    let output = match started.and_then(|mut child| {
      if let (Some(text), Some(mut stdin)) = (&input, child.stdin.take()) {
        use std::io::Write;
        let _ = stdin.write_all(text.as_bytes());
      }
      child.wait_with_output()
    }) {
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
  let ((code, status), current, marks) = match printed() {
    Ok(printed) => printed,
    Err(view) => return view,
  };
  let parsed = parse_status(&status);
  let marked = parse_marks(&marks);
  let current = parse_current(&current).map(Box::new);
  let running: &[usize] = current.as_ref().map_or(&[], |current| &current.running_steps);
  let chapters = parsed
    .chapters
    .into_iter()
    .map(|chapter| ChapterLine {
      mark: marked.iter().find(|(number, _)| *number == chapter.number).map(|(_, mark)| *mark),
      running: running.contains(&chapter.number),
      ..chapter
    })
    .collect();
  let waiting = current.as_ref().is_some_and(|current| current.waiting);
  View::Saga {
    status: Status { chapters, ..parsed },
    current,
    complete: code == 0,
    held: code == 3 && !waiting,
  }
}

// The tokens a step's `round <k>` heading reported, or none when that round reported none.
pub(crate) fn round_tokens(chapter: &ChapterLine, heading: &str) -> Option<(u64, u64)> {
  let round: usize = heading.strip_prefix("round ")?.parse().ok()?;
  chapter.tokens.iter().find(|(number, _)| *number == round).map(|(_, counts)| *counts)
}

// Each line of `saga status --tokens` is a step's number, its round, then that round's new and cached token counts.
pub(crate) fn parse_tokens(text: &str) -> Vec<(usize, usize, (u64, u64))> {
  let read = |line: &str| {
    let words: Vec<&str> = line.split(' ').collect();
    let [step, round, new, cached] = words[..] else { return None };
    Some((step.parse().ok()?, round.parse().ok()?, (new.parse().ok()?, cached.parse().ok()?)))
  };
  text.lines().filter_map(read).collect()
}

// Sets each chapter's token counts from a `saga status --tokens` run, leaving a view whose read failed as it is.
pub(crate) fn with_tokens(view: View, tokens: Run) -> View {
  let View::Saga { mut status, current, complete, held } = view else { return view };
  if let Ok((_, text)) = output(tokens) {
    let counted = parse_tokens(&text);
    for chapter in &mut status.chapters {
      let mut rounds: Vec<(usize, (u64, u64))> = counted.iter().filter(|(number, ..)| *number == chapter.number).map(|(_, round, counts)| (*round, *counts)).collect();
      rounds.sort_by_key(|(round, _)| *round);
      chapter.tokens = rounds;
    }
  }
  View::Saga { status, current, complete, held }
}

// A token count as the step list writes it: whole thousands as `84k`, millions and billions to one decimal as `1.2M`
// and `1.2B`, and fewer than a thousand as they are.
pub(crate) fn compact(count: u64) -> String {
  if count >= 1_000_000_000 {
    return format!("{:.1}B", count as f64 / 1_000_000_000.0);
  }
  if count >= 1_000_000 {
    return format!("{:.1}M", count as f64 / 1_000_000.0);
  }
  if count >= 1_000 {
    return format!("{}k", count / 1_000);
  }
  count.to_string()
}

// Each line of `saga status --marks` is the saga's name, the step's number and its gate's name.
pub(crate) fn parse_marks(text: &str) -> Vec<(usize, Mark)> {
  let mut marks = Vec::new();
  for line in text.lines() {
    let mut words = line.rsplitn(3, ' ');
    let (Some(mark), Some(number)) = (words.next(), words.next()) else { continue };
    let mark = match mark {
      "command_succeed" | "file_exists" | "file_updated" | "file_sections" => Mark::Check,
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

// Each chapter line is two spaces, a label padded to seven characters, a space, `<n>. ` and the goal,
// and a `chapter <k>: <label>` line labels the chapter right under it.
// What `current` and `status` put after a saga's name while it waits for the user's Begin.
pub(crate) const WAITS_TO_BEGIN: &str = ": waits for the user to begin it";

pub(crate) fn parse_status(text: &str) -> Status {
  let mut lines = text.lines();
  let first = lines.next().unwrap_or_default();
  let name = first.strip_suffix(WAITS_TO_BEGIN).unwrap_or(first).to_string();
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

// A chapter is dropped once all its steps are, held once any step in it is held, passed once all are, active while one is, and locked otherwise.
pub(crate) fn chapter_state(labels: impl Iterator<Item = Label> + Clone) -> Label {
  if labels.clone().any(|label| label == Label::Held) {
    return Label::Held;
  }
  if labels.clone().all(|label| label == Label::Dropped) {
    return Label::Dropped;
  }
  if labels.clone().all(|label| label == Label::Passed) {
    return Label::Passed;
  }
  if labels.clone().any(|label| label == Label::Active) {
    return Label::Active;
  }
  Label::Locked
}

// The number and label of a `milestone <k>: <label>` line.
pub(crate) fn milestone_heading(line: &str) -> Option<(usize, String)> {
  let (number, label) = line.strip_prefix("milestone ")?.split_once(": ")?;
  Some((number.parse().ok()?, String::from(label)))
}

// The number and label of a `chapter <k>: <label>` heading.
// The kind and color a `chapter <k> / <kind> <color>: <label>` line names, none for a chapter with no kind.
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
  if let Some(rest) = rest.strip_prefix("dropped ") {
    let (number, written) = rest.split_once(". ")?;
    let (goal, _) = written.rsplit_once(" (")?;
    return chapter_line(Label::Dropped, number, String::from(goal), 1);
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
  chapter_line(label, number, goal, rounds)
}

// The state of one need of a chapter, from the steps of the chapter it names: passed once every one has passed, held
// while one is held, and locked otherwise.
pub(crate) fn need_state(chapters: &[ChapterLine], need: &str) -> Label {
  let first = chapters.iter().position(|chapter| chapter.group.is_some()).unwrap_or(chapters.len());
  let steps = match need.strip_prefix("id:") {
    Some(_) => &chapters[..first],
    None => {
      let start = chapters.iter().position(|chapter| chapter.group.as_ref().is_some_and(|(number, _, _)| number.to_string() == need)).unwrap_or(chapters.len());
      let end = chapters[start..].iter().skip(1).position(|chapter| chapter.group.is_some()).map_or(chapters.len(), |after| start + 1 + after);
      &chapters[start..end]
    }
  };
  if steps.iter().any(|step| step.label == Label::Held) {
    return Label::Held;
  }
  if steps.iter().all(|step| step.label == Label::Passed) {
    return Label::Passed;
  }
  Label::Locked
}

// A listed line with no group, fix steps or mark yet, none when its number is not one.
pub(crate) fn chapter_line(label: Label, number: &str, goal: String, rounds: usize) -> Option<ChapterLine> {
  Some(ChapterLine {
    label,
    number: number.parse().ok()?,
    goal,
    group: None,
    needs: Vec::new(),
    began: None,
    rounds,
    steps: Vec::new(),
    mark: None,
    running: false,
    tokens: Vec::new(),
    milestone: None,
  })
}

// A blocked line ends ` (needs <m>, <k>)`, which the window shows as the note `needs <m>, <k>`.
pub(crate) fn parse_blocked(number: &str, written: &str) -> Option<ChapterLine> {
  let (goal, needs) = written.rsplit_once(" (needs ")?;
  let needs = needs.strip_suffix(')')?;
  chapter_line(Label::Blocked, number, format!("{}  needs {}", goal, needs), 1)
}

// Takes a ` (round <k>)` or ` (<k> rounds)` suffix off a goal, giving the goal and its rounds.
pub(crate) fn split_rounds(written: &str) -> (String, usize) {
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
pub(crate) fn parse_step_line(line: &str) -> Option<Step> {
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
    "declined" => StepLabel::Declined,
    "rejected" => StepLabel::Rejected,
    "failed" => StepLabel::Failed,
    _ => return None,
  };
  Some(Step {
    label,
    goal: String::from(goal.trim_start()),
  })
}

pub(crate) fn parse_current(text: &str) -> Option<Current> {
  if text.trim() == "complete" {
    return None;
  }
  let mut lines = text.lines();
  let heading = lines.next().unwrap_or_default().to_string();
  // Each further active step's block opens with the same `<name>: step ` its first line does.
  let opening = heading.split_once(": step ").map(|(name, _)| format!("{}: step ", name));
  let mut current = Current {
    printed: String::from(text),
    step: fix_step(&heading),
    waiting: heading.ends_with(WAITS_TO_BEGIN),
    heading,
    ..Current::default()
  };
  let mut further: Option<String> = None;
  let first = opening
    .as_ref()
    .and_then(|opening| current.heading.strip_prefix(opening.as_str()))
    .and_then(|place| place.split_once(" of "))
    .map(|(number, _)| String::from(number));
  for line in lines {
    if line.starts_with("running: ")
      && let Some(number) = further.as_ref().or(first.as_ref()).and_then(|number| number.parse().ok())
    {
      current.running_steps.push(number);
    }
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
    } else if let Some(hint) = line.strip_prefix("hint: ").filter(|_| current.waiting) {
      current.hint = hint.to_string();
    }
  }
  Some(current)
}

// The `fix <k> of <m>` a heading ends with while a fix runs.
pub(crate) fn fix_step(heading: &str) -> Option<(usize, usize)> {
  let (_, place) = heading.rsplit_once(", fix ")?;
  let (running, total) = place.split_once(" of ")?;
  Some((running.parse().ok()?, total.parse().ok()?))
}

// The active chapter's number, or one past the last once no chapter is active, complete or held only.
pub(crate) fn active_number(status: &Status, complete: bool) -> usize {
  let active = status.chapters.iter().find(|chapter| chapter.label == Label::Active);
  match active {
    Some(chapter) if !complete => chapter.number,
    _ => status.chapters.len() + 1,
  }
}

// Whether a poll shows the saga started over, under another name or with its active chapter falling, so the list jumps
// to the active chapter rather than gliding.
pub(crate) fn restarted(before: &View, after: &View) -> bool {
  let (View::Saga { status: was, complete: was_complete, .. }, View::Saga { status, complete, .. }) = (before, after) else {
    return false;
  };
  status.name != was.name || active_number(status, *complete) < active_number(was, *was_complete)
}

pub(crate) fn ago(seconds: u64) -> String {
  match seconds {
    0..60 => "just now".into(),
    60..3600 => format!("{}m ago", seconds / 60),
    3600..86400 => format!("{}h ago", seconds / 3600),
    _ => format!("{}d ago", seconds / 86400),
  }
}

// Chapters whose steps have all passed, the steps before the first label counting as one.
// The last chapter whose steps have all passed, as `<number> <label>`, or empty before any has.
pub(crate) fn last_done(status: &Status) -> String {
  let mut last = String::new();
  let mut current = String::new();
  let mut open = false;
  for line in &status.chapters {
    if let Some((number, label, _)) = &line.group {
      if !current.is_empty() && !open {
        last = current;
      }
      current = format!("{} {}", number, label);
      open = false;
    }
    open = open || line.label != Label::Passed;
  }
  if !current.is_empty() && !open {
    last = current;
  }
  last
}

pub(crate) fn chapters_done(status: &Status) -> usize {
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

pub(crate) fn passed_count(status: &Status) -> usize {
  status.chapters.iter().filter(|chapter| chapter.label == Label::Passed).count()
}

pub(crate) fn eyebrow(status: &Status) -> String {
  let counted = status.chapters.iter().filter(|chapter| chapter.label != Label::Dropped).count();
  format!("{} OF {} PASSED", passed_count(status), counted)
}

// The gate the band names: the active chapter's, or the user's while only held chapters are left.
pub(crate) fn active_mark(status: &Status, complete: bool) -> Option<Mark> {
  let active = active_number(status, complete);
  let found = status.chapters.iter().find(|chapter| chapter.number == active).and_then(|chapter| chapter.mark);
  let held = status.chapters.iter().any(|chapter| chapter.label == Label::Held);
  if found.is_none() && held { Some(Mark::User) } else { found }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures::{AT_2, AT_3, CHANGED_PREVIEW, CURRENT, GROUPED, HELD_CURRENT, NOTHING_CHANGED, ON_2, ON_3, ROUNDS_STATUS, STATUS};
  use crate::tabs::Lifecycle;
  use crate::{centered_line, fixtures, layout, placement, sign_off, socket, tabs};
  use std::env;

  #[test]
  fn a_chapter_heading_with_a_kind_names_its_number_label_kind_and_color() {
    let line = "chapter 36 / bugfix red: The window never showed parity's saga";

    assert_eq!(chapter_heading(line), Some((36, String::from("The window never showed parity's saga"))));
    assert_eq!(chapter_kind(line), Some((String::from("bugfix"), String::from("red"))));
  }

  #[test]
  fn a_chapter_heading_without_a_kind_names_none() {
    assert_eq!(chapter_kind("chapter 37: No knowledge of external tools"), None);
  }

  #[test]
  fn list_lines_read_as_each_saga_and_its_state() {
    let found = tabs::listed("one complete run 1\nplan in progress run 1\n");

    assert_eq!(found, vec![fixtures::listed_saga("one", true), fixtures::listed_saga("plan", false)]);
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
  fn a_declined_finding_line_sits_under_its_chapter_with_its_reason() {
    let chapters = parse_status("Saga\n  active  1. Review it (round 2)\n    declined 1. one: settled\n    open    2. two\n").chapters;

    let goals: Vec<String> = chapters[0].steps.iter().map(|step| step.goal.clone()).collect();
    assert_eq!(goals, vec![String::from("1. one: settled"), String::from("2. two")]);
    assert!(![StepLabel::Open, StepLabel::Fixed].contains(&chapters[0].steps[0].label), "a declined finding reads as open or fixed");
    assert_eq!(chapters[0].steps[1].label, StepLabel::Open);
  }

  #[test]
  fn token_counts_read_as_thousands_and_millions() {
    let written = [compact(999), compact(84_000), compact(1_200_000), compact(3_100_000_000)];
    assert_eq!(written, [String::from("999"), String::from("84k"), String::from("1.2M"), String::from("3.1B")]);
  }

  #[test]
  fn token_lines_read_each_count_by_step_and_round() {
    assert_eq!(parse_tokens("2 1 4000 100000\nbad\n2 4000 100000\n5 2 1 2\n"), vec![(2, 1, (4000, 100000)), (5, 2, (1, 2))]);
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
      stdout: String::from("Saga: step 2 of 2\ngoal: Build\n"),
      stderr: String::new(),
    };
    let marks = Run::Exited {
      code: 1,
      stdout: String::new(),
      stderr: String::new(),
    };
    let tokens = Run::Exited {
      code: 1,
      stdout: String::from("1 2 20 200\n1 1 10 100\n"),
      stderr: String::new(),
    };

    let View::Saga { status, .. } = with_tokens(view(status, current, marks), tokens) else { panic!("no saga view") };

    assert_eq!(status.chapters[0].tokens, vec![(1, (10, 100)), (2, (20, 200))]);
    assert_eq!(status.chapters[1].tokens, vec![]);
  }

  #[test]
  fn a_round_heading_carries_its_own_rounds_count() {
    let mut line = chapter_line(Label::Passed, "4", String::from("Review it"), 3).expect("a line");
    line.tokens = vec![(1, (6_000, 1_200_000)), (3, (2_000, 632_000))];

    let found = [round_tokens(&line, "round 1"), round_tokens(&line, "round 2"), round_tokens(&line, "round 3")];
    assert_eq!(found, [Some((6_000, 1_200_000)), None, Some((2_000, 632_000))]);
  }

  #[test]
  fn marks_lines_read_each_gate_by_chapter_number() {
    let marks = parse_marks("my saga 1 file_updated\nmy saga 2 agent_review\nmy saga 3 agent_build\nmy saga 4 user_review\nmy saga 5 other\n");

    assert_eq!(marks, vec![(1, Mark::Check), (2, Mark::Review), (3, Mark::Build), (4, Mark::User)]);
  }

  #[test]
  fn a_sections_gate_reads_as_a_command_gate() {
    let marks = parse_marks("my saga 1 file_sections\n");

    assert_eq!(marks, vec![(1, Mark::Check)]);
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
      stdout: String::from("saga 1 command_succeed\nsaga 2 agent_review\n"),
      stderr: String::new(),
    };

    let View::Saga { status, complete, .. } = view(status, current, marks) else { panic!("no saga view") };

    let found: Vec<Option<Mark>> = status.chapters.iter().map(|chapter| chapter.mark).collect();
    assert_eq!(found, vec![Some(Mark::Check), Some(Mark::Review)]);
    assert_eq!(active_mark(&status, complete), Some(Mark::Review));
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
          needs: Vec::new(),
          began: None,
          rounds: 1,
          steps: Vec::new(),
          mark: None,
          running: false,
          tokens: Vec::new(),
          milestone: None,
        },
        ChapterLine {
          label: Label::Active,
          number: 2,
          goal: "Review the plan".into(),
          group: None,
          needs: Vec::new(),
          began: None,
          rounds: 1,
          steps: Vec::new(),
          mark: None,
          running: false,
          tokens: Vec::new(),
          milestone: None,
        },
        ChapterLine {
          label: Label::Locked,
          number: 10,
          goal: "Commit the work".into(),
          group: None,
          needs: Vec::new(),
          began: None,
          rounds: 1,
          steps: Vec::new(),
          mark: None,
          running: false,
          tokens: Vec::new(),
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
  fn a_held_chapter_line_keeps_its_held_label_number_and_goal() {
    let chapters = parse_status("Shown\n  passed  1. Write the done file\n  held    2. Show the user\n").chapters;

    assert_eq!(chapters.len(), 2);
    assert_eq!(format!("{:?}", chapters[1].label), "Held");
    assert_eq!(chapters[1].number, 2);
    assert_eq!(chapters[1].goal, "Show the user");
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
  fn a_blocked_chapter_line_keeps_its_label_and_shows_its_needs_as_a_note() {
    let chapters = parse_status("Deps\n  held    1. Work a\n  blocked 2. Work b (needs 1, 3)\n").chapters;

    assert_eq!(chapters[1].label, Label::Blocked);
    assert_eq!(chapters[1].number, 2);
    assert_eq!(chapters[1].goal, "Work b  needs 1, 3");
  }

  #[test]
  fn each_block_with_a_running_line_names_its_own_step_as_running() {
    let text = "Deps: step 1 of 2\ngoal: Work a\nnext: work a\n\nDeps: step 2 of 2\nrunning: check\ngoal: Work b\nnext: wait\n";

    assert_eq!(parse_current(text).unwrap_or_default().running_steps, vec![2]);
  }

  #[test]
  fn a_current_with_two_blocks_reads_the_first_and_lists_the_others_goal() {
    let text = "Deps: step 1 of 2\nrunning: review\ngoal: Work a\ncheck: an approving unlock from its opener\n\nhint: wait\nnext: wait for it\n\nDeps: step 2 of 2\ngoal: Work b\ncheck: file b.txt must exist\n\nhint: work\nnext: work b\n";

    let current = parse_current(text).unwrap_or_default();

    assert_eq!(current.goal, "Work a");
    assert_eq!(current.next, "wait for it");
    assert_eq!(current.others, vec![String::from("2. Work b")]);
    assert_eq!(sign_off::band(Some(&current), 2, None).last(), Some(&(String::from("also active"), String::from("2. Work b"))));
  }

  #[test]
  fn a_held_list_line_is_read_as_held_rather_than_in_progress() {
    let found = tabs::listed("shown held run 4\nother in progress run 5\n");

    assert!(format!("{:?}", found[0]).to_lowercase().contains("held"), "{:?}", found[0]);
    assert!(!format!("{:?}", found[1]).to_lowercase().contains("held"), "{:?}", found[1]);
  }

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

    let held = view(exited(3), current(), fixtures::unmarked());
    let in_progress = view(exited(1), current(), fixtures::unmarked());

    assert_ne!(held, in_progress);
  }

  #[test]
  fn a_chapter_heading_labels_the_step_under_it_with_its_number() {
    let chapters = parse_status(GROUPED).chapters;

    assert_eq!(chapters[1].group.clone().map(|(number, label, _)| (number, label)), Some((1, String::from("tests"))));
  }

  #[test]
  fn a_held_steps_rejection_and_failure_read_as_their_reasons() {
    let status = parse_status("Plan\n  held    1. Try it\n    rejected not yet\n  held    2. Pass it\n    failed  3 times: `exit 1` exited with 1\n");

    assert_eq!(status.chapters[0].steps[0].label, StepLabel::Rejected);
    assert_eq!(status.chapters[0].steps[0].goal, "not yet");
    assert_eq!(status.chapters[1].steps[0].label, StepLabel::Failed);
    assert_eq!(status.chapters[1].steps[0].goal, "3 times: `exit 1` exited with 1");
  }

  #[test]
  fn a_chapter_whose_steps_all_dropped_is_dropped() {
    assert_eq!(chapter_state([Label::Dropped, Label::Dropped].into_iter()), Label::Dropped);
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
  fn current_reads_every_prefixed_line() {
    let text = "Saga: step 2 of 3\nrunning: review\ngoal: Review it\ncheck: an approving unlock from its opener\nfinding: 1. too vague (open)\nnext: address it\n";

    assert_eq!(
      parse_current(text),
      Some(Current {
        printed: text.into(),
        waiting: false,
        hint: String::new(),
        heading: "Saga: step 2 of 3".into(),
        goal: "Review it".into(),
        check: "an approving unlock from its opener".into(),
        running: Some("review".into()),
        open: vec!["1. too vague".into()],
        held: Vec::new(),
        blocked: Vec::new(),
        others: Vec::new(),
        running_steps: vec![2],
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
        printed: text.into(),
        waiting: false,
        hint: String::new(),
        heading: "Saga: step 1 of 3".into(),
        goal: "Write it".into(),
        check: "file a.txt".into(),
        running: None,
        open: Vec::new(),
        held: Vec::new(),
        blocked: Vec::new(),
        others: Vec::new(),
        running_steps: Vec::new(),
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

  #[test]
  fn candidates_try_the_saga_beside_the_window_then_the_path() {
    let found = candidates(Path::new("/opt/bin/saga-window"));

    assert_eq!(found, vec![PathBuf::from("/opt/bin/saga"), PathBuf::from("saga")]);
  }

  #[test]
  fn a_status_exiting_1_is_in_progress() {
    let shown = view(fixtures::exited(1, "Saga\n  active  1. Only\n"), fixtures::exited(0, CURRENT), fixtures::unmarked());

    assert!(matches!(shown, View::Saga { complete: false, current: Some(_), .. }));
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
    let shown = view(fixtures::exited(0, "Saga\n  passed  1. Only\ncomplete\n"), fixtures::exited(0, "complete\n"), fixtures::unmarked());

    assert!(matches!(shown, View::Saga { complete: true, current: None, .. }));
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
  fn the_last_active_chapter_held_is_no_restart() {
    let held_only = "Saga\n  passed  1. Write it\n  passed  2. Review it\n  held    3. Ship it\n";
    let on_held = "Saga: held\nheld: 3. Ship it (by user)\nnext: tell the user these chapters wait on them, then stop\n";

    assert!(!restarted(&fixtures::polled(AT_3, ON_3), &view(fixtures::exited(3, held_only), fixtures::exited(0, on_held), fixtures::unmarked())));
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
  fn a_waiting_list_line_is_read_as_waiting() {
    let found = tabs::listed("plan waiting run 4\n");

    assert_eq!(found.iter().map(|saga| (saga.name.as_str(), saga.lifecycle)).collect::<Vec<_>>(), vec![("plan", Lifecycle::Waiting)]);
  }

  #[test]
  fn a_list_line_ends_with_its_runs_id() {
    let found = tabs::listed("one complete run 17\nmy plan in progress run 9\n");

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
  fn a_dropped_step_reads_as_its_goal_alone_and_leaves_the_total() {
    let status = parse_status("Plan\n  passed  1. Write one\n  dropped 2. Write two (no longer wanted)\n  active  3. Write last\n");

    assert_eq!(status.chapters[1].label, Label::Dropped);
    assert_eq!(status.chapters[1].goal, "Write two");
    assert!(status.chapters[1].steps.is_empty());
    assert_eq!(eyebrow(&status), "1 OF 2 PASSED");
  }

  #[test]
  fn the_band_keys_a_review_gate_by_its_kind_and_waits_before_any_review() {
    let current = parse_current(ON_2);

    let expected = vec![(String::from("agent review gate"), "waiting, saga advance hands it to the reviewer".to_string()), (String::from("next"), "ask".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), 3, Some(Mark::Review)), expected);
  }

  #[test]
  fn the_band_names_a_rejected_round_and_lists_only_its_open_findings() {
    let findings = ["finding: 1. No comma test (resolved)", "finding: 2. Exit code only (open)", "finding: 3. Index order (open)"];
    let current = parse_current(&format!("{}{}\n", ON_2.replace("goal: ", "round: 2\ngoal: "), findings.join("\n")));

    assert_eq!(
      sign_off::band(current.as_ref(), 3, Some(Mark::Review)),
      vec![
        (String::from("agent review gate"), "round 1 rejected, 2 findings open".to_string()),
        (String::from("finding"), "2. Exit code only".to_string()),
        (String::from("finding"), "3. Index order".to_string()),
        (String::from("next"), "ask".to_string()),
      ]
    );
  }

  #[test]
  fn the_band_waits_again_once_every_finding_of_a_rejection_is_resolved() {
    let current = parse_current(&format!("{}finding: 1. No comma test (resolved)\n", ON_2.replace("goal: ", "round: 2\ngoal: ")));

    let expected = vec![(String::from("agent review gate"), "waiting, saga advance hands it to the reviewer".to_string()), (String::from("next"), "ask".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), 3, Some(Mark::Review)), expected);
  }

  #[test]
  fn the_band_names_a_running_review_as_held_by_the_reviewer() {
    let current = parse_current(&ON_2.replace("goal: ", "running: review\ngoal: "));

    let expected = vec![(String::from("agent review gate"), "reviewing, the reviewer holds the unlock".to_string()), (String::from("next"), "ask".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), 3, Some(Mark::Review)), expected);
  }

  #[test]
  fn the_band_keys_a_command_gate_by_its_kind_and_names_only_its_check() {
    let current = parse_current(&ON_3.replace("check: file a.txt", "check: command `scripts/check lint` must pass"));

    let expected = vec![(String::from("command gate"), "`scripts/check lint` must pass".to_string()), (String::from("next"), "work".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), 3, Some(Mark::Check)), expected);
  }

  #[test]
  fn the_band_names_a_running_check_as_checking() {
    let current = parse_current(&ON_3.replace("goal: ", "running: check\ngoal: "));

    let expected = vec![(String::from("command gate"), "checking: file a.txt".to_string()), (String::from("next"), "work".to_string())];
    assert_eq!(sign_off::band(current.as_ref(), 3, Some(Mark::Check)), expected);
  }

  #[test]
  fn the_band_keys_a_held_saga_as_a_user_gate_waiting_on_the_users_sign_off() {
    let current = parse_current("Saga: held\nheld: 2. Review it (by user)\nnext: tell the user\n");

    let expected = vec![
      (String::from("held"), "2. Review it (by user)".to_string()),
      (String::from("user gate"), "held for your sign-off, accept or reject".to_string()),
      (String::from("next"), "tell the user".to_string()),
    ];
    assert_eq!(sign_off::band(current.as_ref(), 3, Some(Mark::User)), expected);
  }

  #[test]
  fn the_socket_lives_in_the_runtime_folder() {
    let runtime = std::ffi::OsString::from("/run/user/1000");

    assert_eq!(socket::socket_path(Some(&runtime)), Some(PathBuf::from("/run/user/1000/saga-window.sock")));
  }

  #[test]
  fn a_failed_listing_shows_its_failure_on_only_that_projects_tabs() {
    let mut shown = fixtures::tabs(&["one", "two"], 0);
    shown.tabs[1].project = PathBuf::from("elsewhere");

    let views = tabs::failed_views(&shown, Path::new("."), &View::NotFound);

    assert_eq!(views, vec![(shown.tabs[0].clone(), View::NotFound)]);
  }

  #[test]
  fn changed_work_a_refusing_saga_holds_is_accepted_or_rejected_through_its_request() {
    let shown = View::Refused(String::from("saga: step 2 changed"));

    assert_eq!(sign_off::sign_off("plan", 7, &shown, &fixtures::exited(1, CHANGED_PREVIEW), &fixtures::key, Some("k")), Some(fixtures::accepting_changes()));
  }

  #[test]
  fn changed_work_outranks_a_complete_saga() {
    let status = fixtures::exited(0, "Saga\n  passed  1. Write it\ncomplete\n");
    let shown = view(status, fixtures::exited(0, "complete\n"), fixtures::exited(0, "Saga 1 command_succeed\n"));

    assert_eq!(sign_off::sign_off("plan", 7, &shown, &fixtures::exited(1, CHANGED_PREVIEW), &fixtures::key, Some("k")), Some(fixtures::accepting_changes()));
  }

  #[test]
  fn the_list_centers_the_active_row_past_earlier_rows_steps() {
    let chapters = [fixtures::chapter(Label::Passed, 2), fixtures::chapter(Label::Active, 1), fixtures::chapter(Label::Locked, 0)];

    assert_eq!(centered_line(&chapters, &[]), 3);
  }

  #[test]
  fn a_held_row_passing_glides_to_the_next_held_row() {
    let before = fixtures::held_view(vec![fixtures::chapter(Label::Held, 0), fixtures::chapter(Label::Held, 0)]);
    let after = fixtures::held_view(vec![fixtures::chapter(Label::Passed, 0), fixtures::chapter(Label::Held, 0)]);

    assert_eq!(placement(Some(&before), &after), Some(true));
  }

  #[test]
  fn a_drop_request_s_title_replacing_earlier_findings_counts_as_one_row() {
    let mut asked = fixtures::chapter(Label::Passed, 3);
    asked.number = 1;
    let mut active = fixtures::chapter(Label::Active, 0);
    active.number = 2;
    let chapters = [asked, active];

    assert_eq!(centered_line(&chapters, &[(1, Some(String::from("drop chapter 1 asked: stale")))]), 3);
  }

  #[test]
  fn a_held_saga_centers_its_first_held_row() {
    let chapters = [fixtures::chapter(Label::Passed, 0), fixtures::chapter(Label::Held, 0), fixtures::chapter(Label::Held, 0), fixtures::chapter(Label::Locked, 0)];

    assert_eq!(centered_line(&chapters, &[]), 1);
  }

  #[test]
  fn a_saga_waiting_to_begin_centers_its_first_row() {
    let chapters = [fixtures::chapter(Label::Locked, 0), fixtures::chapter(Label::Locked, 0), fixtures::chapter(Label::Locked, 0)];

    assert_eq!(centered_line(&chapters, &[]), 0);
  }

  #[test]
  fn a_complete_saga_centers_its_last_row() {
    let chapters = [fixtures::chapter(Label::Passed, 3), fixtures::chapter(Label::Passed, 0)];

    assert_eq!(centered_line(&chapters, &[]), 4);
  }

  #[test]
  fn an_accept_preview_refusing_after_the_saga_read_whole_shows_its_refusal() {
    let shown = fixtures::holding("Saga 2 user_review\n");
    let refused = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: String::from("saga: step 2 is missing\n"),
    };

    assert_eq!(sign_off::previewed(shown, &refused), View::Refused(String::from("saga: step 2 is missing")));
  }

  #[test]
  fn an_edit_saga_accept_refuses_shows_no_buttons() {
    let shown = fixtures::holding("Saga 2 user_review\n");
    let refused = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: String::from("saga: step 2 is missing"),
    };

    assert_eq!(sign_off::sign_off("plan", 7, &shown, &refused, &fixtures::key, Some("k")), None);
  }

  #[test]
  fn a_running_saga_with_nothing_held_or_changed_waits_on_no_one() {
    let shown = view(fixtures::exited(1, "Saga\n  active  1. Write it\n"), fixtures::exited(0, CURRENT), fixtures::exited(1, "Saga 1 command_succeed\n"));

    assert_eq!(sign_off::sign_off("plan", 7, &shown, &fixtures::exited(0, NOTHING_CHANGED), &fixtures::key, Some("k")), None);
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

  const NEEDING: &str = "Plan\n  passed  1. Set up\n  passed  2. Set up more\nchapter 1: Build\n  passed  3. Build it\n  passed  4. Test it\nchapter 2: Ship\n    needs id:setup, 1\n  passed  5. Ship it\n  active  6. Announce it\nchapter 3: Check\n  passed  7. Check it\n  held    8. Ask about it\n  locked  9. Note it\nchapter 4: Land\n    needs 3, 2\n  locked  10. Land it\n";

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
  fn a_need_on_a_chapter_holding_a_step_after_a_passed_one_is_held() {
    let status = parse_status(NEEDING);

    assert_eq!(need_state(&status.chapters, "3"), Label::Held);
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
  fn an_id_need_on_steps_before_the_first_chapter_holding_one_after_a_passed_one_is_held() {
    let status = parse_status("Plan\n  passed  1. Set up\n  held    2. Ask\nchapter 1: Build\n    needs id:setup\n  locked  3. Build it\n");

    assert_eq!(need_state(&status.chapters, "id:setup"), Label::Held);
  }
}

use crate::components::agent_sidebar;
use crate::components::agent_sidebar::Prepared;
use crate::components::tabs::TabState;
use crate::notices;
use crate::notices::{HeardPoll, Polled, RunKey};
use crate::parse::{Run, View};
use crate::sign_off::{SignOff, SignOffs, Waiting};
use crate::{USAGE, parse, sign_off, socket, version, watch};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) fn projects(args: &[String]) -> Result<Vec<PathBuf>, String> {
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

// The row `--show` places at the top of the list's view, numbered as `saga status` prints it.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Row {
  Step(usize),
  Chapter(usize),
  Milestone(usize),
}

impl Row {
  // The row as `--show` writes it, as `698` or `milestone:11`.
  pub(crate) fn written(self) -> String {
    match self {
      Row::Step(number) => number.to_string(),
      Row::Chapter(number) => format!("chapter:{}", number),
      Row::Milestone(number) => format!("milestone:{}", number),
    }
  }
}

// What the window opens with: its projects, the saga tab `--tab` names and the row `--show` places.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Launch {
  pub(crate) projects: Vec<PathBuf>,
  pub(crate) tab: Option<String>,
  pub(crate) show: Option<Row>,
}

fn row(written: &str) -> Option<Row> {
  let number = |text: &str| text.parse::<usize>().ok().filter(|&number| number > 0);
  match written.split_once(':') {
    Some(("chapter", text)) => number(text).map(Row::Chapter),
    Some(("milestone", text)) => number(text).map(Row::Milestone),
    Some(_) => None,
    None => number(written).map(Row::Step),
  }
}

pub(crate) fn launch(args: &[String]) -> Result<Launch, String> {
  let usage = || String::from(USAGE);
  let (mut tab, mut show, mut rest) = (None, None, Vec::new());
  let mut words = args.iter();
  while let Some(word) = words.next() {
    match word.as_str() {
      "--tab" => tab = Some(words.next().ok_or_else(usage)?.clone()),
      "--show" => show = Some(row(words.next().ok_or_else(usage)?).ok_or_else(usage)?),
      _ => rest.push(word.clone()),
    }
  }
  if show.is_some() && tab.is_none() {
    return Err(usage());
  }
  let projects = projects(&rest)?;

  Ok(Launch { projects, tab, show })
}

// The tab `--tab` opens on: the saga in the first project, in the order given, whose `saga list` lists it.
pub(crate) fn launched_tab(projects: &[(PathBuf, Vec<Listed>)], saga: &str) -> Result<SagaTab, String> {
  let found = projects.iter().find(|(_, listed)| listed.iter().any(|listed| listed.name == saga));
  let (project, _) = found.ok_or_else(|| format!("no started saga {}", saga))?;
  let (project, saga) = (project.clone(), String::from(saga));

  Ok(SagaTab { project, saga })
}

// Whether the saga `status` prints holds the row `--show` names, checked before the window opens.
pub(crate) fn held_row(status: &str, row: Row) -> Result<(), String> {
  let status = parse::parse_status(status);
  crate::list_rows::shown_item(&crate::list_rows::list_rows(&status.chapters, &[]), row).map(|_| ())
}

// The saga tab `--tab` opens on and the row `--show` places, with how far placing it has come.
pub(crate) struct Launching {
  pub(crate) saga: String,
  pub(crate) show: Option<Row>,
  pub(crate) placed: bool,
  drawn: bool,
  announced: bool,
}

impl Launching {
  pub(crate) fn new(saga: String, show: Option<Row>) -> Launching {
    let (placed, drawn, announced) = (false, false, false);

    Launching { saga, show, placed, drawn, announced }
  }

  pub(crate) fn place(&mut self) {
    self.placed = true;
  }

  // The `shown <row>` line, given once on the frame after the one that placed the row, since the placing frame only
  // asks for the jump and the next one is the first to draw it.
  pub(crate) fn frame(&mut self) -> Option<String> {
    let row = self.show.filter(|_| self.placed && !self.announced)?;
    if !self.drawn {
      self.drawn = true;
      return None;
    }
    self.announced = true;
    Some(format!("shown {}", row.written()))
  }

  // Whether a frame must still follow so the `shown` line is given.
  pub(crate) fn waiting(&self) -> bool {
    self.placed && !self.announced && self.show.is_some()
  }
}

// Where a listed saga stands, as `saga list` prints it.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Lifecycle {
  Waiting,
  InProgress,
  Held,
  Complete,
}

// One saga `saga list` printed: its name and where it stands.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Listed {
  pub(crate) name: String,
  pub(crate) lifecycle: Lifecycle,
  // The id `start` gave this run, new at every start, so a closed tab knows a restarted saga from the one it closed.
  pub(crate) run: u64,
}

// Each line is the saga's name, a space, `waiting`, `in progress`, `held` or `complete`, a space, and `run <id>`.
pub(crate) fn listed(text: &str) -> Vec<Listed> {
  let mut found = Vec::new();
  for line in text.lines() {
    let Some((head, run)) = line.rsplit_once(" run ") else { continue };
    let Ok(run) = run.parse() else { continue };
    let states = [(" waiting", Lifecycle::Waiting), (" in progress", Lifecycle::InProgress), (" complete", Lifecycle::Complete), (" held", Lifecycle::Held)];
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
pub(crate) fn saga_tab(saga: &str, project: &Path, watched: usize) -> (String, String) {
  let folder = if watched > 1 { tab_name(project) } else { String::new() };
  (String::from(saga), folder)
}

// A tab: one saga in one project.
#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) struct SagaTab {
  pub(crate) project: PathBuf,
  pub(crate) saga: String,
}

// The tabs shown, the tabs closed for this window, and the index of the shown tab.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct SagaTabs {
  pub(crate) tabs: Vec<SagaTab>,
  pub(crate) closed: Vec<SagaTab>,
  pub(crate) shown: usize,
}

// The tabs after a poll found each project's listed sagas: a saga gone from its list loses its tab,
// a newly listed one gains a tab after the others unless this window closed it, and a project left
// out of `found`, as one whose list failed, keeps its tabs.
pub(crate) fn reconciled(tabs: &SagaTabs, found: Vec<(PathBuf, Vec<Listed>)>) -> SagaTabs {
  let mut listed_tabs = Vec::new();
  let mut polled = Vec::new();
  for (project, sagas) in found {
    for saga in sagas {
      listed_tabs.push(SagaTab { project: project.clone(), saga: saga.name });
    }
    polled.push(project);
  }

  let mut kept: Vec<SagaTab> = tabs.tabs.iter().filter(|tab| !polled.contains(&tab.project) || listed_tabs.contains(tab)).cloned().collect();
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
pub(crate) fn unwatched(tabs: &SagaTabs, open: &[PathBuf]) -> Vec<(PathBuf, Vec<Listed>)> {
  let mut gone: Vec<PathBuf> = Vec::new();
  for tab in &tabs.tabs {
    if !open.contains(&tab.project) && !gone.contains(&tab.project) {
      gone.push(tab.project.clone());
    }
  }
  gone.into_iter().map(|project| (project, Vec::new())).collect()
}

// Reads every project on a thread of its own, handing each result to `deliver` as soon as its own read ends.
pub(crate) fn read_each<T: Send>(projects: &[PathBuf], read: impl Fn(&Path) -> T + Sync, mut deliver: impl FnMut(&Path, T)) {
  let (sent, received) = std::sync::mpsc::channel();
  std::thread::scope(|scope| {
    for project in projects {
      let sent = sent.clone();
      let read = &read;
      scope.spawn(move || sent.send((project, read(project))));
    }
    drop(sent);
    for (project, result) in received {
      deliver(project, result);
    }
  });
}

// The window's first read since it opened: the projects read so far and the projects it reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FirstRead {
  pub(crate) read: usize,
  pub(crate) total: usize,
  // Whether the read's whole poll was applied, the strip's requests included, after its last project landed.
  pub(crate) settled: bool,
}

impl FirstRead {
  // Whether the first read still has projects left, which keeps the spinner turning and holds sign-offs from opening.
  pub(crate) fn reading(self) -> bool {
    self.read < self.total
  }

  // Whether a sign-off's dialog stays closed, since every sign-off the first read finds waited from before the window
  // opened, which the window learns only once that read's whole poll is applied.
  pub(crate) fn holds_sign_offs(self) -> bool {
    !self.settled
  }

  // The first read's whole poll was applied.
  pub(crate) fn settle(self) -> FirstRead {
    FirstRead { settled: true, ..self }
  }

  // One more project's read ended, whatever it found, a failure or no saga included.
  pub(crate) fn landed(self) -> FirstRead {
    FirstRead {
      read: (self.read + 1).min(self.total),
      ..self
    }
  }
}

// The centered text while no tab is drawn and the first read since the window opened has projects left, of `total`.
pub(crate) fn reading_projects(read: usize, total: usize) -> Option<String> {
  (read < total).then(|| format!("reading projects, {} of {} read", read, total))
}

// The tab bar's text while the first read since the window opened has projects left, of `total`.
pub(crate) fn reading_more(read: usize, total: usize) -> Option<String> {
  (read < total).then(|| format!("reading {} more projects", total - read))
}

// A project whose `saga list` failed shows that failure on each of its tabs, so stale progress never stays up.
pub(crate) fn failed_views(tabs: &SagaTabs, project: &Path, problem: &View) -> Vec<(SagaTab, View)> {
  tabs.tabs.iter().filter(|tab| tab.project == project).map(|tab| (tab.clone(), problem.clone())).collect()
}

// The saga commands one poll runs for one listed saga.
pub(crate) fn poll_commands(saga: &str) -> Vec<Vec<String>> {
  let command = |words: &[&str]| words.iter().map(|word| String::from(*word)).collect();
  vec![
    command(&["status", "--saga", saga]),
    command(&["current", "--saga", saga]),
    command(&["status", "--saga", saga, "--marks"]),
    command(&["accept", "--saga", saga]),
    command(&["status", "--saga", saga, "--tokens"]),
  ]
}

pub(crate) fn tab_name(project: &Path) -> String {
  let real = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
  real.file_name().map_or_else(|| real.display().to_string(), |name| name.to_string_lossy().into_owned())
}

// Shows the tab `step` places from the shown one, wrapping from either end to the other as tmux does.
pub(crate) fn stepped(tabs: &SagaTabs, step: isize) -> SagaTabs {
  let mut next = tabs.clone();
  let count = tabs.tabs.len() as isize;
  if count == 0 {
    return next;
  }
  next.shown = (tabs.shown as isize + step).rem_euclid(count) as usize;
  next
}

// Moves the shown tab `step` places, keeping it shown, swapping across the ends as tmux's swap-window does.
pub(crate) fn moved(tabs: &SagaTabs, step: isize) -> SagaTabs {
  let mut next = stepped(tabs, step);
  if next.shown != tabs.shown {
    next.tabs.swap(tabs.shown, next.shown);
  }
  next
}

// Shows the first tab, or the last when `last`.
pub(crate) fn ended(tabs: &SagaTabs, last: bool) -> SagaTabs {
  let mut next = tabs.clone();
  next.shown = if last { tabs.tabs.len().saturating_sub(1) } else { 0 };
  next
}

// The sagas the switcher lists: the ones waiting to begin or in progress, by project folder name, then saga name, then full path.
pub(crate) fn switcher_rows(listing: &[(SagaTab, Lifecycle)]) -> Vec<SagaTab> {
  let mut rows: Vec<SagaTab> = listing.iter().filter(|(_, lifecycle)| matches!(lifecycle, Lifecycle::Waiting | Lifecycle::InProgress)).map(|(tab, _)| tab.clone()).collect();
  rows.sort_by_cached_key(|row| (tab_name(&row.project), row.saga.clone(), row.project.clone()));
  rows
}

// The selection after a poll changed the rows: the same saga where it is still listed, otherwise the nearest row.
pub(crate) fn reselected(before: &[SagaTab], after: &[SagaTab], index: usize) -> usize {
  let kept = before.get(index).and_then(|tab| after.iter().position(|row| row == tab));
  kept.unwrap_or_else(|| index.min(after.len().saturating_sub(1)))
}

pub(crate) fn first_selected(rows: &[SagaTab], shown: Option<&SagaTab>) -> usize {
  shown.and_then(|shown| rows.iter().position(|row| row == shown)).unwrap_or(0)
}

// The selection `step` rows on, staying put at either end.
pub(crate) fn selection_moved(index: usize, count: usize, step: isize) -> usize {
  let target = index as isize + step;
  if target < 0 || target >= count as isize { index } else { target as usize }
}

// The tabs with `tab` shown, a closed one opened again after the others.
pub(crate) fn switched(tabs: &SagaTabs, tab: &SagaTab) -> SagaTabs {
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
pub(crate) fn closed(tabs: &SagaTabs, index: usize) -> SagaTabs {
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

// Whether a saga waits on the user: a held step to sign off, or a drop, accept or Begin request on its header.
pub(crate) fn waits_on_user(project: &Project) -> bool {
  project.sign_off.is_some() || !project.rows.is_empty()
}

pub(crate) fn tab_state(view: Option<&View>) -> TabState {
  match view {
    Some(View::Saga { complete: true, .. }) => TabState::Complete,
    Some(View::Refused(_)) | Some(View::NotFound) => TabState::Problem,
    _ => TabState::Running,
  }
}

#[derive(Clone)]
pub(crate) struct Project {
  pub(crate) view: Option<View>,
  // The last line of the saga's history, with its time in epoch milliseconds.
  pub(crate) event: Option<(u64, String)>,
  pub(crate) sign_off: Option<SignOff>,
  pub(crate) rows: Vec<(usize, SignOff)>,
  // Each held step's screenshots, which its row and sign-off dialog show.
  pub(crate) screens: Vec<(usize, Vec<crate::screens::Screen>)>,
  // The first line a failed sign-off button printed, shown until the saga's next poll.
  pub(crate) failure: Option<String>,
  // The agent run the last good `--agent-output` read showed, none before any agent ran.
  pub(crate) agent: Option<Prepared>,
  // The first line of stderr from an `--agent-output` read that failed, shown above the lines last read.
  pub(crate) agent_failure: Option<String>,
  // Whether the project turned its agent output sidebar off, as its `--agent-output` read reported.
  pub(crate) sidebar_off: bool,
}

// What an `--agent-output` read printed, with the run it names prepared for the sidebar, the live run or, when `past`,
// an earlier step's.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct AgentRead {
  pub(crate) printed: String,
  pub(crate) prepared: Option<Prepared>,
}

// An `--agent-output` read: what it printed on exit 0, prepared off the window's thread, else the first line of its
// stderr.
pub(crate) fn agent_read(run: Run, past: bool, project: &std::path::Path) -> Result<AgentRead, String> {
  match run {
    Run::Exited { code: 0, stdout, .. } => Ok(AgentRead {
      prepared: agent_sidebar::prepare(&stdout, past, project),
      printed: stdout,
    }),
    Run::Exited { stderr, .. } => Err(stderr.lines().next().unwrap_or_default().to_string()),
    Run::Failed(reason) => Err(reason),
    Run::NotFound => Err(String::from("saga not found")),
  }
}

// Each project's poll, with every shown run's events read whole for the sounds.
pub(crate) fn poll(sagas: &[PathBuf], projects: &[PathBuf], selected: &HashMap<SagaTab, usize>) -> (Vec<Polled>, Vec<HeardPoll>) {
  let mut results = Vec::new();
  let mut heard = Vec::new();
  let read = |project: &Path| poll_project(sagas, project, selected);
  let deliver = |_: &Path, (result, heard_project)| {
    results.push(result);
    heard.push(heard_project);
  };
  read_each(projects, read, deliver);
  (results, heard)
}

// One project's poll, with every shown run's events read whole for the sounds.
fn poll_project(sagas: &[PathBuf], project: &Path, selected: &HashMap<SagaTab, usize>) -> (Polled, HeardPoll) {
  let project = &project.to_path_buf();
  {
    // A project holding nothing valid lists no sagas, so a tab it showed before closes rather than staying stale.
    let polled_list = socket::holds_current_saga(project).then(|| parse::output(parse::run(sagas, project, &[String::from("list")])));
    // A project holding no current saga lists none, which confirms its runs gone as a listing read whole does.
    let listing_read = !matches!(polled_list, Some(Err(_)));
    let listing = match polled_list {
      Some(Ok((_, text))) => text,
      _ => String::new(),
    };
    let mut views = Vec::new();
    let mut heard_runs = Vec::new();
    for saga in listed(&listing).into_iter().filter(|saga| version::declares_current_version(project, &saga.name)) {
      let commands = poll_commands(&saga.name);
      let saga_view = parse::view(parse::run(sagas, project, &commands[0]), parse::run(sagas, project, &commands[1]), parse::run(sagas, project, &commands[2]));
      let saga_view = parse::with_tokens(saga_view, parse::run(sagas, project, &commands[4]));
      let preview = parse::run(sagas, project, &commands[3]);
      // Only a run read whole is heard, so a failed status or current keeps its cursor for the next good poll.
      let cursor = format!("{}:0", saga.run);
      let read = || notices::events_read(parse::run(sagas, project, &[String::from("status"), String::from("--saga"), saga.name.clone(), String::from("--events-after"), cursor]));
      let events = matches!(saga_view, View::Saga { .. }).then(read).flatten();
      let tab = SagaTab {
        project: project.clone(),
        saga: saga.name.clone(),
      };
      let chosen = selected.get(&tab).copied();
      heard_runs.push((RunKey { tab, run: saga.run }, events));
      let requests = socket::project_requests(project);
      if !sign_off::shown(&saga_view, &preview, sign_off::waiting(&requests, &saga.name)) {
        continue;
      }
      let key = |number: usize| socket::held_request(&requests, &saga.name, number);
      let accept_key = socket::saga_request(&requests, &saga.name, sign_off::request_kinds(&preview, &saga_view));
      let agent_command = crate::sidebar::agent_command(&saga.name, chosen);
      let agent = matches!(saga_view, View::Saga { .. }).then(|| agent_read(parse::run(sagas, project, &agent_command), false, std::path::Path::new(project)));
      let rows = sign_off::row_sign_offs(&saga_view, &preview, &key);
      let screens = rows
        .iter()
        .filter(|(_, sign_off)| matches!(sign_off.waiting, Waiting::Held { .. }))
        .map(|(number, _)| {
          let listed = match parse::run(sagas, project, &crate::screens::screens_command(&saga.name, *number)) {
            Run::Exited { code: 0, stdout, .. } => crate::screens::read_screens(Ok(&stdout)),
            _ => Vec::new(),
          };
          (*number, crate::screens::decoded(listed))
        })
        .collect();
      let waiting = SignOffs {
        target: sign_off::sign_off(&saga.name, saga.run, &saga_view, &preview, &key, accept_key.as_deref()).or_else(|| sign_off::refused_drop(&requests, &saga.name)),
        rows,
        agent,
        agent_step: chosen,
        screens,
      };
      views.push((saga, sign_off::previewed(saga_view, &preview), waiting));
    }
    ((project.clone(), Ok(views)), (project.clone(), listing_read.then_some(heard_runs)))
  }
}

// Each saga's inputs, by project and saga name, as its last `--inputs` read left them.
pub(crate) type Inputs = HashMap<(PathBuf, String), Vec<PathBuf>>;

// One project's inputs after its listed sagas' `--inputs` reads, each `(name, code, stdout)`: a list read with exit 0
// replaces the saga's last, one read with exit 2 joins it, and a saga no longer listed drops its inputs.
pub(crate) fn updated_inputs(inputs: Inputs, project: &Path, listed: &[String], reads: &[(String, i32, String)]) -> Inputs {
  let mut found = inputs;
  found.retain(|(owner, name), _| owner != project || listed.contains(name));
  for (name, code, stdout) in reads {
    let paths: Vec<PathBuf> = stdout.lines().filter(|line| line.starts_with('/')).map(PathBuf::from).collect();
    let key = (project.to_path_buf(), name.clone());
    let old = found.get(&key).cloned().unwrap_or_default();
    found.insert(key, watch::inputs_after(&old, &paths, *code));
  }
  found
}

// Each project's poll beside its events, with every saga `saga list` names having its inputs read again, even one whose
// view could not be drawn, so a saga broken by a missing include keeps watching for that include.
pub(crate) fn poll_with_inputs(sagas: &[PathBuf], projects: &[PathBuf], inputs: Inputs, selected: &HashMap<SagaTab, usize>) -> (Vec<(Polled, HeardPoll)>, Inputs) {
  let (results, heard) = poll(sagas, projects, selected);
  let mut found = inputs;
  for (project, runs) in &heard {
    let Some(runs) = runs else { continue };
    let listed: Vec<String> = runs.iter().map(|(key, _)| key.tab.saga.clone()).collect();
    let mut reads = Vec::new();
    for name in &listed {
      let command = [String::from("status"), String::from("--saga"), name.clone(), String::from("--inputs")];
      if let Run::Exited { code: code @ (0 | 2), stdout, .. } = parse::run(sagas, project, &command) {
        reads.push((name.clone(), code, stdout));
      }
    }
    found = updated_inputs(found, project, &listed, &reads);
  }
  (results.into_iter().zip(heard).collect(), found)
}

// Whether the tab bar shows for this many tabs.
pub(crate) fn bar_shown(tabs: usize) -> bool {
  tabs > 0
}

// How long a project's backlog is kept before a read runs `saga issues` again, since the command may reach the network
// and every state change reads the project.
pub(crate) const ISSUES_INTERVAL: u64 = 60_000;

// Whether a read at `now`, in epoch milliseconds, runs `saga issues`, given when the project's backlog was last read.
pub(crate) fn issues_due(last: Option<u64>, now: u64) -> bool {
  last.is_none_or(|last| now >= last + ISSUES_INTERVAL)
}

// The projects of a read whose backlog is due at `now`, each recorded in `last` as read then.
pub(crate) fn issue_reads(reading: &[PathBuf], last: &mut HashMap<PathBuf, u64>, now: u64) -> Vec<PathBuf> {
  let due: Vec<PathBuf> = reading.iter().filter(|project| issues_due(last.get(*project).copied(), now)).cloned().collect();
  for project in &due {
    last.insert(project.clone(), now);
  }
  due
}

// The open projects' cached polls, each agent read in them applied once, so a later replay never puts back a log a
// newer read replaced.
pub(crate) fn replayed(cache: &mut HashMap<PathBuf, (Polled, HeardPoll)>, open: &[PathBuf]) -> (Vec<Polled>, Vec<HeardPoll>) {
  let results = open.iter().filter_map(|project| cache.get(project).cloned()).unzip();
  for ((_, read), _) in cache.values_mut() {
    forget_agent_reads(read);
  }
  results
}

// Clears every saga's agent read in a cached poll, leaving the rest of it to be replayed.
pub(crate) fn forget_agent_reads(read: &mut Result<Vec<(Listed, View, SignOffs)>, View>) {
  for (_, _, sign_offs) in read.iter_mut().flatten() {
    sign_offs.agent = None;
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_first_read_with_projects_left_names_how_many_are_read() {
    assert_eq!(reading_projects(3, 14), Some(String::from("reading projects, 3 of 14 read")));
  }

  #[test]
  fn a_first_read_with_every_project_read_shows_no_reading_text() {
    assert_eq!(reading_projects(14, 14), None);
  }

  #[test]
  fn the_tab_bar_names_the_projects_left_to_read() {
    assert_eq!(reading_more(5, 14), Some(String::from("reading 9 more projects")));
  }

  #[test]
  fn the_tab_bar_shows_nothing_once_every_project_is_read() {
    assert_eq!(reading_more(14, 14), None);
  }

  #[test]
  fn no_projects_to_read_shows_no_reading_text() {
    assert_eq!((reading_projects(0, 0), reading_more(0, 0)), (None, None));
  }

  #[test]
  fn a_first_read_with_projects_left_is_reading() {
    assert!(FirstRead { read: 1, total: 3, settled: false }.reading());
  }

  #[test]
  fn a_first_read_with_every_project_read_is_not_reading() {
    assert!(!FirstRead { read: 3, total: 3, settled: false }.reading());
  }

  #[test]
  fn a_project_landing_counts_one_more_read() {
    assert_eq!(FirstRead { read: 2, total: 5, settled: false }.landed(), FirstRead { read: 3, total: 5, settled: false });
  }

  #[test]
  fn a_landing_after_every_project_was_read_counts_no_further() {
    assert_eq!(FirstRead { read: 5, total: 5, settled: false }.landed(), FirstRead { read: 5, total: 5, settled: false });
  }

  #[test]
  fn a_read_after_the_first_one_ended_shows_no_reading_text() {
    let done = FirstRead { read: 1, total: 2, settled: false }.landed().landed();

    assert_eq!((reading_projects(done.read, done.total), reading_more(done.read, done.total)), (None, None));
  }

  #[test]
  fn a_fast_project_is_delivered_before_a_slow_one_listed_first() {
    let projects = [PathBuf::from("slow"), PathBuf::from("fast")];
    let slow_done = std::sync::atomic::AtomicBool::new(false);
    let read = |project: &Path| {
      if project == Path::new("slow") {
        std::thread::sleep(std::time::Duration::from_millis(300));
        slow_done.store(true, std::sync::atomic::Ordering::SeqCst);
      }
    };
    let mut delivered = Vec::new();

    read_each(&projects, read, |project, _| delivered.push((project.to_path_buf(), slow_done.load(std::sync::atomic::Ordering::SeqCst))));

    assert_eq!(delivered, [(PathBuf::from("fast"), false), (PathBuf::from("slow"), true)]);
  }

  #[test]
  fn a_cached_poll_replays_no_agent_read() {
    let sign_offs = SignOffs {
      agent: Some(Ok(AgentRead {
        printed: String::from("old log"),
        prepared: None,
      })),
      ..SignOffs::default()
    };
    let listed = Listed {
      name: String::from("plan"),
      lifecycle: Lifecycle::InProgress,
      run: 1,
    };
    let mut read: Result<Vec<(Listed, View, SignOffs)>, View> = Ok(vec![(listed, View::NoSaga, sign_offs)]);

    forget_agent_reads(&mut read);

    assert!(read.unwrap().iter().all(|(_, _, sign_offs)| sign_offs.agent.is_none()));
  }

  #[test]
  fn a_replayed_cache_gives_its_agent_read_once() {
    let sign_offs = SignOffs {
      agent: Some(Ok(AgentRead {
        printed: String::from("old log"),
        prepared: None,
      })),
      ..SignOffs::default()
    };
    let listed = Listed {
      name: String::from("plan"),
      lifecycle: Lifecycle::InProgress,
      run: 1,
    };
    let project = PathBuf::from("/p");
    let polled = (project.clone(), Ok(vec![(listed, View::NoSaga, sign_offs)]));
    let mut cache = HashMap::from([(project.clone(), (polled, (project.clone(), None)))]);
    let open = [project];

    replayed(&mut cache, &open);
    let (again, _) = replayed(&mut cache, &open);

    assert!(again.into_iter().flat_map(|(_, read)| read.unwrap()).all(|(_, _, sign_offs)| sign_offs.agent.is_none()));
  }

  #[test]
  fn a_first_read_with_every_project_landed_holds_sign_offs_until_it_settles() {
    assert!(FirstRead { read: 3, total: 3, settled: false }.holds_sign_offs());
  }

  #[test]
  fn a_settled_first_read_holds_no_sign_off() {
    assert!(!FirstRead { read: 3, total: 3, settled: false }.settle().holds_sign_offs());
  }

  #[test]
  fn a_second_read_within_the_interval_runs_no_second_issues_command() {
    let mut last = HashMap::new();
    let project = [PathBuf::from("/p")];

    let first = issue_reads(&project, &mut last, 1_000);
    let second = issue_reads(&project, &mut last, 1_000 + ISSUES_INTERVAL - 1);

    assert_eq!((first, second), (project.to_vec(), Vec::new()));
  }

  #[test]
  fn a_backlog_read_within_the_interval_is_not_read_again() {
    assert!(!issues_due(Some(100_000), 100_000 + ISSUES_INTERVAL - 1));
  }

  #[test]
  fn a_backlog_read_the_interval_ago_or_never_is_read() {
    assert!(issues_due(Some(100_000), 100_000 + ISSUES_INTERVAL) && issues_due(None, 0));
  }
  use crate::fixtures::HOLDING_STATUS;
  use crate::notices::{Notices, Seen};
  use crate::{fixtures, projects};
  use std::env;

  #[test]
  fn a_project_holding_no_current_saga_polls_as_an_empty_listing() {
    let project = std::env::temp_dir().join(format!("saga-poll-old-{}", std::process::id()));
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/run.toml"), "saga = \"run.toml\"\n").unwrap();
    std::fs::write(project.join("run.toml"), "name = \"Run\"\n").unwrap();

    let (polled, _) = poll(&[], std::slice::from_ref(&project), &HashMap::new());
    let _ = std::fs::remove_dir_all(&project);

    assert_eq!(polled.len(), 1);
    assert!(matches!(&polled[0].1, Ok(views) if views.is_empty()));
  }

  #[test]
  fn a_failed_inputs_read_keeps_the_earlier_inputs_and_an_unlisted_saga_drops_its() {
    let project = PathBuf::from("/p");
    let mut inputs = Inputs::new();
    inputs.insert((project.clone(), String::from("plan")), vec![PathBuf::from("/p/sagas/plan.toml")]);
    inputs.insert((project.clone(), String::from("gone")), vec![PathBuf::from("/p/sagas/gone.toml")]);
    let reads = [(String::from("plan"), 2, String::from("/p/sagas/plan.toml\n/far/later.toml\nsaga: cannot read /far/later.toml\n"))];

    let found = updated_inputs(inputs, &project, &[String::from("plan")], &reads);

    let plan = vec![PathBuf::from("/p/sagas/plan.toml"), PathBuf::from("/far/later.toml")];
    assert_eq!(found, Inputs::from([((project, String::from("plan")), plan)]));
  }

  #[test]
  fn the_replacement_is_given_every_watched_project_in_order() {
    let projects = vec![std::path::PathBuf::from("/a"), std::path::PathBuf::from("/b c")];

    assert_eq!(sign_off::restart_arguments(&projects), vec![std::ffi::OsString::from("/a"), std::ffi::OsString::from("/b c")]);
  }

  #[test]
  fn the_switcher_lists_only_in_progress_sagas_by_folder_then_name() {
    let listing = vec![
      (fixtures::tab("/a/zeta", "a"), super::Lifecycle::InProgress),
      (fixtures::tab("/b/alpha", "y"), super::Lifecycle::InProgress),
      (fixtures::tab("/b/alpha", "x"), super::Lifecycle::InProgress),
      (fixtures::tab("/b/alpha", "held"), super::Lifecycle::Held),
      (fixtures::tab("/b/alpha", "done"), super::Lifecycle::Complete),
    ];

    let rows = super::switcher_rows(&listing);

    assert_eq!(rows, vec![fixtures::tab("/b/alpha", "x"), fixtures::tab("/b/alpha", "y"), fixtures::tab("/a/zeta", "a")]);
  }

  #[test]
  fn a_run_seen_in_progress_then_complete_rings() {
    let found = fixtures::two_polls(fixtures::seen(Lifecycle::InProgress, 0, 0), fixtures::seen(Lifecycle::Complete, 0, 0));

    assert!(notices::rings(&found, &fixtures::pressed_tab()));
  }

  #[test]
  fn the_switcher_opens_on_the_shown_tab_s_saga_when_it_is_listed() {
    let rows = vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")];

    assert_eq!(super::first_selected(&rows, Some(&fixtures::tab("/a", "y"))), 1);
  }

  #[test]
  fn the_switcher_opens_on_the_first_row_when_the_shown_saga_is_not_listed() {
    let rows = vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")];

    assert_eq!(super::first_selected(&rows, Some(&fixtures::tab("/a", "done"))), 0);
  }

  #[test]
  fn moving_the_shown_tab_with_no_tabs_leaves_none() {
    let empty = super::SagaTabs {
      tabs: Vec::new(),
      closed: Vec::new(),
      shown: 0,
    };

    let moves = [super::moved(&empty, 1), super::moved(&empty, -1)];

    assert!(moves.iter().all(|moved| moved.tabs.is_empty() && moved.shown == 0));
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
    let listing = vec![(fixtures::tab("/parent-a/shared", "z"), super::Lifecycle::InProgress), (fixtures::tab("/parent-b/shared", "a"), super::Lifecycle::InProgress)];

    assert_eq!(super::switcher_rows(&listing), vec![fixtures::tab("/parent-b/shared", "a"), fixtures::tab("/parent-a/shared", "z")]);
  }

  #[test]
  fn a_poll_keeps_the_selected_saga_selected_where_it_moved() {
    let before = vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y"), fixtures::tab("/a", "z")];
    let after = vec![fixtures::tab("/a", "z")];

    assert_eq!(super::reselected(&before, &after, 2), 0);
  }

  #[test]
  fn a_poll_that_drops_the_selected_saga_selects_the_nearest_row() {
    let before = vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y"), fixtures::tab("/a", "z")];
    let after = vec![fixtures::tab("/a", "x")];

    assert_eq!(super::reselected(&before, &after, 2), 0);
  }

  #[test]
  fn a_poll_into_an_empty_list_and_back_selects_the_first_row() {
    assert_eq!(super::reselected(&[], &[fixtures::tab("/a", "x")], 0), 0);
  }

  #[test]
  fn switching_to_an_open_tab_shows_it() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")], Vec::new(), 0);

    assert_eq!(super::switched(&tabs, &fixtures::tab("/a", "y")), fixtures::tab_set(vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")], Vec::new(), 1));
  }

  #[test]
  fn switching_to_a_closed_tab_opens_it_again_last_and_shows_it() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "x")], vec![fixtures::tab("/a", "y")], 0);

    assert_eq!(super::switched(&tabs, &fixtures::tab("/a", "y")), fixtures::tab_set(vec![fixtures::tab("/a", "x"), fixtures::tab("/a", "y")], Vec::new(), 1));
  }

  #[test]
  fn a_newly_listed_saga_gains_a_tab_after_the_others() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "plan")], Vec::new(), 0);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[("build", false), ("plan", false)])]);

    assert_eq!(next.tabs, vec![fixtures::tab("/a", "plan"), fixtures::tab("/a", "build")]);
    assert_eq!(next.shown, 0);
  }

  #[test]
  fn a_complete_saga_gains_a_tab_and_keeps_it() {
    let tabs = fixtures::tab_set(Vec::new(), Vec::new(), 0);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[("done", true)])]);

    assert_eq!(next.tabs, vec![fixtures::tab("/a", "done")]);
  }

  #[test]
  fn a_closed_tab_stays_closed_while_its_saga_is_listed() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "plan")], vec![fixtures::tab("/a", "build")], 0);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[("build", false), ("plan", false)])]);

    assert_eq!(next.tabs, vec![fixtures::tab("/a", "plan")]);
  }

  #[test]
  fn a_dropped_saga_loses_its_tab_and_the_shown_tab_stays_in_range() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "plan"), fixtures::tab("/a", "build")], Vec::new(), 1);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[("plan", false)])]);

    assert_eq!(next.tabs, vec![fixtures::tab("/a", "plan")]);
    assert_eq!(next.shown, 0);
  }

  #[test]
  fn an_empty_list_leaves_no_tabs() {
    let tabs = fixtures::tab_set(vec![fixtures::tab("/a", "plan")], Vec::new(), 0);

    let next = super::reconciled(&tabs, vec![fixtures::listing("/a", &[])]);

    assert_eq!(next.tabs, Vec::new());
  }

  #[test]
  fn a_poll_runs_status_current_marks_the_accept_preview_and_tokens_for_each_listed_saga() {
    let status = vec![String::from("status"), String::from("--saga"), String::from("plan")];
    let current = vec![String::from("current"), String::from("--saga"), String::from("plan")];
    let marks = vec![String::from("status"), String::from("--saga"), String::from("plan"), String::from("--marks")];
    let accept = vec![String::from("accept"), String::from("--saga"), String::from("plan")];
    let tokens = vec![String::from("status"), String::from("--saga"), String::from("plan"), String::from("--tokens")];
    let expected = vec![status, current, marks, accept, tokens];

    assert_eq!(super::poll_commands("plan"), expected);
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

  #[test]
  fn the_registry_lives_under_the_state_folder() {
    let state = std::ffi::OsString::from("/state");
    let home = std::ffi::OsString::from("/home/user");

    assert_eq!(projects::registry_under(Some(&state), Some(&home)), Some(PathBuf::from("/state/saga/projects")));
  }

  #[test]
  fn with_no_state_folder_the_registry_lives_under_home() {
    let home = std::ffi::OsString::from("/home/user");

    assert_eq!(projects::registry_under(None, Some(&home)), Some(PathBuf::from("/home/user/.local/state/saga/projects")));
  }

  #[test]
  fn with_neither_folder_there_is_no_registry() {
    assert_eq!(projects::registry_under(None, None), None);
  }

  #[test]
  fn a_project_no_longer_watched_loses_its_tabs_while_a_watched_one_keeps_them() {
    let tabs = super::SagaTabs {
      tabs: vec![fixtures::tab("/given", "plan"), fixtures::tab("/registered", "build")],
      closed: Vec::new(),
      shown: 0,
    };

    let next = super::reconciled(&tabs, unwatched(&tabs, &[PathBuf::from("/given")]));

    assert_eq!(next.tabs, vec![fixtures::tab("/given", "plan")]);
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
    assert!(refused.contains(USAGE));
  }

  fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
  }

  #[test]
  fn no_flag_opens_on_no_tab_and_no_row() {
    let launch = launch(&words("src")).unwrap();

    assert_eq!((launch.projects, launch.tab, launch.show), (vec![PathBuf::from("src")], None, None));
  }

  #[test]
  fn tab_and_show_name_the_saga_and_the_row_in_any_order_with_the_projects() {
    let launch = launch(&words("--show milestone:11 src --tab window-backbone")).unwrap();

    let tab = Some(String::from("window-backbone"));

    assert_eq!((launch.projects, launch.tab, launch.show), (vec![PathBuf::from("src")], tab, Some(Row::Milestone(11))));
  }

  #[test]
  fn show_takes_a_step_number_a_chapter_or_a_milestone() {
    assert_eq!(launch(&words("--tab w --show 698")).unwrap().show, Some(Row::Step(698)));
    assert_eq!(launch(&words("--tab w --show chapter:103")).unwrap().show, Some(Row::Chapter(103)));
    assert_eq!(launch(&words("--tab w --show milestone:1")).unwrap().show, Some(Row::Milestone(1)));
  }

  #[test]
  fn a_show_row_of_any_other_form_is_refused_with_the_usage() {
    for row in ["0", "chapter:", "milestone:x", "row:3", "-1"] {
      let refused = launch(&words(&format!("--tab w --show {}", row))).unwrap_err();

      assert!(refused.contains(USAGE), "{}", row);
    }
  }

  #[test]
  fn a_shown_row_is_written_back_as_show_takes_it() {
    for written in ["698", "chapter:103", "milestone:11"] {
      let show = launch(&words(&format!("--tab w --show {}", written))).unwrap().show.unwrap();

      assert_eq!(show.written(), written);
    }
  }

  #[test]
  fn show_without_tab_is_refused_with_the_usage() {
    assert!(launch(&words("--show 3")).unwrap_err().contains(USAGE));
  }

  #[test]
  fn a_flag_without_its_value_is_refused_with_the_usage() {
    assert!(launch(&words("--tab")).unwrap_err().contains(USAGE));
    assert!(launch(&words("--tab w --show")).unwrap_err().contains(USAGE));
  }

  #[test]
  fn a_launched_tab_is_in_the_first_project_listing_its_saga_and_an_unlisted_one_is_refused() {
    let (lifecycle, run) = (Lifecycle::InProgress, 1);
    let listing = |name: &str| vec![Listed { name: String::from(name), lifecycle, run }];
    let projects = vec![(PathBuf::from("/first"), listing("other")), (PathBuf::from("/second"), listing("plan")), (PathBuf::from("/third"), listing("plan"))];

    assert_eq!(launched_tab(&projects, "plan"), Ok(fixtures::tab("/second", "plan")));
    assert_eq!(launched_tab(&projects, "gone"), Err(String::from("no started saga gone")));
  }

  const SHOWN_STATUS: &str = "Window\nmilestone 2: Release\nchapter 3: Export\n  passed  1. Write it\n  active  2. Ship it\n";

  #[test]
  fn a_row_the_saga_holds_is_accepted_before_the_window_opens() {
    for row in [Row::Step(2), Row::Chapter(3), Row::Milestone(2)] {
      assert_eq!(held_row(SHOWN_STATUS, row), Ok(()), "{:?}", row);
    }
  }

  #[test]
  fn a_row_the_saga_does_not_hold_is_refused_before_the_window_opens() {
    assert_eq!(held_row(SHOWN_STATUS, Row::Step(9)), Err(String::from("holds no step 9")));
  }

  #[test]
  fn shown_prints_once_on_the_frame_after_the_row_is_placed() {
    let mut launching = Launching::new(String::from("w"), Some(Row::Step(20)));

    let before = launching.frame();
    launching.place();
    let placing_frame = launching.frame();
    let drawn = launching.frame();
    let later = launching.frame();

    assert_eq!((before, placing_frame, drawn, later), (None, None, Some(String::from("shown 20")), None));
  }

  #[test]
  fn a_frame_must_follow_only_from_placing_the_row_until_shown_prints() {
    let mut launching = Launching::new(String::from("w"), Some(Row::Step(20)));

    let unplaced = launching.waiting();
    launching.place();
    let placed = launching.waiting();
    launching.frame();
    let drawn = launching.waiting();
    launching.frame();
    let announced = launching.waiting();

    assert_eq!((unplaced, placed, drawn, announced), (false, true, true, false));
  }

  #[test]
  fn a_launch_with_no_row_to_show_waits_for_no_frame() {
    let mut launching = Launching::new(String::from("w"), None);

    launching.place();

    assert!(!launching.waiting());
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

  #[test]
  fn stepping_right_shows_the_next_tab() {
    assert_eq!(stepped(&fixtures::tabs(&["a", "b", "c"], 1), 1), fixtures::tabs(&["a", "b", "c"], 2));
  }

  #[test]
  fn stepping_left_shows_the_tab_before() {
    assert_eq!(stepped(&fixtures::tabs(&["a", "b", "c"], 1), -1), fixtures::tabs(&["a", "b", "c"], 0));
  }

  #[test]
  fn stepping_past_the_last_tab_shows_the_first() {
    assert_eq!(stepped(&fixtures::tabs(&["a", "b", "c"], 2), 1), fixtures::tabs(&["a", "b", "c"], 0));
  }

  #[test]
  fn stepping_before_the_first_tab_shows_the_last() {
    assert_eq!(stepped(&fixtures::tabs(&["a", "b", "c"], 0), -1), fixtures::tabs(&["a", "b", "c"], 2));
  }

  #[test]
  fn moving_the_shown_tab_right_keeps_it_shown() {
    assert_eq!(moved(&fixtures::tabs(&["a", "b", "c"], 0), 1), fixtures::tabs(&["b", "a", "c"], 1));
  }

  #[test]
  fn moving_the_shown_tab_left_keeps_it_shown() {
    assert_eq!(moved(&fixtures::tabs(&["a", "b", "c"], 2), -1), fixtures::tabs(&["a", "c", "b"], 1));
  }

  #[test]
  fn moving_the_last_tab_right_swaps_it_with_the_first() {
    assert_eq!(moved(&fixtures::tabs(&["a", "b", "c"], 2), 1), fixtures::tabs(&["c", "b", "a"], 0));
  }

  #[test]
  fn moving_the_first_tab_left_swaps_it_with_the_last() {
    assert_eq!(moved(&fixtures::tabs(&["a", "b", "c"], 0), -1), fixtures::tabs(&["c", "b", "a"], 2));
  }
  #[test]
  fn the_first_and_last_tab_keys_show_either_end() {
    assert_eq!(ended(&fixtures::tabs(&["a", "b", "c"], 1), false), fixtures::tabs(&["a", "b", "c"], 0));
    assert_eq!(ended(&fixtures::tabs(&["a", "b", "c"], 1), true), fixtures::tabs(&["a", "b", "c"], 2));
  }

  #[test]
  fn the_end_keys_leave_an_empty_bar_as_it_is() {
    let empty = fixtures::tabs(&[], 0);

    assert_eq!(ended(&empty, true), empty);
  }

  #[test]
  fn closing_the_last_tab_keeps_it() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a"], 0), 0)), fixtures::names(&["a"], 0));
  }

  #[test]
  fn closing_a_tab_before_the_shown_one_keeps_showing_it() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a", "b", "c"], 2), 0)), fixtures::names(&["b", "c"], 1));
  }

  #[test]
  fn closing_a_tab_after_the_shown_one_keeps_showing_it() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a", "b", "c"], 0), 2)), fixtures::names(&["a", "b"], 0));
  }

  #[test]
  fn closing_the_shown_tab_shows_the_one_before_it() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a", "b", "c"], 2), 2)), fixtures::names(&["a", "b"], 1));
  }

  #[test]
  fn a_closed_tab_is_remembered_as_closed() {
    let after = closed(&fixtures::tabs(&["a", "b"], 0), 1);

    let mut closed_names = Vec::new();
    for tab in after.closed {
      closed_names.push(tab.saga);
    }
    assert_eq!(closed_names, vec![String::from("b")]);
  }

  #[test]
  fn closing_the_shown_first_tab_shows_the_next() {
    assert_eq!(fixtures::left(closed(&fixtures::tabs(&["a", "b"], 0), 0)), fixtures::names(&["b"], 0));
  }

  #[test]
  fn showing_a_ringing_tab_clears_its_bell() {
    let ringing = fixtures::two_polls(fixtures::seen(Lifecycle::InProgress, 0, 0), fixtures::seen(Lifecycle::Complete, 0, 0));

    assert!(!notices::rings(&notices::acknowledged(&ringing, &fixtures::pressed_tab()), &fixtures::pressed_tab()));
  }

  #[test]
  fn a_run_gone_from_the_list_is_forgotten_with_its_bell() {
    let ringing = fixtures::two_polls(fixtures::seen(Lifecycle::InProgress, 0, 0), fixtures::seen(Lifecycle::Complete, 0, 0));

    let found = notices::noticed(&ringing, &fixtures::listing_of(Vec::new()), None);

    assert_eq!(found, Notices::default());
  }

  #[test]
  fn a_bell_stays_through_later_polls_until_its_tab_is_shown() {
    let ringing = fixtures::two_polls(fixtures::seen(Lifecycle::InProgress, 0, 0), fixtures::seen(Lifecycle::Complete, 0, 0));

    let found = notices::noticed(&ringing, &fixtures::listing_of(vec![(fixtures::plan_run(7), fixtures::seen(Lifecycle::Complete, 0, 0))]), None);

    assert!(notices::rings(&found, &fixtures::pressed_tab()));
  }

  #[test]
  fn a_saga_listed_complete_but_read_in_progress_is_seen_in_progress() {
    let listed = Listed {
      name: String::from("plan"),
      lifecycle: Lifecycle::Complete,
      run: 7,
    };
    let reopened = View::Saga {
      status: parse::parse_status(HOLDING_STATUS),
      current: None,
      complete: false,
      held: false,
    };

    let found = notices::notice_polls(&[(PathBuf::from("/a"), Ok(vec![(listed, reopened, SignOffs::default())]))]);

    let expected = Seen {
      ..fixtures::seen(Lifecycle::InProgress, 1, 2).unwrap_or_else(|| unreachable!())
    };
    assert_eq!(found, fixtures::listing_of(vec![(fixtures::plan_run(7), Some(expected))]));
  }

  #[test]
  fn one_tab_shows_the_tab_bar_holding_the_sidebar_toggle() {
    assert!(bar_shown(1));
  }
}

// The agent output sidebar's logic that needs no display: reading `saga status --agent-output`, the heading it shows,
// where its scroll goes as lines arrive, and whether the window is wide enough to show it. The window draws from these.

// The sidebar's share of the window's width.
pub const AGENT_SIDEBAR_WIDTH: f32 = 0.32;
// Below this window width the sidebar is not shown, so a narrow window keeps the list readable.
pub const AGENT_SIDEBAR_MIN_WINDOW: f32 = 900.0;

// What the sidebar says in place of a log before any builder or reviewer ran.
pub const NO_AGENT_YET: &str = "No agent has run yet. When a builder or reviewer works a step, its output streams here.";

// How near the end, in pixels, a scroll still counts as at the bottom and follows the newest line.
const AT_BOTTOM: f32 = 2.0;

// The words that open a line naming a file the agent reads or edits or a command it runs.
const ACTIONS: [&str; 4] = ["Read ", "Edit ", "Write ", "Bash "];

// One agent run as `saga status --saga <name> --agent-output` prints it.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentRun {
  pub agent: String,
  pub step: usize,
  pub goal: String,
  pub running: bool,
  // When it started and, once over, ended, in epoch milliseconds.
  pub started: u64,
  pub ended: Option<u64>,
  // How an ended run came out, such as `approved` or `check failed`, none when saga recorded none.
  pub outcome: Option<String>,
  pub lines: Vec<String>,
}

// How a line of the agent's output is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
  // A file read or edited or a command run, in the brighter text color.
  Action,
  // The agent's prose and its commands' output, muted.
  Prose,
  // A verdict line that approves, in green.
  Approved,
  // A verdict line that rejects or escalates, in red.
  Rejected,
}

// Who a line of the log came from: the agent's own text, a command it ran, or saga's answer to its verdict.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
  Agent(String),
  Tool(String),
  Saga(String),
}

// A `tool: ` line is a command the agent ran and a `saga: ` line saga's own, each without its prefix.
pub fn kind(line: &str) -> Kind {
  if let Some(command) = line.strip_prefix("tool: ") {
    return Kind::Tool(String::from(command));
  }
  if let Some(said) = line.strip_prefix("saga: ") {
    return Kind::Saga(String::from(said));
  }
  Kind::Agent(String::from(line))
}

// The run the output describes, or none when it printed nothing because no agent has run yet: a head line
// `<agent> step <n>: <goal>`, then `running <started>` or `ended <started> <ended>` with any outcome after it, then the
// agent's lines.
pub fn parse(output: &str) -> Option<AgentRun> {
  let mut lines = output.lines();
  let head = lines.next()?;
  let (agent, rest) = head.split_once(" step ")?;
  let (step, goal) = rest.split_once(": ")?;
  let (state, times) = lines.next()?.split_once(' ')?;
  let (running, started, ended, outcome) = match state {
    "running" => (true, times.parse().ok()?, None, None),
    "ended" => {
      let mut words = times.splitn(3, ' ');
      let started = words.next()?.parse().ok()?;
      let ended = words.next()?.parse().ok()?;
      (false, started, Some(ended), words.next().filter(|outcome| !outcome.is_empty()).map(String::from))
    }
    _ => return None,
  };
  Some(AgentRun {
    agent: String::from(agent),
    step: step.parse().ok()?,
    goal: String::from(goal),
    running,
    started,
    ended,
    outcome,
    lines: lines.map(String::from).collect(),
  })
}

// How one line of the agent's output is drawn.
pub fn tone(line: &str) -> Tone {
  let verdict = line.trim().strip_prefix("verdict ");
  if verdict.is_some_and(|rest| rest.ends_with(": approve")) {
    Tone::Approved
  } else if verdict.is_some_and(|rest| rest.ends_with(": reject") || rest.ends_with(": escalate")) {
    Tone::Rejected
  } else if ACTIONS.iter().any(|action| line.starts_with(action)) {
    Tone::Action
  } else {
    Tone::Prose
  }
}

// Seconds from the run's start while it runs, or from its end once it ended, to `now` in epoch milliseconds.
pub fn seconds_since(run: &AgentRun, now: u64) -> u64 {
  now.saturating_sub(run.ended.unwrap_or(run.started)) / 1000
}

// The agent's name as the heading row starts it, as `Builder`.
pub fn agent_title(run: &AgentRun) -> String {
  let mut letters = run.agent.chars();
  letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

// A running agent's time so far, as `48s`, `2m 14s` or `1h 3m`.
pub fn elapsed(seconds: u64) -> String {
  match seconds {
    0..60 => format!("{}s", seconds),
    60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
    _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
  }
}

// The top bar's time: how long a running agent has run, or `ended <ago>` once it ended, `ago` as the status bar words it.
pub fn top_bar_time(run: &AgentRun, seconds: u64, ago: &str) -> String {
  if run.running { elapsed(seconds) } else { format!("ended {}", ago) }
}

// The footer a run shows: only an ended run's, naming how it came out and saying its lines stay.
pub fn footer(run: &AgentRun) -> Option<String> {
  if run.running {
    return None;
  }
  let ended = run.outcome.as_ref().map_or_else(|| String::from("Run ended."), |outcome| format!("Run ended: {}.", outcome));
  Some(format!("{} Kept until the next agent run.", ended))
}

// How far the empty state's message sits in from each side of the sidebar.
pub const EMPTY_INSET: f32 = 40.;

// The width the empty state's message wraps to, centered in a sidebar this wide, so it never runs past either edge.
pub fn empty_text_width(sidebar_width: f32) -> f32 {
  (sidebar_width - EMPTY_INSET * 2.).max(0.)
}

// The window's two columns, the left holding the tab bar, header, list, band, status bar and toasts, and the sidebar
// beside them for the whole height, none when the window is too narrow.
pub fn columns(window_width: f32) -> (f32, f32) {
  let sidebar = sidebar_width(window_width);
  (window_width - sidebar, sidebar)
}

// The scroll offset after new lines arrive: following the newest line while the view was at the bottom, else holding
// the offset the user scrolled to. `offset` and `old_end` are the offset and the end before the lines arrived, `new_end`
// the end after.
pub fn scrolled(offset: f32, old_end: f32, new_end: f32) -> f32 {
  if old_end - offset <= AT_BOTTOM { new_end } else { offset }
}

// The sidebar's width in a window this wide, its share of the window, or nothing when the window shows no sidebar.
pub fn sidebar_width(window_width: f32) -> f32 {
  if shown(window_width) { window_width * AGENT_SIDEBAR_WIDTH } else { 0.0 }
}

// Whether a window this wide shows the sidebar.
pub fn shown(window_width: f32) -> bool {
  window_width >= AGENT_SIDEBAR_MIN_WINDOW
}

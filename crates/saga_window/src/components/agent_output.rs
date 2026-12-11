// The agent output sidebar's logic that needs no display: reading `saga status --agent-output`, the heading it shows,
// where its scroll goes as lines arrive, and whether the window is wide enough to show it. The window draws from these.

// The sidebar's share of the window's width.
pub const AGENT_SIDEBAR_WIDTH: f32 = 0.32;
// Below this window width the sidebar is not shown, so a narrow window keeps the list readable.
pub const AGENT_SIDEBAR_MIN_WINDOW: f32 = 900.0;

// What the sidebar says in place of a log before any builder or reviewer ran.
pub const NO_AGENT_YET: &str = "No agent has run yet. When a builder or reviewer works a step, its output streams here.";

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
  // What `--agent-output` printed, whole and as printed, for raw mode.
  pub printed: String,
}

// How a line of the agent's output is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
  // A file read or edited or a command run, in the brighter text color.
  Action,
  // The agent's prose and its commands' output, muted.
  Prose,
}

// One command the agent ran, its lines exactly as reported and its exit code when it exited non-zero.
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
  pub lines: Vec<String>,
  pub exit: Option<i32>,
  // The command's first line cut into shell spans.
  pub spans: Vec<super::highlight::Span>,
}

// A piece of a round in the order the log holds it: a line of the agent's text, or a band of consecutive commands.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
  Agent(String),
  Commands(Vec<Command>),
}

// One run of the step: its number in the log, when it started, its end and outcome once over, the tokens it reported,
// what it printed and saga's answer to its verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct Round {
  pub number: usize,
  // The earlier step whose kept run the round belongs to, none for the run the sidebar follows.
  pub step: Option<usize>,
  // The kind of run its start line names, such as `check`, none in a log written before saga named it.
  pub agent: Option<String>,
  pub started: u64,
  pub ended: Option<(u64, String)>,
  pub tokens: Option<(u64, u64)>,
  pub items: Vec<Item>,
  pub result: Vec<String>,
  // The answer of the round's last verdict line, which the sidebar draws under its result bar.
  pub verdict: Option<Verdict>,
  // Which of several reviewers ran this part of the round, by its place in the list and its name.
  pub reviewer: Option<(usize, String)>,
  // Every reviewer's name, on the round's first part, which the round's head row lists.
  pub names: Vec<String>,
}

// A reviewer's answer as its JSON verdict line gives it.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
  Approve,
  Reject(Vec<Finding>),
  Escalate(String),
}

// One finding of a reject, the `<path>:<line>` it opens with set apart when it opens with one.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
  pub place: Option<String>,
  pub text: String,
}

// A round with nothing in it yet, numbered `number` and started at `started`.
fn opened(number: usize, started: u64) -> Round {
  Round {
    number,
    step: None,
    agent: None,
    started,
    ended: None,
    tokens: None,
    items: Vec::new(),
    result: Vec::new(),
    verdict: None,
    reviewer: None,
    names: Vec::new(),
  }
}

// A reviewer run's place in the reviewer list and its name, from `reviewer <k> <name>`, `reviewer <k>` naming it by its place.
fn reviewer_of(agent: &str) -> Option<(usize, String)> {
  let mut words = agent.split(' ');
  let (Some("reviewer"), Some(k)) = (words.next(), words.next()) else { return None };
  let k: usize = k.parse().ok()?;
  let name = words.next().map_or_else(|| format!("reviewer {k}"), String::from);
  Some((k, name))
}

// A reviewer run joins round `number` while every part of it is a reviewer's, as runs append in the order they end, and
// each part of the same reviewer gave no verdict, so saga's follow-up to it stays in the round.
fn joins_round(rounds: &[Round], number: usize, k: usize) -> bool {
  rounds.iter().rev().take_while(|round| round.number == number).all(|round| match &round.reviewer {
    Some((other, _)) if *other == k => round.ended.as_ref().is_some_and(|(_, outcome)| outcome == "no verdict"),
    Some(_) => true,
    None => false,
  })
}

// The last round's first part lists every reviewer of the round in list order, for its head row.
fn name_reviewers(rounds: &mut [Round]) {
  let Some(number) = rounds.last().map(|round| round.number) else { return };
  let start = rounds.iter().rposition(|round| round.number != number).map_or(0, |found| found + 1);
  let mut parts: Vec<(usize, String)> = rounds[start..].iter().filter_map(|round| round.reviewer.clone()).collect();
  parts.sort_by_key(|(k, _)| *k);
  parts.dedup_by_key(|(k, _)| *k);
  for round in &mut rounds[start..] {
    round.names = Vec::new();
  }
  rounds[start].names = parts.into_iter().map(|(_, name)| name).collect();
}

// What a round's head row reads after its number: an earlier step's number, then every reviewer of a list review in
// so far, one alone included.
pub fn heading_names(round: &Round) -> Option<String> {
  let mut parts = Vec::new();
  if let Some(step) = round.step {
    parts.push(format!("step {step}"));
  }
  if !round.names.is_empty() {
    parts.push(round.names.join(", "));
  }
  (!parts.is_empty()).then(|| parts.join(" / "))
}

// Whether a round's part is a later reviewer's, drawn under the head row its first part opened.
pub fn joined(round: &Round) -> bool {
  round.reviewer.is_some() && round.names.is_empty()
}

// The word that opens a result bar: a list reviewer's name, else `Result`.
pub fn result_label(round: &Round) -> String {
  match &round.reviewer {
    Some((_, name)) => name.clone(),
    _ => String::from("Result"),
  }
}

// The outcome a result bar shows, a reviewer that gave no verdict reading `no answer`.
pub fn outcome_word(outcome: &str) -> &str {
  if outcome == "no verdict" { "no answer" } else { outcome }
}

// The log's lines split into rounds at each `run: started` line.
pub fn rounds(lines: &[String]) -> Vec<Round> {
  let mut rounds: Vec<Round> = Vec::new();
  for line in lines {
    if let Some(started) = line.strip_prefix("run: started ") {
      let (at, agent) = started.split_once(' ').map_or((started, None), |(at, agent)| (at, Some(String::from(agent))));
      let reviewer = agent.as_deref().and_then(reviewer_of);
      let last = rounds.last().map_or(0, |round| round.number);
      let joins = last > 0 && reviewer.as_ref().is_some_and(|(k, _)| joins_round(&rounds, last, *k));
      let mut round = opened(if joins { last } else { last + 1 }, at.parse().unwrap_or_default());
      round.agent = agent;
      round.reviewer = reviewer;
      rounds.push(round);
      name_reviewers(&mut rounds);
      continue;
    }
    // A log written before saga marked each run's start holds one run, its lines a round with no start time.
    if rounds.is_empty() {
      rounds.push(opened(1, 0));
    }
    let Some(round) = rounds.last_mut() else { continue };
    // Once a round has ended, what follows until the next start is the blank and head line saga writes between runs.
    if round.ended.is_some() {
      continue;
    }
    if let Some(ended) = line.strip_prefix("run: ended ") {
      let (at, outcome) = ended.split_once(' ').unwrap_or((ended, ""));
      round.ended = Some((at.parse().unwrap_or_default(), String::from(outcome)));
    } else if let Some((new, cached)) = tokens(line) {
      let (had_new, had_cached) = round.tokens.unwrap_or_default();
      round.tokens = Some((had_new + new, had_cached + cached));
    } else if let Some(answer) = verdict(line) {
      round.verdict = Some(answer);
    } else if let Some(said) = line.strip_prefix("saga: ") {
      round.result.push(String::from(said));
    } else if let Some(first) = line.strip_prefix("tool: ") {
      let command = Command {
        lines: vec![String::from(first)],
        exit: None,
        spans: super::highlight::command_spans(first),
      };
      match round.items.last_mut() {
        Some(Item::Commands(commands)) => commands.push(command),
        _ => round.items.push(Item::Commands(vec![command])),
      }
    } else if let (Some(further), Some(Item::Commands(commands))) = (line.strip_prefix("tool+ "), round.items.last_mut())
      && let Some(command) = commands.last_mut()
    {
      command.lines.push(String::from(further));
    } else if let (Some(code), Some(Item::Commands(commands))) = (line.strip_prefix("tool exit "), round.items.last_mut())
      && let Some(command) = commands.last_mut()
    {
      command.exit = code.parse().ok();
    } else {
      round.items.push(Item::Agent(line.clone()));
    }
  }
  rounds
}

// The answer a line gives when it is one JSON object with a verdict saga knows, as a reviewer ends its reply.
fn verdict(line: &str) -> Option<Verdict> {
  let answer: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
  match answer.get("verdict")?.as_str()? {
    "approve" => Some(Verdict::Approve),
    "escalate" => Some(Verdict::Escalate(String::from(answer.get("reason").and_then(|reason| reason.as_str()).unwrap_or_default()))),
    "reject" => {
      let findings = answer.get("findings")?.as_array()?.iter().filter_map(|finding| finding.as_str()).map(finding);
      Some(Verdict::Reject(findings.collect()))
    }
    _ => None,
  }
}

// A finding with the `<path>:<line>` it opens with set apart, when its first word is one, a colon after it dropped.
fn finding(text: &str) -> Finding {
  let (head, rest) = text.split_once(' ').unwrap_or((text, ""));
  let place = head.strip_suffix(':').unwrap_or(head);
  if let Some((path, line)) = place.rsplit_once(':')
    && !path.is_empty()
    && !line.is_empty()
    && line.bytes().all(|byte| byte.is_ascii_digit())
  {
    return Finding {
      place: Some(String::from(place)),
      text: String::from(rest.trim_start()),
    };
  }
  Finding { place: None, text: String::from(text) }
}

// The two counts of a `tokens: <new> <cached>` line.
fn tokens(line: &str) -> Option<(u64, u64)> {
  let (new, cached) = line.strip_prefix("tokens: ")?.split_once(' ')?;
  // Only whole numbers in plain digits count, as saga's own accounting reads them, so `+1` stays the agent's text.
  let digits = |count: &str| !count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit());
  if !digits(new) || !digits(cached) {
    return None;
  }
  Some((new.parse().ok()?, cached.parse().ok()?))
}

// The local time of day of an epoch milliseconds, as `14:02`.
pub fn clock(at: u64) -> String {
  let seconds = (at / 1000) as libc::time_t;
  // SAFETY: localtime_r writes only into the zeroed `tm` it is handed and reads the one time it is given.
  let mut tm: libc::tm = unsafe { std::mem::zeroed() };
  unsafe { libc::localtime_r(&seconds, &mut tm) };
  format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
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
    lines: lines.map(plain).collect(),
    printed: String::from(output),
  })
}

// A printed line without the terminal escapes it carries, as a colored diff's, and without other control characters,
// since the window draws neither and either drawn as text breaks the line's look and height.
fn plain(line: &str) -> String {
  let mut kept = String::with_capacity(line.len());
  let mut chars = line.chars();
  while let Some(char) = chars.next() {
    match char {
      '\u{1b}' => match chars.next() {
        // A control sequence runs to its final byte, in `@` through `~`.
        Some('[') => {
          let _ = chars.by_ref().find(|byte| ('@'..='~').contains(byte));
        }
        // An operating system command, as a hyperlink, runs to a bell or to the string terminator `ESC \\`.
        Some(']') => {
          while let Some(byte) = chars.next() {
            if byte == '\u{7}' {
              break;
            }
            if byte == '\u{1b}' {
              chars.next();
              break;
            }
          }
        }
        // A character set choice names its set in the one character after it.
        Some('(' | ')') => {
          chars.next();
        }
        _ => {}
      },
      '\t' => kept.push(char),
      control if control.is_control() => {}
      shown => kept.push(shown),
    }
  }
  kept
}

// How one line of the agent's output is drawn.
pub fn tone(line: &str) -> Tone {
  if ACTIONS.iter().any(|action| line.starts_with(action)) { Tone::Action } else { Tone::Prose }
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

// The footer a run shows: a running run's saying its lines stream in, an ended run's naming how it came out and
// saying its lines stay.
pub fn footer(run: &AgentRun) -> String {
  if run.running {
    return String::from("Running. Lines stream in as the agent prints them.");
  }
  let ended = run.outcome.as_ref().map_or_else(|| String::from("Run ended."), |outcome| format!("Run ended: {}.", outcome));
  format!("{} Kept until the next agent run.", ended)
}

// How far the empty state's message sits in from each side of the sidebar.
pub const EMPTY_INSET: f32 = 40.;

// The width the empty state's message wraps to, centered in a sidebar this wide, so it never runs past either edge.
pub fn empty_text_width(sidebar_width: f32) -> f32 {
  (sidebar_width - EMPTY_INSET * 2.).max(0.)
}

// The narrowest width at most `max` that wraps `text` into as few lines as `max` does, so its lines come out near equal
// in width rather than full lines and a short orphan, as CSS's `text-wrap: balance` sets them.
pub fn balanced_width(text: &str, max: f32, measure: &dyn Fn(&str) -> f32) -> f32 {
  let lines = wrapped_lines(text, max, measure);
  let widest = lines.iter().map(|line| measure(line)).fold(0., f32::max);
  // Each line break moves only when the width falls below a line's own width, so the answer is one of them.
  let words: Vec<&str> = text.split_whitespace().collect();
  let mut candidates: Vec<f32> = Vec::new();
  for start in 0..words.len() {
    for end in start + 1..=words.len() {
      candidates.push(measure(&words[start..end].join(" ")));
    }
  }
  candidates.retain(|width| *width <= widest);
  candidates.sort_by(f32::total_cmp);
  candidates.into_iter().find(|width| wrapped_lines(text, *width, measure).len() == lines.len()).unwrap_or(widest)
}

// The lines `text` wraps into at `width`, breaking only between words, a word wider than the width on a line alone.
fn wrapped_lines(text: &str, width: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
  let mut lines: Vec<String> = Vec::new();
  for word in text.split_whitespace() {
    match lines.last_mut() {
      Some(line) if measure(&format!("{} {}", line, word)) <= width => {
        line.push(' ');
        line.push_str(word);
      }
      _ => lines.push(String::from(word)),
    }
  }
  lines
}

// The window's two columns, the left holding the tab bar, header, list, band, status bar and toasts, and the sidebar
// beside them for the whole height, none when the window is too narrow.
pub fn columns(window_width: f32) -> (f32, f32) {
  let sidebar = sidebar_width(window_width);
  (window_width - sidebar, sidebar)
}

// The sidebar's width in a window this wide, its share of the window, or nothing when the window shows no sidebar.
pub fn sidebar_width(window_width: f32) -> f32 {
  if shown(window_width) { window_width * AGENT_SIDEBAR_WIDTH } else { 0.0 }
}

// Whether a window this wide shows the sidebar.
pub fn shown(window_width: f32) -> bool {
  window_width >= AGENT_SIDEBAR_MIN_WINDOW
}

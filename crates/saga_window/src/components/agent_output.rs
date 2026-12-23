pub const AGENT_SIDEBAR_WIDTH: f32 = 0.32;
pub const AGENT_SIDEBAR_MIN_WINDOW: f32 = 900.0;

pub const NO_AGENT_YET: &str = "No agent has run yet. When a builder or reviewer works a step, its output streams here.";

const ACTIONS: [&str; 4] = ["Read ", "Edit ", "Write ", "Bash "];

#[derive(Debug, Clone, PartialEq)]
pub struct AgentRun {
  pub agent: String,
  pub step: usize,
  pub goal: String,
  pub running: bool,
  pub started: u64,
  pub ended: Option<u64>,
  pub outcome: Option<String>,
  pub lines: Vec<String>,
  pub printed: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
  Action,
  Prose,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
  pub lines: Vec<String>,
  pub exit: Option<i32>,
  pub spans: Vec<super::highlight::Span>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
  Agent(String),
  Commands(Vec<Command>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Round {
  pub number: usize,
  pub step: Option<usize>,
  pub agent: Option<String>,
  pub started: u64,
  pub ended: Option<(u64, String)>,
  pub tokens: Option<(u64, u64)>,
  pub items: Vec<Item>,
  pub result: Vec<String>,
  pub verdict: Option<Verdict>,
  pub reviewer: Option<(usize, String)>,
  pub names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
  Approve,
  Reject(Vec<Finding>),
  Escalate(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
  pub place: String,
  pub text: String,
}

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

fn reviewer_of(agent: &str) -> Option<(usize, String)> {
  let mut words = agent.split(' ').peekable();
  if words.next_if_eq(&"second-opinion").is_some() {
    return Some((usize::MAX, String::from("second opinion")));
  }
  let (Some("reviewer"), Some(second)) = (words.next(), words.next()) else { return None };
  let (k, name) = match second.parse::<usize>() {
    Ok(k) => (k, words.next().filter(|word| *word != "round").map_or_else(|| format!("reviewer {k}"), String::from)),
    Err(_) if second != "round" => (0, String::from(second)),
    Err(_) => return None,
  };
  Some((k, field_after(agent, "model").map_or(name.clone(), |model| format!("{} ({})", name, model))))
}

fn field_after<'a>(agent: &'a str, key: &str) -> Option<&'a str> {
  let words: Vec<&str> = agent.split(' ').collect();
  words.windows(2).find(|pair| pair[0] == key).map(|pair| pair[1])
}

fn round_field(agent: Option<&str>) -> Option<usize> {
  field_after(agent?, "round")?.parse().ok()
}

fn joins_round(rounds: &[Round], number: usize, k: usize) -> bool {
  rounds.iter().rev().take_while(|round| round.number == number).all(|round| match &round.reviewer {
    Some((other, _)) if *other == k => round.ended.as_ref().is_some_and(|(_, outcome)| matches!(outcome.as_str(), "no verdict" | "sent back")),
    Some(_) => true,
    None => false,
  })
}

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

pub fn joined(round: &Round) -> bool {
  round.reviewer.is_some() && round.names.is_empty()
}

pub fn result_label(round: &Round) -> String {
  match &round.reviewer {
    Some((k, name)) if *k > 0 => name.clone(),
    _ => String::from("Result"),
  }
}

pub fn outcome_word(outcome: &str) -> &str {
  if outcome == "no verdict" { "no answer" } else { outcome }
}

pub fn rounds(lines: &[String]) -> Vec<Round> {
  let mut rounds: Vec<Round> = Vec::new();
  for line in lines {
    if let Some(started) = line.strip_prefix("run: started ") {
      let (at, agent) = started.split_once(' ').map_or((started, None), |(at, agent)| (at, Some(String::from(agent))));
      let reviewer = agent.as_deref().and_then(reviewer_of);
      let last = rounds.last().map_or(0, |round| round.number);
      let joins = last > 0 && reviewer.as_ref().is_some_and(|(k, _)| joins_round(&rounds, last, *k));
      let number = round_field(agent.as_deref()).unwrap_or(if joins { last } else { last + 1 });
      let mut round = opened(number, at.parse().unwrap_or_default());
      round.agent = agent;
      round.reviewer = reviewer;
      rounds.push(round);
      name_reviewers(&mut rounds);
      continue;
    }
    if rounds.is_empty() {
      rounds.push(opened(1, 0));
    }
    let Some(round) = rounds.last_mut() else { continue };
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
    } else if judged(line) {
      continue;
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

fn verdict(line: &str) -> Option<Verdict> {
  let answer: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
  match answer.get("verdict")?.as_str()? {
    "approve" => Some(Verdict::Approve),
    "escalate" => Some(Verdict::Escalate(String::from(answer.get("reason").and_then(|reason| reason.as_str()).unwrap_or_default()))),
    "reject" => {
      let findings = answer.get("findings")?.as_array()?.iter().filter_map(finding);
      Some(Verdict::Reject(findings.collect()))
    }
    _ => None,
  }
}

fn finding(finding: &serde_json::Value) -> Option<Finding> {
  let part = |name: &str| finding.get(name)?.as_str().map(String::from);
  Some(Finding { place: part("at")?, text: part("problem")? })
}

fn judged(line: &str) -> bool {
  let answer = serde_json::from_str::<serde_json::Value>(line.trim()).ok();
  answer.is_some_and(|answer| answer.get("judged").is_some_and(serde_json::Value::is_array))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenLine {
  tokens: Counts,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Counts {
  new: u64,
  cached: u64,
}

fn tokens(line: &str) -> Option<(u64, u64)> {
  serde_json::from_str::<TokenLine>(line).ok().map(|line| (line.tokens.new, line.tokens.cached))
}

pub fn clock(at: u64) -> String {
  let seconds = (at / 1000) as libc::time_t;
  let mut tm: libc::tm = unsafe { std::mem::zeroed() };
  #[cfg(unix)]
  unsafe {
    libc::localtime_r(&seconds, &mut tm)
  };
  #[cfg(windows)]
  unsafe {
    libc::localtime_s(&mut tm, &seconds)
  };
  format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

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

fn plain(line: &str) -> String {
  let mut kept = String::with_capacity(line.len());
  let mut chars = line.chars();
  while let Some(char) = chars.next() {
    match char {
      '\u{1b}' => match chars.next() {
        Some('[') => {
          let _ = chars.by_ref().find(|byte| ('@'..='~').contains(byte));
        }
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

pub fn tone(line: &str) -> Tone {
  if ACTIONS.iter().any(|action| line.starts_with(action)) { Tone::Action } else { Tone::Prose }
}

pub fn seconds_since(run: &AgentRun, now: u64) -> u64 {
  now.saturating_sub(run.ended.unwrap_or(run.started)) / 1000
}

pub fn agent_title(run: &AgentRun) -> String {
  let mut letters = run.agent.chars();
  letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

pub fn elapsed(seconds: u64) -> String {
  match seconds {
    0..60 => format!("{}s", seconds),
    60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
    _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
  }
}

pub fn top_bar_time(run: &AgentRun, seconds: u64, ago: &str) -> String {
  if run.running { elapsed(seconds) } else { format!("ended {}", ago) }
}

pub fn footer(run: &AgentRun) -> String {
  if run.running {
    return String::from("Running. Lines stream in as the agent prints them.");
  }
  let ended = run.outcome.as_ref().map_or_else(|| String::from("Run ended."), |outcome| format!("Run ended: {}.", outcome));
  format!("{} Kept until the next agent run.", ended)
}

pub const EMPTY_INSET: f32 = 40.;

pub fn empty_text_width(sidebar_width: f32) -> f32 {
  (sidebar_width - EMPTY_INSET * 2.).max(0.)
}

pub fn balanced_width(text: &str, max: f32, measure: &dyn Fn(&str) -> f32) -> f32 {
  let space = measure(" ");
  let words: Vec<f32> = text.split_whitespace().map(measure).collect();
  let lines = line_widths(&words, space, max);
  let widest = lines.iter().copied().fold(0., f32::max);
  let mut candidates: Vec<f32> = (0..words.len()).flat_map(|start| joined_widths(&words[start..], space)).filter(|width| *width <= widest).collect();
  candidates.sort_by(f32::total_cmp);
  candidates.into_iter().find(|width| line_widths(&words, space, *width).len() == lines.len()).unwrap_or(widest)
}

fn joined_widths(words: &[f32], space: f32) -> Vec<f32> {
  let mut joined: Vec<f32> = Vec::new();
  for word in words {
    joined.push(joined.last().map_or(*word, |line| line + space + word));
  }
  joined
}

fn line_widths(words: &[f32], space: f32, max: f32) -> Vec<f32> {
  let mut lines: Vec<f32> = Vec::new();
  for word in words {
    match lines.last_mut() {
      Some(line) if *line + space + word <= max => *line = *line + space + word,
      _ => lines.push(*word),
    }
  }
  lines
}

pub fn columns(window_width: f32) -> (f32, f32) {
  let sidebar = sidebar_width(window_width);
  (window_width - sidebar, sidebar)
}

pub fn sidebar_width(window_width: f32) -> f32 {
  if shown(window_width) { window_width * AGENT_SIDEBAR_WIDTH } else { 0.0 }
}

pub fn issues_fit(window_width: f32, issues_width: f32, open: (bool, bool)) -> bool {
  let (issues_open, run_log_open) = open;
  issues_open && (!run_log_open || shown(window_width - issues_width))
}

pub fn shown(window_width: f32) -> bool {
  window_width >= AGENT_SIDEBAR_MIN_WINDOW
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn balanced_text_takes_the_narrowest_width_that_keeps_its_line_count() {
    let letters = |text: &str| text.len() as f32;

    let widths = [balanced_width("aaaa bbbb cccc dd", 14., &letters), balanced_width("aaaa bbbb", 20., &letters), balanced_width("", 20., &letters)];

    assert_eq!(widths, [9., 9., 0.]);
  }

  #[test]
  fn balancing_measures_each_word_and_the_space_once() {
    let count = std::cell::Cell::new(0);

    balanced_width("one two three four five", 12., &|text| {
      count.set(count.get() + 1);
      text.len() as f32
    });

    assert_eq!(count.get(), 6);
  }
}

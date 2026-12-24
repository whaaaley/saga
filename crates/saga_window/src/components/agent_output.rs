pub const AGENT_SIDEBAR_WIDTH: f32 = 0.32;
pub const AGENT_SIDEBAR_MIN_WINDOW: f32 = 900.0;

pub const NO_AGENT_YET: &str = "No agent has run yet. When a builder or reviewer works a step, its output streams here.";

const ACTIONS: [&str; 4] = ["Read ", "Edit ", "Write ", "Bash "];

#[derive(Debug, Clone, PartialEq)]
pub struct AgentRun {
  pub agent: String,
  pub step: usize,
  pub title: String,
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
  pub joined: bool,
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
    joined: false,
  }
}

const SECOND_OPINION: &str = "second-opinion";

fn first_word(round: &Round) -> Option<&str> {
  round.agent.as_deref()?.split(' ').next()
}

fn reviews(round: &Round) -> bool {
  matches!(first_word(round), Some("reviewer" | SECOND_OPINION))
}

fn round_field(agent: Option<&str>) -> Option<usize> {
  let mut words = agent?.split(' ').skip_while(|word| *word != "round");
  words.nth(1)?.parse().ok()
}

pub fn heading_step(round: &Round) -> Option<String> {
  round.step.map(|step| format!("step {step}"))
}

pub fn result_label(round: &Round) -> &'static str {
  if first_word(round) == Some(SECOND_OPINION) { "second opinion" } else { "Result" }
}

pub fn outcome_word(outcome: &str) -> &str {
  if outcome == "no verdict" { "no answer" } else { outcome }
}

pub fn rounds(lines: &[String]) -> Vec<Round> {
  let mut rounds: Vec<Round> = Vec::new();
  for line in lines {
    if let Some(started) = line.strip_prefix("run: started ") {
      let (at, agent) = started.split_once(' ').map_or((started, None), |(at, agent)| (at, Some(String::from(agent))));
      let last = rounds.last().map_or(0, |round| round.number);
      let mut round = opened(round_field(agent.as_deref()).unwrap_or(last + 1), at.parse().unwrap_or_default());
      round.agent = agent;
      round.joined = reviews(&round) && rounds.last().is_some_and(|before| before.number == round.number && reviews(before));
      rounds.push(round);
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
      let mut findings: Vec<&serde_json::Value> = answer.get("findings")?.as_array()?.iter().collect();
      findings.sort_by_key(|finding| ["high", "medium", "low"].iter().position(|harm| harm_of(finding) == Some(*harm)));
      Some(Verdict::Reject(findings.into_iter().filter_map(finding).collect()))
    }
    _ => None,
  }
}

fn harm_of(finding: &serde_json::Value) -> Option<&str> {
  finding.get("harm")?.as_str()
}

fn finding(finding: &serde_json::Value) -> Option<Finding> {
  let part = |name: &str| finding.get(name)?.as_str().map(String::from);
  let problem = part("problem")?;
  let text = harm_of(finding).map_or_else(|| problem.clone(), |harm| format!("{} (harm: {})", problem, harm));
  Some(Finding { place: part("at")?, text })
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
  #[serde(default, rename = "output")]
  _output: u64,
  #[serde(default, rename = "calls")]
  _calls: u64,
}

fn tokens(line: &str) -> Option<(u64, u64)> {
  serde_json::from_str::<TokenLine>(line).ok().map(|line| (line.tokens.new, line.tokens.cached))
}

pub fn parse(output: &str) -> Option<AgentRun> {
  let mut lines = output.lines();
  let head = lines.next()?;
  let (agent, rest) = head.split_once(" step ")?;
  let (step, title) = rest.split_once(": ")?;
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
    title: String::from(title),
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

  fn reviewed(lines: &[&str]) -> Round {
    let printed = [&["run: started 1000 reviewer round 1"], lines].concat().iter().map(|line| String::from(*line)).collect::<Vec<String>>();
    rounds(&printed).remove(0)
  }

  #[test]
  fn a_reject_lists_the_worst_finding_first_with_its_harm() {
    let finding = |at: &str, harm: &str| format!(r#"{{"rule": "it works", "at": "{}", "lines": "x", "problem": "wrong", "level": "certain", "harm": "{}"}}"#, at, harm);
    let findings = [finding("a.rs:1", "low"), finding("a.rs:2", "medium"), finding("a.rs:3", "high"), finding("a.rs:4", "medium")].join(", ");

    let round = reviewed(&[&format!(r#"{{"verdict": "reject", "id": "k", "findings": [{}]}}"#, findings)]);

    let listed = |place: &str, text: &str| Finding {
      place: String::from(place),
      text: String::from(text),
    };
    let expected = [
      listed("a.rs:3", "wrong (harm: high)"),
      listed("a.rs:2", "wrong (harm: medium)"),
      listed("a.rs:4", "wrong (harm: medium)"),
      listed("a.rs:1", "wrong (harm: low)"),
    ];
    assert_eq!(round.verdict, Some(Verdict::Reject(expected.to_vec())));
  }

  #[test]
  fn a_finding_the_answer_gives_no_harm_shows_its_problem_alone() {
    let round =
      reviewed(&[r#"{"verdict": "reject", "id": "k", "findings": [{"rule": "r", "at": "b.rs:2", "lines": "x", "problem": "one", "level": "certain"}, {"rule": "r", "at": "a.rs:1", "lines": "x", "problem": "two", "level": "likely"}]}"#]);

    let Some(Verdict::Reject(findings)) = round.verdict else { panic!("not a reject") };
    assert_eq!(findings.iter().map(|finding| (finding.place.as_str(), finding.text.as_str())).collect::<Vec<_>>(), [("b.rs:2", "one"), ("a.rs:1", "two")]);
  }

  #[test]
  fn a_token_line_counts_whether_or_not_it_holds_output_and_calls() {
    let round = reviewed(&[r#"{"tokens": {"new": 10, "cached": 200}}"#, r#"{"tokens": {"new": 5, "cached": 100, "output": 30, "calls": 2}}"#]);

    assert_eq!((round.tokens, round.items.is_empty()), (Some((15, 300)), true));
  }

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

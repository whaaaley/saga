use crate::components::finding::Marks;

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

impl AgentRun {
  pub(crate) fn same(&self, other: &AgentRun) -> bool {
    (self.step, self.started) == (other.step, other.started)
  }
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
  pub model: Option<String>,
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
  pub marks: Option<Marks>,
}

fn opened(number: usize, started: u64) -> Round {
  Round {
    number,
    step: None,
    agent: None,
    started,
    ended: None,
    tokens: None,
    model: None,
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
  if first_word(round) == Some(SECOND_OPINION) { "Asked again" } else { "Result" }
}

pub fn outcome_word(outcome: &str) -> &str {
  match outcome {
    "no verdict" => "no answer",
    "check failed" => "not met yet",
    _ => outcome,
  }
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
    } else if let Some(model) = model(line) {
      round.model = Some(model);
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
  let marks = part("harm").zip(part("level")).map(|(harm, level)| Marks { harm, level });
  Some(Finding {
    place: part("at")?,
    text: part("problem")?,
    marks,
  })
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelLine {
  model: String,
}

fn model(line: &str) -> Option<String> {
  serde_json::from_str::<ModelLine>(line).ok().map(|line| line.model).filter(|model| !model.trim().is_empty())
}

const UNKNOWN: &str = "unknown";

/// The model of the newest review that has said or ended, `unknown` when it ended without a word of it.
pub fn reviewer_model(lines: &[String]) -> Option<String> {
  let rounds = rounds(lines);
  let mut reviews = rounds.iter().rev().filter(|round| first_word(round) == Some("reviewer"));
  reviews.find_map(|round| round.model.clone().or(round.ended.as_ref().map(|_| String::from(UNKNOWN))))
}

pub fn reviewed_by(round: &Round) -> Option<String> {
  reviews(round).then(|| format!("by {}", round.model.as_deref().unwrap_or("an unknown reviewer")))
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
  let ended = run.outcome.as_ref().map_or_else(|| String::from("Run ended."), |outcome| format!("Run ended: {}.", outcome_word(outcome)));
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
  fn a_reject_lists_the_worst_finding_first_with_its_harm_and_level() {
    let finding = |at: &str, harm: &str| format!(r#"{{"rule": "it works", "at": "{}", "lines": "x", "problem": "wrong", "level": "certain", "harm": "{}"}}"#, at, harm);
    let findings = [finding("a.rs:1", "low"), finding("a.rs:2", "medium"), finding("a.rs:3", "high"), finding("a.rs:4", "medium")].join(", ");

    let round = reviewed(&[&format!(r#"{{"verdict": "reject", "id": "k", "findings": [{}]}}"#, findings)]);

    let listed = |place: &str, harm: &str| Finding {
      place: String::from(place),
      text: String::from("wrong"),
      marks: Some(Marks {
        harm: String::from(harm),
        level: String::from("certain"),
      }),
    };
    let expected = [listed("a.rs:3", "high"), listed("a.rs:2", "medium"), listed("a.rs:4", "medium"), listed("a.rs:1", "low")];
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

  const RUNNING: &str = "builder step 3: Write the file\nrunning 1000\nfirst line\nsecond line\n";
  const ENDED: &str = "reviewer step 4: Review it\nended 1000 61000 approved\nverdict <id>: approve\n";
  const ENDED_UNNAMED: &str = "builder step 3: Write the file\nended 1000 2000\n";

  #[test]
  fn a_running_run_reads_its_start() {
    let run = parse(RUNNING).unwrap();

    assert_eq!((run.started, run.ended, run.outcome.as_deref()), (1000, None, None));
    assert_eq!(seconds_since(&run, 49_000), 48);
  }

  #[test]
  fn an_ended_run_reads_its_start_end_and_outcome() {
    let run = parse(ENDED).unwrap();

    assert_eq!((run.started, run.ended, run.outcome.as_deref()), (1000, Some(61000), Some("approved")));
    assert_eq!(seconds_since(&run, 241_000), 180);
  }

  #[test]
  fn the_footer_names_how_the_run_came_out() {
    let run = parse(ENDED).unwrap();

    assert_eq!(footer(&run), "Run ended: approved. Kept until the next agent run.");

    let unmet = AgentRun {
      outcome: Some(String::from("check failed")),
      ..run
    };
    assert_eq!(footer(&unmet), "Run ended: not met yet. Kept until the next agent run.");
  }

  #[test]
  fn a_run_ended_with_no_outcome_says_only_that_it_ended() {
    let run = parse(ENDED_UNNAMED).unwrap();

    assert_eq!(footer(&run), "Run ended. Kept until the next agent run.");
  }

  #[test]
  fn file_reads_edits_and_commands_are_drawn_as_actions() {
    for line in ["Read src/window/sign_off.rs", "Edit src/window/sign_off.rs (+8 -2)", "Write README.md", "Bash scripts/check lint"] {
      assert_eq!(tone(line), Tone::Action, "{}", line);
    }
  }

  #[test]
  fn prose_and_command_output_are_muted() {
    for line in ["The preview exits 1 while a drop request waits", "  test result: ok. 415 passed; 0 failed", "Reading the diff", "verdict pending"] {
      assert_eq!(tone(line), Tone::Prose, "{}", line);
    }
  }

  #[test]
  fn a_json_answer_is_no_tone_of_its_own_but_left_to_the_round() {
    assert_eq!(tone(r#"{"verdict":"approve","id":"<id>"}"#), Tone::Prose);
  }

  #[test]
  fn a_reviewers_verdict_line_is_never_its_text_however_often_printed() {
    let answer = r#"{"verdict":"approve","id":"<id>"}"#;
    let lines = ["run: started 1000 reviewer", "Looks right.", answer, answer, "run: ended 2000 approved"].map(String::from);

    let rounds = rounds(&lines);

    assert_eq!(rounds[0].items, vec![Item::Agent(String::from("Looks right."))]);
    assert_eq!(rounds[0].verdict, Some(Verdict::Approve));
  }

  #[test]
  fn a_reject_lists_each_finding_with_its_place_apart_from_its_problem() {
    let raised = |at: &str, problem: &str| format!(r#"{{"rule":"it works","at":"{}","lines":"let a;","problem":"{}","level":"certain"}}"#, at, problem);
    let answer = format!(r#"{{"verdict":"reject","id":"<id>","findings":[{},{}]}}"#, raised("src/a.rs:3", "Rename it."), raised("src/b.rs", "Covers too little."));
    let lines = [String::from("run: started 1000 reviewer"), answer.clone(), answer, String::from("run: ended 2000 rejected")];

    let rounds = rounds(&lines);

    let finding = |place: &str, text: &str| Finding {
      place: String::from(place),
      text: String::from(text),
      marks: None,
    };
    let findings = vec![finding("src/a.rs:3", "Rename it."), finding("src/b.rs", "Covers too little.")];
    assert_eq!((rounds[0].items.clone(), rounds[0].verdict.clone()), (Vec::new(), Some(Verdict::Reject(findings))));
  }

  #[test]
  fn a_second_opinion_reads_as_one_more_run_of_its_round_without_its_answer_line() {
    let lines = [
      "run: started 1000 reviewer round 1",
      "run: ended 2000 rejected",
      "",
      "second-opinion step 5: Review",
      "run: started 2100 second-opinion round 1 model m",
      "Line 4 checks it.",
      r#"{"id":"<id>","judged":[{"finding":1,"stands":false,"reason":"line 4 checks it"}]}"#,
      "saga: skipped: src/a.rs:3: one (rule: it works): asked again: line 4 checks it",
      "run: ended 3000 0 of 1 stand",
    ]
    .map(String::from);

    let rounds = rounds(&lines);

    assert_eq!(rounds.iter().map(|round| round.number).collect::<Vec<usize>>(), [1, 1]);
    assert_eq!(result_label(&rounds[1]), "Asked again");
    assert_eq!(rounds[1].items, [Item::Agent(String::from("Line 4 checks it."))]);
    assert_eq!(rounds[1].result, ["skipped: src/a.rs:3: one (rule: it works): asked again: line 4 checks it"]);
    assert_eq!(rounds[1].ended, Some((3000, String::from("0 of 1 stand"))));
  }

  #[test]
  fn a_reviewer_sent_back_for_its_quotes_stays_in_its_round() {
    let lines = ["run: started 1000 reviewer round 1", "run: ended 2000 sent back", "", "run: started 2100 reviewer round 1", "run: ended 3000 approved"].map(String::from);

    let rounds = rounds(&lines);

    assert_eq!(rounds.iter().map(|round| round.number).collect::<Vec<usize>>(), [1, 1]);
  }

  #[test]
  fn the_last_verdict_line_of_a_round_is_the_one_drawn() {
    let first = r#"{"verdict":"reject","id":"<id>","findings":[]}"#;
    let last = r#"{"verdict":"escalate","id":"<id>","reason":"Only the user can pick."}"#;
    let lines = ["run: started 1000 reviewer", first, last, last].map(String::from);

    let rounds = rounds(&lines);

    let escalated = Some(Verdict::Escalate(String::from("Only the user can pick.")));
    assert_eq!((rounds[0].items.clone(), rounds[0].verdict.clone()), (Vec::new(), escalated));
  }

  #[test]
  fn a_line_that_is_not_one_verdict_object_stays_the_agents_text() {
    let lines = ["run: started 1000 reviewer", r#"I end with {"verdict":"approve"}"#, r#"{"verdict":"maybe","id":"<id>"}"#].map(String::from);

    let rounds = rounds(&lines);

    assert_eq!((rounds[0].items.len(), rounds[0].verdict.clone()), (2, None));
  }

  fn two_rounds() -> Vec<String> {
    let lines = [
      "run: started 1000",
      "  I read the diff, keeping   its spacing.",
      "tool: rg -n",
      "tool+ foo src",
      "tool: cargo test",
      "tool exit 101",
      "1. src/a.rs:3: a finding",
      r#"{"tokens": {"new": 4000, "cached": 1000000}}"#,
      r#"{"tokens": {"new": 1000, "cached": 100000}}"#,
      "saga: not yet: 1 finding open",
      "saga: hint: fix it",
      "run: ended 101000 rejected",
      "",
      "reviewer step 4: Review the work",
      "run: started 200000",
      "Checking again.",
    ];
    lines.iter().map(|line| String::from(*line)).collect()
  }

  #[test]
  fn a_log_splits_into_one_numbered_round_per_run_started_line() {
    let rounds = rounds(&two_rounds());

    assert_eq!(rounds.iter().map(|round| (round.number, round.started)).collect::<Vec<_>>(), vec![(1, 1000), (2, 200000)]);
  }

  #[test]
  fn each_round_keeps_the_kind_its_start_line_names() {
    let lines = ["run: started 1000 reviewer", "run: ended 2000 rejected", "run: started 3000 check", "run: started 4000"].map(String::from);

    let rounds = rounds(&lines);

    assert_eq!(rounds.iter().map(|round| round.agent.as_deref()).collect::<Vec<_>>(), vec![Some("reviewer"), Some("check"), None]);
  }

  #[test]
  fn an_ended_round_takes_its_end_outcome_and_summed_tokens_and_a_running_one_has_none() {
    let rounds = rounds(&two_rounds());

    assert_eq!(rounds[0].ended, Some((101000, String::from("rejected"))));
    assert_eq!(rounds[0].tokens, Some((5000, 1100000)));
    assert_eq!((rounds[1].ended.clone(), rounds[1].tokens), (None, None));
  }

  #[test]
  fn consecutive_commands_join_into_one_band_each_with_its_further_lines_and_exit() {
    let rounds = rounds(&two_rounds());

    let Item::Commands(commands) = &rounds[0].items[1] else { panic!("the second item is a command band") };
    let shown: Vec<(Vec<String>, Option<i32>)> = commands.iter().map(|command| (command.lines.clone(), command.exit)).collect();

    let expected = vec![(vec![String::from("rg -n"), String::from("foo src")], None), (vec![String::from("cargo test")], Some(101))];
    assert_eq!(shown, expected);
  }

  #[test]
  fn the_agent_text_is_kept_exactly_as_printed() {
    let rounds = rounds(&two_rounds());

    assert_eq!(rounds[0].items[0], Item::Agent(String::from("  I read the diff, keeping   its spacing.")));
    assert_eq!(rounds[0].items[2], Item::Agent(String::from("1. src/a.rs:3: a finding")));
  }

  #[test]
  fn a_rounds_saga_lines_gather_into_its_result_without_prefix() {
    let rounds = rounds(&two_rounds());

    assert_eq!(rounds[0].result, vec![String::from("not yet: 1 finding open"), String::from("hint: fix it")]);
    assert_eq!(rounds[0].items.len(), 3);
  }

  #[test]
  fn a_later_rounds_repeated_head_line_and_the_blank_before_it_are_not_agent_text() {
    let rounds = rounds(&two_rounds());

    assert_eq!(rounds[1].items, vec![Item::Agent(String::from("Checking again."))]);
  }

  #[test]
  fn a_review_and_a_second_opinion_each_say_who_gave_them() {
    let said = |agent: &str, lines: &[&str]| {
      let started = format!("run: started 1 {} round 1", agent);
      let lines: Vec<String> = [&[started.as_str()], lines].concat().into_iter().map(String::from).collect();
      reviewed_by(&rounds(&lines)[0])
    };

    let named = ["reviewer", "second-opinion", "builder"].map(|agent| said(agent, &[r#"{"model": "one"}"#]));
    assert_eq!(named, [Some(String::from("by one")), Some(String::from("by one")), None]);
    assert_eq!(said("reviewer", &["Reading."]), Some(String::from("by an unknown reviewer")));
  }

  #[test]
  fn a_line_naming_a_model_is_the_agents_text_only_when_it_fails_its_schema() {
    let bad = [r#"{"model": ""}"#, r#"{"model": "  "}"#, r#"{"model": 5}"#, r#"{"model": "one", "extra": 1}"#, "model: one"];
    for agent in ["reviewer", "builder", "second-opinion"] {
      let started = format!("run: started 1000 {} round 1", agent);
      let lines: Vec<String> = [started.as_str(), r#"{"model": "one"}"#].into_iter().chain(bad).map(String::from).collect();

      let text: Vec<Item> = bad.iter().map(|line| Item::Agent(String::from(*line))).collect();
      assert_eq!(rounds(&lines)[0].items, text, "{}", agent);
    }
  }

  #[test]
  fn a_tokens_line_failing_its_schema_stays_the_agents_text() {
    let bad = [
      r#"{"tokens": {"new": "1", "cached": 2}}"#,
      r#"{"tokens": {"new": 1, "cached": 2}, "extra": 1}"#,
      r#"{"tokens": {"new": 1, "cached": 2, "extra": 1}}"#,
      r#"{"tokens": {"new": 1}}"#,
      r#"{"tokens": {"new": -1, "cached": 2}}"#,
      r#"{"tokens": {"new": null, "cached": 2}}"#,
      "tokens: 1 2",
    ];
    let lines: Vec<String> = ["run: started 1000"].into_iter().chain(bad).map(String::from).collect();

    let rounds = rounds(&lines);

    let text: Vec<Item> = bad.iter().map(|line| Item::Agent(String::from(*line))).collect();
    assert_eq!((rounds[0].tokens, rounds[0].items.clone()), (None, text));
  }

  #[test]
  fn an_agent_line_reading_like_the_head_within_a_round_is_kept() {
    let lines = ["run: started 1000", "reviewer step 4: Review the work"].map(String::from);

    let rounds = rounds(&lines);

    assert_eq!(rounds[0].items, vec![Item::Agent(String::from("reviewer step 4: Review the work"))]);
  }

  #[test]
  fn the_sidebar_names_the_agent_and_step_with_the_title_and_lines() {
    let run = parse(RUNNING).unwrap();

    assert_eq!((agent_title(&run), run.step), (String::from("Builder"), 3));
    assert_eq!(run.agent, "builder");
    assert_eq!(run.title, "Write the file");
    assert!(run.running);
    assert_eq!(run.lines, vec![String::from("first line"), String::from("second line")]);
  }

  #[test]
  fn a_run_that_ended_stays_readable_with_its_lines_and_no_spinner() {
    let run = parse(ENDED).unwrap();

    assert_eq!(run.step, 4);
    assert!(!run.running);
    assert_eq!(run.lines, vec![String::from("verdict <id>: approve")]);
  }

  #[test]
  fn a_check_s_terminal_color_codes_are_dropped_from_its_lines() {
    let output = "check step 4: Fix it\nended 1 2 check failed\ntool+ \u{1b}[31m-old\u{1b}(B\u{1b}[m\ntool+ \u{1b}[1;32m+new\u{1b}[0m\n";

    let run = parse(output).unwrap();

    assert_eq!(run.lines, vec![String::from("tool+ -old"), String::from("tool+ +new")]);
  }

  #[test]
  fn a_hyperlink_s_escape_is_dropped_and_its_text_kept() {
    let output = "check step 4: Fix it\nended 1 2 check failed\ntool+ \u{1b}]8;;https://a.test\u{1b}\\docs\u{1b}]8;;\u{7} end\n";

    let run = parse(output).unwrap();

    assert_eq!(run.lines, vec![String::from("tool+ docs end")]);
  }

  fn a_second_opinion_then_a_later_round() -> Vec<String> {
    [
      "run: started 1000 reviewer round 1",
      "run: ended 2000 rejected",
      "",
      "second-opinion step 5: Review",
      "run: started 2100 second-opinion round 1",
      "run: ended 3000 approved",
      "",
      "reviewer step 5: Review",
      "run: started 5000 reviewer round 2",
    ]
    .map(String::from)
    .to_vec()
  }

  #[test]
  fn a_round_is_headed_by_its_step_once_it_has_one() {
    let mut round = rounds(&a_second_opinion_then_a_later_round()).remove(0);
    assert_eq!(heading_step(&round), None);

    round.step = Some(5);

    assert_eq!(heading_step(&round), Some(String::from("step 5")));
  }

  #[test]
  fn a_run_of_the_same_round_joins_it_and_a_later_round_opens_its_own() {
    let rounds = rounds(&a_second_opinion_then_a_later_round());

    let parts: Vec<(usize, bool)> = rounds.iter().map(|round| (round.number, round.joined)).collect();

    assert_eq!(parts, vec![(1, false), (1, true), (2, false)]);
  }

  #[test]
  fn a_second_opinion_s_result_bar_says_so_and_a_reviewer_s_says_result() {
    let rounds = rounds(&a_second_opinion_then_a_later_round());

    assert_eq!((result_label(&rounds[0]), result_label(&rounds[1])), ("Result", "Asked again"));
  }

  #[test]
  fn a_reviewer_that_gave_no_verdict_reads_no_answer() {
    assert_eq!(outcome_word("no verdict"), "no answer");
    assert_eq!(outcome_word("check failed"), "not met yet");
    assert_eq!(outcome_word("rejected"), "rejected");
  }

  #[test]
  fn no_output_means_no_agent_has_run_yet() {
    assert_eq!(parse(""), None);
    assert!(NO_AGENT_YET.starts_with("No agent has run yet."), "{}", NO_AGENT_YET);
  }

  #[test]
  fn the_empty_state_wraps_centered_inside_the_sidebar() {
    let (_, sidebar) = columns(AGENT_SIDEBAR_MIN_WINDOW * 1.5);

    let width = empty_text_width(sidebar);

    assert!(width > 0.0 && width < sidebar, "{} in {}", width, sidebar);
    assert_eq!((sidebar - width) / 2.0, EMPTY_INSET);
  }

  #[test]
  fn the_empty_state_never_wraps_wider_than_a_tiny_sidebar() {
    assert_eq!(empty_text_width(EMPTY_INSET), 0.0);
  }

  #[test]
  fn the_top_bar_shows_how_long_a_running_agent_has_run() {
    let run = parse(RUNNING).unwrap();

    assert_eq!(top_bar_time(&run, 48, "just now"), "48s");
    assert_eq!(top_bar_time(&run, 134, "2m ago"), "2m 14s");
    assert_eq!(top_bar_time(&run, 3780, "1h ago"), "1h 3m");
  }

  #[test]
  fn the_top_bar_shows_when_an_ended_run_ended() {
    let run = parse(ENDED).unwrap();

    assert_eq!(top_bar_time(&run, 180, "3m ago"), "ended 3m ago");
  }

  #[test]
  fn a_running_runs_footer_says_its_lines_stream_in() {
    let running = parse(RUNNING).unwrap();

    assert_eq!(footer(&running), "Running. Lines stream in as the agent prints them.");
  }

  #[test]
  fn the_sidebar_takes_its_column_beside_the_whole_left_column() {
    let wide = AGENT_SIDEBAR_MIN_WINDOW * 2.0;

    let (left, sidebar) = columns(wide);

    assert_eq!(sidebar, sidebar_width(wide));
    assert_eq!(left + sidebar, wide);
  }

  #[test]
  fn a_narrow_window_gives_the_left_column_the_whole_width() {
    let narrow = AGENT_SIDEBAR_MIN_WINDOW - 1.0;

    assert_eq!(columns(narrow), (narrow, 0.0));
  }

  #[test]
  fn a_window_narrower_than_the_minimum_shows_no_sidebar() {
    let minimum = AGENT_SIDEBAR_MIN_WINDOW;

    assert!(!shown(minimum - 1.0));
    assert!(shown(minimum));
    assert_eq!(sidebar_width(minimum - 1.0), 0.0);
  }

  #[test]
  fn the_sidebar_takes_its_share_of_a_wide_window() {
    let wide = AGENT_SIDEBAR_MIN_WINDOW * 2.0;

    assert_eq!(sidebar_width(wide), wide * AGENT_SIDEBAR_WIDTH);
  }

  #[test]
  fn a_round_is_numbered_by_its_head_lines_round_field() {
    let lines = ["run: started 1000 reviewer round 3", "run: ended 2000 rejected"].map(String::from);

    let rounds = rounds(&lines);

    assert_eq!(rounds[0].number, 3);
  }

  #[test]
  fn a_follow_up_stays_in_its_round_by_its_round_field() {
    let lines = [
      "run: started 1000 reviewer round 2",
      "run: ended 2000 no verdict",
      "run: started 3000 reviewer round 2",
      "run: ended 4000 approved",
      "run: started 5000 check text round 2",
    ]
    .map(String::from);

    let rounds = rounds(&lines);

    assert!(rounds.iter().all(|round| round.number == 2), "{:?}", rounds.iter().map(|round| round.number).collect::<Vec<_>>());
  }

  #[test]
  fn an_older_log_that_names_its_reviewers_still_reads() {
    let lines = ["run: started 1000 reviewer 1 codex round 1 model gpt-5.5", "run: ended 2000 approved", "run: started 1000 reviewer review round 2 model m"].map(String::from);

    let rounds = rounds(&lines);

    assert_eq!(rounds.iter().map(|round| (round.number, result_label(round))).collect::<Vec<_>>(), vec![(1, "Result"), (2, "Result")]);
  }

  #[test]
  fn a_narrowing_window_closes_the_issues_before_the_run_log() {
    let narrow = AGENT_SIDEBAR_MIN_WINDOW + 100.;
    let wide = AGENT_SIDEBAR_MIN_WINDOW + 400.;

    assert_eq!(
      (issues_fit(narrow, 380., (true, true)), shown(narrow), issues_fit(wide, 380., (true, true)), issues_fit(narrow, 380., (true, false))),
      (false, true, true, true)
    );
  }
}

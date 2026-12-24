use crate::output::texts::{self, SKILL_LINE};
use crate::progression::types::Raised;
use saga_format::stream::Press;

const SHOWN_PASSES: usize = 10;

const SHOWN_LINES: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Guide {
  pub(crate) hint: String,
  pub(crate) next: Option<String>,
  pub(crate) named: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Block {
  pub(crate) first: String,
  pub(crate) started: Vec<String>,
  pub(crate) passes: Vec<String>,
  pub(crate) running: Option<String>,
  pub(crate) stop: Option<String>,
  pub(crate) output: Vec<String>,
  pub(crate) id: Option<String>,
  pub(crate) rejected: Option<String>,
  pub(crate) goal: Option<String>,
  pub(crate) check: Option<String>,
  pub(crate) findings: Vec<(usize, String)>,
  pub(crate) skipped: Option<String>,
  pub(crate) no_opinion: Option<String>,
  pub(crate) guide: Option<Guide>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BuildBrief {
  pub(crate) step: usize,
  pub(crate) saga: String,
  pub(crate) goal: String,
  pub(crate) chapter: Option<String>,
  pub(crate) check: String,
  pub(crate) decisions: Option<Vec<String>>,
  pub(crate) fixes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OpinionBrief {
  pub(crate) step: usize,
  pub(crate) saga: String,
  pub(crate) project: String,
  pub(crate) goal: String,
  pub(crate) claims: Vec<Raised>,
  pub(crate) id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReviewBrief {
  pub(crate) step: usize,
  pub(crate) saga: String,
  pub(crate) project: String,
  pub(crate) goal: String,
  pub(crate) changes: Vec<String>,
  pub(crate) template: Option<String>,
  pub(crate) settled: Vec<String>,
  pub(crate) id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Message {
  Block(Box<Block>),
  Line(String),
  BuildBrief(BuildBrief),
  ReviewBrief(ReviewBrief),
  OpinionBrief(OpinionBrief),
  Unquoted { id: String, missing: Vec<String> },
  FollowUp { id: String },
  Hint(Guide),
  Woke(Press),
  Rejected { step: Option<usize>, kind: String, reason: String },
  Sleeping,
  Said(Said),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Said {
  Begun(String),
  NotBegun(String),
  TookEdit(Vec<String>),
  KeptConfig,
  ReviewPrompt,
  ReviewUnset(String),
  Wrote(String),
}

impl Said {
  pub(crate) fn event(&self) -> String {
    match self {
      Said::TookEdit(changes) if !changes.is_empty() => format!("Took the edited saga: {}", changes.join("; ")),
      _ => String::from("Took the edited saga"),
    }
  }
}

fn acknowledged(said: &Said) -> String {
  match said {
    Said::Begun(saga) => format!("begun {}", saga),
    Said::NotBegun(saga) => format!("not begun {}", saga),
    Said::TookEdit(changes) => std::iter::once(String::from("took the edited saga")).chain(changes.iter().map(|change| format!("  {}", change))).collect::<Vec<_>>().join("\n"),
    Said::KeptConfig => String::from("kept the saga config"),
    Said::ReviewPrompt => String::from("agent review command (the reviewer a run hands each review step to, such as sh ~/.config/saga/scripts/review <agent>): "),
    Said::ReviewUnset(config) => format!("hint: set saga.hooks.review in {} or the global config before a run reaches a review", config),
    Said::Wrote(path) => format!("wrote {}", path),
  }
}

pub(crate) fn render(message: &Message) -> Vec<String> {
  match message {
    Message::Block(shown) => block(shown),
    Message::Line(line) => vec![line.clone()],
    Message::BuildBrief(brief) => build_brief(brief),
    Message::ReviewBrief(brief) => review_brief(brief),
    Message::OpinionBrief(brief) => opinion_brief(brief),
    Message::Unquoted { id, missing } => unquoted(id, missing),
    Message::Hint(guide) => guided(guide),
    Message::Woke(press) => vec![said(press)],
    Message::Rejected { step: Some(number), reason, .. } => vec![format!("the user rejected step {}: {}", number, reason)],
    Message::Rejected { step: None, kind, reason } => vec![format!("the user rejected the {} question: {}", kind, reason)],
    Message::Sleeping => vec![String::from("waiting for the user")],
    Message::Said(line) => vec![acknowledged(line)],
    Message::FollowUp { id } => vec![
      String::from("Your reply did not end with a JSON line saga could read, so resend your review."),
      verdict_instruction(id),
      format!("unlock id: {}", id),
    ],
  }
}

pub(crate) fn print(message: &Message) {
  for line in render(message) {
    crate::output::print::write(format_args!("{}\n", line));
  }
}

pub(crate) fn wake(message: &Message) {
  for line in render(message) {
    crate::output::print::write_wake(format_args!("{}\n", line));
  }
}

pub(crate) fn prompt(message: &Message) -> String {
  render(message).join("\n")
}

pub(crate) fn text(message: &Message) -> String {
  format!("{}\n", render(message).join("\n"))
}

fn said(press: &Press) -> String {
  let pressed = format!("the user pressed {} on the {} request of {}: {}", press.answer, press.kind, press.tool, press.title);
  match press.outcome.as_str() {
    "acted" => pressed,
    "stale" => format!("{}, which was stale", pressed),
    "dismissed" => format!("{}, which was dismissed", pressed),
    failed => format!("{}, which {}", pressed, failed),
  }
}

fn guided(guide: &Guide) -> Vec<String> {
  let mut lines = vec![String::new(), format!("hint: {}", guide.hint), String::from(SKILL_LINE)];
  lines.extend(guide.next.iter().map(|next| format!("next: {}", next)));
  match &guide.named {
    Some(name) => lines.iter().map(|line| texts::with_saga(line, name)).collect(),
    None => lines,
  }
}

fn block(shown: &Block) -> Vec<String> {
  let mut lines = vec![shown.first.clone()];
  lines.extend(shown.started.iter().cloned());
  if !shown.passes.is_empty() {
    lines.push(String::from("since your last answer:"));
    lines.extend(shown.passes.iter().take(SHOWN_PASSES).map(|pass| format!("  {}", pass)));
    if shown.passes.len() > SHOWN_PASSES {
      lines.push(format!("  and {} more", shown.passes.len() - SHOWN_PASSES));
    }
  }
  lines.extend(shown.running.iter().map(|gate| format!("running: {}", gate)));
  lines.extend(shown.stop.iter().map(|stop| format!("stop: {}", stop)));
  if !shown.output.is_empty() {
    lines.extend(shown.output[shown.output.len().saturating_sub(SHOWN_LINES)..].iter().map(|line| format!("  {}", line)));
    lines.push(String::from("  (full output in the agent log and the window's sidebar)"));
  }
  lines.extend(shown.id.iter().map(|id| format!("id: {}", id)));
  lines.extend(shown.rejected.iter().map(|reason| format!("rejected: {}", reason)));
  lines.extend(shown.goal.iter().map(|goal| format!("goal: {}", goal)));
  lines.extend(shown.check.iter().map(|check| format!("check: {}", check)));
  lines.extend(shown.findings.iter().map(|(number, finding)| format!("finding: {}. {}", number, finding)));
  lines.extend(shown.skipped.iter().map(|skipped| format!("skipped: {}, kept in the agent log", skipped)));
  lines.extend(shown.no_opinion.iter().map(|why| format!("second opinion failed: {}", why)));
  lines.extend(shown.guide.iter().flat_map(guided));
  lines
}

fn build_brief(brief: &BuildBrief) -> Vec<String> {
  let mut lines = vec![format!("Build step {} of the saga {}: {}", brief.step, brief.saga, brief.goal)];
  lines.extend(brief.chapter.iter().map(|label| format!("Its chapter: {}", label)));
  lines.push(format!("It passes once this check holds: {}", brief.check));
  if let Some(decisions) = &brief.decisions {
    lines.push(String::from("Settled decisions the work follows:"));
    lines.extend(decisions.iter().cloned());
  }
  if !brief.fixes.is_empty() {
    lines.push(String::from("Findings to fix:"));
    lines.extend(brief.fixes.iter().cloned());
  }
  lines
}

const HOLDS: &str = "Each finding holds five parts: rule, what the lines break, a rule of the project, the step's goal, or what the code must do; at, the path:line; lines, the lines it rests on, copied from that file as they stand; problem, what is wrong with them; and level.";

const LEVELS: &str = "The level says how sure you are, not how much it matters: certain when the quoted lines alone show it, likely when it follows from them and something else you read or worked out, doubtful when you could not confirm it. A finding about something missing quotes the lines where it belongs and is likely at most.";

fn unquoted(id: &str, missing: &[String]) -> Vec<String> {
  let opening = "Your reply did not quote lines saga could find, so resend your whole review with these copied exactly as they stand in the file, or without a finding that was wrong.";
  let mut lines = vec![String::from(opening)];
  lines.extend(missing.iter().map(|finding| format!("not found: {}", finding)));
  lines.extend([verdict_instruction(id), format!("unlock id: {}", id)]);
  lines
}

fn opinion_brief(brief: &OpinionBrief) -> Vec<String> {
  let claims = if brief.claims.len() == 1 { String::from("1 claim") } else { format!("{} claims", brief.claims.len()) };
  let mut lines = vec![
    format!("Judge {} about step {} of the saga {} in {}: {}", claims, brief.step, brief.saga, brief.project, brief.goal),
    String::from("Each claim may be wrong. Read the file it names and whatever else it rests on, test it there, and change nothing."),
  ];
  for (index, claim) in brief.claims.iter().enumerate() {
    lines.extend([format!("claim {}", index + 1), format!("rule: {}", claim.rule), format!("at: {}", claim.at), String::from("lines:")]);
    lines.extend(claim.lines.lines().map(|line| format!("  {}", line)));
    lines.push(format!("problem: {}", claim.problem));
  }
  lines.push(format!(
    "End your reply with one JSON line and nothing after it, judging every claim by its number: {{\"id\": \"{}\", \"judged\": [{{\"finding\": 1, \"stands\": true}}, {{\"finding\": 2, \"stands\": false, \"reason\": \"...\"}}]}}, with a reason for each that does not stand.",
    brief.id
  ));
  lines.push(format!("unlock id: {}", brief.id));
  lines
}

fn review_brief(brief: &ReviewBrief) -> Vec<String> {
  let mut lines = vec![
    format!("Review step {} of the saga {} in {}: {}", brief.step, brief.saga, brief.project, brief.goal),
    where_to_look(&brief.changes),
    String::from(HOLDS),
    String::from(LEVELS),
  ];
  if let Some(template) = &brief.template {
    let values = [("goal", brief.goal.clone()), ("project", brief.project.clone()), ("saga", brief.saga.clone()), ("step", brief.step.to_string())];
    lines.push(fill(template, &values));
  }
  lines.extend(brief.settled.iter().cloned());
  lines.push(verdict_instruction(&brief.id));
  lines.push(format!("unlock id: {}", brief.id));
  lines
}

fn where_to_look(changes: &[String]) -> String {
  match changes {
    [] => String::from("Find what this step changed in the working tree yourself, read it and run what you need, proving each finding against the code."),
    files => format!(
      "Read what changed in {}: edits and new files not committed, then commits not pushed. Judge only this step's, read what else you need, and prove each finding against the code.",
      files.join(", ")
    ),
  }
}

fn fill(template: &str, values: &[(&str, String)]) -> String {
  let mut filled = String::new();
  let mut rest = template;
  while let Some(open) = rest.find('{') {
    filled.push_str(&rest[..open]);
    let after = &rest[open..];
    let named = values.iter().find(|(name, _)| after.starts_with(&format!("{{{}}}", name)));
    let Some((name, value)) = named else {
      filled.push('{');
      rest = &after[1..];
      continue;
    };
    filled.push_str(value);
    rest = &after[name.len() + 2..];
  }
  filled.push_str(rest);
  filled
}

pub(crate) fn verdict_instruction(id: &str) -> String {
  format!(
    "End your reply with one JSON line and nothing after it: {{\"verdict\": \"approve\", \"id\": \"{id}\"}} when nothing is wrong, {{\"verdict\": \"reject\", \"id\": \"{id}\", \"findings\": [{{\"rule\": \"...\", \"at\": \"path:line\", \"lines\": \"...\", \"problem\": \"...\", \"level\": \"certain, likely or doubtful\"}}]}} with one object for each finding, or {{\"verdict\": \"escalate\", \"id\": \"{id}\", \"reason\": \"...\"}} with the reason only the user can decide.",
    id = id
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  const SKILL: &str = "skill: read saga's SKILL.md before acting on this output";

  fn guide(hint: &str, next: Option<&str>) -> Guide {
    Guide {
      hint: String::from(hint),
      next: next.map(String::from),
      named: None,
    }
  }

  fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|line| String::from(*line)).collect()
  }

  #[test]
  fn a_block_renders_each_part_it_holds_in_order() {
    let shown = Block {
      first: String::from("Search: stopped at step 7 of 12, for the agent"),
      passes: vec![String::from("passed 6. Write it")],
      stop: Some(String::from("check failed: exit 101")),
      output: vec![String::from("test failed")],
      goal: Some(String::from("Implement search")),
      check: Some(String::from("command `scripts/check test` must pass")),
      findings: vec![(2, String::from("src/a.rs:1: wrong"))],
      guide: Some(guide("saga runs this check again when you go", Some("fix what failed, then run saga go"))),
      ..Block::default()
    };

    assert_eq!(
      render(&Message::Block(Box::new(shown))),
      lines(&[
        "Search: stopped at step 7 of 12, for the agent",
        "since your last answer:",
        "  passed 6. Write it",
        "stop: check failed: exit 101",
        "  test failed",
        "  (full output in the agent log and the window's sidebar)",
        "goal: Implement search",
        "check: command `scripts/check test` must pass",
        "finding: 2. src/a.rs:1: wrong",
        "",
        "hint: saga runs this check again when you go",
        SKILL,
        "next: fix what failed, then run saga go",
      ])
    );
  }

  #[test]
  fn a_question_shows_its_id_then_its_refusal() {
    let shown = Block {
      first: String::from("Search: stopped at step 7 of 12, for the user"),
      stop: Some(String::from("begin: Search")),
      id: Some(String::from("4f1c")),
      rejected: Some(String::from("keep it")),
      ..Block::default()
    };

    assert_eq!(render(&Message::Block(Box::new(shown)))[1..], lines(&["stop: begin: Search", "id: 4f1c", "rejected: keep it"])[..]);
  }

  #[test]
  fn a_long_run_lists_ten_passes_and_a_long_failure_its_last_forty_lines() {
    let shown = Block {
      passes: (1..=12).map(|step| format!("passed {}. Step", step)).collect(),
      output: (1..=45).map(|line| format!("line {}", line)).collect(),
      ..Block::default()
    };

    let rendered = render(&Message::Block(Box::new(shown)));

    assert_eq!(rendered[11..14], lines(&["  passed 10. Step", "  and 2 more", "  line 6"])[..]);
    assert_eq!(rendered[52], "  line 45");
  }

  #[test]
  fn a_guide_names_the_saga_in_its_commands_when_several_are_started() {
    let mut named = guide("saga go runs every gate; saga goes on", Some("fix what failed, then run saga go"));
    named.named = Some(String::from("work"));

    assert_eq!(
      render(&Message::Hint(named)),
      lines(&["", "hint: saga go --saga work runs every gate; saga goes on", SKILL, "next: fix what failed, then run saga go --saga work"])
    );
    let mut given = guide("saga go --saga work takes it up again", None);
    given.named = Some(String::from("work"));
    assert_eq!(render(&Message::Hint(given))[1], "hint: saga go --saga work takes it up again");
  }

  #[test]
  fn a_refusal_that_wakes_the_agent_names_the_step_or_the_question() {
    let rejected = |step| Message::Rejected {
      step,
      kind: String::from("begin"),
      reason: String::from("split it"),
    };

    assert_eq!(render(&rejected(Some(9))), lines(&["the user rejected step 9: split it"]));
    assert_eq!(render(&rejected(None)), lines(&["the user rejected the begin question: split it"]));
  }

  #[test]
  fn a_build_brief_holds_its_chapter_check_decisions_and_findings() {
    let message = Message::BuildBrief(BuildBrief {
      step: 7,
      saga: String::from("Search"),
      goal: String::from("Implement search"),
      chapter: Some(String::from("search")),
      check: String::from("command `scripts/check test` must pass"),
      decisions: Some(vec![String::from("- Searches match labels")]),
      fixes: vec![String::from("1. src/search.rs:41: empty query")],
    });

    assert_eq!(
      render(&message),
      lines(&[
        "Build step 7 of the saga Search: Implement search",
        "Its chapter: search",
        "It passes once this check holds: command `scripts/check test` must pass",
        "Settled decisions the work follows:",
        "- Searches match labels",
        "Findings to fix:",
        "1. src/search.rs:41: empty query",
      ])
    );
  }

  #[test]
  fn a_review_brief_opens_with_the_step_and_ends_with_the_verdict_and_id() {
    let message = Message::ReviewBrief(ReviewBrief {
      step: 6,
      saga: String::from("Search"),
      project: String::from("/p"),
      goal: String::from("Review the tests"),
      changes: Vec::new(),
      template: Some(String::from("Read the tests of step {step}.")),
      settled: vec![String::from("Decisions:"), String::from("- Searches match labels")],
      id: String::from("abc"),
    });

    let rendered = render(&message);

    assert_eq!(
      rendered[..7],
      lines(&[
        "Review step 6 of the saga Search in /p: Review the tests",
        "Find what this step changed in the working tree yourself, read it and run what you need, proving each finding against the code.",
        HOLDS,
        LEVELS,
        "Read the tests of step 6.",
        "Decisions:",
        "- Searches match labels",
      ])[..]
    );
    assert!(rendered[7].starts_with("End your reply with one JSON line and nothing after it: {\"verdict\": \"approve\", \"id\": \"abc\"}"));
    assert_eq!(rendered[8], "unlock id: abc");
  }

  #[test]
  fn a_review_brief_names_each_file_of_changes() {
    let line = where_to_look(&[String::from("a.diff"), String::from("b.diff")]);

    assert!(line.starts_with("Read what changed in a.diff, b.diff: "), "{}", line);
  }

  #[test]
  fn a_review_brief_keeps_a_brace_it_does_not_name() {
    let message = Message::ReviewBrief(ReviewBrief {
      step: 2,
      saga: String::from("Search"),
      project: String::from("/p"),
      goal: String::from("Review"),
      changes: Vec::new(),
      template: Some(String::from("Check {a} in {saga}.")),
      settled: Vec::new(),
      id: String::from("abc"),
    });

    assert_eq!(render(&message)[4], "Check {a} in Search.");
  }

  #[test]
  fn a_session_driver_names_the_press_that_woke_it_and_when_it_sleeps() {
    let press = |outcome: &str| Press {
      millis: 1,
      tool: String::from("saga"),
      id: String::from("r1"),
      kind: String::from("sign-off"),
      title: String::from("search: step 6. Review the tests"),
      answer: String::from("accept"),
      outcome: String::from(outcome),
    };
    let pressed = "the user pressed accept on the sign-off request of saga: search: step 6. Review the tests";

    assert_eq!(render(&Message::Woke(press("acted"))), lines(&[pressed]));
    assert_eq!(render(&Message::Woke(press("stale"))), lines(&[&format!("{}, which was stale", pressed)]));
    assert_eq!(render(&Message::Woke(press("dismissed"))), lines(&[&format!("{}, which was dismissed", pressed)]));
    assert_eq!(render(&Message::Woke(press("failed: exit 2"))), lines(&[&format!("{}, which failed: exit 2", pressed)]));
    assert_eq!(render(&Message::Sleeping), lines(&["waiting for the user"]));
  }

  #[test]
  fn a_follow_up_asks_for_the_review_again_with_its_id() {
    let rendered = render(&Message::FollowUp { id: String::from("abc") });

    assert_eq!(rendered[0], "Your reply did not end with a JSON line saga could read, so resend your review.");
    assert_eq!(rendered[2], "unlock id: abc");
  }

  #[test]
  fn each_command_acknowledgement_renders_its_line() {
    let cases = [
      (Said::Begun(String::from("work")), vec!["begun work"]),
      (Said::NotBegun(String::from("work")), vec!["not begun work"]),
      (Said::KeptConfig, vec!["kept the saga config"]),
      (
        Said::ReviewUnset(String::from(".saga/config.toml")),
        vec!["hint: set saga.hooks.review in .saga/config.toml or the global config before a run reaches a review"],
      ),
      (Said::Wrote(String::from(".saga/config.toml")), vec!["wrote .saga/config.toml"]),
      (Said::TookEdit(Vec::new()), vec!["took the edited saga"]),
    ];
    for (said, expected) in cases {
      assert_eq!(render(&Message::Said(said)), lines(&expected));
    }
  }

  #[test]
  fn the_review_prompt_ends_without_a_newline_for_the_answer() {
    assert_eq!(
      prompt(&Message::Said(Said::ReviewPrompt)),
      "agent review command (the reviewer a run hands each review step to, such as sh ~/.config/saga/scripts/review <agent>): "
    );
  }
}

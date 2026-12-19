use crate::output::texts::{self, SKILL_LINE};
use saga_format::stream::Press;

const SHOWN_PASSES: usize = 10;

const SHOWN_LINES: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Guide {
  pub(crate) hint: String,
  pub(crate) next: Option<String>,
  pub(crate) named: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StepBlock {
  pub(crate) saga: String,
  pub(crate) step: usize,
  pub(crate) total: usize,
  pub(crate) fix: Option<(usize, usize)>,
  pub(crate) running: Option<String>,
  pub(crate) round: Option<usize>,
  pub(crate) goal: String,
  pub(crate) check: String,
  pub(crate) findings: Vec<String>,
  pub(crate) guide: Option<Guide>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeldBlock {
  pub(crate) saga: String,
  pub(crate) held: Vec<(usize, String, String)>,
  pub(crate) blocked: Vec<(usize, String, String)>,
  pub(crate) guide: Guide,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Reason {
  Failed(String),
  Rejected { round: usize, findings: Vec<(usize, String)> },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StopBlock {
  pub(crate) saga: String,
  pub(crate) step: usize,
  pub(crate) total: usize,
  pub(crate) fix: Option<(usize, usize)>,
  pub(crate) passes: Vec<String>,
  pub(crate) reason: Reason,
  pub(crate) guide: Guide,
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
pub(crate) struct ReviewBrief {
  pub(crate) step: usize,
  pub(crate) saga: String,
  pub(crate) project: String,
  pub(crate) goal: String,
  pub(crate) template: Option<String>,
  pub(crate) settled: Vec<String>,
  pub(crate) id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Message {
  Step(StepBlock),
  Held(HeldBlock),
  Waiting { saga: String, guide: Guide },
  Complete { saga: Option<String>, guide: Option<Guide> },
  Stopped(StopBlock),
  Passed(String),
  Refused { reason: String, guide: Guide },
  BuildBrief(BuildBrief),
  ReviewBrief(ReviewBrief),
  FollowUp { id: String },
  Hint(Guide),
  Woke(Press),
  Sleeping,
  Said(Said),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Said {
  Resolved(usize),
  Declined(usize),
  Held(String),
  DropAfterRun(String),
  Begun(String),
  NotBegun(String),
  KeptRefusal,
  Started {
    saga: String,
    state: String,
    window: String,
    configs: Vec<String>,
    found: Vec<String>,
  },
  KeptConfig,
  ReviewPrompt,
  ReviewUnset(String),
  Wrote(String),
  DropRequested(String),
  ChapterDropRequested {
    chapters: Vec<usize>,
    reason: String,
  },
  NothingToAccept,
  Broken(String),
  Entry {
    word: String,
    number: usize,
    goal: String,
  },
  AcceptedConfig,
  ChangedConfig {
    key: String,
    was: String,
    now: String,
  },
  Updated(String),
}

fn acknowledged(said: &Said) -> Vec<String> {
  match said {
    Said::Resolved(k) => vec![format!("resolved finding {}", k)],
    Said::Declined(k) => vec![format!("declined finding {}", k)],
    Said::Held(line) | Said::Updated(line) => vec![line.clone()],
    Said::DropAfterRun(saga) => vec![format!("the drop of {} takes effect once the running check or review finishes", saga)],
    Said::Begun(saga) => vec![format!("begun {}", saga)],
    Said::NotBegun(saga) => vec![format!("not begun {}", saga)],
    Said::KeptRefusal => vec![String::from("kept the refusal")],
    Said::Started { saga, state, window, configs, found } => {
      let head = [format!("{}: waits for the user to begin it", saga), format!("state: {}", state), format!("window: saga window {}", window)];
      head
        .into_iter()
        .chain(configs.iter().map(|path| format!("config: {}", path)))
        .chain(found.iter().map(|path| format!("found: {}", path)))
        .collect()
    }
    Said::KeptConfig => vec![String::from("kept the saga config")],
    Said::ReviewPrompt => vec![String::from(
      "agent review command (the reviewer a run hands each review step to, a project or global script such as the saga-library repository's scripts/review): ",
    )],
    Said::ReviewUnset(config) => vec![format!("hint: set saga.hooks.review in {} or the global config before a run reaches a review", config)],
    Said::Wrote(path) => vec![format!("wrote {}", path)],
    Said::DropRequested(reason) => vec![format!("drop requested: {}", reason)],
    Said::ChapterDropRequested { chapters, reason } => {
      vec![format!("chapter drop requested: {}: {}", chapters.iter().map(usize::to_string).collect::<Vec<_>>().join(", "), reason)]
    }
    Said::NothingToAccept => vec![String::from("nothing to accept")],
    Said::Broken(saga) => vec![format!("broken {}: drop and start again", saga)],
    Said::Entry { word, number, goal } => vec![format!("{} {}. {}", word, number, goal)],
    Said::AcceptedConfig => vec![String::from("accepted config")],
    Said::ChangedConfig { key, was, now } => vec![format!("changed config: {}", key), format!("was: {}", was), format!("now: {}", now)],
  }
}

pub(crate) fn render(message: &Message) -> Vec<String> {
  match message {
    Message::Step(block) => step(block),
    Message::Held(block) => held(block),
    Message::Waiting { saga, guide } => [vec![format!("{}: waits for the user to begin it", saga)], guided(guide)].concat(),
    Message::Complete { saga: None, .. } => vec![String::from("complete")],
    Message::Complete { saga: Some(saga), guide } => [vec![format!("{}: complete", saga)], guide.as_ref().map(guided).unwrap_or_default()].concat(),
    Message::Stopped(block) => stopped(block),
    Message::Passed(line) => vec![line.clone()],
    Message::Refused { reason, guide } => [vec![reason.clone()], guided(guide)].concat(),
    Message::BuildBrief(brief) => build_brief(brief),
    Message::ReviewBrief(brief) => review_brief(brief),
    Message::Hint(guide) => guided(guide),
    Message::Woke(press) => vec![said(press)],
    Message::Sleeping => vec![String::from("waiting for the user")],
    Message::Said(line) => acknowledged(line),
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

fn place(saga: &str, step: usize, total: usize, fix: Option<(usize, usize)>) -> String {
  let fixing = fix.map_or_else(String::new, |(index, count)| format!(", fix {} of {}", index, count));
  format!("{}: step {} of {}{}", saga, step, total, fixing)
}

fn step(block: &StepBlock) -> Vec<String> {
  let mut lines = vec![place(&block.saga, block.step, block.total, block.fix)];
  lines.extend(block.running.iter().map(|gate| format!("running: {}", gate)));
  lines.extend(block.round.iter().map(|round| format!("round: {}", round)));
  lines.push(format!("goal: {}", block.goal));
  lines.push(format!("check: {}", block.check));
  lines.extend(block.findings.iter().map(|finding| format!("finding: {}", finding)));
  lines.extend(block.guide.iter().flat_map(guided));
  lines
}

fn held(block: &HeldBlock) -> Vec<String> {
  let mut lines = vec![format!("{}: held", block.saga)];
  lines.extend(block.held.iter().map(|(step, goal, reason)| format!("held: {}. {} ({})", step, goal, reason)));
  lines.extend(block.blocked.iter().map(|(step, goal, needs)| format!("blocked: {}. {}{}", step, goal, needs)));
  lines.extend(guided(&block.guide));
  lines
}

fn stopped(block: &StopBlock) -> Vec<String> {
  let mut lines = vec![place(&block.saga, block.step, block.total, block.fix).replacen(": step ", ": stopped at step ", 1)];
  if !block.passes.is_empty() {
    lines.push(String::from("since your last answer:"));
    lines.extend(block.passes.iter().take(SHOWN_PASSES).map(|pass| format!("  {}", pass)));
    if block.passes.len() > SHOWN_PASSES {
      lines.push(format!("  and {} more", block.passes.len() - SHOWN_PASSES));
    }
  }
  match &block.reason {
    Reason::Failed(why) => {
      let failure: Vec<&str> = why.lines().collect();
      lines.push(format!("stop: check failed: {}", failure.first().copied().unwrap_or_default()));
      let rest = &failure[failure.len().min(1)..];
      lines.extend(rest[rest.len().saturating_sub(SHOWN_LINES)..].iter().map(|line| String::from(*line)));
    }
    Reason::Rejected { round, findings } => {
      lines.push(format!("stop: review rejected (round {})", round));
      lines.extend(findings.iter().map(|(number, finding)| format!("  {}. {}", number, finding)));
    }
  }
  lines.extend(guided(&block.guide));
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

fn review_brief(brief: &ReviewBrief) -> Vec<String> {
  let mut lines = vec![
    format!("Review step {} of the saga {} in {}: {}", brief.step, brief.saga, brief.project, brief.goal),
    String::from("Find what this step changed in the working tree yourself, read it and run what you need, proving each finding against the code."),
    String::from("Number each finding and open it with the path:line it concerns."),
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
    "End your reply with one JSON line and nothing after it: {{\"verdict\": \"approve\", \"id\": \"{id}\"}} when nothing is wrong, {{\"verdict\": \"reject\", \"id\": \"{id}\", \"findings\": [\"path:line: ...\"]}} with each finding one string, or {{\"verdict\": \"escalate\", \"id\": \"{id}\", \"reason\": \"...\"}} with the reason only the user can decide.",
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
  fn a_step_block_renders_its_place_goal_check_findings_and_guide() {
    let message = Message::Step(StepBlock {
      saga: String::from("Search"),
      step: 6,
      total: 12,
      fix: None,
      running: None,
      round: Some(2),
      goal: String::from("Review the tests"),
      check: String::from("an approving unlock from its opener"),
      findings: vec![String::from("1. src/search.rs:41: the empty query returns every step (open)")],
      guide: Some(guide(
        "each finding is a subtask; fix it, then mark it with saga resolve <k>, and closing the last one starts the next review",
        Some("fix each open finding, then run saga resolve <k> for it"),
      )),
    });

    assert_eq!(
      render(&message),
      lines(&[
        "Search: step 6 of 12",
        "round: 2",
        "goal: Review the tests",
        "check: an approving unlock from its opener",
        "finding: 1. src/search.rs:41: the empty query returns every step (open)",
        "",
        "hint: each finding is a subtask; fix it, then mark it with saga resolve <k>, and closing the last one starts the next review",
        SKILL,
        "next: fix each open finding, then run saga resolve <k> for it",
      ])
    );
  }

  #[test]
  fn a_step_block_names_its_fix_and_running_gate() {
    let message = Message::Step(StepBlock {
      saga: String::from("Search"),
      step: 7,
      total: 12,
      fix: Some((1, 2)),
      running: Some(String::from("check")),
      round: None,
      goal: String::from("Prove each finding"),
      check: String::from("command `scripts/check test` must pass"),
      findings: Vec::new(),
      guide: Some(guide(
        "saga runs this check itself when you stop, so the step passes only once its check holds: command `scripts/check test` must pass",
        Some("work toward the goal, then stop"),
      )),
    });

    assert_eq!(render(&message)[..3], lines(&["Search: step 7 of 12, fix 1 of 2", "running: check", "goal: Prove each finding"])[..]);
  }

  #[test]
  fn a_guide_names_the_saga_in_its_commands_when_several_are_started() {
    let mut named = guide("fix it, then mark it with saga resolve <k>", Some("fix what failed, then run saga retry"));
    named.named = Some(String::from("work"));
    let message = Message::Waiting { saga: String::from("Work"), guide: named };

    assert_eq!(
      render(&message),
      lines(&[
        "Work: waits for the user to begin it",
        "",
        "hint: fix it, then mark it with saga resolve --saga work <k>",
        SKILL,
        "next: fix what failed, then run saga retry --saga work",
      ])
    );
  }

  #[test]
  fn a_waiting_saga_renders_the_begin_line_and_its_guide() {
    let message = Message::Waiting {
      saga: String::from("Search"),
      guide: guide("the user begins it with the window's Begin, which holds the only key", Some("tell the user the saga waits for them to begin it, then stop")),
    };

    assert_eq!(
      render(&message),
      lines(&[
        "Search: waits for the user to begin it",
        "",
        "hint: the user begins it with the window's Begin, which holds the only key",
        SKILL,
        "next: tell the user the saga waits for them to begin it, then stop",
      ])
    );
  }

  #[test]
  fn a_held_block_lists_each_held_and_blocked_step() {
    let message = Message::Held(HeldBlock {
      saga: String::from("Search"),
      held: vec![(6, String::from("Review the tests"), String::from("by user"))],
      blocked: vec![(9, String::from("Write the docs"), String::from(" (needs 6)"))],
      guide: guide(
        "held steps wait on the user's sign-off, given with the window's buttons, which hold the only key",
        Some("tell the user these steps wait on them, then stop"),
      ),
    });

    assert_eq!(
      render(&message),
      lines(&[
        "Search: held",
        "held: 6. Review the tests (by user)",
        "blocked: 9. Write the docs (needs 6)",
        "",
        "hint: held steps wait on the user's sign-off, given with the window's buttons, which hold the only key",
        SKILL,
        "next: tell the user these steps wait on them, then stop",
      ])
    );
  }

  #[test]
  fn complete_alone_is_one_line_and_after_passes_carries_its_hint() {
    assert_eq!(render(&Message::Complete { saga: None, guide: None }), lines(&["complete"]));
    let hint = "the saga is complete; saga list shows every started saga and saga drop <name> clears a finished one";
    assert_eq!(
      render(&Message::Complete {
        saga: Some(String::from("Search")),
        guide: Some(guide(hint, None))
      }),
      lines(&["Search: complete", "", &format!("hint: {}", hint), SKILL])
    );
  }

  #[test]
  fn a_failed_stop_shows_its_passes_and_the_first_and_last_lines_of_the_failure() {
    let mut why = vec![String::from("exit 101")];
    why.extend((1..=45).map(|line| format!("line {}", line)));
    let message = Message::Stopped(StopBlock {
      saga: String::from("Search"),
      step: 7,
      total: 12,
      fix: None,
      passes: (1..=12).map(|step| format!("passed step {}", step)).collect(),
      reason: Reason::Failed(why.join("\n")),
      guide: guide("saga runs this check itself when you stop", Some("fix what failed, then run saga retry")),
    });

    let rendered = render(&message);

    assert_eq!(rendered[..3], lines(&["Search: stopped at step 7 of 12", "since your last answer:", "  passed step 1"])[..]);
    assert_eq!(rendered[11..14], lines(&["  passed step 10", "  and 2 more", "stop: check failed: exit 101"])[..]);
    assert_eq!(rendered[14], "line 6");
    assert_eq!(rendered[53], "line 45");
    assert_eq!(rendered[54..], lines(&["", "hint: saga runs this check itself when you stop", SKILL, "next: fix what failed, then run saga retry"])[..]);
  }

  #[test]
  fn a_rejected_stop_lists_its_round_and_open_findings() {
    let message = Message::Stopped(StopBlock {
      saga: String::from("Search"),
      step: 6,
      total: 12,
      fix: Some((2, 3)),
      passes: Vec::new(),
      reason: Reason::Rejected {
        round: 1,
        findings: vec![(2, String::from("src/search.rs:41: the empty query returns every step"))],
      },
      guide: guide("each finding is a subtask", Some("fix each open finding, then run saga resolve <k> for it")),
    });

    assert_eq!(
      render(&message)[..3],
      lines(&["Search: stopped at step 6 of 12, fix 2 of 3", "stop: review rejected (round 1)", "  2. src/search.rs:41: the empty query returns every step"])[..]
    );
  }

  #[test]
  fn a_pass_and_a_refusal_render_as_their_lines() {
    assert_eq!(render(&Message::Passed(String::from("passed step 4"))), lines(&["passed step 4"]));
    let refused = Message::Refused {
      reason: String::from("saga: the saga config changed"),
      guide: guide("run saga status to see every started saga and its steps", None),
    };
    assert_eq!(render(&refused), lines(&["saga: the saga config changed", "", "hint: run saga status to see every started saga and its steps", SKILL]));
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
      template: Some(String::from("Read the tests of step {step}.")),
      settled: vec![String::from("Decisions:"), String::from("- Searches match labels")],
      id: String::from("abc"),
    });

    let rendered = render(&message);

    assert_eq!(
      rendered[..6],
      lines(&[
        "Review step 6 of the saga Search in /p: Review the tests",
        "Find what this step changed in the working tree yourself, read it and run what you need, proving each finding against the code.",
        "Number each finding and open it with the path:line it concerns.",
        "Read the tests of step 6.",
        "Decisions:",
        "- Searches match labels",
      ])[..]
    );
    assert!(rendered[6].starts_with("End your reply with one JSON line and nothing after it: {\"verdict\": \"approve\", \"id\": \"abc\"}"));
    assert_eq!(rendered[7], "unlock id: abc");
  }

  #[test]
  fn a_review_brief_keeps_a_brace_it_does_not_name() {
    let message = Message::ReviewBrief(ReviewBrief {
      step: 2,
      saga: String::from("Search"),
      project: String::from("/p"),
      goal: String::from("Review"),
      template: Some(String::from("Check {a} in {saga}.")),
      settled: Vec::new(),
      id: String::from("abc"),
    });

    assert_eq!(render(&message)[3], "Check {a} in Search.");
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
      (Said::Resolved(2), vec!["resolved finding 2"]),
      (Said::Declined(3), vec!["declined finding 3"]),
      (Said::Held(String::from("held step 4: by user")), vec!["held step 4: by user"]),
      (Said::DropAfterRun(String::from("work")), vec!["the drop of work takes effect once the running check or review finishes"]),
      (Said::Begun(String::from("work")), vec!["begun work"]),
      (Said::NotBegun(String::from("work")), vec!["not begun work"]),
      (Said::KeptRefusal, vec!["kept the refusal"]),
      (Said::KeptConfig, vec!["kept the saga config"]),
      (
        Said::ReviewUnset(String::from(".saga/config.toml")),
        vec!["hint: set saga.hooks.review in .saga/config.toml or the global config before a run reaches a review"],
      ),
      (Said::Wrote(String::from(".saga/config.toml")), vec!["wrote .saga/config.toml"]),
      (Said::DropRequested(String::from("done")), vec!["drop requested: done"]),
      (
        Said::ChapterDropRequested {
          chapters: vec![2, 5],
          reason: String::from("moot"),
        },
        vec!["chapter drop requested: 2, 5: moot"],
      ),
      (Said::NothingToAccept, vec!["nothing to accept"]),
      (Said::Broken(String::from("work")), vec!["broken work: drop and start again"]),
      (
        Said::Entry {
          word: String::from("accepted"),
          number: 7,
          goal: String::from("Write it"),
        },
        vec!["accepted 7. Write it"],
      ),
      (Said::AcceptedConfig, vec!["accepted config"]),
      (
        Said::ChangedConfig {
          key: String::from("saga.hooks.review"),
          was: String::from("sh a"),
          now: String::from("sh b"),
        },
        vec!["changed config: saga.hooks.review", "was: sh a", "now: sh b"],
      ),
      (Said::Updated(String::from("updated saga v0.1.1 to v0.1.2")), vec!["updated saga v0.1.1 to v0.1.2"]),
    ];
    for (said, expected) in cases {
      assert_eq!(render(&Message::Said(said)), lines(&expected));
    }
  }

  #[test]
  fn the_review_prompt_ends_without_a_newline_for_the_answer() {
    assert_eq!(
      prompt(&Message::Said(Said::ReviewPrompt)),
      "agent review command (the reviewer a run hands each review step to, a project or global script such as the saga-library repository's scripts/review): "
    );
  }

  #[test]
  fn a_start_names_its_state_window_configs_and_found_files() {
    let started = Said::Started {
      saga: String::from("Work"),
      state: String::from("/p/.saga/state/work.toml"),
      window: String::from("/p"),
      configs: vec![String::from("/home/u/.config/saga/config.toml")],
      found: vec![String::from("/home/u/.config/saga/chapters/check.toml")],
    };

    assert_eq!(
      render(&Message::Said(started)),
      lines(&[
        "Work: waits for the user to begin it",
        "state: /p/.saga/state/work.toml",
        "window: saga window /p",
        "config: /home/u/.config/saga/config.toml",
        "found: /home/u/.config/saga/chapters/check.toml",
      ])
    );
  }
}

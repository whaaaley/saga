use std::path::Path;
use std::process::Command;

#[path = "../src/style.rs"]
#[allow(dead_code)]
mod style;

#[test]
fn a_later_project_that_is_not_a_directory_exits_2_with_usage_and_no_display() {
  let runtime = Runtime::new("later");

  let ended = runtime.window(&[".", "Cargo.toml"]);

  assert_eq!(ended.code, Some(2));
  assert!(ended.stderr.contains("usage"));
}

#[test]
fn a_project_that_is_not_a_directory_exits_2() {
  let runtime = Runtime::new("not-directory");

  let ended = runtime.window(&["Cargo.toml"]);

  assert_eq!(ended.code, Some(2));
}

fn built_version() -> String {
  saga_format::version::build_version(option_env!("SAGA_VERSION"))
}

#[test]
fn version_prints_the_window_s_one_line_and_exits_0_reading_no_config() {
  let runtime = Runtime::new("version");
  std::fs::create_dir_all(runtime.folder.join("saga")).unwrap();
  std::fs::write(runtime.folder.join("saga/config.toml"), "[saga-window\nsound = maybe\n").unwrap();
  std::fs::write(runtime.folder.join("saga/tabs.toml"), "not toml [").unwrap();

  for flag in ["--version", "-v"] {
    let ended = runtime.window(&[flag]);

    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(ended.stdout, format!("saga-window {}\n", built_version()));
    assert_eq!(ended.stderr, "");
  }
}

#[test]
fn saga_window_version_prints_the_window_s_line() {
  let runtime = Runtime::new("saga-window-version");

  for flag in ["--version", "-v"] {
    let ended = runtime.saga(&["window", flag]);

    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    assert_eq!(ended.stdout, format!("saga-window {}\n", built_version()));
  }
}

#[test]
fn version_beside_another_word_exits_2_with_usage() {
  let runtime = Runtime::new("version-beside");

  for args in [["--version", "--all"], ["-v", "."]] {
    let ended = runtime.window(&args);

    assert_eq!(ended.code, Some(2));
    assert!(ended.stderr.contains("usage"), "{}", ended.stderr);
    assert_eq!(ended.stdout, "");
  }
}

#[path = "../src/components/agent_output.rs"]
mod agent_output;

#[path = "../src/components/raw_text.rs"]
mod raw_text;

#[test]
fn raw_mode_shows_saga_current_then_the_run_output_each_line_as_printed() {
  let current = "Window: step 5 of 9\ngoal: Write it\n\n  indented\n";
  let output = "reviewer step 4: Review it\nrun: started 1 reviewer 1 codex\n";

  let lines = raw_text::raw_lines(current, &[], output);

  let printed = |line: &str| raw_text::RawLine::Printed(String::from(line));
  assert_eq!(
    lines,
    vec![
      raw_text::RawLine::Label("SAGA STATUS"),
      printed("Window: step 5 of 9"),
      printed("goal: Write it"),
      printed(""),
      printed("  indented"),
      raw_text::RawLine::Label("RUN OUTPUT"),
      printed("reviewer step 4: Review it"),
      printed("run: started 1 reviewer 1 codex"),
    ]
  );
}

const RUNNING: &str = "builder step 3: Write the file\nrunning 1000\nfirst line\nsecond line\n";
const ENDED: &str = "reviewer step 4: Review it\nended 1000 61000 approved\nverdict <id>: approve\n";
const ENDED_UNNAMED: &str = "builder step 3: Write the file\nended 1000 2000\n";

#[test]
fn a_running_run_reads_its_start() {
  let run = agent_output::parse(RUNNING).unwrap();

  assert_eq!((run.started, run.ended, run.outcome.as_deref()), (1000, None, None));
  assert_eq!(agent_output::seconds_since(&run, 49_000), 48);
}

#[test]
fn an_ended_run_reads_its_start_end_and_outcome() {
  let run = agent_output::parse(ENDED).unwrap();

  assert_eq!((run.started, run.ended, run.outcome.as_deref()), (1000, Some(61000), Some("approved")));
  assert_eq!(agent_output::seconds_since(&run, 241_000), 180);
}

#[test]
fn the_footer_names_how_the_run_came_out() {
  let run = agent_output::parse(ENDED).unwrap();

  assert_eq!(agent_output::footer(&run), "Run ended: approved. Kept until the next agent run.");
}

#[test]
fn a_run_ended_with_no_outcome_says_only_that_it_ended() {
  let run = agent_output::parse(ENDED_UNNAMED).unwrap();

  assert_eq!(agent_output::footer(&run), "Run ended. Kept until the next agent run.");
}

#[test]
fn file_reads_edits_and_commands_are_drawn_as_actions() {
  for line in ["Read src/window/sign_off.rs", "Edit src/window/sign_off.rs (+8 -2)", "Write README.md", "Bash scripts/check lint"] {
    assert_eq!(agent_output::tone(line), agent_output::Tone::Action, "{}", line);
  }
}

#[test]
fn prose_and_command_output_are_muted() {
  for line in ["The preview exits 1 while a drop request waits", "  test result: ok. 415 passed; 0 failed", "Reading the diff", "verdict pending"] {
    assert_eq!(agent_output::tone(line), agent_output::Tone::Prose, "{}", line);
  }
}

#[test]
fn a_json_answer_is_no_tone_of_its_own_but_left_to_the_round() {
  assert_eq!(agent_output::tone(r#"{"verdict":"approve","id":"<id>"}"#), agent_output::Tone::Prose);
}

#[test]
fn a_reviewers_verdict_line_is_never_its_text_however_often_printed() {
  let answer = r#"{"verdict":"approve","id":"<id>"}"#;
  let lines = ["run: started 1000 reviewer", "Looks right.", answer, answer, "run: ended 2000 approved"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!(rounds[0].items, vec![agent_output::Item::Agent(String::from("Looks right."))]);
  assert_eq!(rounds[0].verdict, Some(agent_output::Verdict::Approve));
}

#[test]
fn a_reject_lists_each_finding_with_its_place_apart_from_its_problem() {
  let raised = |at: &str, problem: &str| format!(r#"{{"rule":"it works","at":"{}","lines":"let a;","problem":"{}","level":"certain"}}"#, at, problem);
  let answer = format!(r#"{{"verdict":"reject","id":"<id>","findings":[{},{}]}}"#, raised("src/a.rs:3", "Rename it."), raised("src/b.rs", "Covers too little."));
  let lines = [String::from("run: started 1000 reviewer"), answer.clone(), answer, String::from("run: ended 2000 rejected")];

  let rounds = agent_output::rounds(&lines);

  let finding = |place: &str, text: &str| agent_output::Finding {
    place: String::from(place),
    text: String::from(text),
  };
  let findings = vec![finding("src/a.rs:3", "Rename it."), finding("src/b.rs", "Covers too little.")];
  assert_eq!((rounds[0].items.clone(), rounds[0].verdict.clone()), (Vec::new(), Some(agent_output::Verdict::Reject(findings))));
}

#[test]
fn a_second_opinion_reads_as_one_more_run_of_its_round_without_its_answer_line() {
  let lines = [
    "run: started 1000 reviewer codex round 1",
    "run: ended 2000 rejected",
    "",
    "second-opinion step 5: Review",
    "run: started 2100 second-opinion round 1 model m",
    "Line 4 checks it.",
    r#"{"id":"<id>","judged":[{"finding":1,"stands":false,"reason":"line 4 checks it"}]}"#,
    "saga: skipped: src/a.rs:3: one (rule: it works): the second reviewer: line 4 checks it",
    "run: ended 3000 0 of 1 stand",
  ]
  .map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!(rounds.iter().map(|round| round.number).collect::<Vec<usize>>(), [1, 1]);
  assert_eq!(rounds[0].names, ["codex", "second opinion"]);
  assert_eq!(agent_output::result_label(&rounds[1]), "second opinion");
  assert_eq!(rounds[1].items, [agent_output::Item::Agent(String::from("Line 4 checks it."))]);
  assert_eq!(rounds[1].result, ["skipped: src/a.rs:3: one (rule: it works): the second reviewer: line 4 checks it"]);
  assert_eq!(rounds[1].ended, Some((3000, String::from("0 of 1 stand"))));
}

#[test]
fn a_reviewer_sent_back_for_its_quotes_stays_in_its_round() {
  let lines = ["run: started 1000 reviewer codex", "run: ended 2000 sent back", "", "run: started 2100 reviewer codex", "run: ended 3000 approved"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!(rounds.iter().map(|round| round.number).collect::<Vec<usize>>(), [1, 1]);
}

#[test]
fn the_last_verdict_line_of_a_round_is_the_one_drawn() {
  let first = r#"{"verdict":"reject","id":"<id>","findings":[]}"#;
  let last = r#"{"verdict":"escalate","id":"<id>","reason":"Only the user can pick."}"#;
  let lines = ["run: started 1000 reviewer", first, last, last].map(String::from);

  let rounds = agent_output::rounds(&lines);

  let escalated = Some(agent_output::Verdict::Escalate(String::from("Only the user can pick.")));
  assert_eq!((rounds[0].items.clone(), rounds[0].verdict.clone()), (Vec::new(), escalated));
}

#[test]
fn a_line_that_is_not_one_verdict_object_stays_the_agents_text() {
  let lines = ["run: started 1000 reviewer", r#"I end with {"verdict":"approve"}"#, r#"{"verdict":"maybe","id":"<id>"}"#].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!((rounds[0].items.len(), rounds[0].verdict.clone()), (2, None));
}

// The lines of a log holding two review rounds of step 4, the second still running.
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
fn a_rounds_start_shows_as_hours_and_minutes() {
  let shown = agent_output::clock(1_796_745_418_008);

  let digits = shown.split(':').map(|part| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit()));
  assert_eq!(digits.collect::<Vec<_>>(), vec![true, true], "{}", shown);
}

#[test]
fn a_log_splits_into_one_numbered_round_per_run_started_line() {
  let rounds = agent_output::rounds(&two_rounds());

  assert_eq!(rounds.iter().map(|round| (round.number, round.started)).collect::<Vec<_>>(), vec![(1, 1000), (2, 200000)]);
}

#[test]
fn each_round_keeps_the_kind_its_start_line_names() {
  let lines = ["run: started 1000 reviewer", "run: ended 2000 rejected", "run: started 3000 check", "run: started 4000"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!(rounds.iter().map(|round| round.agent.as_deref()).collect::<Vec<_>>(), vec![Some("reviewer"), Some("check"), None]);
}

#[test]
fn an_ended_round_takes_its_end_outcome_and_summed_tokens_and_a_running_one_has_none() {
  let rounds = agent_output::rounds(&two_rounds());

  assert_eq!(rounds[0].ended, Some((101000, String::from("rejected"))));
  assert_eq!(rounds[0].tokens, Some((5000, 1100000)));
  assert_eq!((rounds[1].ended.clone(), rounds[1].tokens), (None, None));
}

#[test]
fn consecutive_commands_join_into_one_band_each_with_its_further_lines_and_exit() {
  let rounds = agent_output::rounds(&two_rounds());

  let agent_output::Item::Commands(commands) = &rounds[0].items[1] else { panic!("the second item is a command band") };
  let shown: Vec<(Vec<String>, Option<i32>)> = commands.iter().map(|command| (command.lines.clone(), command.exit)).collect();

  let expected = vec![(vec![String::from("rg -n"), String::from("foo src")], None), (vec![String::from("cargo test")], Some(101))];
  assert_eq!(shown, expected);
}

#[test]
fn the_agent_text_is_kept_exactly_as_printed() {
  let rounds = agent_output::rounds(&two_rounds());

  assert_eq!(rounds[0].items[0], agent_output::Item::Agent(String::from("  I read the diff, keeping   its spacing.")));
  assert_eq!(rounds[0].items[2], agent_output::Item::Agent(String::from("1. src/a.rs:3: a finding")));
}

#[test]
fn a_rounds_saga_lines_gather_into_its_result_without_prefix() {
  let rounds = agent_output::rounds(&two_rounds());

  assert_eq!(rounds[0].result, vec![String::from("not yet: 1 finding open"), String::from("hint: fix it")]);
  assert_eq!(rounds[0].items.len(), 3);
}

#[test]
fn a_later_rounds_repeated_head_line_and_the_blank_before_it_are_not_agent_text() {
  let rounds = agent_output::rounds(&two_rounds());

  assert_eq!(rounds[1].items, vec![agent_output::Item::Agent(String::from("Checking again."))]);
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

  let rounds = agent_output::rounds(&lines);

  let text: Vec<agent_output::Item> = bad.iter().map(|line| agent_output::Item::Agent(String::from(*line))).collect();
  assert_eq!((rounds[0].tokens, rounds[0].items.clone()), (None, text));
}

#[test]
fn an_agent_line_reading_like_the_head_within_a_round_is_kept() {
  let lines = ["run: started 1000", "reviewer step 4: Review the work"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!(rounds[0].items, vec![agent_output::Item::Agent(String::from("reviewer step 4: Review the work"))]);
}

#[test]
fn the_sidebar_names_the_agent_and_step_with_the_goal_and_lines() {
  let run = agent_output::parse(RUNNING).unwrap();

  assert_eq!((agent_output::agent_title(&run), run.step), (String::from("Builder"), 3));
  assert_eq!(run.agent, "builder");
  assert_eq!(run.goal, "Write the file");
  assert!(run.running);
  assert_eq!(run.lines, vec![String::from("first line"), String::from("second line")]);
}

#[test]
fn a_run_that_ended_stays_readable_with_its_lines_and_no_spinner() {
  let run = agent_output::parse(ENDED).unwrap();

  assert_eq!(run.step, 4);
  assert!(!run.running);
  assert_eq!(run.lines, vec![String::from("verdict <id>: approve")]);
}

#[test]
fn a_check_s_terminal_color_codes_are_dropped_from_its_lines() {
  let output = "check step 4: Fix it\nended 1 2 check failed\ntool+ \u{1b}[31m-old\u{1b}(B\u{1b}[m\ntool+ \u{1b}[1;32m+new\u{1b}[0m\n";

  let run = agent_output::parse(output).unwrap();

  assert_eq!(run.lines, vec![String::from("tool+ -old"), String::from("tool+ +new")]);
}

#[test]
fn a_hyperlink_s_escape_is_dropped_and_its_text_kept() {
  let output = "check step 4: Fix it\nended 1 2 check failed\ntool+ \u{1b}]8;;https://a.test\u{1b}\\docs\u{1b}]8;;\u{7} end\n";

  let run = agent_output::parse(output).unwrap();

  assert_eq!(run.lines, vec![String::from("tool+ docs end")]);
}

fn two_reviewers() -> Vec<String> {
  [
    "run: started 1000 reviewer 1 codex",
    "Looks right.",
    "run: ended 2000 approved",
    "",
    "reviewer 2 step 5: Review",
    "run: started 3000 reviewer 2 agy",
    "run: ended 4000 no verdict",
    "",
    "reviewer 1 step 5: Review",
    "run: started 5000 reviewer 1 codex",
  ]
  .map(String::from)
  .to_vec()
}

#[test]
fn a_later_reviewer_s_run_joins_the_round_its_first_reviewer_opened() {
  let rounds = agent_output::rounds(&two_reviewers());

  let parts: Vec<(usize, Option<(usize, String)>)> = rounds.iter().map(|round| (round.number, round.reviewer.clone())).collect();

  assert_eq!(parts, vec![(1, Some((1, String::from("codex")))), (1, Some((2, String::from("agy")))), (2, Some((1, String::from("codex"))))]);
}

#[test]
fn a_round_s_first_part_lists_every_reviewer_of_it() {
  let rounds = agent_output::rounds(&two_reviewers());

  assert_eq!(rounds[0].names, vec![String::from("codex"), String::from("agy")]);
}

#[test]
fn a_reviewer_s_result_bar_opens_with_its_name_and_a_lone_reviewer_s_with_result() {
  let rounds = agent_output::rounds(&two_reviewers());
  let alone = agent_output::rounds(&[String::from("run: started 1 reviewer")]);

  assert_eq!((agent_output::result_label(&rounds[1]), agent_output::result_label(&alone[0])), (String::from("agy"), String::from("Result")));
}

#[test]
fn reviewers_ending_in_reverse_order_share_a_round_named_in_list_order() {
  let lines = [
    "run: started 1000 reviewer 2 agy",
    "run: ended 2000 approved",
    "",
    "reviewer 1 step 5: Review",
    "run: started 1500 reviewer 1 codex",
    "run: ended 3000 approved",
    "",
    "reviewer 2 step 5: Review",
    "run: started 5000 reviewer 2 agy",
  ]
  .map(String::from);

  let rounds = agent_output::rounds(&lines);

  let numbers: Vec<usize> = rounds.iter().map(|round| round.number).collect();
  assert_eq!((numbers, rounds[0].names.clone()), (vec![1, 1, 2], vec![String::from("codex"), String::from("agy")]));
}

#[test]
fn saga_s_follow_up_to_a_reviewer_that_gave_no_verdict_stays_in_its_round() {
  let lines = [
    "run: started 1000 reviewer 1 codex",
    "run: ended 2000 no verdict",
    "",
    "reviewer 1 step 5: Review",
    "run: started 2100 reviewer 1 codex",
    "run: ended 3000 approved",
    "",
    "reviewer 2 step 5: Review",
    "run: started 1500 reviewer 2 agy",
    "run: ended 4000 approved",
  ]
  .map(String::from);

  let rounds = agent_output::rounds(&lines);

  let numbers: Vec<usize> = rounds.iter().map(|round| round.number).collect();
  assert_eq!((numbers, rounds[0].names.clone()), (vec![1, 1, 1], vec![String::from("codex"), String::from("agy")]));
}

#[test]
fn a_reviewer_that_gave_no_verdict_reads_no_answer() {
  assert_eq!(agent_output::outcome_word("no verdict"), "no answer");
}

#[test]
fn no_output_means_no_agent_has_run_yet() {
  assert_eq!(agent_output::parse(""), None);
  assert!(agent_output::NO_AGENT_YET.starts_with("No agent has run yet."), "{}", agent_output::NO_AGENT_YET);
}

#[test]
fn the_empty_state_wraps_centered_inside_the_sidebar() {
  let (_, sidebar) = agent_output::columns(agent_output::AGENT_SIDEBAR_MIN_WINDOW * 1.5);

  let width = agent_output::empty_text_width(sidebar);

  assert!(width > 0.0 && width < sidebar, "{} in {}", width, sidebar);
  assert_eq!((sidebar - width) / 2.0, agent_output::EMPTY_INSET);
}

#[test]
fn the_empty_state_wraps_in_lines_of_near_equal_width_rather_than_a_short_orphan() {
  let measure = |text: &str| text.chars().count() as f32 * 10.;

  assert_eq!(agent_output::balanced_width("aaaa bbbb cccc dddd e", 180., &measure), 110.);
}

#[test]
fn a_text_that_fits_on_one_line_keeps_its_own_width() {
  let measure = |text: &str| text.chars().count() as f32 * 10.;

  assert_eq!(agent_output::balanced_width("aaaa bbbb", 180., &measure), 90.);
}

#[test]
fn the_empty_state_never_wraps_wider_than_a_tiny_sidebar() {
  assert_eq!(agent_output::empty_text_width(agent_output::EMPTY_INSET), 0.0);
}

#[test]
fn the_heading_row_starts_with_the_agent_capitalized() {
  let run = agent_output::parse(ENDED).unwrap();

  assert_eq!(agent_output::agent_title(&run), "Reviewer");
}

#[test]
fn the_top_bar_shows_how_long_a_running_agent_has_run() {
  let run = agent_output::parse(RUNNING).unwrap();

  assert_eq!(agent_output::top_bar_time(&run, 48, "just now"), "48s");
  assert_eq!(agent_output::top_bar_time(&run, 134, "2m ago"), "2m 14s");
  assert_eq!(agent_output::top_bar_time(&run, 3780, "1h ago"), "1h 3m");
}

#[test]
fn the_top_bar_shows_when_an_ended_run_ended() {
  let run = agent_output::parse(ENDED).unwrap();

  assert_eq!(agent_output::top_bar_time(&run, 180, "3m ago"), "ended 3m ago");
}

#[test]
fn a_running_runs_footer_says_its_lines_stream_in() {
  let running = agent_output::parse(RUNNING).unwrap();

  assert_eq!(agent_output::footer(&running), "Running. Lines stream in as the agent prints them.");
}

#[test]
fn the_sidebar_takes_its_column_beside_the_whole_left_column() {
  let wide = agent_output::AGENT_SIDEBAR_MIN_WINDOW * 2.0;

  let (left, sidebar) = agent_output::columns(wide);

  assert_eq!(sidebar, agent_output::sidebar_width(wide));
  assert_eq!(left + sidebar, wide);
}

#[test]
fn a_narrow_window_gives_the_left_column_the_whole_width() {
  let narrow = agent_output::AGENT_SIDEBAR_MIN_WINDOW - 1.0;

  assert_eq!(agent_output::columns(narrow), (narrow, 0.0));
}

#[test]
fn a_window_narrower_than_the_minimum_shows_no_sidebar() {
  let minimum = agent_output::AGENT_SIDEBAR_MIN_WINDOW;

  assert!(!agent_output::shown(minimum - 1.0));
  assert!(agent_output::shown(minimum));
  assert_eq!(agent_output::sidebar_width(minimum - 1.0), 0.0);
}

#[test]
fn the_sidebar_takes_its_share_of_a_wide_window() {
  let wide = agent_output::AGENT_SIDEBAR_MIN_WINDOW * 2.0;

  assert_eq!(agent_output::sidebar_width(wide), wide * agent_output::AGENT_SIDEBAR_WIDTH);
}

#[test]
fn saga_window_runs_the_window_beside_it_and_exits_as_it_does() {
  let runtime = Runtime::new("beside");

  let ended = runtime.saga(&["window", "Cargo.toml"]);

  assert_eq!(ended.code, Some(2));
  assert!(ended.stderr.contains("usage: saga-window [--all] [-C <dir>]... [--tab <saga> [--show <step|chapter:k|milestone:k>]] [<project>...]"));
}

#[test]
fn a_tab_no_project_lists_is_refused_before_the_window_opens() {
  let runtime = Runtime::new("unlisted-tab");
  let project = runtime.folder.join("project");
  std::fs::create_dir_all(&project).unwrap();

  let ended = runtime.window(&["--tab", "bogus", project.to_str().unwrap()]);

  assert_eq!(ended.code, Some(2));
  assert!(ended.stderr.contains("no started saga bogus"));
}

// How a run ended, its exit code, or none when it outlived its deadline and was killed, and its standard error.
struct Ended {
  code: Option<i32>,
  stdout: String,
  stderr: String,
}

const DEADLINE: std::time::Duration = std::time::Duration::from_secs(20);

// A runtime folder of its own for each test, so no run can reach the socket of the user's own window.
struct Runtime {
  folder: std::path::PathBuf,
}

impl Runtime {
  fn new(name: &str) -> Runtime {
    let folder = std::env::temp_dir().join(format!("saga-window-test-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    Runtime { folder }
  }

  fn window(&self, args: &[&str]) -> Ended {
    self.run(Command::new(env!("CARGO_BIN_EXE_saga-window")).args(args))
  }

  fn saga(&self, args: &[&str]) -> Ended {
    self.run(Command::new(Path::new(env!("CARGO_BIN_EXE_saga-window")).with_file_name("saga")).args(args))
  }

  // Runs with no display in its own process group under the deadline, with standard error written to a file, so
  // neither a window that would open nor a descendant holding a pipe can hang the test.
  fn run(&self, command: &mut Command) -> Ended {
    use std::os::unix::process::CommandExt;
    let stderr_path = self.folder.join("stderr");
    let stderr_file = std::fs::File::create(&stderr_path).unwrap();
    let stdout_path = self.folder.join("stdout");
    let stdout_file = std::fs::File::create(&stdout_path).unwrap();
    let mut child = command
      .process_group(0)
      .env("XDG_RUNTIME_DIR", &self.folder)
      .env("XDG_STATE_HOME", &self.folder)
      .env("XDG_CONFIG_HOME", &self.folder)
      .env("HOME", &self.folder)
      .env_remove("WAYLAND_DISPLAY")
      .env_remove("DISPLAY")
      .stdin(std::process::Stdio::null())
      .stdout(stdout_file)
      .stderr(stderr_file)
      .spawn()
      .unwrap();
    let deadline = std::time::Instant::now() + DEADLINE;
    let code = loop {
      if let Some(status) = child.try_wait().unwrap() {
        break status.code();
      }
      if std::time::Instant::now() > deadline {
        break None;
      }
      std::thread::sleep(std::time::Duration::from_millis(50));
    };
    // Every descendant goes too, whether the run ended or timed out, since a window started under it would outlive it.
    Command::new("kill").args(["-KILL", "--", &format!("-{}", child.id())]).stderr(std::process::Stdio::null()).status().unwrap();
    let _ = child.wait();
    let stderr = std::fs::read_to_string(&stderr_path).unwrap();
    let stdout = std::fs::read_to_string(&stdout_path).unwrap();
    Ended { code, stdout, stderr }
  }
}

impl Drop for Runtime {
  fn drop(&mut self) {
    let _ = std::fs::remove_dir_all(&self.folder);
  }
}

// A listener on a runtime folder's socket in place of a running window, which records what each connection sends and
// answers it as a window does once the projects joined its list, except the first `silent` connections, which it
// closes unanswered as a restarting window does.
struct Listening {
  runtime: Runtime,
  sent: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
}

impl Listening {
  fn new(name: &str) -> Listening {
    Listening::answering_after(name, 0)
  }

  fn answering_after(name: &str, silent: usize) -> Listening {
    use std::io::{Read, Write};
    let runtime = Runtime::new(name);
    let listener = std::os::unix::net::UnixListener::bind(runtime.folder.join("saga-window.sock")).unwrap();
    let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recording = sent.clone();
    std::thread::spawn(move || {
      for (index, connection) in listener.incoming().enumerate() {
        let Ok(mut stream) = connection else { continue };
        stream.set_read_timeout(Some(DEADLINE)).unwrap();
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes);
        recording.lock().unwrap().push(bytes);
        if index >= silent {
          let _ = stream.write_all(b"\n");
        }
      }
    });
    Listening { runtime, sent }
  }

  // Everything each connection sent, in order.
  fn connections(&self) -> Vec<Vec<u8>> {
    self.sent.lock().unwrap().clone()
  }

  // Everything the first connection sent, or nothing when none came.
  fn received(&self) -> Vec<u8> {
    self.connections().into_iter().next().unwrap_or_default()
  }
}

fn absolute(path: &str) -> String {
  std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned()
}

#[test]
fn a_running_window_receives_each_project_as_an_absolute_path_ended_by_nul_and_nothing_opens() {
  let listening = Listening::new("send");

  let ended = listening.runtime.window(&["--all", ".", "src"]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0{}\0", absolute("."), absolute("src")).into_bytes());
}

#[test]
fn a_window_closing_a_request_unanswered_is_sent_it_again() {
  let listening = Listening::answering_after("again", 1);

  let ended = listening.runtime.window(&["--all", "."]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  let sent = format!("{}\0", absolute(".")).into_bytes();
  assert_eq!(listening.connections(), vec![sent.clone(), sent]);
}

#[test]
fn no_project_given_sends_the_current_directory() {
  let listening = Listening::new("bare");

  let ended = listening.runtime.window(&["--all"]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0", absolute(".")).into_bytes());
}

#[test]
fn a_bad_later_argument_exits_2_sending_nothing() {
  let listening = Listening::new("bad");

  let ended = listening.runtime.window(&[".", "Cargo.toml"]);

  assert_eq!(ended.code, Some(2));
  assert!(listening.received().is_empty());
}

#[test]
fn a_folder_name_holding_a_newline_is_sent_as_one_project() {
  let listening = Listening::new("newline");
  let folder = listening.runtime.folder.join("two\nlines");
  std::fs::create_dir_all(&folder).unwrap();

  let ended = listening.runtime.window(&["--all", folder.to_str().unwrap()]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0", folder.canonicalize().unwrap().to_string_lossy()).into_bytes());
}

#[test]
fn saga_window_forwards_through_the_running_window_and_exits_0() {
  let listening = Listening::new("through-saga");

  let ended = listening.runtime.saga(&["window", "--all", "."]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0", absolute(".")).into_bytes());
}

#[path = "../src/components/diff.rs"]
mod diff;

#[path = "../src/components/highlight.rs"]
#[allow(dead_code)]
mod highlight;

use diff::{Kind, Piece, Row};

fn lines(text: &str) -> Vec<String> {
  text.lines().map(String::from).collect()
}

fn prose(text: &str) -> Piece {
  Piece::Prose(lines(text))
}

// The pieces with every line's highlighting left off, so a test of where a diff starts and ends reads its rows alone.
fn plain(pieces: Vec<Piece>) -> Vec<Piece> {
  let unhighlighted = |row: Row| match row {
    Row::Line(kind, text, _) => Row::Line(kind, text, None),
    row => row,
  };
  pieces
    .into_iter()
    .map(|piece| match piece {
      Piece::Diff(rows) => Piece::Diff(rows.into_iter().map(unhighlighted).collect()),
      piece => piece,
    })
    .collect()
}

fn added(text: &str) -> Row {
  Row::Line(Kind::Added, String::from(text), None)
}

fn removed(text: &str) -> Row {
  Row::Line(Kind::Removed, String::from(text), None)
}

fn context(text: &str) -> Row {
  Row::Line(Kind::Context, String::from(text), None)
}

fn hunk(text: &str) -> Row {
  Row::Hunk(String::from(text))
}

#[test]
fn a_git_diff_drops_its_file_headers_and_keeps_its_hunks() {
  let text = "Edit src/a.rs\ndiff --git a/src/a.rs b/src/a.rs\nindex 1234567..89abcde 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@ fn main\n keep\n-old\n+new\nDone.";

  let pieces = plain(diff::split(&lines(text), std::path::Path::new("")));

  assert_eq!(
    pieces,
    vec![prose("Edit src/a.rs"), Piece::Diff(vec![hunk("@@ -1,2 +1,2 @@ fn main"), context("keep"), removed("old"), added("new")]), prose("Done.")]
  );
}

#[test]
fn prose_after_a_git_diff_line_stays_prose_before_a_later_hunk() {
  let text = "diff --git a/src/a.rs b/src/a.rs\nImportant explanation\n@@ -1 +1 @@\n-old\n+new";

  let pieces = plain(diff::split(&lines(text), std::path::Path::new("")));

  assert_eq!(
    pieces,
    vec![
      Piece::Prose(vec![String::from("diff --git a/src/a.rs b/src/a.rs"), String::from("Important explanation")]),
      Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("old"), added("new")])
    ]
  );
}

#[test]
fn a_plain_diff_u_header_with_timestamps_starts_a_diff() {
  let text = "--- src/a.rs\t2026-12-08 09:00\n+++ src/a.rs\t2026-12-08 10:00\n@@ -1 +1 @@\n-a != b\n+a == b";

  let pieces = plain(diff::split(&lines(text), std::path::Path::new("")));

  assert_eq!(pieces, vec![Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("a != b"), added("a == b")])]);
}

#[test]
fn a_bare_hunk_under_an_edit_line_is_a_diff() {
  let text = "Edit src/a.rs\n@@ -3,1 +3,2 @@\n x\n+y";

  let pieces = plain(diff::split(&lines(text), std::path::Path::new("")));

  assert_eq!(pieces, vec![prose("Edit src/a.rs"), Piece::Diff(vec![hunk("@@ -3,1 +3,2 @@"), context("x"), added("y")])]);
}

#[test]
fn a_counted_hunk_ends_after_its_count_and_the_rest_is_prose() {
  let text = "@@ -1,1 +1,1 @@\n-a\n+b\n- not part of it\nprose";

  let pieces = plain(diff::split(&lines(text), std::path::Path::new("")));

  assert_eq!(pieces, vec![Piece::Diff(vec![hunk("@@ -1,1 +1,1 @@"), removed("a"), added("b")]), prose("- not part of it\nprose")]);
}

#[test]
fn a_no_newline_line_after_the_count_still_belongs_to_the_hunk() {
  let text = "@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\nafter";

  let pieces = plain(diff::split(&lines(text), std::path::Path::new("")));

  assert_eq!(
    pieces,
    vec![Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("a"), added("b"), Row::NoNewline(String::from("\\ No newline at end of file"))]), prose("after")]
  );
}

#[test]
fn two_hunks_run_in_one_block() {
  let text = "@@ -1 +1 @@\n-a\n+b\n@@ -9 +9 @@\n-c\n+d";

  let pieces = plain(diff::split(&lines(text), std::path::Path::new("")));

  assert_eq!(pieces, vec![Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("a"), added("b"), hunk("@@ -9 +9 @@"), removed("c"), added("d")])]);
}

#[test]
fn a_hunk_header_that_does_not_parse_leaves_the_lines_as_prose() {
  let text = "@@ not a hunk @@\n-a\n+b";

  assert_eq!(diff::split(&lines(text), std::path::Path::new("")), vec![prose(text)]);
}

#[test]
fn signed_lines_before_any_hunk_header_stay_prose() {
  let text = "- a bullet\n+ a plus\n--- a rule";

  assert_eq!(diff::split(&lines(text), std::path::Path::new("")), vec![prose(text)]);
}

#[test]
fn added_and_removed_lines_take_their_colors_on_an_eight_percent_tint() {
  assert_eq!((diff::color(Kind::Added), diff::tint(Kind::Added)), (0x34D399, Some(0x34D39914)));
  assert_eq!((diff::color(Kind::Removed), diff::tint(Kind::Removed)), (0xF87171, Some(0xF8717114)));
  assert_eq!(diff::tint(Kind::Context), None);
}

#[test]
fn a_list_review_round_with_one_reviewer_in_so_far_names_it_on_the_head_row_and_its_bar() {
  let lines = ["run: started 1000 reviewer 1 codex", "Looks right.", "run: ended 2000 approved"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!((agent_output::heading_names(&rounds[0]), agent_output::result_label(&rounds[0])), (Some(String::from("codex")), String::from("codex")));
}

#[test]
fn a_later_reviewer_s_part_joins_the_round_its_first_reviewer_opened() {
  let lines = ["run: started 1000 reviewer 1 codex", "run: ended 2000 approved", "run: started 1000 reviewer 2 agy", "run: ended 3000 approved"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!(rounds.iter().map(agent_output::joined).collect::<Vec<_>>(), vec![false, true]);
}

#[test]
fn a_round_is_numbered_by_its_head_lines_round_field() {
  let lines = ["run: started 1000 reviewer 1 codex round 3 model gpt-5.5", "run: ended 2000 rejected"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!(rounds[0].number, 3);
}

#[test]
fn a_follow_up_stays_in_its_round_by_its_round_field() {
  let lines = [
    "run: started 1000 reviewer 1 codex round 2",
    "run: ended 2000 no verdict",
    "run: started 3000 reviewer 1 codex round 2",
    "run: ended 4000 approved",
    "run: started 5000 check text round 2",
  ]
  .map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert!(rounds.iter().all(|round| round.number == 2), "{:?}", rounds.iter().map(|round| round.number).collect::<Vec<_>>());
}

#[test]
fn a_reviewer_with_a_model_is_named_with_it() {
  let lines = ["run: started 1000 reviewer 1 codex round 1 model gpt-5.5", "run: started 1000 reviewer 2 agy round 1"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!(rounds[0].names, vec![String::from("codex (gpt-5.5)"), String::from("agy")]);
}

#[test]
fn a_lone_named_reviewer_heads_its_round_by_name_and_keeps_a_result_bar() {
  let lines = ["run: started 1000 reviewer review round 1 model m", "Looks right.", "run: ended 2000 approved"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!((agent_output::heading_names(&rounds[0]), agent_output::result_label(&rounds[0])), (Some(String::from("review (m)")), String::from("Result")));
}

#[test]
fn a_narrowing_window_closes_the_issues_before_the_run_log() {
  let narrow = agent_output::AGENT_SIDEBAR_MIN_WINDOW + 100.;
  let wide = agent_output::AGENT_SIDEBAR_MIN_WINDOW + 400.;

  assert_eq!(
    (
      agent_output::issues_fit(narrow, 380., (true, true)),
      agent_output::shown(narrow),
      agent_output::issues_fit(wide, 380., (true, true)),
      agent_output::issues_fit(narrow, 380., (true, false))
    ),
    (false, true, true, true)
  );
}

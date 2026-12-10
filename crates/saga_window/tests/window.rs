use std::path::Path;
use std::process::Command;

#[path = "../src/style.rs"]
#[allow(dead_code)]
mod style;

// Every family name a TrueType font's name table gives, its name ids 1 and 16, decoded from UTF-16 or Latin-1.
fn font_families(font: &[u8]) -> Vec<String> {
  let read16 = |at: usize| usize::from(u16::from_be_bytes([font[at], font[at + 1]]));
  let read32 = |at: usize| u32::from_be_bytes([font[at], font[at + 1], font[at + 2], font[at + 3]]) as usize;
  let tables = read16(4);
  let name = (0..tables)
    .map(|table| 12 + table * 16)
    .find(|&record| &font[record..record + 4] == b"name")
    .map(|record| read32(record + 8))
    .expect("a name table");
  let (count, strings) = (read16(name + 2), name + read16(name + 4));
  let mut families = Vec::new();
  for record in (0..count).map(|index| name + 6 + index * 12) {
    if ![1, 16].contains(&read16(record + 6)) {
      continue;
    }
    let (platform, length, offset) = (read16(record), read16(record + 8), read16(record + 10));
    let bytes = &font[strings + offset..strings + offset + length];
    let text = if platform == 1 {
      bytes.iter().map(|&byte| char::from(byte)).collect()
    } else {
      String::from_utf16_lossy(&bytes.chunks(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect::<Vec<_>>())
    };
    families.push(text);
  }
  families
}

#[test]
fn the_bundled_monospace_font_is_the_family_the_window_draws_code_in() {
  let font = include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");

  let families = font_families(font);

  assert!(families.iter().any(|family| family == style::MONO_FAMILY), "{families:?}");
}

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

#[path = "../src/components/agent_output.rs"]
mod agent_output;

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
fn a_json_answer_that_approves_is_green_and_one_that_rejects_or_escalates_is_red() {
  assert_eq!(agent_output::tone(r#"{"verdict":"approve","id":"<id>"}"#), agent_output::Tone::Approved);
  assert_eq!(agent_output::tone(r#"{"verdict": "reject", "id": "<id>", "findings": ["src/a.rs:3: x"]}"#), agent_output::Tone::Rejected);
  assert_eq!(agent_output::tone(r#"{"verdict":"escalate","id":"<id>","reason":"r"}"#), agent_output::Tone::Rejected);
}

#[test]
fn a_line_that_is_not_one_json_answer_stays_prose() {
  for line in [r#"I will end with {"verdict":"approve"}"#, r#"{"verdict":"maybe","id":"<id>"}"#, "verdict <id>: approve"] {
    assert_eq!(agent_output::tone(line), agent_output::Tone::Prose, "{}", line);
  }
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
    "tokens: 4000 1000000",
    "tokens: 1000 100000",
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

  let commands = vec![
    agent_output::Command {
      lines: vec![String::from("rg -n"), String::from("foo src")],
      exit: None,
    },
    agent_output::Command {
      lines: vec![String::from("cargo test")],
      exit: Some(101),
    },
  ];
  assert_eq!(rounds[0].items[1], agent_output::Item::Commands(commands));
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
fn a_tokens_line_with_anything_but_plain_digits_stays_the_agents_text() {
  let lines = ["run: started 1000", "tokens: +1 2"].map(String::from);

  let rounds = agent_output::rounds(&lines);

  assert_eq!((rounds[0].tokens, rounds[0].items.clone()), (None, vec![agent_output::Item::Agent(String::from("tokens: +1 2"))]));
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
fn the_sidebar_follows_the_newest_line_while_at_the_bottom() {
  assert_eq!(agent_output::scrolled(400.0, 400.0, 460.0), 460.0);
}

#[test]
fn a_sidebar_scrolled_up_holds_its_place_as_lines_arrive() {
  assert_eq!(agent_output::scrolled(120.0, 400.0, 460.0), 120.0);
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
  assert!(ended.stderr.contains("saga-window [<project>...]"));
}

// How a run ended, its exit code, or none when it outlived its deadline and was killed, and its standard error.
struct Ended {
  code: Option<i32>,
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
    let mut child = command
      .process_group(0)
      .env("XDG_RUNTIME_DIR", &self.folder)
      .env("XDG_STATE_HOME", &self.folder)
      .env("XDG_CONFIG_HOME", &self.folder)
      .env("HOME", &self.folder)
      .env_remove("WAYLAND_DISPLAY")
      .env_remove("DISPLAY")
      .stdin(std::process::Stdio::null())
      .stdout(std::process::Stdio::null())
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
    Ended { code, stderr }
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

  let ended = listening.runtime.window(&[".", "src"]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0{}\0", absolute("."), absolute("src")).into_bytes());
}

#[test]
fn a_window_closing_a_request_unanswered_is_sent_it_again() {
  let listening = Listening::answering_after("again", 1);

  let ended = listening.runtime.window(&["."]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  let sent = format!("{}\0", absolute(".")).into_bytes();
  assert_eq!(listening.connections(), vec![sent.clone(), sent]);
}

#[test]
fn no_project_given_sends_the_current_directory() {
  let listening = Listening::new("bare");

  let ended = listening.runtime.window(&[]);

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

  let ended = listening.runtime.window(&[folder.to_str().unwrap()]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0", folder.canonicalize().unwrap().to_string_lossy()).into_bytes());
}

#[test]
fn saga_window_forwards_through_the_running_window_and_exits_0() {
  let listening = Listening::new("through-saga");

  let ended = listening.runtime.saga(&["window", "."]);

  assert_eq!(ended.code, Some(0), "{}", ended.stderr);
  assert_eq!(listening.received(), format!("{}\0", absolute(".")).into_bytes());
}

#[path = "../src/components/diff.rs"]
mod diff;

use diff::{Kind, Piece, Row};

fn lines(text: &str) -> Vec<String> {
  text.lines().map(String::from).collect()
}

fn prose(text: &str) -> Piece {
  Piece::Prose(lines(text))
}

fn added(text: &str) -> Row {
  Row::Line(Kind::Added, String::from(text))
}

fn removed(text: &str) -> Row {
  Row::Line(Kind::Removed, String::from(text))
}

fn context(text: &str) -> Row {
  Row::Line(Kind::Context, String::from(text))
}

fn hunk(text: &str) -> Row {
  Row::Hunk(String::from(text))
}

#[test]
fn a_git_diff_drops_its_file_headers_and_keeps_its_hunks() {
  let text = "Edit src/a.rs\ndiff --git a/src/a.rs b/src/a.rs\nindex 1234567..89abcde 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@ fn main\n keep\n-old\n+new\nDone.";

  let pieces = diff::split(&lines(text));

  assert_eq!(
    pieces,
    vec![prose("Edit src/a.rs"), Piece::Diff(vec![hunk("@@ -1,2 +1,2 @@ fn main"), context("keep"), removed("old"), added("new")]), prose("Done.")]
  );
}

#[test]
fn prose_after_a_git_diff_line_stays_prose_before_a_later_hunk() {
  let text = "diff --git a/src/a.rs b/src/a.rs\nImportant explanation\n@@ -1 +1 @@\n-old\n+new";

  let pieces = diff::split(&lines(text));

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

  let pieces = diff::split(&lines(text));

  assert_eq!(pieces, vec![Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("a != b"), added("a == b")])]);
}

#[test]
fn a_bare_hunk_under_an_edit_line_is_a_diff() {
  let text = "Edit src/a.rs\n@@ -3,1 +3,2 @@\n x\n+y";

  let pieces = diff::split(&lines(text));

  assert_eq!(pieces, vec![prose("Edit src/a.rs"), Piece::Diff(vec![hunk("@@ -3,1 +3,2 @@"), context("x"), added("y")])]);
}

#[test]
fn a_counted_hunk_ends_after_its_count_and_the_rest_is_prose() {
  let text = "@@ -1,1 +1,1 @@\n-a\n+b\n- not part of it\nprose";

  let pieces = diff::split(&lines(text));

  assert_eq!(pieces, vec![Piece::Diff(vec![hunk("@@ -1,1 +1,1 @@"), removed("a"), added("b")]), prose("- not part of it\nprose")]);
}

#[test]
fn a_no_newline_line_after_the_count_still_belongs_to_the_hunk() {
  let text = "@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\nafter";

  let pieces = diff::split(&lines(text));

  assert_eq!(
    pieces,
    vec![Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("a"), added("b"), Row::NoNewline(String::from("\\ No newline at end of file"))]), prose("after")]
  );
}

#[test]
fn two_hunks_run_in_one_block() {
  let text = "@@ -1 +1 @@\n-a\n+b\n@@ -9 +9 @@\n-c\n+d";

  let pieces = diff::split(&lines(text));

  assert_eq!(pieces, vec![Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("a"), added("b"), hunk("@@ -9 +9 @@"), removed("c"), added("d")])]);
}

#[test]
fn a_hunk_header_that_does_not_parse_leaves_the_lines_as_prose() {
  let text = "@@ not a hunk @@\n-a\n+b";

  assert_eq!(diff::split(&lines(text)), vec![prose(text)]);
}

#[test]
fn signed_lines_before_any_hunk_header_stay_prose() {
  let text = "- a bullet\n+ a plus\n--- a rule";

  assert_eq!(diff::split(&lines(text)), vec![prose(text)]);
}

#[test]
fn added_and_removed_lines_take_their_colors_on_an_eight_percent_tint() {
  assert_eq!((diff::color(Kind::Added), diff::tint(Kind::Added)), (0x3DD68C, Some(0x3DD68C14)));
  assert_eq!((diff::color(Kind::Removed), diff::tint(Kind::Removed)), (0xF2555A, Some(0xF2555A14)));
  assert_eq!(diff::tint(Kind::Context), None);
}

#[path = "../src/components/markdown.rs"]
mod markdown;

use markdown::{Block, Part, Span, Style};

fn plain(text: &str) -> Span {
  Span {
    text: String::from(text),
    style: Style::Plain,
  }
}

// One line's spans as the sidebar draws them.
fn line_spans(text: &str) -> Vec<Span> {
  match markdown::blocks(&lines(text)).as_slice() {
    [Block::Line(spans)] => spans.clone(),
    other => panic!("{:?} is not one line", other),
  }
}

fn styled(text: &str, style: Style) -> Span {
  Span { text: String::from(text), style }
}

#[test]
fn double_stars_draw_their_text_bold_without_the_stars() {
  assert_eq!(line_spans("a **bold** word"), vec![plain("a "), styled("bold", Style::Bold), plain(" word")]);
}

#[test]
fn single_stars_and_underscores_draw_their_text_italic() {
  assert_eq!(line_spans("*one* and _two_"), vec![styled("one", Style::Italic), plain(" and "), styled("two", Style::Italic)]);
}

#[test]
fn backticks_draw_their_text_as_code() {
  assert_eq!(line_spans("run `cargo test` now"), vec![plain("run "), styled("cargo test", Style::Code), plain(" now")]);
}

#[test]
fn a_marker_without_its_closing_pair_stays_the_text_it_is() {
  assert_eq!(line_spans("a ** b and `c"), vec![plain("a ** b and `c")]);
}

#[test]
fn a_line_opening_with_hashes_is_a_heading_without_them() {
  assert_eq!(markdown::blocks(&lines("## Findings")), vec![Block::Heading(vec![plain("Findings")])]);
}

#[test]
fn a_dash_star_or_numbered_line_is_a_list_item_keeping_its_marker() {
  let expected = vec![
    Block::Item {
      marker: String::from("-"),
      spans: vec![plain("one")],
    },
    Block::Item {
      marker: String::from("*"),
      spans: vec![plain("two")],
    },
    Block::Item {
      marker: String::from("3."),
      spans: vec![plain("three")],
    },
  ];
  assert_eq!(markdown::blocks(&lines("- one\n* two\n3. three")), expected);
}

#[test]
fn a_fenced_block_is_one_code_block_without_its_fence_lines() {
  let expected = vec![Block::Line(vec![plain("before")]), Block::Code(vec![String::from("let a = **1**;"), String::new()]), Block::Line(vec![plain("after")])];
  assert_eq!(markdown::blocks(&lines("before\n```rust\nlet a = **1**;\n\n```\nafter")), expected);
}

#[test]
fn a_fence_never_closed_runs_to_the_end_as_code() {
  assert_eq!(markdown::blocks(&lines("```\ncode\nmore")), vec![Block::Code(lines("code\nmore"))]);
}

#[test]
fn a_link_draws_as_the_source_text_it_spans() {
  assert_eq!(line_spans("see [docs](https://example.com) now"), vec![plain("see [docs](https://example.com) now")]);
}

#[test]
fn a_blockquote_draws_as_the_source_text_it_spans() {
  assert_eq!(markdown::blocks(&lines("> quoted")), vec![Block::Line(vec![plain("> quoted")])]);
}

#[test]
fn blank_lines_before_or_after_the_text_add_no_space() {
  assert_eq!(markdown::blocks(&lines("\nsaid\n\n")), vec![Block::Line(vec![plain("said")])]);
}

#[test]
fn a_blank_line_between_paragraphs_stays_one_half_line() {
  let expected = vec![Block::Line(vec![plain("one")]), Block::Line(Vec::new()), Block::Line(vec![plain("two")])];

  assert_eq!(markdown::blocks(&lines("one\n\ntwo")), expected);
}

#[test]
fn lines_of_one_paragraph_stay_separate_lines() {
  assert_eq!(markdown::blocks(&lines("first\nsecond")), vec![Block::Line(vec![plain("first")]), Block::Line(vec![plain("second")])]);
}

#[test]
fn plain_text_keeps_every_character_as_written() {
  let line = "  spaced   out, 2 * 3 = 6 and a_b_c ";
  assert_eq!(line_spans(line), vec![plain(line)]);
}

#[test]
fn double_stars_closed_by_one_star_read_as_commonmark_does() {
  assert_eq!(line_spans("**bold*"), vec![plain("*"), styled("bold", Style::Italic)]);
}

#[test]
fn a_fence_keeps_diff_lines_inside_it_as_its_own_lines() {
  let expected = vec![markdown::Part::Fence(lines("@@ -1 +1 @@\n-old\n+new"))];
  assert_eq!(markdown::fenced(&lines("```\n@@ -1 +1 @@\n-old\n+new\n```")), expected);
}

#[test]
fn a_list_item_keeps_the_source_between_its_paragraphs() {
  let expected = vec![Block::Item {
    marker: String::from("-"),
    spans: vec![plain("first\n\n  second")],
  }];
  assert_eq!(markdown::blocks(&lines("- first\n\n  second")), expected);
}

#[test]
fn inline_code_keeps_the_spaces_inside_its_backticks() {
  assert_eq!(line_spans("run ` a ` now"), vec![plain("run "), styled(" a ", Style::Code), plain(" now")]);
}

#[test]
fn a_continuation_line_keeps_its_indent_once() {
  assert_eq!(markdown::blocks(&lines("first\n  second")), vec![Block::Line(vec![plain("first")]), Block::Line(vec![plain("  second")])]);
}

#[test]
fn a_space_after_inline_code_ending_in_a_space_stays() {
  assert_eq!(line_spans("`a ` "), vec![styled("a ", Style::Code), plain(" ")]);
}

#[test]
fn a_tab_inside_a_line_keeps_the_line_whole() {
  assert_eq!(line_spans("a\tb"), vec![plain("a\tb")]);
}

#[test]
fn a_carriage_return_inside_a_line_keeps_the_line_whole() {
  assert_eq!(line_spans("a\rb"), vec![plain("a\rb")]);
}

#[test]
fn text_around_a_fence_split_by_carriage_returns_stays() {
  let line = vec![String::from("before\r```\rcode\r```\rafter")];
  let parts = markdown::fenced(&line);
  let expected = vec![Part::Text(vec![String::from("before")]), Part::Fence(vec![String::from("code")]), Part::Text(vec![String::from("after")])];
  assert_eq!(parts, expected);
}

#[test]
fn a_blank_last_line_with_no_fence_after_it_stays() {
  let lines = vec![String::from("a"), String::new()];
  assert_eq!(markdown::fenced(&lines), vec![Part::Text(lines.clone())]);
}

#[test]
fn a_lone_empty_line_stays() {
  let lines = vec![String::new()];
  assert_eq!(markdown::fenced(&lines), vec![Part::Text(lines.clone())]);
}

#[test]
fn an_empty_line_after_a_closing_fence_stays() {
  let lines: Vec<String> = ["```", "code", "```", ""].map(String::from).to_vec();
  assert_eq!(markdown::fenced(&lines), vec![Part::Fence(vec![String::from("code")]), Part::Text(vec![String::new()])]);
}

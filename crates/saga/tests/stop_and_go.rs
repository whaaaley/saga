mod left;

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static NEXT_PROJECT: AtomicUsize = AtomicUsize::new(0);

const PASS: &str = r#"{ gate = "command_succeed", run = "exit 0" }"#;
const NEEDS_OK: &str = r#"{ gate = "command_succeed", run = "test -f ok" }"#;
const REVIEW: &str = r#"{ gate = "agent_review" }"#;
const USER: &str = r#"{ gate = "user_review" }"#;

// Waits for the test to write `ok`, and ends when the test's folder is deleted.
const WAITS: &str = "touch asking; while [ -f asking ] && [ ! -f ok ]; do sleep 0.05; done";

const REVIEWER: &str = r#"brief=$(cat)
printf '%s\n' "$brief" > brief.txt
id=$(printf '%s\n' "$brief" | tail -n 1 | sed -n 's/^unlock id: //p')
case $brief in
"Judge "*)
  printf '%s\n' "$brief" > opinion-brief.txt
  ls "$SAGA_REVIEW_DIR" > opinion-folder.txt
  touch "$SAGA_REVIEW_DIR/kept"
  echo run >> opinions.txt
  sed "s/ID/$id/" opinion
  exit
  ;;
"Your reply did not quote "*)
  printf '%s\n' "$brief" > sent-back.txt
  sed "s/ID/$id/" resent
  exit
  ;;
esac
echo run >> reviews.txt
echo $$ > reviewing.part
mv reviewing.part reviewing
while [ -f slow ]; do sleep 0.05; done
if [ -f answer ]; then sed "s/ID/$id/" answer; else printf '{"verdict": "approve", "id": "%s"}\n' "$id"; fi
"#;

struct Run {
  code: i32,
  text: String,
}

impl From<Output> for Run {
  fn from(output: Output) -> Run {
    Run {
      code: output.status.code().unwrap_or(-1),
      text: format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)),
    }
  }
}

struct Project {
  root: PathBuf,
}

impl Drop for Project {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.root);
    left::nothing_in(&self.root);
  }
}

impl Project {
  fn new() -> Project {
    let number = NEXT_PROJECT.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!("saga-stop-go-{}-{}", std::process::id(), number));
    let _ = fs::remove_dir_all(&root);
    let project = Project { root };
    project.write("quoted.txt", "a quoted line\n");
    project.write("reviewer.sh", REVIEWER);
    project.write("builder.sh", "cat > build-brief.txt\necho run >> builds.txt\n");
    project.cap(5);
    project
  }

  fn cap(&self, cap: usize) {
    self.write(".saga/config.toml", &format!("[saga]\nround_cap = {}\nhooks.read = \"sh reviewer.sh\"\nhooks.write = \"sh builder.sh\"\n", cap));
  }

  fn write(&self, path: &str, text: &str) {
    let full = self.root.join(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, text).unwrap();
  }

  fn remove(&self, path: &str) {
    fs::remove_file(self.root.join(path)).unwrap();
  }

  fn lines(&self, path: &str) -> usize {
    fs::read_to_string(self.root.join(path)).map_or(0, |text| text.lines().count())
  }

  fn command(&self, args: &[&str]) -> Command {
    self.command_of(Path::new(env!("CARGO_BIN_EXE_saga")), args)
  }

  fn command_of(&self, program: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.env_remove("SAGA_CHECK").env_remove("SAGA_STATE").args(args).current_dir(&self.root);
    command.env("XDG_STATE_HOME", self.root.join("state-home")).env("XDG_CONFIG_HOME", self.root.join("config-home"));
    command
  }

  // Starts a saga next to any already started, as a project from before the rule of one saga holds them,
  // by setting the others' state aside while it starts.
  fn beside(&self, args: &[&str]) -> Run {
    let (state, aside) = (self.root.join(".saga/state"), self.root.join(".saga/aside"));
    fs::create_dir_all(&state).unwrap();
    fs::rename(&state, &aside).unwrap();
    let run = self.saga(args);
    for entry in fs::read_dir(&aside).unwrap() {
      let entry = entry.unwrap();
      fs::rename(entry.path(), state.join(entry.file_name())).unwrap();
    }
    fs::remove_dir(&aside).unwrap();
    assert_eq!(run.code, 0, "{}", run.text);
    run
  }

  fn saga(&self, args: &[&str]) -> Run {
    Run::from(self.command(args).output().unwrap())
  }

  fn spawn(&self, args: &[&str]) -> Running {
    running(&mut self.command(args))
  }

  fn start(&self, name: &str, text: &str) {
    self.write(&format!("sagas/{}.toml", name), text);
    let run = self.beside(&["start", name]);
    assert_eq!(run.code, 0, "{}", run.text);
  }

  fn status(&self, name: &str) -> String {
    self.saga(&["status", "--saga", name]).text
  }

  fn state(&self, name: &str) -> String {
    let list = self.saga(&["status", "--list"]);
    assert_eq!(list.code, 0, "{}", list.text);
    let line = list.text.lines().find(|line| line.starts_with(&format!("{} ", name))).unwrap_or_default();
    String::from(line.split(' ').nth(1).unwrap_or_default())
  }

  fn id(&self, name: &str) -> String {
    let text = self.status(name);
    let id = text.lines().find_map(|line| line.strip_prefix("id: ")).map(String::from);
    id.unwrap_or_else(|| panic!("no id in {}", text))
  }

  fn requests_folder(&self) -> PathBuf {
    let root = fs::canonicalize(&self.root).unwrap();
    self.root.join("state-home/saga/unlock").join(root.strip_prefix("/").unwrap()).join("saga")
  }

  // How many requests the window would show for this project.
  fn requests(&self) -> usize {
    fs::read_dir(self.requests_folder()).map_or(0, |entries| entries.count())
  }

  // Leaves a request of a kind only an older saga files.
  fn old_request(&self, kind: &str) -> String {
    let id = String::from("00000000000000aa");
    fs::create_dir_all(self.requests_folder()).unwrap();
    let text = format!("tool = \"saga\"\nproject = \"{}\"\nkind = \"{}\"\ntitle = \"ship: Ship\"\ndetail = \"\"\n", self.root.display(), kind);
    fs::write(self.requests_folder().join(format!("{}.toml", id)), text).unwrap();
    id
  }

  fn answer(&self, line: &str) {
    self.write("answer", &format!("{}\n", line));
  }

  fn rejects(&self, findings: &[&str]) {
    let findings: Vec<String> = findings
      .iter()
      .map(|finding| format!(r#"{{"rule": "it works", "at": "quoted.txt:1", "lines": "a quoted line", "problem": "{}", "level": "certain", "harm": "high"}}"#, finding))
      .collect();
    self.answer(&format!(r#"{{"verdict": "reject", "id": "ID", "findings": [{}]}}"#, findings.join(", ")));
  }

  fn escalates(&self, reason: &str) {
    self.answer(&format!(r#"{{"verdict": "escalate", "id": "ID", "reason": "{}"}}"#, reason));
  }
}

fn saga_of(name: &str, steps: &[(&str, &str)]) -> String {
  let mut text = format!("version = 1\nname = \"{}\"\n", name);
  for (prompt, check) in steps {
    text.push_str(&format!("\n[[step]]\nprompt = \"{}\"\ncheck = {}\n", prompt, check));
  }
  text
}

fn shipping(steps: &[(&str, &str)]) -> Project {
  let project = Project::new();
  project.start("ship", &saga_of("Ship", steps));
  project
}

fn eventually(mut ready: impl FnMut() -> bool) -> bool {
  for _ in 0..400 {
    if ready() {
      return true;
    }
    std::thread::sleep(Duration::from_millis(25));
  }
  false
}

struct Printed {
  seen: Arc<Mutex<Vec<u8>>>,
  reader: std::thread::JoinHandle<()>,
}

impl Printed {
  fn follow(mut from: impl Read + Send + 'static) -> Printed {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&seen);
    let reader = std::thread::spawn(move || {
      let mut buffer = [0u8; 4096];
      while let Ok(count @ 1..) = from.read(&mut buffer) {
        kept.lock().unwrap().extend_from_slice(&buffer[..count]);
      }
    });
    Printed { seen, reader }
  }

  fn text(&self) -> String {
    String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned()
  }
}

struct Running {
  child: Child,
  stdout: Printed,
  stderr: Printed,
}

impl Drop for Running {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

fn running(command: &mut Command) -> Running {
  let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
  let stdout = Printed::follow(child.stdout.take().unwrap());
  let stderr = Printed::follow(child.stderr.take().unwrap());
  Running { child, stdout, stderr }
}

fn finished(mut running: Running) -> Run {
  let ended = eventually(|| running.child.try_wait().unwrap().is_some());
  let text = || format!("{}{}", running.stdout.text(), running.stderr.text());
  assert!(ended, "still running after:\n{}", text());
  assert!(eventually(|| running.stdout.reader.is_finished() && running.stderr.reader.is_finished()), "output still open after:\n{}", text());
  let text = text();
  Run {
    code: running.child.wait().unwrap().code().unwrap_or(-1),
    text,
  }
}

fn has(text: &str, wanted: &str) {
  assert!(text.contains(wanted), "no {:?} in:\n{}", wanted, text);
}

fn lacks(text: &str, unwanted: &str) {
  assert!(!text.contains(unwanted), "{:?} in:\n{}", unwanted, text);
}

mod beginning {
  use super::*;

  #[test]
  fn start_begins_the_first_step_asks_nobody_and_runs_no_gate_itself() {
    let project = Project::new();
    project.write("sagas/ship.toml", &saga_of("Ship", &[("First", r#"{ gate = "command_succeed", run = "touch ran" }"#)]));

    let start = project.saga(&["start", "ship"]);

    assert_eq!(start.code, 0, "{}", start.text);
    has(&start.text, "Ship: running step 1 of 1\nstate: ");
    assert!(start.text.ends_with("next: run saga go\n"), "{}", start.text);
    assert!(!project.root.join("ran").exists());
    assert_eq!(project.state("ship"), "running");
    assert_eq!(project.requests(), 0);
  }

  #[test]
  fn a_run_an_older_saga_left_waiting_to_begin_goes_from_its_first_step() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("First", PASS), ("Second", NEEDS_OK)]));
    let text = fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap();
    let state: Vec<&str> = text.lines().filter(|line| ["saga = ", "run = ", "hash = ", "shared = "].iter().any(|kept| line.starts_with(kept))).collect();
    project.write(".saga/state/ship.toml", &format!("{}\nwaiting = true\n", state.join("\n")));
    project.old_request("begin");

    let status = project.saga(&["status"]);
    let go = project.saga(&["go"]);

    assert_eq!(status.code, 1, "{}", status.text);
    has(&status.text, "Ship: running step 1 of 2\n");
    has(&go.text, "passed step 1\nShip: stopped at step 2 of 2, for the agent\n");
    assert_eq!(project.requests(), 0);
  }

  #[test]
  fn an_end_or_a_restore_an_older_saga_still_asks_is_dropped_and_changes_nothing() {
    let project = shipping(&[("First", NEEDS_OK)]);
    for kind in ["end", "restore"] {
      project.write(&format!(".saga/state/ship.{}", kind), "run = \"1\"\nabout = \"done\"\nat = 1\n");
      let id = project.old_request(kind);

      let pressed = project.saga(&["accept", "--id", &id]);

      assert_eq!(pressed.code, 2, "{}", pressed.text);
      assert_eq!(project.requests(), 0, "{}", kind);
      assert_eq!(project.state("ship"), "running");
    }
  }
}

mod the_agents_stop {
  use super::*;

  #[test]
  fn a_failed_check_stops_for_the_agent_with_the_whole_block() {
    let project = shipping(&[("First", PASS), ("Second", NEEDS_OK)]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(
      &go.text,
      "Ship: stopped at step 2 of 2, for the agent\nsince your last answer:\n  passed 1. First\nstop: check failed: exit status: 1, expected 0\nprompt: Second\n",
    );
    has(&go.text, "prompt: Second\ncheck: command `test -f ok` must pass\n\nhint: saga runs this check again when you go\nrule: ");
    assert!(go.text.ends_with("next: fix what failed, then run saga go\n"), "{}", go.text);
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn status_shows_the_same_stop_and_exits_1() {
    let project = shipping(&[("Second", NEEDS_OK)]);
    project.saga(&["go"]);

    let status = project.saga(&["status"]);

    assert_eq!(status.code, 1, "{}", status.text);
    has(&status.text, "Ship: stopped at step 1 of 1, for the agent\nstop: check failed: exit status: 1, expected 0\n");
    has(&status.text, "prompt: Second\ncheck: command `test -f ok` must pass\n");
    assert!(status.text.ends_with("next: fix what failed, then run saga go\n"), "{}", status.text);
  }

  #[test]
  fn going_after_the_fix_runs_the_check_again_and_goes_on() {
    let project = shipping(&[("First", NEEDS_OK), ("Second", PASS)]);
    project.saga(&["go"]);
    project.write("ok", "");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "passed step 1\npassed step 2\n");
    has(&go.text, "Ship: complete\n");
    assert_eq!(project.state("ship"), "complete");
  }

  #[test]
  fn a_bare_go_leaves_the_agents_stop_alone_when_several_sagas_are_started() {
    let project = Project::new();
    let counted = r#"{ gate = "command_succeed", run = "echo run >> runs.txt; test -f ok" }"#;
    project.start("ship", &saga_of("Ship", &[("First", counted)]));
    project.start("dock", &saga_of("Dock", &[("Other", USER)]));
    project.saga(&["go", "--saga", "ship"]);
    assert_eq!(project.lines("runs.txt"), 1);

    let bare = project.saga(&["go"]);
    let after_bare = project.lines("runs.txt");
    let named = project.saga(&["go", "--saga", "ship"]);

    assert_eq!(bare.code, 2, "{}", bare.text);
    has(&bare.text, "next: fix what failed, then run saga go --saga ship\n");
    assert_eq!(after_bare, 1);
    assert_eq!(named.code, 2, "{}", named.text);
    assert_eq!(project.lines("runs.txt"), 2);
  }

  #[test]
  fn a_steps_own_next_replaces_the_line_while_the_agent_works_it() {
    let project = Project::new();
    project.start("ship", &format!("{}next = \"write ok, then go\"\n", saga_of("Ship", &[("First", NEEDS_OK)])));

    let go = project.saga(&["go"]);

    assert!(go.text.ends_with("next: write ok, then go\n"), "{}", go.text);
  }
}

mod the_round_cap {
  use super::*;

  #[test]
  fn the_first_check_of_a_step_counts_nothing() {
    let project = Project::new();
    project.cap(2);
    project.start("ship", &saga_of("Ship", &[("First", NEEDS_OK)]));

    let stuck: Vec<bool> = (0..3).map(|_| project.saga(&["go"]).text.contains("stop: stuck: ")).collect();

    assert_eq!(stuck, [false, false, true]);
    has(&project.status("ship"), "Ship: stopped at step 1 of 1, for the agent\nstop: stuck: ");
    assert_eq!(project.saga(&["status"]).code, 1);
    assert_eq!(project.requests(), 0);
  }

  fn capped() -> Project {
    let project = Project::new();
    project.cap(1);
    project.start("ship", &saga_of("Ship", &[("First", NEEDS_OK), ("Second", PASS)]));
    project.saga(&["go"]);
    project.saga(&["go"]);
    has(&project.status("ship"), "stop: stuck: ");
    project
  }

  #[test]
  fn going_on_a_stuck_step_starts_its_count_over_and_passes_no_failure() {
    let project = capped();

    let again = project.saga(&["go"]);

    assert_eq!(again.code, 2, "{}", again.text);
    has(&again.text, "stop: stuck: failed once: ");
    lacks(&again.text, "passed step 1");
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn a_stuck_step_leaves_nothing_to_accept_or_reject() {
    let project = capped();

    let accept = project.saga(&["accept"]);
    let reject = project.saga(&["reject", "write ok by hand"]);

    assert_eq!((accept.code, reject.code), (2, 2), "{}{}", accept.text, reject.text);
    has(&accept.text, "nothing waits for the user\n");
    has(&project.status("ship"), "stop: stuck: ");
  }

  #[test]
  fn going_on_a_stuck_step_whose_check_now_passes_goes_on() {
    let project = capped();
    project.write("ok", "");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    assert_eq!(project.state("ship"), "complete");
  }

  #[test]
  fn a_review_rejected_at_the_cap_is_stuck_and_starts_no_fix() {
    let project = Project::new();
    project.cap(1);
    project.write("chapters/prove.toml", &saga_of("Prove", &[("Prove it", r#"{ gate = "command_succeed", run = "echo run >> fixes.txt" }"#)]));
    project.start("ship", &format!("{}on_dirty = \"prove\"\n", saga_of("Ship", &[("Review it", REVIEW)])));
    project.rejects(&["wrong"]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "for the agent\n");
    has(&go.text, "stop: stuck: ");
    assert_eq!(project.lines("fixes.txt"), 0);
    assert_eq!(project.requests(), 0);
  }
}

mod reviews {
  use super::*;

  #[test]
  fn a_rejection_stops_for_the_agent_with_its_findings() {
    let project = shipping(&[("Review it", REVIEW), ("After", PASS)]);
    project.rejects(&["wrong", "worse"]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, round 2, for the agent\nstop: review rejected\nprompt: Review it\n");
    has(&go.text, "finding: 1. quoted.txt:1: wrong (harm: high, rule: it works)\nfinding: 2. quoted.txt:1: worse (harm: high, rule: it works)\n");
    has(&go.text, "hint: going closes these findings and starts the next review; write why into .saga/decisions.md for any you will not fix\n");
    assert!(go.text.ends_with("next: fix each finding, then run saga go\n"), "{}", go.text);
  }

  #[test]
  fn each_review_round_leaves_one_checkpoint_the_one_the_state_names() {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.rejects(&["wrong"]);
    project.saga(&["go"]);
    project.saga(&["go"]);

    let left: Vec<_> = fs::read_dir(project.root.join(".saga/checkpoints")).unwrap().map(|file| file.unwrap().file_name()).collect();

    assert_eq!(left.len(), 1, "{:?}", left);
    has(&fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap(), left[0].to_str().unwrap());
  }

  #[test]
  fn going_closes_the_findings_and_starts_the_next_review() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.rejects(&["wrong"]);
    project.saga(&["go"]);
    project.remove("answer");

    let go = project.saga(&["go"]);
    let steps = project.saga(&["status", "--steps", "--saga", "ship"]).text;

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "reviewed 1. Review it (approved, 2 rounds)");
    assert_eq!(project.lines("reviews.txt"), 2);
    has(&steps, "  passed  1. Review it (2 rounds)\n");
    has(&steps, "      answered 1. quoted.txt:1: wrong (harm: high, rule: it works)\n");
  }

  #[test]
  fn an_open_finding_reads_open_in_the_step_list() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.rejects(&["wrong"]);
    project.saga(&["go"]);

    let steps = project.saga(&["status", "--steps", "--saga", "ship"]);

    assert_eq!(steps.code, 1, "{}", steps.text);
    has(&steps.text, "  active  1. Review it (round 2)\n");
    has(&steps.text, "    stop     review rejected\n");
    has(&steps.text, "      open     1. quoted.txt:1: wrong (harm: high, rule: it works)\n");
  }

  #[test]
  fn fixes_run_one_at_a_time_and_the_findings_stay_open_until_the_last_passes() {
    let project = Project::new();
    project.write(
      "chapters/prove.toml",
      &saga_of(
        "Prove",
        &[("Reproduce it", r#"{ gate = "command_succeed", run = "test -f proof" }"#), ("Fix it", r#"{ gate = "command_succeed", run = "test -f fixed" }"#)],
      ),
    );
    project.start("ship", &format!("{}on_dirty = \"prove\"\n", saga_of("Ship", &[("Review it", REVIEW)])));
    project.rejects(&["wrong"]);

    let rejected = project.saga(&["go"]);
    has(&rejected.text, "Ship: stopped at step 1 of 1, fix 1 of 2, round 2, for the agent\nstop: review rejected\nprompt: Reproduce it\n");
    has(&rejected.text, "finding: 1. quoted.txt:1: wrong (harm: high, rule: it works)\n");
    has(&rejected.text, "hint: going runs this fix's check; the review runs again once every fix passes\n");

    project.write("proof", "");
    let second = project.saga(&["go"]);
    assert_eq!(second.code, 2, "{}", second.text);
    has(&second.text, "passed fix 1\n");
    has(&second.text, "fix 2 of 2, round 2, for the agent\n");
    has(&second.text, "prompt: Fix it\n");
    has(&second.text, "finding: 1. quoted.txt:1: wrong (harm: high, rule: it works)\n");
    assert_eq!(project.lines("reviews.txt"), 1);

    project.write("fixed", "");
    project.remove("answer");
    let last = project.saga(&["go"]);
    assert_eq!(last.code, 0, "{}", last.text);
    assert_eq!(project.lines("reviews.txt"), 2);
    assert_eq!(project.state("ship"), "complete");
  }

  #[test]
  fn a_rejection_waits_for_the_agent_before_a_builder_writes_the_fix() {
    let project = Project::new();
    project.write("chapters/repair.toml", &saga_of("Repair", &[("Repair it", r#"{ gate = "agent_build", run = "exit 0" }"#)]));
    project.start("ship", &format!("{}on_dirty = \"repair\"\n", saga_of("Ship", &[("Review it", REVIEW)])));
    project.rejects(&["wrong"]);

    let rejected = project.saga(&["go"]);
    let builds_before = project.lines("builds.txt");
    project.remove("answer");
    let go = project.saga(&["go"]);

    assert_eq!(rejected.code, 2, "{}", rejected.text);
    assert_eq!(builds_before, 0);
    assert_eq!(go.code, 0, "{}", go.text);
    assert_eq!(project.lines("builds.txt"), 1);
    has(&fs::read_to_string(project.root.join("build-brief.txt")).unwrap(), "Findings to fix:\n1. quoted.txt:1: wrong (harm: high, rule: it works)");
  }

  #[test]
  fn an_escalated_review_stops_for_the_agent_and_is_reviewed_again_when_it_goes() {
    let project = shipping(&[("Review it", REVIEW), ("After", PASS)]);
    project.escalates("should search match labels");

    let go = project.saga(&["go"]);
    let asked = project.requests();
    project.remove("answer");
    let again = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, for the agent\nstop: stuck: should search match labels\n");
    assert_eq!(asked, 0);
    assert_eq!(again.code, 0, "{}", again.text);
    has(&again.text, "passed step 1\n");
  }

  #[test]
  fn a_reviewer_that_ends_with_no_answer_leaves_the_step_stuck() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.answer("looks fine to me");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "stop: stuck: the reviewer gave no answer\n");
    assert_eq!(project.requests(), 0);
  }

  #[test]
  fn the_brief_carries_the_agents_claims_and_ends_with_the_id() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.write(".saga/decisions.md", "finding 1 waits for the export chapter\n");

    project.saga(&["go"]);

    let brief = fs::read_to_string(project.root.join("brief.txt")).unwrap();
    has(
      &brief,
      "Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:\nfinding 1 waits for the export chapter\n",
    );
    assert!(brief.lines().last().unwrap_or_default().starts_with("unlock id: "), "{}", brief);
    lacks(&brief, "saga unlock");
    lacks(&brief, "declined");
  }
}

mod the_users_stop {
  use super::*;

  #[test]
  fn a_user_step_asks_for_a_sign_off_and_runs_nothing_after_it() {
    let project = shipping(&[("Show it", USER), ("After", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, for the user\nstop: sign-off: Show it\nid: ");
    has(&go.text, "prompt: Show it\n");
    assert!(go.text.ends_with("next: show the user the work, then stop\n"), "{}", go.text);
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn accepting_a_sign_off_passes_the_step() {
    let project = shipping(&[("Show it", USER), ("After", PASS)]);
    project.saga(&["go"]);

    let accept = project.saga(&["accept"]);

    assert_eq!(accept.code, 0, "{}", accept.text);
    has(&accept.text, "passed step 1\nShip: running step 2 of 2\n");
  }

  #[test]
  fn carrying_on_after_an_accept_runs_the_next_gates_and_reruns_none_the_agent_has_not_answered() {
    let project = shipping(&[("Show it", USER), ("Next", PASS), ("Fix it", r#"{ gate = "command_succeed", run = "echo run >> runs; test -f ok" }"#)]);
    project.saga(&["go"]);
    project.saga(&["accept"]);

    let first = project.saga(&["go", "--saga", "ship", "--carry-on"]);
    let again = project.saga(&["go", "--saga", "ship", "--carry-on"]);

    has(&first.text, "passed step 2\nShip: stopped at step 3 of 3, for the agent\nsince your last answer:\n  passed 2. Next\nstop: check failed: ");
    has(&again.text, "Ship: stopped at step 3 of 3, for the agent\nstop: check failed: ");
    assert_eq!((first.code, again.code, project.lines("runs")), (2, 2, 1));
  }

  #[test]
  fn findings_met_while_carrying_on_are_shown_before_the_agent_answers_them() {
    let project = shipping(&[("Show it", USER), ("Review it", REVIEW)]);
    project.rejects(&["the first finding"]);
    project.saga(&["go"]);
    project.saga(&["accept"]);
    project.saga(&["go", "--saga", "ship", "--carry-on"]);

    let shown = project.saga(&["go", "--saga", "ship"]);
    let shown_at = project.lines("reviews.txt");
    project.saga(&["go", "--saga", "ship"]);

    has(&shown.text, "the first finding");
    assert_eq!((shown_at, project.lines("reviews.txt")), (1, 2));
  }

  #[test]
  fn a_check_that_failed_after_an_approval_while_carrying_on_runs_again_at_the_agents_first_go() {
    let project = shipping(&[("Show it", USER), ("Review it", REVIEW), ("Fix it", NEEDS_OK)]);
    project.saga(&["go"]);
    project.saga(&["accept"]);
    let carried = project.saga(&["go", "--saga", "ship", "--carry-on"]);
    project.write("ok", "");

    let go = project.saga(&["go", "--saga", "ship"]);

    has(&carried.text, "stopped at step 3 of 3, for the agent");
    has(&go.text, "Ship: complete");
  }

  #[test]
  fn carrying_on_leaves_a_paused_saga_paused_and_needs_a_saga_s_name() {
    let project = shipping(&[("Ship it", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);
    project.saga(&["stop", "--saga", "ship"]);

    let paused = project.saga(&["go", "--saga", "ship", "--carry-on"]);
    let unnamed = project.saga(&["go", "--carry-on"]);

    assert_eq!((paused.code, unnamed.code), (0, 2), "{}", paused.text);
    assert_eq!((project.state("ship").as_str(), project.root.join("ran").exists()), ("paused", false));
    has(&unnamed.text, "usage: saga ");
  }

  #[test]
  fn rejecting_a_sign_off_hands_the_reason_to_the_agent_and_going_asks_again() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);
    let first = project.id("ship");

    let reject = project.saga(&["reject", "--id", &first, "the empty state needs a message"]);
    assert_eq!(reject.code, 0, "{}", reject.text);
    has(
      &reject.text,
      "rejected step 1: the empty state needs a message\nShip: stopped at step 1 of 1, round 2, for the agent\nstop: rejected by the user\n",
    );
    has(&reject.text, "finding: 1. the empty state needs a message\n");
    has(&reject.text, "hint: going asks the user again\n");

    let go = project.saga(&["go"]);
    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "stop: sign-off: Show it\n");
    assert_ne!(project.id("ship"), first);

    let stale = project.saga(&["accept", "--id", &first]);
    assert_eq!(stale.code, 2, "{}", stale.text);
    has(&stale.text, &format!("request {} is stale: the window shows the current one\n", first));
    assert_eq!(project.state("ship"), "user");
  }

  #[test]
  fn a_reject_needs_a_reason_on_one_line() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);

    for args in [&["reject"][..], &["reject", ""], &["reject", "  "]] {
      let run = project.saga(args);
      assert_eq!(run.code, 2, "{:?}: {}", args, run.text);
      has(&run.text, "a reject needs its reason\n");
    }
    for reason in ["one\ntwo", "fix this\n", "\tfix this"] {
      let broken = project.saga(&["reject", reason]);
      assert_eq!(broken.code, 2, "{:?}: {}", reason, broken.text);
      has(&broken.text, "a reject reason must be one line with no control characters\n");
    }
    assert_eq!(project.state("ship"), "user");
  }

  #[test]
  fn an_answer_with_nothing_waiting_is_refused() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["go"]);

    for args in [&["accept"][..], &["reject", "no"]] {
      let run = project.saga(args);
      assert_eq!(run.code, 2, "{:?}: {}", args, run.text);
      has(&run.text, "nothing waits for the user\n");
    }
  }

  #[test]
  fn an_answer_with_several_waiting_names_each_and_takes_the_one_given() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("Show it", USER)]));
    project.start("dock", &saga_of("Dock", &[("Show it", USER)]));
    let (ship, dock) = (project.id("ship"), project.id("dock"));

    let bare = project.saga(&["accept"]);
    let named = project.saga(&["accept", "--id", &dock]);

    assert_eq!(bare.code, 2, "{}", bare.text);
    has(&bare.text, "several sagas wait for the user: name one with --id\n");
    has(&bare.text, &format!("{} ship: Show it\n", ship));
    has(&bare.text, &format!("{} dock: Show it\n", dock));
    assert_eq!(named.code, 0, "{}", named.text);
    assert_eq!((project.state("ship"), project.state("dock")), (String::from("user"), String::from("complete")));
  }

  #[test]
  fn a_question_is_filed_for_the_window_under_the_id_status_prints() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);
    let unlock = project.root.join("state-home/saga/unlock");
    let root = fs::canonicalize(&project.root).unwrap();
    let file = |id: &str| unlock.join(root.strip_prefix("/").unwrap()).join("saga").join(format!("{}.toml", id));
    let id = project.id("ship");

    let text = fs::read_to_string(file(&id)).unwrap();
    has(&text, "kind = \"sign-off\"");
    project.saga(&["accept", "--id", &id]);
    assert!(!file(&id).exists());
  }

  #[test]
  fn an_end_and_a_restore_happen_at_once_and_ask_nobody() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["go"]);

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);
    let after_end = project.requests();
    let restore = project.saga(&["restore", "ship"]);

    assert_eq!((end.code, restore.code), (0, 0), "{}{}", end.text, restore.text);
    has(&end.text, "ended ship\n");
    has(&restore.text, "restored ship run ");
    assert_eq!((after_end, project.requests()), (0, 0));
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn an_end_removes_its_own_checkpoints_and_a_restore_makes_one() {
    let project = Project::new();
    let left = || {
      let mut names: Vec<_> = fs::read_dir(project.root.join(".saga/checkpoints")).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
      names.sort();
      names
    };
    project.start("ship-more", &saga_of("Ship more", &[("First", NEEDS_OK)]));
    let other = left();
    let when = format!("version = 1\nname = \"Ship\"\n\n[[step]]\nprompt = \"First\"\nwhen = \"echo yes\"\ncheck = {}\n", NEEDS_OK);
    project.start("ship", &when);
    project.saga(&["go", "--saga", "ship"]);
    assert_eq!(left().len(), 3, "{:?}", left());

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);

    assert_eq!((end.code, left()), (0, other), "{}", end.text);
    project.saga(&["restore", "ship"]);
    let state = fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap();
    assert_eq!(left().iter().filter(|name| state.contains(name.as_str())).count(), 1, "{:?}", left());
  }

  #[test]
  fn starting_over_removes_the_checkpoint_of_the_run_before() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["go"]);

    let started = project.saga(&["start", "--force", "ship"]);

    assert_eq!(started.code, 0, "{}", started.text);
    let left: Vec<_> = fs::read_dir(project.root.join(".saga/checkpoints")).unwrap().map(|file| file.unwrap().file_name()).collect();
    assert_eq!(left.len(), 1, "{:?}", left);
    has(&fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap(), left[0].to_str().unwrap());
  }

  #[test]
  fn an_end_takes_the_waiting_sign_off_with_it() {
    let project = shipping(&[("Show it", USER)]);
    assert_eq!(project.requests(), 1);

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);

    assert_eq!(end.code, 0, "{}", end.text);
    assert_eq!(project.requests(), 0);
  }
}

mod approving_for_the_user {
  use super::*;

  const USER_ONLY: &str = r#"{ gate = "user_review", user_only = true }"#;
  const ON: &str = "[saga]\napprove_for_me = true\n";
  const OFF: &str = "[saga]\napprove_for_me = false\n";
  const GLOBAL: &str = "config-home/saga/config.toml";

  fn away(steps: &[(&str, &str)]) -> Project {
    let project = Project::new();
    project.write(GLOBAL, ON);
    project.start("ship", &saga_of("Ship", steps));
    project
  }

  fn history(project: &Project) -> String {
    fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap_or_default()
  }

  fn waits(project: &Project) -> usize {
    history(project).matches("Step 1 waits for the user: sign-off: Show it\n").count()
  }

  fn request(project: &Project) -> String {
    let filed = fs::read_dir(project.requests_folder()).unwrap().next().unwrap().unwrap();
    fs::read_to_string(filed.path()).unwrap()
  }

  #[test]
  fn an_approval_passes_the_step_and_every_record_says_who_gave_it() {
    let project = away(&[("Show it", USER), ("After", NEEDS_OK)]);

    let go = project.saga(&["go"]);

    has(
      &go.text,
      "Ship: stopped at step 2 of 2, for the agent\nsince your last answer:\n  reviewed 1. Show it (approved for the user)\nstop: check failed: ",
    );
    let brief = fs::read_to_string(project.root.join("brief.txt")).unwrap();
    let said: Vec<&str> = brief.lines().take(2).collect();
    assert!(said[0].starts_with("Review step 1 of the saga Ship in ") && said[0].ends_with(": Show it"), "{}", said[0]);
    let role = "The user signs off this step and is away, so you answer for them: approve only what they would plainly accept, reject what is wrong, and escalate when it is a matter of taste, cannot be undone or you are unsure, which leaves it to them.";
    assert_eq!(said[1], role);
    has(&history(&project), "Step 1 passed: Show it (approved for the user)\n");
    lacks(&history(&project), "waits for the user");
    assert_eq!(project.requests(), 0);
  }

  #[test]
  fn an_agent_review_s_brief_and_receipt_say_nothing_of_the_user() {
    let project = away(&[("Review it", REVIEW), ("After", NEEDS_OK)]);

    let go = project.saga(&["go"]);

    has(&go.text, "  reviewed 1. Review it (approved)\n");
    lacks(&fs::read_to_string(project.root.join("brief.txt")).unwrap(), "The user signs off this step");
    lacks(&history(&project), "for the user");
  }

  #[test]
  fn a_rejection_goes_to_the_agent_and_the_reviewer_is_asked_again_after_the_fix() {
    let project = away(&[("Show it", USER), ("After", NEEDS_OK)]);
    project.rejects(&["wrong"]);

    let go = project.saga(&["go"]);

    assert_eq!((go.code, project.requests()), (2, 0), "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, round 2, for the agent\nstop: review rejected\n");
    has(&go.text, "finding: 1. quoted.txt:1: wrong (harm: high, rule: it works)\n");
    has(&go.text, "hint: going closes these findings and starts the next review; ");

    project.remove("answer");
    let again = project.saga(&["go"]);

    has(&again.text, "  reviewed 1. Show it (approved for the user, 2 rounds)\n");
    has(
      &project.saga(&["status", "--steps"]).text,
      "  passed  1. Show it (2 rounds)\n    round 1\n      answered 1. quoted.txt:1: wrong (harm: high, rule: it works)\n",
    );
    assert_eq!(project.lines("reviews.txt"), 2);
    lacks(&history(&project), "waits for the user");
  }

  #[test]
  fn an_escalation_asks_the_user_with_the_reason_and_the_reviewer_is_never_asked_again() {
    let project = away(&[("Show it", USER), ("After", NEEDS_OK)]);
    project.escalates("only the user can say");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, for the user\nstop: sign-off: Show it\nid: ");
    has(&go.text, &format!("id: {}\n  left to the user: only the user can say\nprompt: Show it\n", project.id("ship")));
    has(&request(&project), "detail = \"left to the user: only the user can say\"\n");
    has(&history(&project), "Step 1 waits for the user: sign-off: Show it\n");

    project.remove("answer");
    project.saga(&["go"]);
    project.saga(&["reject", "make it red"]);
    let after_reject = project.saga(&["go"]);

    has(&after_reject.text, "for the user\nstop: sign-off: Show it\n");
    lacks(&after_reject.text, "left to the user");
    assert_eq!(project.lines("reviews.txt"), 1);

    project.saga(&["accept"]);
    let passed = history(&project);
    has(&passed, "Step 1 passed: Show it\n");
    lacks(&passed, "(approved for the user)");
  }

  #[test]
  fn a_reviewer_who_gives_no_answer_or_is_not_set_leaves_the_step_to_the_user() {
    let silent = away(&[("Show it", USER)]);
    silent.answer("thinking");
    let unset = away(&[("Show it", USER)]);
    unset.write(".saga/config.toml", "[saga]\nround_cap = 5\n");

    for (project, why) in [(silent, "the reviewer gave no answer"), (unset, "no read hook set: run saga init or add saga.hooks.read to .saga/config.toml")] {
      let go = project.saga(&["go"]);

      assert_eq!(go.code, 0, "{}", go.text);
      has(&go.text, &format!("  left to the user: {}\n", why));
      has(&history(&project), "Step 1 waits for the user: sign-off: Show it\n");
      assert_eq!((project.requests(), project.state("ship").as_str()), (1, "user"));
    }
  }

  #[test]
  fn a_rejection_at_the_round_cap_leaves_the_step_to_the_user() {
    let project = away(&[("Show it", USER)]);
    project.cap(1);
    project.rejects(&["wrong"]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "  left to the user: failed once: review rejected: quoted.txt:1: wrong (harm: high, rule: it works)\n");
    lacks(&go.text, "finding: ");
  }

  #[test]
  fn a_user_only_step_asks_the_user_and_no_other_gate_takes_the_key() {
    let project = away(&[("Show it", USER_ONLY)]);

    let go = project.saga(&["go"]);

    has(&go.text, "stop: sign-off: Show it\n");
    assert_eq!((go.code, project.lines("reviews.txt")), (0, 0));

    project.write("sagas/odd.toml", &saga_of("Odd", &[("Review it", r#"{ gate = "agent_review", user_only = true }"#)]));
    let odd = project.saga(&["start", "odd"]);
    assert_eq!(odd.code, 2, "{}", odd.text);
    has(&odd.text, "user_only");
  }

  #[test]
  fn a_step_made_user_only_while_the_reviewer_works_is_not_passed_by_it() {
    let project = away(&[("Show it", USER)]);
    project.write("slow", "");
    let running = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));
    has(&project.status("ship"), "running: review\n");
    assert_eq!(project.requests(), 0);

    project.write("sagas/ship.toml", &saga_of("Ship", &[("Show it", USER_ONLY)]));
    project.remove("slow");
    finished(running);

    project.saga(&["go"]);
    assert_eq!((project.state("ship").as_str(), project.lines("reviews.txt")), ("user", 1));
    assert_eq!(waits(&project), 1);
  }

  #[test]
  fn a_changed_setting_applies_at_the_next_go() {
    let project = shipping(&[("Show it", USER), ("Second", USER)]);
    project.saga(&["go"]);
    assert_eq!((project.state("ship").as_str(), project.requests()), ("user", 1));

    project.write(GLOBAL, ON);
    project.escalates("ask them");
    project.saga(&["go"]);
    assert_eq!((project.lines("reviews.txt"), project.state("ship").as_str()), (1, "user"));

    project.write(GLOBAL, OFF);
    project.saga(&["accept"]);
    let second = project.saga(&["go"]);

    has(&second.text, "Ship: stopped at step 2 of 2, for the user\n");
    assert_eq!(project.lines("reviews.txt"), 1);
  }

  #[test]
  fn a_setting_turned_off_before_the_review_leaves_one_line_that_the_step_waits() {
    let project = away(&[("Show it", USER)]);
    assert_eq!(waits(&project), 0);

    project.write(GLOBAL, OFF);
    project.saga(&["go", "--saga", "ship"]);
    project.saga(&["go", "--saga", "ship"]);

    assert_eq!((project.state("ship").as_str(), project.lines("reviews.txt"), waits(&project)), ("user", 0, 1));
  }

  #[test]
  fn an_edit_that_hands_a_working_step_to_the_user_leaves_one_line_that_it_waits() {
    let project = shipping(&[("Show it", NEEDS_OK)]);
    project.saga(&["go"]);
    project.write("sagas/ship.toml", &saga_of("Ship", &[("Show it", USER_ONLY)]));

    project.saga(&["go"]);
    project.saga(&["go"]);

    assert_eq!((project.state("ship").as_str(), waits(&project)), ("user", 1));
  }

  #[test]
  fn a_step_the_user_rejected_before_the_setting_came_on_stays_theirs() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);
    project.saga(&["reject", "make it red"]);

    project.write(GLOBAL, ON);
    let go = project.saga(&["go"]);

    has(&go.text, "for the user\nstop: sign-off: Show it\n");
    assert_eq!((project.lines("reviews.txt"), project.requests()), (0, 1));
  }

  #[test]
  fn the_setting_counts_only_in_the_global_config() {
    let project = shipping(&[("Show it", USER)]);
    let features = || project.saga(&["status", "--features"]);
    assert!(features().text.starts_with("approve_for_me off\nbuilder on\n"));
    project.write(GLOBAL, ON);
    assert!(features().text.starts_with("approve_for_me on\nbuilder on\n"));

    let here = fs::canonicalize(&project.root).unwrap();
    project.write(GLOBAL, &format!("{}\n[project.\"{}\".saga]\napprove_for_me = false\n", ON, here.display()));
    assert!(features().text.starts_with("approve_for_me off\n"));

    let global = project.root.join(GLOBAL);
    project.write(GLOBAL, "[saga]\napprove_for_me = \"yes\"\n");
    let odd = features();
    assert_eq!(odd.code, 2);
    has(&odd.text, &format!("approve_for_me in {} takes true or false", global.display()));
    lacks(&odd.text, "cannot read");

    project.write(GLOBAL, OFF);
    for value in ["true", "false"] {
      project.write(".saga/config.toml", &format!("[saga]\napprove_for_me = {}\n", value));
      let local = features();
      assert_eq!(local.code, 2);
      has(&local.text, "approve_for_me in .saga/config.toml belongs in the global config");
      lacks(&local.text, "cannot read");
    }
  }
}

mod broken_and_unowned {
  use super::*;

  #[test]
  fn a_saga_whose_file_is_broken_can_be_ended() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.write("sagas/ship.toml", "version = 1\nname = ");

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);

    assert_eq!(end.code, 0, "{}", end.text);
    has(&end.text, "ended ship\n");
  }

  #[test]
  fn a_saga_whose_file_names_no_known_gate_is_listed_as_the_agent_s() {
    let project = shipping(&[("First", NEEDS_OK)]);

    project.write("sagas/ship.toml", &saga_of("Ship", &[("First", r#"{ gate = "nothing" }"#)]));

    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn an_end_whose_runner_record_cannot_be_removed_says_so_and_finishes_once_it_can() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.write(".saga/state/ship.runners/kept", "");

    let blocked = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);
    fs::remove_dir_all(project.root.join(".saga/state/ship.runners")).unwrap();
    let after = project.saga(&["status", "--list"]);

    has(&blocked.text, "cannot remove .saga/state/ship.runners");
    lacks(&after.text, "ship ");
  }

  #[test]
  fn stopping_and_driving_with_no_saga_started() {
    let project = Project::new();

    let stop = project.saga(&["stop"]);
    let driver = finished(project.spawn(&["go", "--session", "s1"]));

    assert_eq!(stop.code, 2, "{}", stop.text);
    has(&stop.text, "no saga is started");
    assert_eq!((driver.code, driver.text.as_str()), (0, ""));
  }

  #[test]
  fn a_reject_by_id_with_no_reason_is_refused() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);
    let id = project.id("ship");

    let refused = project.saga(&["reject", "--id", &id]);

    assert_eq!(refused.code, 2, "{}", refused.text);
    has(&refused.text, "a reject needs its reason");
    assert_eq!(project.id("ship"), id);
  }

  #[test]
  fn a_session_reads_its_own_saga_then_names_who_drives_the_others() {
    let project = shipping(&[("First", NEEDS_OK)]);
    finished(project.spawn(&["go", "--session", "s1"]));
    project.start("other", &saga_of("Other", &[("First", NEEDS_OK)]));
    project.saga(&["go", "--saga", "other", "--session", "s2"]);

    let read = project.saga(&["status", "--session", "s1"]);

    has(&read.text, "Ship: stopped at step 1 of 1, for the agent\n");
    has(&read.text, "\n\nowned by s2: other\n");
  }
}

mod late_answers {
  use super::*;

  const STATE: &str = ".saga/state/ship.toml";

  fn reviewing(reviewers: &str) -> (Project, Running) {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.write(".saga/config.toml", &format!("[saga]\nround_cap = 5\nhooks.read = {}\n", reviewers));
    project.write("slow", "");
    let running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()), "no reviewer started");
    (project, running)
  }

  fn rewrite(project: &Project, change: impl FnOnce(&mut toml::Table)) {
    let path = project.root.join(STATE);
    let mut state: toml::Table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    change(&mut state);
    // saga reads this file while the test runs, so it is replaced whole, as saga does.
    let whole = path.with_extension("rewritten");
    fs::write(&whole, toml::to_string(&state).unwrap()).unwrap();
    fs::rename(whole, path).unwrap();
  }

  #[test]
  fn a_reviewer_answering_after_its_vote_was_recorded_leaves_that_vote() {
    let (project, running) = reviewing(r#""sh reviewer.sh""#);
    rewrite(&project, |state| {
      let vote = "verdict = \"reject\"\nfindings = [{ rule = \"it works\", at = \"quoted.txt:1\", lines = \"a quoted line\", problem = \"the first vote\", level = \"certain\", harm = \"high\" }]";
      let vote = toml::Value::Table(toml::from_str(vote).unwrap());
      state["running"].as_table_mut().unwrap().insert(String::from("answer"), vote);
    });
    project.remove("slow");

    let run = finished(running);

    has(&run.text, "for the agent");
    has(&run.text, "quoted.txt:1: the first vote");
  }
}

mod editing {
  use super::*;

  const TWO: &[(&str, &str)] = &[("Show it", USER), ("After", NEEDS_OK)];

  fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
      for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
          folders.push(path);
        } else {
          found.push((path.clone(), fs::read(&path).unwrap_or_default()));
        }
      }
    }
    found.sort();
    found
  }

  fn edited(project: &Project) -> String {
    let text = fs::read_to_string(project.root.join("sagas/ship.toml")).unwrap();
    project.write("sagas/ship.toml", &text.replace("prompt = \"After\"", "prompt = \"Afterwards\""));
    text
  }

  #[test]
  fn an_edit_asks_nobody_and_going_takes_it() {
    let project = shipping(&[("First", NEEDS_OK), ("After", PASS)]);
    project.saga(&["go"]);
    edited(&project);

    let status = project.status("ship");
    let go = project.saga(&["go", "--saga", "ship"]);

    has(&status, "Ship: stopped at step 1 of 2, for the agent\nstop: check failed: ");
    has(&go.text, "took the edited saga\n");
    has(&go.text, "Ship: stopped at step 1 of 2, for the agent\n");
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn reading_an_edit_writes_nothing() {
    let project = shipping(&[("First", NEEDS_OK), ("After", PASS)]);
    project.saga(&["go"]);
    edited(&project);
    let before = files(&project.root);

    let status = project.saga(&["status"]);

    assert_eq!(status.code, 1, "{}", status.text);
    assert!(files(&project.root) == before);
  }

  #[test]
  fn an_edit_leaves_the_question_a_step_asked() {
    let project = shipping(TWO);
    project.saga(&["go"]);
    edited(&project);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "took the edited saga\n");
    has(&project.status("ship"), "stop: sign-off: Show it\n");
  }

  fn failed_once_counted() -> Project {
    let project = Project::new();
    project.cap(2);
    project.start("ship", &saga_of("Ship", &[("First", NEEDS_OK), ("After", PASS)]));
    project.saga(&["go"]);
    project.saga(&["go"]);
    assert_eq!(project.state("ship"), "agent");
    project
  }

  #[test]
  fn an_edit_keeps_the_active_step_s_failure_count() {
    let project = failed_once_counted();
    edited(&project);

    let go = project.saga(&["go"]);

    has(&go.text, "stop: stuck: failed 2 times, the last: ");
  }

  #[test]
  fn an_edit_leaves_a_stuck_step_stuck() {
    let project = failed_once_counted();
    project.saga(&["go"]);
    let title = |text: String| text.lines().find(|line| line.starts_with("stop: stuck: ")).map(String::from);
    let before = title(project.status("ship"));
    edited(&project);

    assert!(before.is_some());
    assert_eq!(title(project.status("ship")), before);
  }

  #[test]
  fn an_edit_that_hands_the_asking_step_to_a_check_takes_its_question_along() {
    let project = shipping(TWO);
    project.saga(&["go"]);
    let text = fs::read_to_string(project.root.join("sagas/ship.toml")).unwrap();
    project.write("sagas/ship.toml", &text.replacen(USER, PASS, 1));

    let go = project.saga(&["go"]);

    has(&go.text, "took the edited saga\npassed step 1\n");
    lacks(&project.status("ship"), "sign-off");
  }

  #[test]
  fn an_edit_that_turns_an_escalated_review_into_a_check_runs_the_check() {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.escalates("which export format?");
    project.saga(&["go"]);
    let text = fs::read_to_string(project.root.join("sagas/ship.toml")).unwrap();
    project.write("sagas/ship.toml", &text.replacen(REVIEW, PASS, 1));

    let go = project.saga(&["go"]);

    has(&go.text, "took the edited saga\npassed step 1\n");
    lacks(&project.status("ship"), "escalated");
  }

  #[test]
  fn an_edit_that_removes_the_asking_step_takes_its_question_along() {
    let project = shipping(TWO);
    project.saga(&["go"]);
    let text = fs::read_to_string(project.root.join("sagas/ship.toml")).unwrap();
    let blocks: Vec<&str> = text.split("[[step]]").collect();
    project.write("sagas/ship.toml", &format!("{}[[step]]{}", blocks[0], blocks[2]));

    let go = project.saga(&["go"]);

    has(&go.text, "took the edited saga\n  removes Show it: waiting on you\n");
    has(&go.text, "Ship: stopped at step 1 of 1, for the agent\n");
    lacks(&project.status("ship"), "sign-off");
  }
}

mod pausing {
  use super::*;

  #[test]
  fn a_paused_saga_goes_on_only_when_named() {
    let project = shipping(&[("First", r#"{ gate = "command_succeed", run = "echo run >> runs.txt" }"#)]);

    let stop = project.saga(&["stop"]);
    let bare = project.saga(&["go"]);
    let runs_after_bare = project.lines("runs.txt");
    let session = finished(project.spawn(&["go", "--session", "s1"]));
    let runs_after_session = project.lines("runs.txt");
    let named = project.saga(&["go", "--saga", "ship"]);

    assert_eq!((stop.code, stop.text.lines().next()), (0, Some("Ship: paused at step 1 of 1")));
    assert_eq!(bare.code, 0, "{}", bare.text);
    has(&bare.text, "Ship: paused at step 1 of 1\n");
    has(&bare.text, "hint: saga go --saga ship takes it up again where it stopped\n");
    assert_eq!(session.code, 0, "{}", session.text);
    assert_eq!((runs_after_bare, runs_after_session), (0, 0));
    assert_eq!(named.code, 0, "{}", named.text);
    assert_eq!(project.lines("runs.txt"), 1);
  }

  #[test]
  fn a_paused_saga_reads_paused_and_status_exits_1() {
    let project = shipping(&[("First", PASS)]);
    project.saga(&["stop", "--saga", "ship"]);

    let status = project.saga(&["status"]);

    assert_eq!(project.state("ship"), "paused");
    assert_eq!(status.code, 1, "{}", status.text);
    assert!(status.text.ends_with("next: tell the user the saga is paused, then stop\n"), "{}", status.text);
  }

  #[test]
  fn pausing_twice_changes_nothing() {
    let project = shipping(&[("First", PASS)]);
    let first = project.saga(&["stop"]);

    let second = project.saga(&["stop"]);

    assert_eq!((second.code, second.text), (0, first.text));
  }

  #[test]
  fn a_pause_during_a_gate_returns_at_once_and_lets_it_finish() {
    let project = shipping(&[("Review it", REVIEW), ("After", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);
    project.write("slow", "");
    let child = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));

    let stop = finished(project.spawn(&["stop"]));
    let during = project.status("ship");
    let state_during = project.state("ship");
    project.remove("slow");
    let go = finished(child);

    assert_eq!(stop.code, 0, "{}", stop.text);
    has(&stop.text, "Ship: pauses once the review of step 1 finishes\n");
    has(&during, "running: review (pauses after it)\n");
    assert_eq!(state_during, "running");
    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "passed step 1");
    assert_eq!(project.state("ship"), "paused");
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn lifting_a_pause_shows_the_stop_under_it_rather_than_answering_it() {
    let project = shipping(&[("First", r#"{ gate = "command_succeed", run = "echo run >> runs.txt; test -f ok" }"#)]);
    project.saga(&["go"]);
    project.saga(&["stop"]);

    let go = project.saga(&["go", "--saga", "ship"]);

    assert_eq!(go.code, 2, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 1, for the agent\nstop: check failed: ");
    assert_eq!(project.lines("runs.txt"), 1);
  }

  #[test]
  fn a_saga_that_cannot_pause_says_why() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("Show it", USER)]));
    let waiting = project.saga(&["stop"]);
    project.saga(&["accept"]);
    project.saga(&["go"]);
    let complete = project.saga(&["stop"]);
    project.start("dock", &saga_of("Dock", &[("Show it", USER)]));
    let several = project.saga(&["stop"]);

    assert_eq!((waiting.code, complete.code, several.code), (2, 2, 2));
    has(&waiting.text, "ship already waits for the user\n");
    has(&complete.text, "ship is complete\n");
    has(&several.text, "several sagas are started: name one with --saga\n");
  }
}

mod stopped_by_the_user {
  use super::*;

  const FAILS: &str = r#"{ gate = "command_succeed", run = "echo run >> runs.txt; test -f ok" }"#;

  fn held(steps: &[(&str, &str)]) -> Project {
    let project = shipping(steps);
    let stop = project.saga(&["stop", "--hold"]);
    assert_eq!((stop.code, stop.text.lines().next()), (0, Some("Ship: stopped by the user at step 1 of 1")), "{}", stop.text);
    project
  }

  #[test]
  fn an_agent_s_go_starts_nothing_and_lifts_nothing() {
    let project = held(&[("First", FAILS)]);

    for go in [&["go", "--saga", "ship"][..], &["go"], &["go", "--saga", "ship", "--carry-on"]] {
      let go = project.saga(go);
      assert_eq!(go.code, 0, "{}", go.text);
      has(&go.text, "Ship: stopped by the user at step 1 of 1\n");
      has(&go.text, "hint: only the user lets it go on, in the window; saga go starts nothing until then\n");
      assert!(go.text.ends_with("next: stop, and wait for the user\n"), "{}", go.text);
    }
    let status = project.saga(&["status"]);

    assert_eq!((status.code, project.state("ship").as_str(), project.lines("runs.txt")), (3, "held", 0));
  }

  #[test]
  fn a_running_review_finishes_before_the_saga_stops() {
    let project = shipping(&[("Review it", REVIEW), ("After", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);
    project.write("slow", "");
    let child = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));

    let stop = project.saga(&["stop", "--hold"]);
    let during = project.status("ship");
    project.remove("slow");
    let go = finished(child);

    has(&stop.text, "Ship: stops once the review of step 1 finishes\n");
    has(&during, "running: review (stops after it, by the user)\n");
    has(&go.text, "passed step 1");
    has(&go.text, "Ship: stopped by the user at step 2 of 2\n");
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn resuming_wakes_the_agent_with_the_stop_it_was_told_of_before() {
    let project = shipping(&[("First", FAILS)]);
    let told = finished(project.spawn(&["go", "--session", "s1"]));
    project.saga(&["stop", "--hold"]);
    let driver = project.spawn(&["go", "--session", "s1"]);
    assert!(eventually(|| driver.stdout.text().contains("waiting for the user\n")), "{}", driver.stdout.text());

    let resume = project.saga(&["resume"]);
    let woken = finished(driver);

    assert_eq!((told.code, resume.text.as_str()), (2, "Ship: goes on from step 1 of 1\n"));
    assert_eq!(woken.code, 2, "{}", woken.text);
    has(&woken.text, "Ship: stopped at step 1 of 1, for the agent\nstop: check failed: ");
    assert_eq!(project.lines("runs.txt"), 1);
  }

  #[test]
  fn resuming_with_nobody_waiting_says_so_and_lifts_a_pause_too() {
    let project = held(&[("First", PASS)]);
    let resume = project.saga(&["resume"]);
    let again = project.saga(&["resume"]);
    project.saga(&["stop"]);
    let paused = project.saga(&["resume", "--saga", "ship"]);

    let said = "Ship: goes on from step 1 of 1\nno agent is waiting to go on: tell yours to run saga go\n";
    assert_eq!((resume.code, resume.text.as_str(), paused.text.as_str()), (0, said, said));
    assert_eq!(again.code, 2);
    has(&again.text, "ship is not stopped\n");
    assert_eq!(project.saga(&["go"]).code, 0);
  }

  #[test]
  fn resuming_during_a_gate_takes_the_stop_back() {
    let project = shipping(&[("Review it", REVIEW), ("After", r#"{ gate = "command_succeed", run = "touch ran" }"#)]);
    project.write("slow", "");
    let child = project.spawn(&["go"]);
    assert!(eventually(|| project.root.join("reviewing").exists()));
    project.saga(&["stop", "--hold"]);

    let resume = project.saga(&["resume"]);
    let during = project.status("ship");
    project.remove("slow");
    let go = finished(child);

    assert_eq!((resume.code, resume.text.lines().next()), (0, Some("Ship: goes on from step 1 of 2")), "{}", resume.text);
    has(&during, "running: review\n");
    has(&go.text, "Ship: complete\n");
    assert!(project.root.join("ran").exists());
  }

  #[test]
  fn the_time_of_the_stop_is_told_as_the_last_work_and_as_its_end() {
    let project = held(&[("First", PASS)]);

    let worked = project.saga(&["status", "--worked"]);

    let (at, until) = worked.text.strip_prefix("ship worked ").and_then(|times| times.trim_end().split_once(" until ")).unwrap_or_default();
    assert!(worked.code == 0 && at == until && at.parse::<u64>().is_ok_and(|at| at > 0), "{}", worked.text);
  }
}

mod past_a_question {
  use super::*;

  const RAN: &str = r#"{ gate = "command_succeed", run = "echo $SAGA_CHECK >> runs.txt" }"#;

  fn entry(id: &str, needs: Option<&str>, check: &str) -> String {
    let needs = needs.map_or(String::new(), |needs| format!("needs = [{}]\n", needs));
    format!("\n[[step]]\nid = \"{}\"\n{}prompt = \"Work {}\"\ncheck = {}\n", id, needs, id, check)
  }

  fn started(entries: &[String]) -> Project {
    let project = Project::new();
    project.start("ship", &format!("version = 1\nname = \"Ship\"\n{}", entries.concat()));
    project
  }

  fn asked(project: &Project) -> String {
    let text = project.status("ship");
    let line = text.lines().find(|line| line.starts_with("meanwhile: ")).unwrap_or_else(|| panic!("no question in {}", text));
    String::from(line.rsplit_once('(').unwrap().1.trim_end_matches(')'))
  }

  #[test]
  fn a_chapter_that_writes_no_needs_waits_behind_the_question() {
    let project = started(&[entry("show", None, USER), entry("next", None, RAN), entry("told", Some("\"next\""), RAN)]);

    let go = project.saga(&["go"]);

    assert_eq!((go.code, project.state("ship").as_str(), project.lines("runs.txt")), (0, "user", 0), "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 3, for the user\n");
  }

  #[test]
  fn a_chapter_whose_needs_have_passed_goes_on_and_the_question_stays_open() {
    let project = started(&[entry("show", None, USER), entry("next", None, RAN), entry("docs", Some(""), NEEDS_OK)]);

    let go = project.saga(&["go"]);
    let asked = asked(&project);
    let steps = project.saga(&["status", "--steps"]);

    has(&go.text, "Ship: stopped at step 3 of 3, for the agent\n");
    has(&go.text, &format!("meanwhile: step 1 waits for the user: Work show ({})\n", asked));
    assert_eq!(project.state("ship"), "agent");
    has(&steps.text, "  waiting 1. Work show\n  locked  2. Work next\n");
    has(&steps.text, "  active  3. Work docs\n");
    let history = fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap();
    has(&history, "Went on to step 3 while step 1 waits for the user");
  }

  #[test]
  fn an_accept_is_taken_up_once_the_chapter_that_went_on_ends() {
    let project = started(&[entry("show", None, USER), entry("next", None, RAN), entry("docs", Some(""), NEEDS_OK)]);
    project.saga(&["go"]);

    let accept = project.saga(&["accept", "--id", &asked(&project)]);
    let during = project.status("ship");
    let again = project.saga(&["accept"]);
    project.write("ok", "");
    let go = project.saga(&["go"]);

    has(&accept.text, "accepted step 1, taken up once this chapter ends\n");
    has(&during, "stopped at step 3 of 3, for the agent\n");
    has(&during, "meanwhile: step 1 was accepted, taken up once this chapter ends\n");
    assert_eq!(again.code, 2, "{}", again.text);
    has(&go.text, "Ship: complete\n");
    assert_eq!((project.state("ship").as_str(), project.lines("runs.txt")), ("complete", 1));
  }

  #[test]
  fn a_reject_is_handed_to_the_agent_once_the_chapter_that_went_on_ends() {
    let project = started(&[entry("show", None, USER), entry("next", None, RAN), entry("docs", Some(""), NEEDS_OK)]);
    project.saga(&["go"]);

    let reject = project.saga(&["reject", "--id", &asked(&project), "make it blue"]);
    project.write("ok", "");
    let go = project.saga(&["go"]);

    has(&reject.text, "rejected step 1: make it blue, taken up once this chapter ends\n");
    has(&go.text, "Ship: stopped at step 1 of 3, round 2, for the agent\n");
    has(&go.text, "make it blue");
    assert_eq!(project.lines("runs.txt"), 0);
  }

  #[test]
  fn an_unanswered_question_is_asked_again_once_nothing_else_may_go_on() {
    let project = started(&[entry("show", None, USER), entry("docs", Some(""), RAN), entry("more", Some("\"docs\""), RAN), entry("last", Some("\"show\""), RAN)]);

    let go = project.saga(&["go"]);
    let accept = project.saga(&["accept"]);
    let after = project.saga(&["go"]);

    has(&go.text, "Ship: stopped at step 1 of 4, for the user\n");
    assert_eq!((project.lines("runs.txt"), accept.code), (3, 0), "{} {} {}", go.text, accept.text, after.text);
    assert_eq!(project.state("ship"), "complete");
  }

  #[test]
  fn a_second_question_met_on_the_way_stops_the_run() {
    let project = started(&[entry("show", None, USER), entry("ask", Some(""), USER), entry("docs", Some(""), RAN)]);

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: stopped at step 2 of 3, for the user\n");
    has(&go.text, "meanwhile: step 1 waits for the user: ");
    assert_eq!(project.lines("runs.txt"), 0);
  }

  #[test]
  fn a_failed_check_and_a_rejected_review_are_never_gone_on_past() {
    for (check, stop) in [(NEEDS_OK, "stop: check failed: "), (REVIEW, "stop: review rejected\n")] {
      let first = started(&[entry("work", None, check), entry("docs", Some(""), RAN)]);
      let ahead = started(&[entry("show", None, USER), entry("work", Some(""), check), entry("docs", Some(""), RAN)]);
      for (project, step) in [(first, "Ship: stopped at step 1 of 2, "), (ahead, "Ship: stopped at step 2 of 3, ")] {
        project.rejects(&["wrong"]);

        let go = project.saga(&["go"]);

        has(&go.text, step);
        has(&go.text, stop);
        assert_eq!((project.state("ship").as_str(), project.lines("runs.txt")), ("agent", 0), "{}", go.text);
      }
    }
  }

  #[test]
  fn a_stop_by_the_user_holds_the_chapter_that_went_on_too() {
    let project = started(&[entry("show", None, USER), entry("docs", Some(""), NEEDS_OK)]);
    project.saga(&["go"]);
    project.saga(&["stop", "--hold"]);
    project.write("ok", "");

    let go = project.saga(&["go"]);

    has(&go.text, "Ship: stopped by the user at step 2 of 2\n");
  }

  #[test]
  fn an_edit_that_drops_the_question_leaves_the_chapter_that_went_on() {
    let entries = [entry("show", None, USER), entry("docs", Some(""), NEEDS_OK)];
    let project = started(&entries);
    project.saga(&["go"]);
    project.write("sagas/ship.toml", &format!("version = 1\nname = \"Ship\"\n{}", entries[1]));
    project.write("ok", "");

    let go = project.saga(&["go"]);

    assert!(!go.text.contains("meanwhile: "), "{}", go.text);
    assert_eq!(project.state("ship"), "complete", "{}", go.text);
  }
}

// A Mac starts the program at the path it ran from, so there an update has to leave one.
#[cfg(not(target_os = "macos"))]
mod updating {
  use super::*;

  #[test]
  fn a_run_whose_program_was_replaced_still_starts_its_review() {
    let project = shipping(&[("Update it", r#"{ gate = "command_succeed", run = "rm bin/saga" }"#), ("Review it", REVIEW)]);
    let program = project.root.join("bin/saga");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    // Copied by another process, since a test forking while this one holds the copy open for writing would make starting it fail.
    assert!(Command::new("cp").arg(env!("CARGO_BIN_EXE_saga")).arg(&program).status().unwrap().success());

    let go = Run::from(project.command_of(&program, &["go"]).output().unwrap());

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "passed step 1\npassed step 2\n");
  }
}

mod the_session_driver {
  use super::*;

  #[test]
  fn a_driver_reports_a_stop_once_and_never_reruns_it() {
    let project = shipping(&[("First", r#"{ gate = "command_succeed", run = "echo run >> runs.txt; test -f ok" }"#)]);

    let first = finished(project.spawn(&["go", "--session", "s1"]));
    let second = finished(project.spawn(&["go", "--session", "s1"]));

    assert_eq!(first.code, 2, "{}", first.text);
    has(&first.text, "Ship: stopped at step 1 of 1, for the agent\n");
    assert_eq!(second.code, 0, "{}", second.text);
    assert_eq!(project.lines("runs.txt"), 1);
  }

  #[test]
  fn of_drivers_started_during_a_check_one_waits_and_none_runs_it_again() {
    let check = r#"{ gate = "command_succeed", run = "echo run >> runs.txt; while test -f slow; do sleep 0.05; done; test -f ok" }"#;
    let project = shipping(&[("First", check)]);
    project.write("slow", "");
    let first = project.spawn(&["go", "--session", "s1"]);
    assert!(eventually(|| project.lines("runs.txt") == 1));

    let mut later = project.spawn(&["go", "--session", "s1"]);
    for _ in 0..2 {
      let before = queued(&project, first.child.id());
      let newer = project.spawn(&["go", "--session", "s1"]);
      assert!(eventually(|| queued(&project, first.child.id()) != before));
      let replaced = finished(std::mem::replace(&mut later, newer));
      assert_eq!((replaced.code, replaced.text.as_str()), (0, ""));
    }
    project.remove("slow");
    let ends = [finished(first), finished(later)];

    has(&ends[0].text, "Ship: stopped at step 1 of 1, for the agent\n");
    assert_eq!(ends.map(|run| run.code), [2, 0]);
    assert_eq!(project.lines("runs.txt"), 1);
  }

  fn queued(project: &Project, running: u32) -> String {
    let root = fs::canonicalize(&project.root).unwrap();
    let owner = project.root.join("state-home/saga").join(root.strip_prefix("/").unwrap()).join("waits/s1.owner");
    let mut text = String::new();
    let another = || {
      fs::read_to_string(&owner).is_ok_and(|owner| {
        text = owner;
        text.split(' ').next() != Some(running.to_string().as_str())
      })
    };
    assert!(eventually(another), "no second driver ever queued");
    text
  }

  #[test]
  fn a_driver_reports_a_stuck_step_once_and_never_tries_it_again() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.escalates("should search match labels");

    let first = finished(project.spawn(&["go", "--session", "s1"]));
    let second = finished(project.spawn(&["go", "--session", "s1"]));

    assert_eq!(first.code, 2, "{}", first.text);
    has(&first.text, "stop: stuck: should search match labels\n");
    assert_eq!((second.code, project.lines("reviews.txt")), (0, 1), "{}", second.text);
  }

  fn waiting(project: &Project) -> Running {
    let running = project.spawn(&["go", "--session", "s1"]);
    assert!(eventually(|| running.stdout.text().contains("waiting for the user\n")), "the driver never waited:\n{}", running.stdout.text());
    running
  }

  #[test]
  fn another_tool_s_press_wakes_the_agent_with_every_saga_it_drives() {
    use std::io::Write;
    let project = shipping(&[("Show it", USER)]);
    project.start("other", &saga_of("Other", &[("Show it", USER)]));
    let child = waiting(&project);
    let root = fs::canonicalize(&project.root).unwrap();
    let presses = project.root.join("state-home/saga").join(root.strip_prefix("/").unwrap()).join("presses.log");

    fs::OpenOptions::new()
      .create(true)
      .append(true)
      .open(presses)
      .unwrap()
      .write_all(b"1\tcanon\ta1\tchanged\tcanon.toml\taccept\tacted\n")
      .unwrap();
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "Other: stopped at step 1 of 1, for the user\n");
    has(&run.text, "\n\nShip: stopped at step 1 of 1, for the user\n");
  }

  #[test]
  fn a_reject_wakes_the_agent_with_its_reason() {
    let project = shipping(&[("Show it", USER)]);
    let child = waiting(&project);

    project.saga(&["reject", "the empty state needs a message"]);
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "the user rejected step 1: the empty state needs a message\nShip: stopped at step 1 of 1, round 2, for the agent\n");
  }

  #[test]
  fn an_accept_lets_the_driver_go_on_to_the_next_stop() {
    let project = shipping(&[("Show it", USER), ("After", NEEDS_OK)]);
    let child = waiting(&project);

    project.saga(&["accept"]);
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "Ship: stopped at step 2 of 2, for the agent\n");
  }
}

mod reading {
  use super::*;

  #[test]
  fn the_list_names_each_saga_its_state_and_its_run() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("First", NEEDS_OK)]));
    project.start("dock", &saga_of("Dock", &[("Show it", USER)]));
    project.start("anchor", &saga_of("Anchor", &[("First", PASS)]));
    project.saga(&["go"]);

    let list = project.saga(&["status", "--list"]);

    assert_eq!(list.code, 0, "{}", list.text);
    let lines: Vec<Vec<&str>> = list.text.lines().map(|line| line.split(' ').collect()).collect();
    let heads: Vec<&[&str]> = lines.iter().map(|line| &line[..3]).collect();
    assert_eq!(heads, [["anchor", "complete", "run"], ["dock", "user", "run"], ["ship", "agent", "run"]]);
    assert!(lines.iter().all(|line| line.len() == 4 && line[3].bytes().all(|byte| byte.is_ascii_digit())), "{}", list.text);
  }

  #[test]
  fn status_exits_by_whoever_the_work_waits_on() {
    let project = Project::new();
    let none = project.saga(&["status"]);
    project.start("ship", &saga_of("Ship", &[("Show it", USER), ("After", PASS)]));
    let user = project.saga(&["status"]);
    project.saga(&["accept"]);
    let running = project.saga(&["status"]);
    project.saga(&["go"]);
    let complete = project.saga(&["status"]);

    assert_eq!((none.code, user.code, running.code, complete.code), (2, 3, 1, 0));
    assert_eq!(complete.text, "Ship: complete\n");
  }

  #[test]
  fn the_step_list_shows_what_the_active_step_asks() {
    let project = shipping(&[("First", PASS), ("Show it", USER), ("After", PASS)]);
    project.saga(&["go"]);

    let steps = project.saga(&["status", "--steps", "--saga", "ship"]);

    assert_eq!(steps.code, 3, "{}", steps.text);
    let wanted = format!(
      "Ship\n  passed  1. First\n  active  2. Show it\n    stop     sign-off: Show it\n    asks     sign-off {}\n  locked  3. After\n",
      project.id("ship")
    );
    assert_eq!(steps.text, wanted);
  }

  #[test]
  fn the_replaced_commands_are_gone() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["go"]);

    for args in [&["current"][..], &["list"], &["retry"], &["resolve", "1"], &["decline", "1", "why"], &["unlock", "x", "approve"], &["decide", "x", "accept"]] {
      let run = project.saga(args);
      assert_eq!(run.code, 2, "{:?}: {}", args, run.text);
      has(&run.text, "usage: saga ");
    }
    assert_eq!(project.state("ship"), "agent");
  }
}

mod order {
  use super::*;

  const PASS: &str = r#"{ gate = "command_succeed", run = "true" }"#;
  const REVIEW: &str = r#"{ gate = "agent_review" }"#;

  fn entry(id: &str, needs: &str, check: &str) -> String {
    format!("\n[[step]]\nid = \"{}\"\n{}prompt = \"Work {}\"\ncheck = {}\n", id, needs, id, check)
  }

  fn saga_with(entries: &[String]) -> String {
    format!("version = 1\nname = \"Order\"\n{}", entries.concat())
  }

  fn reviewing(needs: &str) -> Project {
    let project = Project::new();
    project.start("order", &saga_with(&[entry("a", "", PASS), entry("b", needs, REVIEW), entry("c", "", PASS)]));
    project.rejects(&["not yet"]);
    let run = project.saga(&["go", "--saga", "order"]);
    assert_eq!(run.code, 2, "{}", run.text);
    project
  }

  #[test]
  fn unfinished_work_never_goes_before_work_that_has_begun_whatever_it_needs() {
    for needs in ["", "needs = []\n", "needs = [\"a\"]\n"] {
      let project = reviewing(needs);
      let state = fs::read_to_string(project.root.join(".saga/state/order.toml")).unwrap();
      project.write("sagas/order.toml", &saga_with(&[entry("a", "", PASS), entry("n", "", PASS), entry("b", needs, REVIEW), entry("c", "", PASS)]));

      let gone = project.saga(&["go"]);
      let linted = project.saga(&["lint", "order"]);

      let refusal = "entry b has begun, so n cannot go before it: put n after it";
      assert_eq!(gone.code, 2, "{}", gone.text);
      has(&gone.text, refusal);
      assert_eq!(linted.code, 2, "{}", linted.text);
      has(&linted.text, &format!("error: {}", refusal));
      assert_eq!(fs::read_to_string(project.root.join(".saga/state/order.toml")).unwrap(), state);
    }
  }

  #[test]
  fn work_added_after_the_active_entry_waits_its_turn_and_keeps_the_round() {
    let project = reviewing("");
    project.write("sagas/order.toml", &saga_with(&[entry("a", "", PASS), entry("b", "", REVIEW), entry("n", "", PASS), entry("c", "", PASS)]));

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 1, "{}", run.text);
    has(&project.status("order"), "Order: stopped at step 2 of 4, round 2, for the agent");
    has(&project.saga(&["status", "--steps"]).text, "  locked  3. Work n\n");
  }

  #[test]
  fn steps_added_to_the_last_passed_entry_of_a_complete_saga_reopen_it_at_the_first() {
    let project = Project::new();
    let chapter = |steps: &[(&str, &str)]| saga_of("Part", steps);
    project.write("chapters/part.toml", &chapter(&[("Work b", PASS)]));
    let included = "\n[[step]]\nid = \"b\"\nsaga = \"part\"\n";
    project.start("order", &saga_with(&[entry("a", "", PASS), String::from(included)]));
    assert_eq!(project.saga(&["go", "--saga", "order"]).code, 0);
    assert_eq!(project.state("order"), "complete");
    project.write("chapters/part.toml", &chapter(&[("Work b", PASS), ("More b", REVIEW)]));

    let run = project.saga(&["status"]);

    assert_eq!(run.code, 1, "{}", run.text);
    has(&project.status("order"), "Order: running step 3 of 3");
    has(&project.saga(&["status", "--steps"]).text, "  active  3. More b\n");
  }

  #[test]
  fn steps_added_to_two_passed_entries_put_in_another_order_are_refused() {
    let project = Project::new();
    let include = |id: &str| format!("\n[[step]]\nid = \"{}\"\nneeds = []\nsaga = \"{}\"\n", id, id);
    for id in ["a", "b"] {
      project.write(&format!("chapters/{}.toml", id), &saga_of("Part", &[("Work", PASS)]));
    }
    project.start("order", &saga_with(&[include("a"), include("b")]));
    assert_eq!(project.saga(&["go", "--saga", "order"]).code, 0);
    let state = fs::read_to_string(project.root.join(".saga/state/order.toml")).unwrap();
    for id in ["a", "b"] {
      project.write(&format!("chapters/{}.toml", id), &saga_of("Part", &[("Work", PASS), ("More", PASS)]));
    }
    project.write("sagas/order.toml", &saga_with(&[include("b"), include("a")]));

    let run = project.saga(&["go"]);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "entry b has passed: put the new steps in an entry of their own after the last one that passed");
    assert_eq!(fs::read_to_string(project.root.join(".saga/state/order.toml")).unwrap(), state);
  }
}

mod evidence {
  use super::*;

  const FOUND: &str = "a quoted line";
  const MISSING: &str = "a line that was never there";

  fn finding(problem: &str, lines: &str, level: &str) -> String {
    format!(r#"{{"rule": "it works", "at": "quoted.txt:1", "lines": "{}", "problem": "{}", "level": "{}", "harm": "high"}}"#, lines, problem, level)
  }

  fn rejection(findings: &[String]) -> String {
    format!("{{\"verdict\": \"reject\", \"id\": \"ID\", \"findings\": [{}]}}\n", findings.join(", "))
  }

  fn reviewed(findings: &[String]) -> Project {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.write("answer", &rejection(findings));
    project
  }

  fn judged(project: &Project, judged: &str) {
    project.write("opinion", &format!("{{\"id\": \"ID\", \"judged\": [{}]}}\n", judged));
  }

  fn read(project: &Project, path: &str) -> String {
    fs::read_to_string(project.root.join(path)).unwrap_or_default()
  }

  fn go(project: &Project) -> String {
    project.saga(&["go", "--saga", "ship"]).text
  }

  fn steps(project: &Project) -> String {
    project.saga(&["status", "--saga", "ship", "--steps"]).text
  }

  fn log(project: &Project) -> String {
    project.saga(&["status", "--saga", "ship", "--agent-output", "--step", "1"]).text
  }

  #[test]
  fn the_worst_finding_is_listed_first_whatever_the_reviewer_s_order() {
    let harm = |harm: &str, problem: &str| finding(problem, FOUND, "certain").replace("high", harm);
    let project = reviewed(&[harm("low", "one"), harm("medium", "two"), harm("high", "three")]);

    let run = go(&project);

    has(
      &run,
      "finding: 1. quoted.txt:1: three (harm: high, rule: it works)\nfinding: 2. quoted.txt:1: two (harm: medium, rule: it works)\nfinding: 3. quoted.txt:1: one (harm: low, rule: it works)\n",
    );
  }

  #[test]
  fn a_quote_not_in_the_file_goes_back_and_the_second_answer_replaces_the_first() {
    let project = reviewed(&[finding("one", MISSING, "certain"), finding("two", FOUND, "certain")]);
    project.write("resent", &rejection(&[finding("three", FOUND, "certain")]));

    let run = go(&project);

    has(&run, "finding: 1. quoted.txt:1: three (harm: high, rule: it works)\n\nhint: ");
    let sent = read(&project, "sent-back.txt");
    has(&sent, "\nnot found: quoted.txt:1: one (harm: high, rule: it works)\nThe brief again:\n\nReview step 1");
    assert!(!sent.contains("two"), "{}", sent);
    has(&log(&project), " sent back\n");
  }

  #[test]
  fn a_quote_still_not_in_the_file_is_skipped_and_the_step_passes_saying_so() {
    let project = reviewed(&[finding("one", MISSING, "certain")]);
    project.write("resent", &rejection(&[finding("one", MISSING, "certain")]));

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved, 1 finding skipped)\n");
    has(&steps(&project), "    round 1\n      skipped  1. quoted.txt:1: one (harm: high, rule: it works): the quoted lines are not in quoted.txt\n");
    has(&log(&project), "\nsaga: skipped: quoted.txt:1: one (harm: high, rule: it works): the quoted lines are not in quoted.txt\n");
  }

  #[test]
  fn a_reviewer_sent_back_that_gives_no_answer_leaves_its_first_one() {
    let project = reviewed(&[finding("one", MISSING, "certain"), finding("two", FOUND, "certain")]);
    project.write("resent", "thinking\n");
    project.write("reviewer.sh", &REVIEWER.replace("echo run >> reviews.txt", "echo run >> reviews.txt\nif [ -f sent-back.txt ]; then echo thinking; exit; fi"));

    let run = go(&project);

    has(&run, "finding: 1. quoted.txt:1: two (harm: high, rule: it works)\nskipped: 1 finding, kept in the agent log\n");
    assert_eq!(project.lines("reviews.txt"), 2);
  }

  #[test]
  fn lines_are_found_whatever_their_spacing_and_a_place_may_name_a_range_or_a_whole_path() {
    let project = shipping(&[("Review it", REVIEW), ("After", NEEDS_OK)]);
    project.write("quoted.txt", "fn a() {\n    let one = 1;\n\n    let two = 2;\n}\n");
    let at = |place: &str, lines: &str, problem: &str| finding(problem, lines, "certain").replace("quoted.txt:1", place);
    let whole = project.root.join("quoted.txt").display().to_string();
    let found = [at("quoted.txt:90", r"let one = 1;\nlet two = 2;", "one"), at("quoted.txt:2-4", r"\t let two = 2; \n}", "two"), at(&whole, "}", "three")];
    let missing = [
      at("quoted.txt:2", r"let two = 2;\nlet one = 1;", "four"),
      at("quoted.txt:2", r"fn a() {\nlet two = 2;", "five"),
      at("quoted.txt:2", "let one", "six"),
    ];
    let all = rejection(&[&found[..], &missing[..]].concat());
    project.write("answer", &all);
    project.write("resent", &all);

    let run = go(&project);

    has(
      &run,
      &format!(
        "finding: 1. quoted.txt:90: one (harm: high, rule: it works)\nfinding: 2. quoted.txt:2-4: two (harm: high, rule: it works)\nfinding: 3. {}: three (harm: high, rule: it works)\nskipped: 3 findings, ",
        whole
      ),
    );
    for problem in ["four", "five", "six"] {
      has(&steps(&project), &format!(": {} (harm: high, rule: it works): the quoted lines are not in quoted.txt\n", problem));
    }
  }

  #[test]
  fn a_finding_that_is_not_six_filled_parts_is_no_answer() {
    let whole = finding("one", FOUND, "certain");
    let refused = [
      String::from(r#""quoted.txt:1: one""#),
      whole.replace(r#", "level": "certain""#, ""),
      whole.replace(r#", "harm": "high""#, ""),
      whole.replace(r#""level""#, r#""note": "x", "level""#),
      whole.replace("certain", "sure"),
      whole.replace("high", "huge"),
      whole.replace("it works", " "),
      whole.replace(FOUND, r"\n"),
    ];
    for finding in refused {
      let project = reviewed(std::slice::from_ref(&finding));

      let run = go(&project);

      assert!(run.contains("stop: stuck: the reviewer gave no answer\n"), "{} gave {}", finding, run);
      assert_eq!(project.lines("reviews.txt"), 2, "{}", finding);
    }
  }

  fn unwatched(findings: &[String]) -> Project {
    let project = reviewed(findings);
    project.write("slow", "");
    let mut running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()), "no reviewer started");
    running.child.kill().unwrap();
    running.child.wait().unwrap();
    let reviewer = read(&project, "reviewing").trim().parse().unwrap();
    project.remove("slow");
    assert!(eventually(|| lib::process::start_time(reviewer).is_none()), "the reviewer never ended");
    project
  }

  #[test]
  fn a_review_taken_over_skips_only_the_doubtful_and_asks_no_one_again() {
    let project = unwatched(&[finding("one", MISSING, "certain"), finding("two", FOUND, "likely"), finding("three", FOUND, "doubtful")]);

    let run = go(&project);

    has(
      &run,
      "finding: 1. quoted.txt:1: one (harm: high, rule: it works)\nfinding: 2. quoted.txt:1: two (harm: high, rule: it works)\nskipped: 1 finding, kept in the agent log\n",
    );
    assert_eq!((project.lines("sent-back.txt"), project.lines("opinions.txt")), (0, 0));
  }

  #[test]
  fn a_rejection_nobody_watched_is_shown_by_one_run_and_answered_by_the_next() {
    let project = unwatched(&[finding("one", FOUND, "certain")]);

    let shown = project.saga(&["go", "--saga", "ship"]);
    let shown_at = project.lines("reviews.txt");
    let answered = [(); 2].map(|()| {
      go(&project);
      project.lines("reviews.txt")
    });

    assert_eq!(shown.code, 2, "{}", shown.text);
    has(&shown.text, "finding: 1. quoted.txt:1: one (harm: high, rule: it works)\n");
    assert_eq!((shown_at, answered), (1, [2, 3]));
  }

  #[test]
  fn a_rejection_a_refused_start_records_is_still_shown_first() {
    let project = unwatched(&[finding("one", FOUND, "certain")]);
    project.write("sagas/other.toml", &saga_of("Other", &[("Wait", NEEDS_OK)]));
    assert_eq!(project.saga(&["start", "other"]).code, 2);
    has(&project.status("ship"), "finding: 1. quoted.txt:1: one (harm: high, rule: it works)\n");

    let shown = go(&project);

    has(&shown, "finding: 1. quoted.txt:1: one (harm: high, rule: it works)\n");
    assert_eq!(project.lines("reviews.txt"), 1);
  }

  #[test]
  fn a_rejection_a_session_driver_showed_is_answered_by_the_next_run() {
    let project = unwatched(&[finding("one", FOUND, "certain")]);

    let shown = finished(project.spawn(&["go", "--session", "s1"]));
    let shown_at = project.lines("reviews.txt");
    let answered = [(); 2].map(|()| {
      go(&project);
      project.lines("reviews.txt")
    });

    has(&shown.text, "finding: 1. quoted.txt:1: one (harm: high, rule: it works)\n");
    assert_eq!((shown_at, answered), (1, [2, 3]));
  }

  #[test]
  fn a_doubtful_finding_is_skipped_without_another_run() {
    let project = reviewed(&[finding("one", MISSING, "doubtful"), finding("two", MISSING, "doubtful")]);

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved, 2 findings skipped)\n");
    has(&steps(&project), "      skipped  2. quoted.txt:1: two (harm: high, rule: it works): doubtful\n");
    assert_eq!((project.lines("reviews.txt"), project.lines("opinions.txt")), (1, 0));
  }

  #[test]
  fn the_second_reviewer_s_answers_reach_the_findings_as_ordered_by_harm() {
    let harm = |harm: &str, problem: &str| finding(problem, FOUND, "likely").replace("high", harm);
    let project = reviewed(&[harm("low", "one"), harm("medium", "two"), harm("high", "three")]);
    judged(&project, r#"{"finding": 1, "stands": false, "reason": "line 4 checks it"}, {"finding": 3, "stands": true}"#);

    let run = go(&project);

    has(
      &run,
      "finding: 1. quoted.txt:1: two (harm: medium, rule: it works)\nfinding: 2. quoted.txt:1: one (harm: low, rule: it works)\nskipped: 1 finding, ",
    );
    has(&steps(&project), "      skipped  1. quoted.txt:1: three (harm: high, rule: it works): the second reviewer: line 4 checks it\n");
  }

  #[test]
  fn a_likely_finding_the_second_reviewer_finds_wrong_is_skipped_and_the_rest_stand() {
    let project = reviewed(&[finding("one", FOUND, "likely"), finding("two", FOUND, "certain"), finding("three", FOUND, "likely"), finding("four", FOUND, "likely")]);
    judged(&project, r#"{"finding": 1, "stands": false, "reason": "line 4 checks it"}, {"finding": 2, "stands": true}"#);

    let run = go(&project);

    let open = "finding: 1. quoted.txt:1: two (harm: high, rule: it works)\nfinding: 2. quoted.txt:1: three (harm: high, rule: it works)\nfinding: 3. quoted.txt:1: four (harm: high, rule: it works)\nskipped: 1 finding, kept in the agent log\n\nhint: ";
    has(&run, open);
    has(&project.status("ship"), open);
    has(
      &steps(&project),
      "      open     3. quoted.txt:1: four (harm: high, rule: it works)\n      skipped  1. quoted.txt:1: one (harm: high, rule: it works): the second reviewer: line 4 checks it\n",
    );
    let log = log(&project);
    has(&log, "\nsecond-opinion step 1: Review it\nrun: started ");
    has(&log, " second-opinion round 1\n");
    has(&log, "\nsaga: skipped: quoted.txt:1: one (harm: high, rule: it works): the second reviewer: line 4 checks it\nrun: ended ");
    has(&log, " 2 of 3 stand\n");
    let runs = project.saga(&["status", "--saga", "ship", "--tokens"]);
    assert_eq!(runs.text, "1 1 reviewer 0 0 unknown\n1 1 second-opinion 0 0 unknown\n");
  }

  #[test]
  fn the_second_reviewer_reads_the_claims_without_their_level_in_a_fresh_folder() {
    let project = reviewed(&[finding("one", FOUND, "certain"), finding("two", FOUND, "likely")]);
    judged(&project, r#"{"finding": 1, "stands": true}"#);

    go(&project);
    let brief = read(&project, "opinion-brief.txt");
    go(&project);

    let root = fs::canonicalize(&project.root).unwrap();
    let opening = format!(
      "Judge 1 claim about step 1 of the saga Ship in {}: Review it\nEach claim may be wrong. Read the file it names and whatever else it rests on, test it there, and change nothing.\nclaim 1\nrule: it works\nat: quoted.txt:1\nlines:\n  a quoted line\nproblem: two\nEnd your reply with one JSON line",
      root.display()
    );
    assert!(brief.starts_with(&opening), "{}", brief);
    assert!(!brief.contains("likely") && !brief.contains("reviewer"), "{}", brief);
    assert_eq!(project.lines("opinions.txt"), 2);
    assert_eq!(read(&project, "opinion-folder.txt"), "");
  }

  #[test]
  fn a_second_opinion_that_gives_no_answer_skips_nothing_and_says_so() {
    let project = reviewed(&[finding("one", FOUND, "likely")]);
    project.write("opinion", "thinking\n");

    let run = go(&project);

    has(&run, "finding: 1. quoted.txt:1: one (harm: high, rule: it works)\nsecond opinion failed: it gave no answer\n");
    has(&steps(&project), "      open     1. quoted.txt:1: one (harm: high, rule: it works)\n      failed   second opinion: it gave no answer\n");
    has(&log(&project), "\nsaga: second opinion failed: it gave no answer\nrun: ended ");
    assert_eq!(project.lines("opinions.txt"), 1);
  }

  #[test]
  fn a_second_opinion_on_a_finding_no_one_asked_about_judges_nothing() {
    let wrong = r#"{"finding": 1, "stands": false, "reason": "no"}"#;
    for extra in [r#"{"finding": 2, "stands": true}"#, wrong, r#"{"finding": 0, "stands": true}"#] {
      let project = reviewed(&[finding("one", FOUND, "likely")]);
      judged(&project, &format!("{}, {}", wrong, extra));

      let run = go(&project);

      has(&run, "finding: 1. quoted.txt:1: one (harm: high, rule: it works)\nsecond opinion failed: it gave no answer\n");
    }
  }

  #[test]
  fn a_second_opinion_that_cannot_start_skips_nothing_and_says_so() {
    let project = reviewed(&[finding("one", FOUND, "likely")]);
    project.write("reviewer.sh", &REVIEWER.replace("echo run >> reviews.txt", "echo run >> reviews.txt\ntouch \"$SAGA_REVIEW_DIR/second\""));

    let run = go(&project);

    has(&run, "finding: 1. quoted.txt:1: one (harm: high, rule: it works)\nsecond opinion failed: could not start\n");
    assert_eq!(project.lines("opinions.txt"), 0);
  }

  fn with_a_second(project: &Project, script: &str) {
    project.write("second.sh", script);
    project.write(".saga/config.toml", "[saga]\nhooks.read = \"sh reviewer.sh\"\nhooks.second = \"sh second.sh {review_dir}\"\n");
  }

  const SECOND: &str = r#"brief=$(cat)
echo '{"model": "two"}'
ls "$SAGA_REVIEW_DIR" > second-folder.txt
touch "$1/mine"
id=$(printf '%s\n' "$brief" | tail -n 1 | sed -n 's/^unlock id: //p')
sed "s/ID/$id/" opinion
"#;

  #[test]
  fn a_second_reviewer_set_judges_what_the_first_was_unsure_of_and_keeps_its_folder() {
    let project = reviewed(&[finding("one", FOUND, "likely"), finding("two", FOUND, "certain")]);
    with_a_second(&project, SECOND);
    judged(&project, r#"{"finding": 1, "stands": false, "reason": "line 4 checks it"}"#);

    let run = go(&project);
    let folder = read(&project, "second-folder.txt");
    go(&project);

    has(&run, "finding: 1. quoted.txt:1: two (harm: high, rule: it works)\nskipped: 1 finding, ");
    assert_eq!((project.lines("reviews.txt"), project.lines("opinions.txt")), (2, 0));
    assert_eq!((folder.as_str(), read(&project, "second-folder.txt").as_str()), ("", "mine\n"));
    let runs = project.saga(&["status", "--saga", "ship", "--tokens"]).text;
    has(&runs, "1 1 reviewer 0 0 unknown\n1 1 second-opinion 0 0 two\n");
  }

  #[test]
  fn a_second_reviewer_that_fails_leaves_the_judging_to_the_first_and_the_log_says_so() {
    for script in ["echo 'usage limit reached'; exit 1\n", "cat > /dev/null\n"] {
      let project = reviewed(&[finding("one", FOUND, "likely"), finding("two", FOUND, "certain")]);
      with_a_second(&project, script);
      judged(&project, r#"{"finding": 1, "stands": false, "reason": "line 4 checks it"}"#);

      let run = go(&project);

      has(&run, "finding: 1. quoted.txt:1: two (harm: high, rule: it works)\nskipped: 1 finding, ");
      assert!(!run.contains("second opinion failed"), "{}", run);
      has(&log(&project), "\nsaga: second opinion failed: it gave no answer, so the first reviewer judges\nrun: ended ");
      assert_eq!(project.lines("opinions.txt"), 1);
    }
  }

  #[test]
  fn a_second_hook_is_refused_for_what_a_read_hook_is() {
    let project = reviewed(&[finding("one", FOUND, "certain")]);
    let refused = [
      ("5", "is not a command"),
      ("[\"sh second.sh\"]", "is not a command"),
      ("\"sh second.sh {build_dir}\"", "uses {build_dir}, which is not review_dir"),
    ];
    for (value, why) in refused {
      for hook in ["read", "second"] {
        let read = if hook == "second" { "hooks.read = \"sh reviewer.sh\"\n" } else { "" };
        project.write(".saga/config.toml", &format!("[saga]\n{}hooks.{} = {}\n", read, hook, value));

        let run = project.saga(&["go"]);

        assert_eq!(run.code, 2, "{}", run.text);
        has(&run.text, &format!("saga.hooks.{} {}", hook, why));
      }
    }
  }

  #[test]
  fn a_second_reviewer_with_nothing_unsure_to_judge_never_runs() {
    let project = reviewed(&[finding("one", FOUND, "certain")]);
    with_a_second(&project, SECOND);

    go(&project);

    assert!(!project.root.join("second-folder.txt").exists());
  }

  #[test]
  fn an_escalation_asks_for_no_second_opinion() {
    let project = reviewed(&[finding("one", FOUND, "likely")]);
    project.write("escalate.sh", "id=$(sed -n 's/^unlock id: //p')\nprintf '{\"verdict\": \"escalate\", \"id\": \"%s\", \"reason\": \"ask\"}\\n' \"$id\"\n");
    project.write(".saga/config.toml", "[saga]\nhooks.read = \"sh escalate.sh\"\n");

    let run = go(&project);

    has(&run, "stop: stuck: ask\n");
    assert_eq!(project.lines("opinions.txt"), 0);
  }

  #[test]
  fn a_passed_step_keeps_what_each_round_skipped() {
    let project = reviewed(&[finding("one", FOUND, "certain"), finding("two", FOUND, "doubtful")]);
    go(&project);
    project.write("answer", &rejection(&[finding("three", FOUND, "doubtful")]));

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved, 1 finding skipped, 2 rounds)\n");
    let kept = "    round 1\n      answered 1. quoted.txt:1: one (harm: high, rule: it works)\n      skipped  1. quoted.txt:1: two (harm: high, rule: it works): doubtful\n    round 2\n      skipped  1. quoted.txt:1: three (harm: high, rule: it works): doubtful\n";
    has(&steps(&project), kept);
  }
}

mod a_when {
  use super::*;

  const FAILS: &str = r#"{ gate = "command_succeed", run = "exit 1" }"#;

  fn step(prompt: &str, more: &str, check: &str) -> String {
    format!("\n[[step]]\nprompt = \"{}\"\n{}\ncheck = {}\n", prompt, more, check)
  }

  fn chapter(id: &str, saga: &str, more: &str) -> String {
    format!("\n[[step]]\nid = \"{}\"\nlabel = \"{}\"\nsaga = \"{}\"\n{}\n", id, id.to_uppercase(), saga, more)
  }

  fn saga(steps: &[String]) -> String {
    format!("version = 1\nname = \"Ship\"\n{}", steps.concat())
  }

  fn started(chapters: &[(&str, &[String])], steps: &[String]) -> Project {
    let project = Project::new();
    for (name, steps) in chapters {
      project.write(&format!("chapters/{}.toml", name), &saga(steps));
    }
    project.start("ship", &saga(steps));
    project
  }

  fn begun(text: &str) -> Project {
    let project = Project::new();
    project.start("ship", text);
    project
  }

  fn go(project: &Project) -> Run {
    project.saga(&["go", "--saga", "ship"])
  }

  fn steps(project: &Project) -> String {
    project.saga(&["status", "--steps", "--saga", "ship"]).text
  }

  fn events(project: &Project) -> Vec<String> {
    let log = fs::read_to_string(project.root.join(".saga/history/ship.log")).unwrap();
    log.lines().map(|line| String::from(line.splitn(4, ' ').nth(3).unwrap())).collect()
  }

  fn refusal(text: &str) -> Run {
    let project = Project::new();
    project.write("chapters/fix.toml", &saga(&[step("Fix it", "when = \"echo yes\"", PASS)]));
    project.write("sagas/ship.toml", text);
    project.saga(&["start", "ship"])
  }

  #[test]
  fn a_step_with_nothing_to_do_is_skipped_and_one_with_something_runs() {
    let project = started(&[], &[step("One", "when = \"echo; true\"", FAILS), step("Two", "when = \"echo a.rs\"", FAILS)]);

    let run = go(&project);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "skipped step 1: nothing from: echo; true\n");
    has(&run.text, "since your last answer:\n  skipped step 1: nothing from: echo; true\n");
    has(&run.text, "Ship: stopped at step 2 of 2, for the agent\n");
    has(&steps(&project), "  skipped 1. One\n    reason   nothing from: echo; true\n  active  2. Two\n");
    assert_eq!(events(&project)[0], "Step 1 skipped: One: nothing from: echo; true");
    lacks(&events(&project).join("\n"), "passed");
  }

  #[test]
  fn what_a_when_writes_to_standard_error_is_not_something_to_do() {
    let project = started(&[], &[step("One", "when = \"echo looked >&2\"", FAILS), step("Two", "", PASS)]);

    let run = go(&project);

    assert_eq!(run.code, 0, "{}", run.text);
    has(&run.text, "skipped step 1: nothing from: echo looked >&2\n");
  }

  #[test]
  fn a_when_runs_as_a_check_does_and_reads_no_input() {
    let project = started(&[], &[step("One", "when = \"printenv SAGA_CHECK > marked; cat\"", FAILS), step("Two", "", PASS)]);
    project.write("typed", "read me\n");

    let typed = fs::File::open(project.root.join("typed")).unwrap();
    let run = Run::from(project.command(&["go", "--saga", "ship"]).stdin(typed).output().unwrap());

    assert_eq!(run.code, 0, "{}", run.text);
    has(&run.text, "skipped step 1: ");
    assert_eq!(project.lines("marked"), 1);
  }

  #[test]
  fn an_empty_answer_skips_a_whole_chapter_and_meets_the_needs_on_it() {
    let bench = [step("Run it", "", FAILS), step("Read it", "", REVIEW)];
    let more = "when = \"\"\"\ntrue\n  true\"\"\"";
    let after = "\n[[step]]\nid = \"b\"\nlabel = \"B\"\nneeds = [\"a\"]\nprompt = \"After\"\ncheck = { gate = \"command_succeed\", run = \"exit 0\" }\n";
    let project = started(&[("bench", &bench)], &[chapter("a", "bench", more), String::from(after)]);

    let run = go(&project);

    assert_eq!(run.code, 0, "{}", run.text);
    has(&run.text, "skipped steps 1 to 2: nothing from: true true\npassed step 3\n");
    let told = [
      "Step 1 skipped: Run it: nothing from: true true",
      "Step 2 skipped: Read it: nothing from: true true",
      "Chapter 1 skipped: A",
      "Step 3 passed: After",
      "Chapter 2 passed: B",
      "Saga complete",
    ];
    let kept: Vec<String> = events(&project).into_iter().filter(|event| !event.starts_with("Run ended")).collect();
    assert_eq!(kept, told);
    assert_eq!(project.lines("reviews.txt"), 0);
  }

  #[test]
  fn a_milestone_passes_unless_all_its_steps_were_skipped() {
    let milestone = |label: &str| format!("\n[[step]]\nmilestone = \"{}\"\n", label);
    let skipped = || step("Skip", "when = \"true\"", PASS);
    let project = started(&[], &[milestone("None"), skipped(), milestone("Some"), step("Do", "", PASS), skipped()]);

    go(&project);

    let events = events(&project).join("\n");
    lacks(&events, "Milestone 1 passed");
    has(&events, "Milestone 2 passed: Some\nSaga complete");
  }

  #[test]
  fn a_chapter_with_one_passed_step_passes_when_its_last_is_skipped() {
    let work = [step("Do", "", PASS), step("Extra", "when = \"true\"", PASS)];
    let project = started(&[("work", &work)], &[chapter("a", "work", "")]);

    go(&project);

    let events = events(&project).join("\n");
    has(&events, "Step 2 skipped: Extra: nothing from: true\nChapter 1 passed: A\nSaga complete");
  }

  #[test]
  fn a_when_that_fails_stops_for_the_agent_and_is_asked_again() {
    let project = started(&[], &[step("Build", "next = \"mend the build\"\nwhen = \"echo listed; echo broken >&2; test -f ok\"", PASS)]);

    let run = go(&project);

    assert_eq!(run.code, 2, "{}", run.text);
    has(
      &run.text,
      "stop: when failed: `echo listed; echo broken >&2; test -f ok` exited with exit status: 1, expected 0\n  listed\n  broken\nprompt: Build\n",
    );
    has(&run.text, "hint: the step has not begun: saga asks its when again when you go\n");
    has(&run.text, "next: fix what failed, then run saga go\n");
    has(&events(&project)[0], "Check failed on step 1: `echo listed;");
    assert_eq!(project.lines(".saga/logs/ship.log"), 0);
    project.write("ok", "");
    let again = go(&project);
    assert_eq!(again.code, 0, "{}", again.text);
    has(&again.text, "passed step 1\n");
  }

  #[test]
  fn a_when_that_keeps_failing_counts_toward_the_round_cap() {
    let project = started(&[], &[step("Build", "when = \"exit 3\"", PASS)]);
    project.cap(2);

    go(&project);
    go(&project);
    let capped = go(&project);

    has(&capped.text, "stop: stuck: failed 2 times, the last: `exit 3` exited with exit status: 3, expected 0\n");
  }

  #[test]
  fn when_is_asked_once_for_a_step_that_runs() {
    let project = started(&[], &[step("Build", "when = \"echo asked >> asked; cat asked\"", NEEDS_OK)]);

    go(&project);
    project.write("ok", "");
    go(&project);

    assert_eq!(project.lines("asked"), 1);
  }

  #[test]
  fn the_outermost_when_is_asked_first_and_a_skip_asks_no_other() {
    let inner = [step("First", "when = \"echo inner >> asked; test ! -f all\"", FAILS), step("Second", "", PASS)];
    let outer = |last: &str| format!("when = \"echo outer >> asked; {}\"", last);
    let runs = started(&[("inner", &inner)], &[chapter("a", "inner", &outer("echo yes"))]);
    let skips = started(&[("inner", &inner)], &[chapter("a", "inner", &outer("true"))]);

    has(&go(&runs).text, "skipped step 1: nothing from: echo inner >> asked; test ! -f all\npassed step 2\n");
    has(&go(&skips).text, "skipped steps 1 to 2: nothing from: echo outer >> asked; true\n");

    assert_eq!(fs::read_to_string(runs.root.join("asked")).unwrap(), "outer\ninner\n");
    assert_eq!(fs::read_to_string(skips.root.join("asked")).unwrap(), "outer\n");
  }

  #[test]
  fn a_chapter_that_opens_with_a_sign_off_asks_its_when_before_the_user() {
    let sign_off = [step("Look at it", "", USER)];
    let when = "when = \"cat found\"";
    let empty = started(&[("look", &sign_off)], &[step("Write", "", PASS), chapter("a", "look", when)]);
    let found = started(&[("look", &sign_off)], &[step("Write", "", PASS), chapter("a", "look", when)]);
    empty.write("found", "");
    found.write("found", "a.rs\n");

    let skipped = go(&empty);
    let asked = go(&found);

    has(&skipped.text, "skipped step 2: nothing from: cat found\n");
    lacks(&events(&empty).join("\n"), "waits for the user");
    has(&asked.text, "Ship: stopped at step 2 of 2, for the user\n");
    assert_eq!((empty.requests(), found.requests()), (0, 1));
  }

  // Each `when` lists the files written since the date it is given, so a skip or a run tells the date.
  #[test]
  fn saga_state_is_dated_when_the_work_before_the_step_began() {
    let writes = |path: &str| format!(r#"{{ gate = "command_succeed", run = "sleep 0.05; touch {}" }}"#, path);
    let since = |path: &str| format!("when = \"find {} -newer \\\"$SAGA_STATE\\\"\"", path);
    let work = [step("Write", "", &writes("first")), step("Same chapter", &since("first"), PASS)];
    let steps = [
      chapter("a", "work", ""),
      step("Not since a began", &format!("id = \"b\"\n{}", since("old")), PASS),
      step("Since a began", &format!("id = \"c\"\n{}", since("first")), PASS),
      step("Not since c began", &format!("id = \"d\"\n{}", since("first")), PASS),
      step("Since the earliest need", &format!("id = \"e\"\nneeds = [\"a\", \"c\"]\n{}", since("first")), PASS),
    ];
    let project = Project::new();
    project.write("old", "");
    std::thread::sleep(Duration::from_millis(50));
    project.write("chapters/work.toml", &saga(&work));
    project.start("ship", &saga(&steps));

    let run = go(&project);

    assert_eq!(run.code, 0, "{}", run.text);
    let told: Vec<&str> = run.text.lines().take_while(|line| !line.starts_with("Ship: ")).map(|line| line.split(':').next().unwrap()).collect();
    assert_eq!(told, ["passed step 1", "passed step 2", "skipped step 3", "passed step 4", "skipped step 5", "passed step 6"]);
  }

  #[test]
  fn a_when_on_the_first_entry_is_dated_when_the_saga_began() {
    let text = saga(&[step("First", "when = \"find a.rs -newer \\\"$SAGA_STATE\\\"\"", PASS)]);
    let before = Project::new();
    before.write("a.rs", "");
    std::thread::sleep(Duration::from_millis(50));
    before.start("ship", &text);
    let after = begun(&text);
    std::thread::sleep(Duration::from_millis(50));
    after.write("a.rs", "");

    has(&go(&before).text, "skipped step 1: ");
    has(&go(&after).text, "passed step 1\n");
  }

  #[test]
  fn a_skip_is_kept_through_an_edit_and_forgotten_by_a_new_start() {
    let text = |when: &str| saga(&[step("One", &format!("id = \"a\"\nwhen = \"{}\"", when), PASS), step("Two", "id = \"b\"", NEEDS_OK)]);
    let project = begun(&text("true"));
    go(&project);

    project.write("sagas/ship.toml", &text("echo yes"));
    has(&go(&project).text, "took the edited saga\n");
    has(&steps(&project), "  skipped 1. One\n    reason   nothing from: true\n");

    project.saga(&["start", "--force", "ship"]);
    lacks(&steps(&project), "skipped");
    has(&go(&project).text, "passed step 1\n");
  }

  #[test]
  fn a_step_may_be_added_at_the_end_of_a_chapter_that_runs_after_its_when_was_asked() {
    let work = [step("First", "", PASS), step("Second", "", NEEDS_OK)];
    let project = started(&[("work", &work)], &[chapter("work", "work", "when = \"echo a.rs\"")]);
    assert_eq!(go(&project).code, 2);

    project.write("chapters/work.toml", &saga(&[work.concat(), step("Third", "", PASS)]));
    let run = go(&project);

    has(&run.text, "Ship: stopped at step 2 of 3, for the agent\n");
  }

  #[test]
  fn removing_a_skipped_step_says_so_and_adding_it_again_below_runs_it() {
    let text = |steps: &str| format!("version = 1\nname = \"Ship\"\n{}", steps);
    let one = |id: &str, when: &str| step("One", &format!("id = \"{}\"\n{}", id, when), PASS);
    let two = step("Two", "id = \"b\"", NEEDS_OK);
    let project = begun(&text(&[one("a", "when = \"true\""), two.clone()].concat()));
    go(&project);

    project.write("sagas/ship.toml", &text(&[two, one("c", "")].concat()));
    project.write("ok", "");
    let run = go(&project);

    has(&run.text, "took the edited saga\n  removes One: skipped\n");
    has(&run.text, "passed step 2\n");
  }

  #[test]
  fn taking_a_failing_when_out_begins_the_step() {
    let text = |when: &str| saga(&[step("One", &format!("id = \"a\"\n{}", when), PASS)]);
    let project = begun(&text("when = \"exit 1\""));
    go(&project);

    project.write("sagas/ship.toml", &text(""));

    let status = project.status("ship");
    lacks(&status, "failed");
    has(&go(&project).text, "passed step 1\n");
  }

  #[test]
  fn a_when_is_refused_where_it_could_drop_a_review_or_ask_nothing() {
    let on = |check: &str| refusal(&saga(&[step("Look", "when = \"true\"", check)]));
    let blank = refusal(&saga(&[step("Do", "when = \" \"", PASS)]));
    let fix = refusal(&saga(&[step("Look", "on_dirty = \"fix\"", REVIEW)]));
    let milestone = refusal(&saga(&[String::from("\n[[step]]\nmilestone = \"M\"\nwhen = \"true\"\n"), step("Do", "", PASS)]));

    let said = |gate: &str| format!("step 1 of sagas/ship.toml: when is not allowed on {} step: put it on the chapter\n", gate);
    for (run, wanted) in [
      (on(REVIEW), said("an agent_review")),
      (on(USER), said("a user_review")),
      (blank, String::from("step 1 of sagas/ship.toml: when must name a command\n")),
      (fix, String::from("the fix `Fix it` in chapters/fix.toml holds when, which a fix does not take\n")),
      (milestone, String::from("step 1 of sagas/ship.toml: a milestone entry holds only its label\n")),
    ] {
      assert_eq!(run.code, 2, "{}", run.text);
      has(&run.text, &wanted);
    }
  }

  #[test]
  fn a_running_when_is_named_and_an_interrupted_one_is_a_failure() {
    let project = started(&[], &[step("One", &format!("when = \"{}\"", WAITS), PASS)]);
    let mut running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("asking").exists()));

    let status = project.status("ship");
    has(&status, "running: when\n");
    running.child.kill().unwrap();
    running.child.wait().unwrap();

    has(&project.saga(&["stop", "--saga", "ship"]).text, "Ship: ");
    has(&events(&project).join("\n"), "Check failed on step 1: when interrupted");
  }
}

mod a_dead_or_unseen_run {
  use super::*;

  // One project for each gate that runs a command, with that gate running until `ok` is written.
  fn asking() -> Vec<(Project, Running, &'static str)> {
    let first = |more: &str| format!("version = 1\nname = \"Ship\"\n\n[[step]]\nprompt = \"First\"\n{}\n", more);
    let gates = [
      ("check", first(&format!("check = {{ gate = \"command_succeed\", run = \"{}\" }}", WAITS))),
      ("build", first("check = { gate = \"agent_build\", run = \"exit 0\" }")),
      ("when", first(&format!("when = \"{}\"\ncheck = {}", WAITS, PASS))),
    ];
    let begun = gates.map(|(gate, text)| {
      let project = Project::new();
      project.write("builder.sh", &format!("cat > build-brief.txt\n{}\n", WAITS));
      project.start("ship", &text);
      let running = project.spawn(&["go", "--saga", "ship"]);
      assert!(eventually(|| project.root.join("asking").exists()), "the {} never began", gate);
      (project, running, gate)
    });
    Vec::from(begun)
  }

  // Rewrites every pid saga recorded, as a process of another PID namespace finds them: naming nothing.
  fn unseen_pids(project: &Project) {
    for file in [".saga/state/ship.toml", ".saga/state/ship.runners"] {
      let text = fs::read_to_string(project.root.join(file)).unwrap();
      let lines: Vec<&str> = text.lines().map(|line| if line.starts_with("pid = ") { "pid = 4194305" } else { line }).collect();
      assert!(lines.contains(&"pid = 4194305"), "{}", text);
      project.write(file, &format!("{}\n", lines.join("\n")));
    }
  }

  #[test]
  fn status_tells_the_agent_to_go_once_the_run_of_a_gate_is_gone_and_changes_nothing() {
    for (project, mut running, gate) in asking() {
      has(&project.status("ship"), &format!("running: {}\n", gate));
      running.child.kill().unwrap();
      running.child.wait().unwrap();
      let state = || fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap();
      let before = state();

      let status = project.saga(&["status", "--saga", "ship"]);

      assert_eq!((status.code, state() == before), (1, true), "{}", status.text);
      has(&status.text, "Ship: running step 1 of 1\n");
      lacks(&status.text, &format!("running: {}", gate));
      assert!(status.text.ends_with("next: run saga go\n"), "{}", status.text);
      project.write("ok", "");
      has(&project.saga(&["go"]).text, "Ship: complete\n");
    }
  }

  #[test]
  fn status_leaves_a_review_that_outlives_its_run_in_flight_until_its_reviewer_ends() {
    let project = shipping(&[("Judge it", REVIEW)]);
    project.write("slow", "");
    let mut running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()), "no reviewer started");
    running.child.kill().unwrap();
    running.child.wait().unwrap();

    let during = project.status("ship");
    project.remove("slow");

    has(&during, "running: review\n");
    assert!(during.ends_with("next: stop\n"), "{}", during);
    assert!(eventually(|| project.status("ship").ends_with("next: run saga go\n")), "{}", project.status("ship"));
  }

  #[test]
  fn a_command_that_cannot_see_the_pid_of_a_live_gate_leaves_it_running() {
    for (project, running, gate) in asking() {
      unseen_pids(&project);

      let status = project.status("ship");
      let end = project.saga(&["end", "--reason", "done", "ship"]);
      let stop = project.saga(&["stop", "--saga", "ship"]);
      project.write("ok", "");
      let ran = finished(running);

      has(&status, &format!("running: {}\n", gate));
      assert_eq!(end.code, 2, "{}", end.text);
      has(&end.text, &format!("a {} of step 1 is running; wait for it to finish\n", gate));
      has(&stop.text, &format!("Ship: pauses once the {} of step 1 finishes\n", gate));
      lacks(&format!("{}{}", ran.text, project.status("ship")), "interrupted");
    }
  }

  #[test]
  fn a_saga_that_cannot_be_read_is_not_ended_under_a_live_gate_whose_pid_is_unseen() {
    for (project, _running, gate) in asking() {
      unseen_pids(&project);
      let state = fs::read_to_string(project.root.join(".saga/state/ship.toml")).unwrap();
      project.write(".saga/state/ship.toml", "broken");

      let end = project.saga(&["end", "--reason", "broken", "ship"]);
      project.write(".saga/state/ship.toml", &state);
      project.write("ok", "");

      assert_eq!(end.code, 2, "{}: {}", gate, end.text);
      has(&end.text, "is running; wait for it to finish\n");
    }
  }
}

mod moved_sessions {
  use super::*;

  fn from(project: &Project, folder: &str, args: &[&str]) -> Run {
    finished(started(project, folder, args))
  }

  fn started(project: &Project, folder: &str, args: &[&str]) -> Running {
    fs::create_dir_all(project.root.join(folder)).unwrap();
    running(project.command(args).current_dir(project.root.join(folder)))
  }

  fn begin(project: &Project, folder: &str, saga: &str, steps: &[(&str, &str)], owner: &[&str]) {
    project.write(&format!("{}/sagas/{}.toml", folder, saga.to_lowercase()), &saga_of(saga, steps));
    let name = saga.to_lowercase();
    let words = [&["start"], owner, &[name.as_str()]].concat();
    let run = from(project, folder, &words);
    assert_eq!(run.code, 0, "{}", run.text);
  }

  fn place(project: &Project, folder: &str) -> String {
    format!("project: {}\n", fs::canonicalize(project.root.join(folder)).unwrap().display())
  }

  const MINE: &[&str] = &["--session", "s1"];

  const DRIVE: &[&str] = &["go", "--session", "s1"];

  const READ: &[&str] = &["status", "--session", "s1"];

  #[test]
  fn a_session_still_run_in_its_old_folder_drives_the_saga_of_its_new_one() {
    let project = Project::new();
    begin(&project, "old", "Old", &[("First", NEEDS_OK)], MINE);
    let told = from(&project, "old", DRIVE);
    begin(&project, "new", "New", &[("Pass", PASS), ("Second", NEEDS_OK)], MINE);

    let run = from(&project, "old", DRIVE);

    has(&told.text, "Old: stopped at step 1 of 1, for the agent\n");
    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, &format!("{}New: stopped at step 2 of 2, for the agent\n", place(&project, "new")));
  }

  #[test]
  fn a_session_outside_every_project_drives_its_saga() {
    let project = Project::new();
    begin(&project, "new", "New", &[("First", NEEDS_OK)], MINE);

    let run = from(&project, "elsewhere", DRIVE);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, &format!("{}New: stopped at step 1 of 1, for the agent\n", place(&project, "new")));
  }

  #[test]
  fn a_folder_inside_a_project_belongs_to_the_project() {
    let project = Project::new();
    begin(&project, "new", "New", &[("First", NEEDS_OK)], &[]);

    let run = from(&project, "new/src/deep", DRIVE);
    let read = from(&project, "new/src/deep", READ);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "New: stopped at step 1 of 1, for the agent\n");
    has(&read.text, "New: stopped at step 1 of 1, for the agent\n");
    lacks(&run.text, "project: ");
    assert!(!project.root.join("new/src/deep/.saga").exists());
  }

  #[test]
  fn a_saga_elsewhere_that_is_not_the_session_s_is_left_alone() {
    let project = Project::new();
    begin(&project, "free", "Free", &[("Pass", PASS), ("Second", NEEDS_OK)], &[]);
    begin(&project, "taken", "Taken", &[("Pass", PASS), ("Second", NEEDS_OK)], &["--session", "s2"]);

    let run = from(&project, "elsewhere", DRIVE);
    let read = from(&project, "elsewhere", READ);

    assert_eq!((run.code, run.text.as_str()), (0, ""));
    has(&read.text, "no saga is started");
    has(&from(&project, "free", &["status"]).text, "Free: running");
    has(&from(&project, "taken", &["status"]).text, "Taken: running");
    assert!(!project.root.join("elsewhere/.saga").exists());
  }

  #[test]
  fn an_accept_in_another_project_wakes_the_session() {
    let project = Project::new();
    begin(&project, "here", "Here", &[("Show it", USER)], MINE);
    begin(&project, "there", "There", &[("Show it", USER), ("After", NEEDS_OK)], MINE);
    let driver = started(&project, "here", DRIVE);
    assert!(eventually(|| driver.stdout.text().contains("waiting for the user\n")), "{}", driver.stdout.text());

    from(&project, "there", &["accept"]);
    let run = finished(driver);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, &format!("{}There: stopped at step 2 of 2, for the agent\n", place(&project, "there")));
    lacks(&run.text, "Here: ");
  }

  #[test]
  fn a_saga_elsewhere_that_cannot_be_read_does_not_hold_up_the_one_here() {
    let project = Project::new();
    begin(&project, "broken", "Broken", &[("First", NEEDS_OK)], MINE);
    project.write("broken/sagas/broken.toml", "version = 1\nname = ");
    begin(&project, "here", "Here", &[("First", NEEDS_OK)], MINE);

    let run = from(&project, "here", DRIVE);
    let quiet = from(&project, "here", DRIVE);
    let read = from(&project, "here", READ);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "Here: stopped at step 1 of 1, for the agent\n");
    assert_eq!(quiet.code, 0, "{}", quiet.text);
    has(&read.text, "Here: stopped at step 1 of 1, for the agent\n");
    has(&read.text, &place(&project, "broken"));
  }

  #[test]
  fn a_session_reads_its_unfinished_sagas_in_every_project() {
    let project = Project::new();
    begin(&project, "done", "Done", &[("Pass", PASS)], MINE);
    from(&project, "done", &["go"]);
    begin(&project, "here", "Here", &[("First", NEEDS_OK)], MINE);
    begin(&project, "there", "There", &[("Show it", USER)], MINE);
    from(&project, "there", &["go"]);

    let here = from(&project, "here", READ);
    let outside = from(&project, "elsewhere", READ);

    assert_eq!(here.code, 1, "{}", here.text);
    has(&here.text, "Here: running");
    has(&here.text, &format!("\n\n{}There: ", place(&project, "there")));
    lacks(&here.text, "Done");
    has(&outside.text, &format!("{}Here: running", place(&project, "here")));
  }
}

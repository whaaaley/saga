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
    self.write(".saga/config.toml", &format!("[saga]\nround_cap = {}\nhooks.review = \"sh reviewer.sh\"\nhooks.build = \"sh builder.sh\"\n", cap));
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
    let mut command = Command::new(env!("CARGO_BIN_EXE_saga"));
    command.env_remove("SAGA_CHECK").env_remove("SAGA_STATE").args(args).current_dir(&self.root);
    command.env("XDG_STATE_HOME", self.root.join("state-home")).env("XDG_CONFIG_HOME", self.root.join("config-home"));
    command
  }

  fn saga(&self, args: &[&str]) -> Run {
    Run::from(self.command(args).output().unwrap())
  }

  fn spawn(&self, args: &[&str]) -> Running {
    let mut child = self.command(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let stdout = Printed::follow(child.stdout.take().unwrap());
    let stderr = Printed::follow(child.stderr.take().unwrap());
    Running { child, stdout, stderr }
  }

  fn start(&self, name: &str, text: &str) {
    self.write(&format!("sagas/{}.toml", name), text);
    let run = self.saga(&["start", name]);
    assert_eq!(run.code, 0, "{}", run.text);
  }

  fn begun(&self, name: &str, text: &str) {
    self.start(name, text);
    let run = self.saga(&["accept", "--id", &self.id(name)]);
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

  fn answer(&self, line: &str) {
    self.write("answer", &format!("{}\n", line));
  }

  fn rejects(&self, findings: &[&str]) {
    let findings: Vec<String> = findings
      .iter()
      .map(|finding| format!(r#"{{"rule": "it works", "at": "quoted.txt:1", "lines": "a quoted line", "problem": "{}", "level": "certain"}}"#, finding))
      .collect();
    self.answer(&format!(r#"{{"verdict": "reject", "id": "ID", "findings": [{}]}}"#, findings.join(", ")));
  }

  fn escalates(&self, reason: &str) {
    self.answer(&format!(r#"{{"verdict": "escalate", "id": "ID", "reason": "{}"}}"#, reason));
  }
}

fn saga_of(name: &str, steps: &[(&str, &str)]) -> String {
  let mut text = format!("version = 1\nname = \"{}\"\n", name);
  for (goal, check) in steps {
    text.push_str(&format!("\n[[step]]\ngoal = \"{}\"\ncheck = {}\n", goal, check));
  }
  text
}

fn shipping(steps: &[(&str, &str)]) -> Project {
  let project = Project::new();
  project.begun("ship", &saga_of("Ship", steps));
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
  fn a_started_saga_asks_the_user_to_begin_it() {
    let project = Project::new();
    project.write("sagas/ship.toml", &saga_of("Ship", &[("First", PASS)]));

    let start = project.saga(&["start", "ship"]);
    let status = project.saga(&["status"]);

    assert_eq!(start.code, 0, "{}", start.text);
    has(&start.text, "Ship: waits for the user to begin it\nstate: ");
    has(&start.text, "stop: begin: Ship\nid: ");
    has(&start.text, "hint: the user answers this in the window\n");
    assert!(start.text.ends_with("next: tell the user what waits on them, then stop\n"), "{}", start.text);
    assert_eq!(status.code, 3, "{}", status.text);
    assert_eq!(project.state("ship"), "user");
  }

  #[test]
  fn going_before_the_begin_is_refused_and_runs_nothing() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("First", r#"{ gate = "command_succeed", run = "touch ran" }"#)]));

    let named = project.saga(&["go", "--saga", "ship"]);
    let bare = project.saga(&["go"]);

    assert_eq!(named.code, 2, "{}", named.text);
    has(&named.text, "ship waits for the user: begin\n");
    assert_eq!(bare.code, 0, "{}", bare.text);
    has(&bare.text, "Ship: waits for the user to begin it\n");
    assert!(!project.root.join("ran").exists());
  }

  #[test]
  fn accepting_begins_the_saga_and_runs_no_gate_itself() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("First", r#"{ gate = "command_succeed", run = "touch ran" }"#)]));

    let accept = project.saga(&["accept"]);

    assert_eq!(accept.code, 0, "{}", accept.text);
    has(&accept.text, "begun ship\nShip: running step 1 of 1\n");
    has(&accept.text, "hint: saga go runs every gate it can until one does not pass\n");
    assert!(accept.text.ends_with("next: run saga go\n"), "{}", accept.text);
    assert!(!project.root.join("ran").exists());
    assert_eq!(project.state("ship"), "running");
  }

  #[test]
  fn a_rejected_begin_still_waits_and_shows_the_reason() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("First", PASS)]));
    let first = project.id("ship");

    let reject = project.saga(&["reject", "split the export first"]);

    assert_eq!(reject.code, 0, "{}", reject.text);
    has(&reject.text, "not begun ship\n");
    has(&project.status("ship"), "rejected: split the export first\n");
    assert_eq!(project.state("ship"), "user");
    assert_ne!(project.id("ship"), first);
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
      "Ship: stopped at step 2 of 2, for the agent\nsince your last answer:\n  passed 1. First\nstop: check failed: `test -f ok` exited with",
    );
    has(&go.text, "goal: Second\ncheck: command `test -f ok` must pass\n\nhint: saga runs this check again when you go\nskill: ");
    assert!(go.text.ends_with("next: fix what failed, then run saga go\n"), "{}", go.text);
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn status_shows_the_same_stop_and_exits_1() {
    let project = shipping(&[("Second", NEEDS_OK)]);
    project.saga(&["go"]);

    let status = project.saga(&["status"]);

    assert_eq!(status.code, 1, "{}", status.text);
    has(&status.text, "Ship: stopped at step 1 of 1, for the agent\nstop: check failed: `test -f ok` exited with");
    has(&status.text, "goal: Second\ncheck: command `test -f ok` must pass\n");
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
    project.begun("ship", &saga_of("Ship", &[("First", counted)]));
    project.begun("dock", &saga_of("Dock", &[("Other", USER)]));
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
    project.begun("ship", &format!("{}next = \"write ok, then go\"\n", saga_of("Ship", &[("First", NEEDS_OK)])));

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
    project.begun("ship", &saga_of("Ship", &[("First", NEEDS_OK)]));

    let mut states = Vec::new();
    for _ in 0..3 {
      project.saga(&["go"]);
      states.push(project.state("ship"));
    }

    assert_eq!(states, ["agent", "agent", "user"]);
    has(&project.status("ship"), "Ship: stopped at step 1 of 1, for the user\nstop: capped: ");
    assert_eq!(project.saga(&["status"]).code, 3);
  }

  fn capped() -> Project {
    let project = Project::new();
    project.cap(1);
    project.begun("ship", &saga_of("Ship", &[("First", NEEDS_OK), ("Second", PASS)]));
    project.saga(&["go"]);
    project.saga(&["go"]);
    assert_eq!(project.state("ship"), "user");
    project
  }

  #[test]
  fn accepting_a_capped_step_runs_its_check_again_and_passes_no_failure() {
    let project = capped();

    let accept = project.saga(&["accept"]);
    let go = project.saga(&["go"]);

    assert_eq!(accept.code, 0, "{}", accept.text);
    has(&accept.text, "step 1 runs again\nShip: running step 1 of 2\n");
    assert_eq!(go.code, 2, "{}", go.text);
    lacks(&go.text, "passed step 1");
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn accepting_a_capped_step_whose_check_now_passes_goes_on() {
    let project = capped();
    project.write("ok", "");

    project.saga(&["accept"]);
    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    assert_eq!(project.state("ship"), "complete");
  }

  #[test]
  fn rejecting_a_capped_step_hands_it_to_the_agent_with_the_reason_and_a_fresh_count() {
    let project = capped();

    let reject = project.saga(&["reject", "write ok by hand"]);

    assert_eq!(reject.code, 0, "{}", reject.text);
    has(&reject.text, "rejected step 1: write ok by hand\nShip: stopped at step 1 of 2, for the agent\nstop: rejected by the user\n");
    has(&project.status("ship"), "finding: 1. write ok by hand\n");
    assert!(project.status("ship").ends_with("next: fix each finding, then run saga go\n"));
    project.write("ok", "");
    let go = project.saga(&["go"]);
    assert_eq!(go.code, 0, "{}", go.text);
  }

  #[test]
  fn a_review_rejected_at_the_cap_asks_the_user_and_starts_no_fix() {
    let project = Project::new();
    project.cap(1);
    project.write("chapters/prove.toml", &saga_of("Prove", &[("Prove it", r#"{ gate = "command_succeed", run = "echo run >> fixes.txt" }"#)]));
    project.begun("ship", &format!("{}on_dirty = \"prove\"\n", saga_of("Ship", &[("Review it", REVIEW)])));
    project.rejects(&["wrong"]);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "for the user\n");
    has(&go.text, "stop: capped: ");
    assert_eq!(project.lines("fixes.txt"), 0);

    project.saga(&["reject", "fix it properly"]);
    let status = project.status("ship");
    has(&status, "Ship: stopped at step 1 of 1, fix 1 of 1");
    has(&status, "finding: 1. quoted.txt:1: wrong (rule: it works)\nfinding: 2. fix it properly\n");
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
    has(&go.text, "Ship: stopped at step 1 of 2, round 2, for the agent\nstop: review rejected\ngoal: Review it\n");
    has(&go.text, "finding: 1. quoted.txt:1: wrong (rule: it works)\nfinding: 2. quoted.txt:1: worse (rule: it works)\n");
    has(&go.text, "hint: going closes these findings and starts the next review; write why into .saga/decisions.md for any you will not fix\n");
    assert!(go.text.ends_with("next: fix each finding, then run saga go\n"), "{}", go.text);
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
    has(&steps, "      answered 1. quoted.txt:1: wrong (rule: it works)\n");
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
    has(&steps.text, "      open     1. quoted.txt:1: wrong (rule: it works)\n");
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
    project.begun("ship", &format!("{}on_dirty = \"prove\"\n", saga_of("Ship", &[("Review it", REVIEW)])));
    project.rejects(&["wrong"]);

    let rejected = project.saga(&["go"]);
    has(&rejected.text, "Ship: stopped at step 1 of 1, fix 1 of 2, round 2, for the agent\nstop: review rejected\ngoal: Reproduce it\n");
    has(&rejected.text, "finding: 1. quoted.txt:1: wrong (rule: it works)\n");
    has(&rejected.text, "hint: going runs this fix's check; the review runs again once every fix passes\n");

    project.write("proof", "");
    let second = project.saga(&["go"]);
    assert_eq!(second.code, 2, "{}", second.text);
    has(&second.text, "passed fix 1\n");
    has(&second.text, "fix 2 of 2, round 2, for the agent\n");
    has(&second.text, "goal: Fix it\n");
    has(&second.text, "finding: 1. quoted.txt:1: wrong (rule: it works)\n");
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
    project.begun("ship", &format!("{}on_dirty = \"repair\"\n", saga_of("Ship", &[("Review it", REVIEW)])));
    project.rejects(&["wrong"]);

    let rejected = project.saga(&["go"]);
    let builds_before = project.lines("builds.txt");
    project.remove("answer");
    let go = project.saga(&["go"]);

    assert_eq!(rejected.code, 2, "{}", rejected.text);
    assert_eq!(builds_before, 0);
    assert_eq!(go.code, 0, "{}", go.text);
    assert_eq!(project.lines("builds.txt"), 1);
    has(&fs::read_to_string(project.root.join("build-brief.txt")).unwrap(), "Findings to fix:\n1. quoted.txt:1: wrong (rule: it works)");
  }

  #[test]
  fn an_escalated_review_asks_the_user_and_an_accept_passes_it() {
    let project = shipping(&[("Review it", REVIEW), ("After", PASS)]);
    project.escalates("should search match labels");

    let go = project.saga(&["go"]);
    let accept = project.saga(&["accept"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "Ship: stopped at step 1 of 2, for the user\nstop: escalated: should search match labels\nid: ");
    assert_eq!(accept.code, 0, "{}", accept.text);
    has(&accept.text, "passed step 1\nShip: running step 2 of 2\n");
  }

  #[test]
  fn a_rejected_escalation_becomes_a_finding_for_the_agent() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.escalates("should search match labels");
    project.saga(&["go"]);

    project.saga(&["reject", "yes, match labels"]);

    assert_eq!(project.state("ship"), "agent");
    has(&project.status("ship"), "finding: 1. yes, match labels\n");
  }

  #[test]
  fn a_reviewer_that_ends_with_no_answer_asks_the_user() {
    let project = shipping(&[("Review it", REVIEW)]);
    project.answer("looks fine to me");

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    has(&go.text, "stop: escalated: the reviewer gave no answer\n");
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
    has(&go.text, "goal: Show it\n");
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
    project.start("ship", &saga_of("Ship", &[("First", PASS)]));
    project.start("dock", &saga_of("Dock", &[("First", PASS)]));
    let (ship, dock) = (project.id("ship"), project.id("dock"));

    let bare = project.saga(&["accept"]);
    let named = project.saga(&["accept", "--id", &dock]);

    assert_eq!(bare.code, 2, "{}", bare.text);
    has(&bare.text, "several sagas wait for the user: name one with --id\n");
    has(&bare.text, &format!("{} ship: begin: Ship\n", ship));
    has(&bare.text, &format!("{} dock: begin: Dock\n", dock));
    assert_eq!(named.code, 0, "{}", named.text);
    assert_eq!((project.state("ship"), project.state("dock")), (String::from("user"), String::from("running")));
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
  fn an_end_and_a_restore_are_asked_and_answered() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["go"]);

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);
    has(&project.status("ship"), "stop: end: moved elsewhere\n");
    let ended = project.saga(&["accept"]);
    let restore = project.saga(&["restore", "ship"]);
    let left = project.saga(&["reject", "not now"]);
    let again = project.saga(&["restore", "ship"]);
    let restored = project.saga(&["accept"]);

    assert_eq!(end.code, 3, "{}", end.text);
    has(&ended.text, "ended ship\n");
    assert_eq!((restore.code, again.code), (3, 3), "{}{}", restore.text, again.text);
    has(&left.text, "left ship run ");
    has(&restored.text, "restored ship run ");
    assert_eq!(project.state("ship"), "agent");
  }

  #[test]
  fn an_end_is_asked_before_the_question_already_waiting_which_returns_when_it_is_kept() {
    let project = shipping(&[("Show it", USER)]);
    project.saga(&["go"]);

    project.saga(&["end", "--reason", "moved elsewhere", "ship"]);
    let asked = project.status("ship");
    let keep = project.saga(&["reject", "still needed"]);
    let after = project.status("ship");

    has(&asked, "stop: end: moved elsewhere\n");
    lacks(&asked, "stop: sign-off");
    has(&keep.text, "kept ship\n");
    has(&after, "stop: sign-off: Show it\n");
  }
}

mod broken_and_unowned {
  use super::*;

  #[test]
  fn an_end_of_a_saga_whose_file_is_broken_can_still_be_kept() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.write("sagas/ship.toml", "version = 1\nname = ");

    let end = project.saga(&["end", "--reason", "moved elsewhere", "ship"]);
    let id = project.saga(&["status", "--saga", "ship"]).text;
    let kept = project.saga(&["reject", "still needed"]);

    assert_eq!(end.code, 3, "{}{}", end.text, id);
    assert_eq!(kept.code, 0, "{}", kept.text);
    has(&kept.text, "kept ship\n");
  }

  #[test]
  fn a_saga_whose_file_names_no_known_gate_is_listed_as_the_agent_s_until_it_is_begun_as_the_user_s() {
    let broken = saga_of("Ship", &[("First", r#"{ gate = "nothing" }"#)]);
    let begun = shipping(&[("First", NEEDS_OK)]);
    let unbegun = Project::new();
    unbegun.start("ship", &saga_of("Ship", &[("First", NEEDS_OK)]));

    begun.write("sagas/ship.toml", &broken);
    unbegun.write("sagas/ship.toml", &broken);

    assert_eq!((begun.state("ship"), unbegun.state("ship")), (String::from("agent"), String::from("user")));
  }

  #[test]
  fn an_end_whose_runner_record_cannot_be_removed_says_so_and_finishes_once_it_can() {
    let project = shipping(&[("First", NEEDS_OK)]);
    project.saga(&["end", "--reason", "moved elsewhere", "ship"]);
    project.write(".saga/state/ship.runners/kept", "");

    let blocked = project.saga(&["accept"]);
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
    project.begun("other", &saga_of("Other", &[("First", NEEDS_OK)]));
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
    project.write(".saga/config.toml", &format!("[saga]\nround_cap = 5\nhooks.review = {}\n", reviewers));
    project.write("slow", "");
    let running = project.spawn(&["go", "--saga", "ship"]);
    assert!(eventually(|| project.root.join("reviewing").exists()), "no reviewer started");
    (project, running)
  }

  fn rewrite(project: &Project, change: impl FnOnce(&mut toml::Table)) {
    let path = project.root.join(STATE);
    let mut state: toml::Table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    change(&mut state);
    fs::write(path, toml::to_string(&state).unwrap()).unwrap();
  }

  #[test]
  fn a_reviewer_answering_after_its_vote_was_recorded_leaves_that_vote() {
    let (project, running) = reviewing(r#"["sh reviewer.sh", "sh reviewer.sh"]"#);
    assert!(eventually(|| project.lines("reviews.txt") == 2), "one reviewer never started");
    rewrite(&project, |state| {
      let vote = "verdict = \"reject\"\nfindings = [{ rule = \"it works\", at = \"quoted.txt:1\", lines = \"a quoted line\", problem = \"the first vote\", level = \"certain\" }]";
      let vote = toml::Value::Table(toml::from_str(vote).unwrap());
      let ballots = state["running"]["ballots"].as_array_mut().unwrap();
      ballots[0].as_table_mut().unwrap().insert(String::from("answer"), vote);
    });
    project.remove("slow");

    let run = finished(running);

    has(&run.text, "for the agent");
    has(&run.text, "[reviewer.sh] quoted.txt:1: the first vote");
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
    project.write("sagas/ship.toml", &text.replace("goal = \"After\"", "goal = \"Afterwards\""));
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
    project.begun("ship", &saga_of("Ship", &[("First", NEEDS_OK), ("After", PASS)]));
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

    has(&go.text, "stop: capped: failed 2 times: ");
    assert_eq!(project.state("ship"), "user");
  }

  #[test]
  fn an_edit_leaves_a_capped_step_s_question_as_it_was() {
    let project = failed_once_counted();
    project.saga(&["go"]);
    let title = |text: String| text.lines().find(|line| line.starts_with("stop: capped: ")).map(String::from);
    let before = title(project.status("ship"));
    edited(&project);

    project.saga(&["go"]);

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
    project.start("ship", &saga_of("Ship", &[("First", PASS)]));
    let waiting = project.saga(&["stop"]);
    project.saga(&["accept"]);
    project.saga(&["go"]);
    let complete = project.saga(&["stop"]);
    project.start("dock", &saga_of("Dock", &[("First", PASS)]));
    let several = project.saga(&["stop"]);

    assert_eq!((waiting.code, complete.code, several.code), (2, 2, 2));
    has(&waiting.text, "ship already waits for the user\n");
    has(&complete.text, "ship is complete\n");
    has(&several.text, "several sagas are started: name one with --saga\n");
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

  fn waiting(project: &Project) -> Running {
    let running = project.spawn(&["go", "--session", "s1"]);
    assert!(eventually(|| running.stdout.text().contains("waiting for the user\n")), "the driver never waited:\n{}", running.stdout.text());
    running
  }

  #[test]
  fn another_tool_s_press_wakes_the_agent_with_every_saga_it_drives() {
    use std::io::Write;
    let project = shipping(&[("Show it", USER)]);
    project.begun("other", &saga_of("Other", &[("Show it", USER)]));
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
  fn a_rejected_begin_wakes_the_agent_though_the_saga_still_waits() {
    let project = Project::new();
    project.start("ship", &saga_of("Ship", &[("First", PASS)]));
    let child = waiting(&project);

    project.saga(&["reject", "split the export first"]);
    let run = finished(child);

    assert_eq!(run.code, 2, "{}", run.text);
    has(&run.text, "the user rejected the begin question: split the export first\nShip: waits for the user to begin it\n");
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
    project.begun("ship", &saga_of("Ship", &[("First", NEEDS_OK)]));
    project.begun("dock", &saga_of("Dock", &[("Show it", USER)]));
    project.begun("anchor", &saga_of("Anchor", &[("First", PASS)]));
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
    project.start("ship", &saga_of("Ship", &[("First", PASS)]));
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
  fn a_later_entry_never_runs_ahead_of_one_that_has_not_passed() {
    let project = Project::new();
    let text =
      "version = 1\nname = \"Ship\"\n\n[[step]]\nid = \"a\"\ngoal = \"Show it\"\ncheck = { gate = \"user_review\" }\n\n[[step]]\nid = \"b\"\nneeds = []\ngoal = \"Free\"\ncheck = { gate = \"command_succeed\", run = \"touch ran\" }\n";
    project.begun("ship", text);

    let go = project.saga(&["go"]);

    assert_eq!(go.code, 0, "{}", go.text);
    assert_eq!(project.state("ship"), "user");
    assert!(!project.root.join("ran").exists());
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
    format!("\n[[step]]\nid = \"{}\"\n{}goal = \"Work {}\"\ncheck = {}\n", id, needs, id, check)
  }

  fn saga_with(entries: &[String]) -> String {
    format!("version = 1\nname = \"Order\"\n{}", entries.concat())
  }

  fn reviewing(needs: &str) -> Project {
    let project = Project::new();
    project.begun("order", &saga_with(&[entry("a", "", PASS), entry("b", needs, REVIEW), entry("c", "", PASS)]));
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
    project.begun("order", &saga_with(&[entry("a", "", PASS), String::from(included)]));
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
    project.begun("order", &saga_with(&[include("a"), include("b")]));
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
    format!(r#"{{"rule": "it works", "at": "quoted.txt:1", "lines": "{}", "problem": "{}", "level": "{}"}}"#, lines, problem, level)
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
  fn a_quote_not_in_the_file_goes_back_and_the_second_answer_replaces_the_first() {
    let project = reviewed(&[finding("one", MISSING, "certain"), finding("two", FOUND, "certain")]);
    project.write("resent", &rejection(&[finding("three", FOUND, "certain")]));

    let run = go(&project);

    has(&run, "finding: 1. quoted.txt:1: three (rule: it works)\n\nhint: ");
    let sent = read(&project, "sent-back.txt");
    has(&sent, "\nnot found: quoted.txt:1: one (rule: it works)\nEnd your reply with one JSON line");
    assert!(!sent.contains("two"), "{}", sent);
    has(&log(&project), " sent back\n");
  }

  #[test]
  fn a_quote_still_not_in_the_file_is_skipped_and_the_step_passes_saying_so() {
    let project = reviewed(&[finding("one", MISSING, "certain")]);
    project.write("resent", &rejection(&[finding("one", MISSING, "certain")]));

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved, 1 finding skipped)\n");
    has(&steps(&project), "    round 1 / reviewer.sh\n      skipped  1. quoted.txt:1: one (rule: it works): the quoted lines are not in quoted.txt\n");
    has(&log(&project), "\nsaga: skipped: quoted.txt:1: one (rule: it works): the quoted lines are not in quoted.txt\n");
  }

  #[test]
  fn a_reviewer_sent_back_that_gives_no_answer_leaves_its_first_one() {
    let project = reviewed(&[finding("one", MISSING, "certain"), finding("two", FOUND, "certain")]);
    project.write("resent", "thinking\n");
    project.write("reviewer.sh", &REVIEWER.replace("echo run >> reviews.txt", "echo run >> reviews.txt\nif [ -f sent-back.txt ]; then echo thinking; exit; fi"));

    let run = go(&project);

    has(&run, "finding: 1. quoted.txt:1: two (rule: it works)\nskipped: 1 finding, kept in the agent log\n");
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
        "finding: 1. quoted.txt:90: one (rule: it works)\nfinding: 2. quoted.txt:2-4: two (rule: it works)\nfinding: 3. {}: three (rule: it works)\nskipped: 3 findings, ",
        whole
      ),
    );
    for problem in ["four", "five", "six"] {
      has(&steps(&project), &format!(": {} (rule: it works): the quoted lines are not in quoted.txt\n", problem));
    }
  }

  #[test]
  fn a_finding_that_is_not_five_filled_parts_is_no_answer() {
    let whole = finding("one", FOUND, "certain");
    let refused = [
      String::from(r#""quoted.txt:1: one""#),
      whole.replace(r#", "level": "certain""#, ""),
      whole.replace(r#""level""#, r#""note": "x", "level""#),
      whole.replace("certain", "sure"),
      whole.replace("it works", " "),
      whole.replace(FOUND, r"\n"),
    ];
    for finding in refused {
      let project = reviewed(std::slice::from_ref(&finding));

      let run = go(&project);

      assert!(run.contains("stop: escalated: the reviewer gave no answer\n"), "{} gave {}", finding, run);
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
    let reviewer = PathBuf::from("/proc").join(read(&project, "reviewing").trim());
    project.remove("slow");
    assert!(eventually(|| !reviewer.exists()), "the reviewer never ended");
    project
  }

  #[test]
  fn a_review_taken_over_skips_only_the_doubtful_and_asks_no_one_again() {
    let project = unwatched(&[finding("one", MISSING, "certain"), finding("two", FOUND, "likely"), finding("three", FOUND, "doubtful")]);

    let run = go(&project);

    has(
      &run,
      "finding: 1. quoted.txt:1: one (rule: it works)\nfinding: 2. quoted.txt:1: two (rule: it works)\nskipped: 1 finding, kept in the agent log\n",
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
    has(&shown.text, "finding: 1. quoted.txt:1: one (rule: it works)\n");
    assert_eq!((shown_at, answered), (1, [2, 3]));
  }

  #[test]
  fn a_rejection_another_sagas_start_records_is_still_shown_first() {
    let project = unwatched(&[finding("one", FOUND, "certain")]);
    project.begun("other", &saga_of("Other", &[("Wait", NEEDS_OK)]));
    has(&project.status("ship"), "finding: 1. quoted.txt:1: one (rule: it works)\n");

    let shown = go(&project);

    has(&shown, "finding: 1. quoted.txt:1: one (rule: it works)\n");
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

    has(&shown.text, "finding: 1. quoted.txt:1: one (rule: it works)\n");
    assert_eq!((shown_at, answered), (1, [2, 3]));
  }

  #[test]
  fn a_doubtful_finding_is_skipped_without_another_run() {
    let project = reviewed(&[finding("one", MISSING, "doubtful"), finding("two", MISSING, "doubtful")]);

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved, 2 findings skipped)\n");
    has(&steps(&project), "      skipped  2. quoted.txt:1: two (rule: it works): doubtful\n");
    assert_eq!((project.lines("reviews.txt"), project.lines("opinions.txt")), (1, 0));
  }

  #[test]
  fn a_likely_finding_the_second_reviewer_finds_wrong_is_skipped_and_the_rest_stand() {
    let project = reviewed(&[finding("one", FOUND, "likely"), finding("two", FOUND, "certain"), finding("three", FOUND, "likely"), finding("four", FOUND, "likely")]);
    judged(&project, r#"{"finding": 1, "stands": false, "reason": "line 4 checks it"}, {"finding": 2, "stands": true}"#);

    let run = go(&project);

    let open = "finding: 1. quoted.txt:1: two (rule: it works)\nfinding: 2. quoted.txt:1: three (rule: it works)\nfinding: 3. quoted.txt:1: four (rule: it works)\nskipped: 1 finding, kept in the agent log\n\nhint: ";
    has(&run, open);
    has(&project.status("ship"), open);
    has(
      &steps(&project),
      "      open     3. quoted.txt:1: four (rule: it works)\n      skipped  1. quoted.txt:1: one (rule: it works): the second reviewer: line 4 checks it\n",
    );
    let log = log(&project);
    has(&log, "\nsecond-opinion step 1: Review it\nrun: started ");
    has(&log, " second-opinion round 1\n");
    has(&log, "\nsaga: skipped: quoted.txt:1: one (rule: it works): the second reviewer: line 4 checks it\nrun: ended ");
    has(&log, " 2 of 3 stand\n");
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

    has(&run, "finding: 1. quoted.txt:1: one (rule: it works)\nsecond opinion failed: it gave no answer\n");
    has(&steps(&project), "      open     1. quoted.txt:1: one (rule: it works)\n      failed   second opinion: it gave no answer\n");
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

      has(&run, "finding: 1. quoted.txt:1: one (rule: it works)\nsecond opinion failed: it gave no answer\n");
    }
  }

  #[test]
  fn a_second_opinion_that_cannot_start_skips_nothing_and_says_so() {
    let project = reviewed(&[finding("one", FOUND, "likely")]);
    project.write("reviewer.sh", &REVIEWER.replace("echo run >> reviews.txt", "echo run >> reviews.txt\ntouch \"$SAGA_REVIEW_DIR/second\""));

    let run = go(&project);

    has(&run, "finding: 1. quoted.txt:1: one (rule: it works)\nsecond opinion failed: could not start\n");
    assert_eq!(project.lines("opinions.txt"), 0);
  }

  #[test]
  fn one_second_opinion_covers_every_reviewer_of_a_list() {
    let project = reviewed(&[finding("one", FOUND, "likely")]);
    project.write(".saga/config.toml", "[saga]\nhooks.review = [\"sh reviewer.sh\", \"sh reviewer.sh --model m\"]\n");
    judged(&project, r#"{"finding": 2, "stands": false, "reason": "no"}"#);

    let run = go(&project);

    has(&run, "finding: 1. [reviewer.sh] quoted.txt:1: one (rule: it works)\nskipped: 1 finding, kept in the agent log\n");
    has(&steps(&project), "      skipped  1. [reviewer.sh (m)] quoted.txt:1: one (rule: it works): the second reviewer: no\n");
    assert_eq!(project.lines("opinions.txt"), 1);
  }

  #[test]
  fn an_escalation_asks_for_no_second_opinion() {
    let project = reviewed(&[finding("one", FOUND, "likely")]);
    project.write("escalate.sh", "id=$(sed -n 's/^unlock id: //p')\nprintf '{\"verdict\": \"escalate\", \"id\": \"%s\", \"reason\": \"ask\"}\\n' \"$id\"\n");
    project.write(".saga/config.toml", "[saga]\nhooks.review = [\"sh reviewer.sh\", \"sh escalate.sh\"]\n");

    let run = go(&project);

    has(&run, "stop: escalated: [escalate.sh] ask\n");
    assert_eq!(project.lines("opinions.txt"), 0);
  }

  #[test]
  fn a_passed_step_keeps_what_each_round_skipped() {
    let project = reviewed(&[finding("one", FOUND, "certain"), finding("two", FOUND, "doubtful")]);
    go(&project);
    project.write("answer", &rejection(&[finding("three", FOUND, "doubtful")]));

    let run = go(&project);

    has(&run, "  reviewed 1. Review it (approved, 1 finding skipped, 2 rounds)\n");
    let kept = "    round 1 / reviewer.sh\n      answered 1. quoted.txt:1: one (rule: it works)\n      skipped  1. quoted.txt:1: two (rule: it works): doubtful\n    round 2 / reviewer.sh\n      skipped  1. quoted.txt:1: three (rule: it works): doubtful\n";
    has(&steps(&project), kept);
  }
}

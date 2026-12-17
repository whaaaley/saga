use crate::format::saga::Saga;
use crate::gates::outcome::Answer;
use crate::progression::machine::{Event, Progression};
use crate::progression::machine::{Mode, Next};
use crate::progression::types::Lifecycle;
use crate::progression::types::State;

const SAGA: &str = r#"
name = "Machine"
version = 1

[[step]]
id = "a"
goal = "Write a"
check = { gate = "command_succeed", run = "true" }

[[step]]
id = "b"
goal = "Review a"
check = { gate = "agent_review" }

[[step]]
id = "c"
goal = "Sign a off"
check = { gate = "user_review" }

[[step]]
id = "d"
goal = "Write d"
check = { gate = "command_succeed", run = "true" }
"#;

struct Written(std::path::PathBuf);

impl Drop for Written {
  fn drop(&mut self) {
    let _ = std::fs::remove_file(&self.0);
  }
}

fn written(name: &str, text: &str) -> Written {
  static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
  let path = std::env::temp_dir().join(format!("saga-machine-{}-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst), name));
  std::fs::write(&path, text).unwrap();
  Written(path)
}

fn saga_of(name: &str, text: &str) -> Saga {
  let file = written(name, text);
  crate::format::include::read_saga(&file.0.display().to_string()).unwrap()
}

fn saga() -> Saga {
  saga_of("machine.toml", SAGA)
}

fn begun(saga: &Saga) -> State {
  let waiting = State {
    waiting: true,
    run: 7,
    config: crate::gates::review::config_fingerprint(),
    ..State::default()
  };
  Progression::new(saga, waiting).apply(Event::Begin).unwrap().state
}

#[test]
fn begin_makes_the_first_step_active() {
  let saga = saga();
  let state = begun(&saga);
  assert!(!state.waiting);
  assert_eq!(state.entry().as_deref(), Some("a"));
  assert!(crate::progression::machine::lifecycle(&state) == Lifecycle::InProgress);
}

#[test]
fn a_passing_check_moves_to_the_next_step_and_says_so() {
  let saga = saga();
  let applied = Progression::new(&saga, begun(&saga)).apply(Event::Checked { answer: Answer::Approve, cap: 3 }).unwrap();
  assert_eq!(applied.line, "passed step 1");
  assert_eq!((applied.code, applied.failed), (0, 0));
  assert_eq!(applied.state.entry().as_deref(), Some("b"));
}

#[test]
fn a_failing_check_below_the_cap_counts_a_failure() {
  let saga = saga();
  let applied = Progression::new(&saga, begun(&saga))
    .apply(Event::Checked {
      answer: Answer::Reject(String::from("boom")),
      cap: 3,
    })
    .unwrap();
  assert_eq!(applied.line, "not yet: boom");
  assert_eq!(applied.failed, 1);
  assert_eq!(applied.state.failures(), 1);
  assert_eq!(applied.events, ["Check failed on step 1: boom"]);
}

#[test]
fn a_failing_check_at_the_cap_holds_the_step_for_a_request() {
  let saga = saga();
  let applied = Progression::new(&saga, begun(&saga))
    .apply(Event::Checked {
      answer: Answer::Reject(String::from("boom")),
      cap: 1,
    })
    .unwrap();
  assert_eq!(applied.line, "held step 1: boom");
  assert_eq!(applied.holds_from, 0);
  assert_eq!(applied.state.held.len(), 1);
  assert_eq!(applied.state.held[0].failed, 1);
  assert_eq!(applied.state.held[0].id, "a");
  assert!(applied.events.contains(&String::from("Step 1 held: Write a")));
}

#[test]
fn a_hold_with_no_other_entry_to_open_leaves_the_saga_held() {
  let saga = saga_of("one.toml", "name = \"One\"\nversion = 1\n\n[[step]]\nid = \"a\"\ngoal = \"Write a\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n");
  let applied = Progression::new(&saga, begun(&saga))
    .apply(Event::Checked {
      answer: Answer::Reject(String::from("boom")),
      cap: 1,
    })
    .unwrap();
  assert!(crate::progression::machine::lifecycle(&applied.state) == Lifecycle::Held);
}

fn reviewing(saga: &Saga) -> State {
  Progression::new(saga, begun(saga)).apply(Event::Checked { answer: Answer::Approve, cap: 3 }).unwrap().state
}

#[test]
fn a_rejected_review_opens_its_findings() {
  let saga = saga();
  let applied = Progression::new(&saga, reviewing(&saga))
    .apply(Event::Reviewed {
      answer: Answer::Reject(String::from("1. a.rs:1: x\n2. b.rs:2: y")),
      cap: 3,
    })
    .unwrap();
  assert_eq!(applied.failed, 1);
  assert_eq!(applied.state.findings().len(), 2);
  assert_eq!(applied.state.rejected(), 1);
}

#[test]
fn an_approved_review_reaching_a_user_step_holds_it_at_once() {
  let saga = saga();
  let applied = Progression::new(&saga, reviewing(&saga)).apply(Event::Reviewed { answer: Answer::Approve, cap: 3 }).unwrap();
  assert_eq!(applied.line, "passed step 2\nheld step 3: by user");
  assert_eq!(applied.holds_from, 0);
  assert_eq!(applied.state.held.len(), 1);
  assert!(applied.events.contains(&String::from("Step 3 held: Sign a off")));
}

#[test]
fn an_escalated_review_holds_with_its_reason() {
  let saga = saga();
  let applied = Progression::new(&saga, reviewing(&saga))
    .apply(Event::Reviewed {
      answer: Answer::Escalate(String::from("ask")),
      cap: 3,
    })
    .unwrap();
  assert_eq!(applied.line, "held step 2: ask");
  assert_eq!(applied.state.held[0].reason, "ask");
}

#[test]
fn dropping_the_active_chapter_opens_the_next_met_entry() {
  let saga = saga();
  let applied = Progression::new(&saga, begun(&saga))
    .apply(Event::DropChapters {
      ids: vec![String::from("a")],
      reason: String::from("gone"),
    })
    .unwrap();
  assert_eq!(applied.state.entry().as_deref(), Some("b"));
  assert!(applied.state.dropped.iter().any(|dropped| dropped.id == "a" && dropped.reason == "gone"));
}

fn fixed() -> Saga {
  let fixes = written(
    "fixes.toml",
    "name = \"Fixes\"\nversion = 1\n\n[[step]]\ngoal = \"Reproduce\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n\n[[step]]\ngoal = \"Fix\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n",
  );
  let text = format!(
    "name = \"Fixed\"\nversion = 1\n\n[[step]]\nid = \"r\"\ngoal = \"Review r\"\ncheck = {{ gate = \"agent_review\" }}\non_dirty = {:?}\n",
    fixes.0.display().to_string()
  );
  saga_of("fixed.toml", &text)
}

fn rejected(saga: &Saga) -> State {
  Progression::new(saga, begun(saga))
    .apply(Event::Reviewed {
      answer: Answer::Reject(String::from("1. a.rs:1: x")),
      cap: 5,
    })
    .unwrap()
    .state
}

#[test]
fn a_rejected_review_with_fixes_enters_its_first_fix() {
  let saga = fixed();
  let state = rejected(&saga);
  assert_eq!(state.fixing(), Some(0));
  assert_eq!(state.findings().len(), 1);
}

#[test]
fn a_passing_fix_moves_to_the_next_fix_then_back_to_review() {
  let saga = fixed();
  let first = Progression::new(&saga, rejected(&saga)).apply(Event::Checked { answer: Answer::Approve, cap: 5 }).unwrap();
  assert_eq!(first.line, "passed fix 1");
  assert_eq!(first.state.fixing(), Some(1));
  let last = Progression::new(&saga, first.state).apply(Event::Checked { answer: Answer::Approve, cap: 5 }).unwrap();
  assert_eq!(last.line, "passed fix 2");
  assert_eq!(last.state.fixing(), None);
  assert_eq!(last.state.entry().as_deref(), Some("r"));
}

#[test]
fn a_failing_fix_counts_a_failure_and_stays_on_its_fix() {
  let saga = fixed();
  let applied = Progression::new(&saga, rejected(&saga))
    .apply(Event::Checked {
      answer: Answer::Reject(String::from("still")),
      cap: 5,
    })
    .unwrap();
  assert_eq!(applied.failed, 1);
  assert_eq!(applied.state.fixing(), Some(0));
  assert_eq!(applied.state.failures(), 2);
}

fn running(saga: &Saga, auto: bool) -> State {
  let mut state = begun(saga);
  let identity = crate::progression::types::Identity { pid: 1, start: 1, boot: String::new() };
  let attempt = crate::progression::types::Attempt {
    number: 1,
    gate: crate::progression::types::Gate::Check,
    hash: String::from("h"),
    entry: String::from("a"),
    inner: 0,
    fixing: None,
    work: String::new(),
    whole: String::new(),
    config: String::new(),
    started: 0,
    supervisor: identity,
    runner: None,
    token: None,
    consumed: None,
    ballots: Vec::new(),
    auto,
  };
  state.active.iter_mut().for_each(|active| active.running = Some(attempt.clone()));
  state
}

#[test]
fn a_failing_check_an_auto_advance_started_withdraws_its_attempt_counting_nothing() {
  let saga = saga();
  let applied = Progression::new(&saga, running(&saga, true))
    .apply(Event::Checked {
      answer: Answer::Reject(String::from("boom")),
      cap: 3,
    })
    .unwrap();
  assert_eq!((applied.line.as_str(), applied.failed, applied.code), ("", 0, 0));
  assert!(applied.events.is_empty());
  assert!(applied.state.running().is_none());
  assert_eq!(applied.state.failures(), 0);
  assert_eq!(applied.state.entry().as_deref(), Some("a"));
}

#[test]
fn a_passing_check_an_auto_advance_started_passes_as_a_manual_one() {
  let saga = saga();
  let applied = Progression::new(&saga, running(&saga, true)).apply(Event::Checked { answer: Answer::Approve, cap: 3 }).unwrap();
  assert_eq!(applied.line, "passed step 1");
}

#[test]
fn next_and_acting_read_the_active_step() {
  let saga = saga();
  let progression = Progression::new(&saga, begun(&saga));
  assert_eq!(progression.next(Mode::Auto, false), Next::Run);
  assert_eq!(progression.acting("machine"), Some((String::from("machine"), 7, String::from("a"), 0, None, 0, 0)));
  let waiting = Progression::new(&saga, State { waiting: true, ..State::default() });
  assert_eq!(waiting.next(Mode::Manual, false), Next::Waiting);
  assert_eq!(waiting.acting("machine"), None);
}

#[test]
fn withdrawing_an_auto_attempt_needs_no_saga_and_counts_nothing() {
  let saga = saga();
  let state = crate::progression::machine::withdraw(running(&saga, true));
  assert!(state.running().is_none());
  assert_eq!(state.failures(), 0);
  assert_eq!(state.entry().as_deref(), Some("a"));
}

#[test]
fn a_hold_whose_step_changed_since_its_key_reads_stale() {
  let saga = saga();
  let applied = Progression::new(&saga, begun(&saga))
    .apply(Event::Checked {
      answer: Answer::Reject(String::from("boom")),
      cap: 1,
    })
    .unwrap();
  let held = applied.state.held[0].clone();
  assert_eq!(crate::progression::machine::stale_hold(&saga, &held, 0), None);
  let changed = crate::progression::types::Held { work: String::from("other"), ..held };
  assert_eq!(crate::progression::machine::stale_hold(&saga, &changed, 0).as_deref(), Some("step 1 changed since its key was issued; run saga accept"));
}

fn held_at(id: &str) -> crate::progression::types::Held {
  crate::progression::types::Held {
    id: String::from(id),
    ..crate::progression::types::Held::default()
  }
}

#[test]
fn a_press_on_a_held_command_check_retries_on_accept_and_sends_back_on_reject() {
  use crate::progression::machine::{Press, route_press};
  let saga = saga();
  assert_eq!(route_press(&saga, &held_at("a"), Answer::Approve), Ok(Press::Retry));
  assert_eq!(route_press(&saga, &held_at("a"), Answer::Reject(String::from("no"))), Ok(Press::SendBack));
  assert_eq!(route_press(&saga, &held_at("a"), Answer::SendBack), Ok(Press::SendBack));
}

#[test]
fn a_press_on_a_held_review_passes_on_accept_keeps_it_on_reject_and_reopens_on_send_back() {
  use crate::progression::machine::{Press, route_press};
  let saga = saga();
  assert_eq!(route_press(&saga, &held_at("b"), Answer::Approve), Ok(Press::Pass));
  assert_eq!(route_press(&saga, &held_at("b"), Answer::Reject(String::from("no"))), Ok(Press::Reject(String::from("no"))));
  assert_eq!(route_press(&saga, &held_at("b"), Answer::SendBack), Ok(Press::SendBack));
}

#[test]
fn a_press_on_a_held_user_step_passes_or_keeps_it_and_refuses_send_back() {
  use crate::progression::machine::{Press, route_press};
  let saga = saga();
  assert_eq!(route_press(&saga, &held_at("c"), Answer::Approve), Ok(Press::Pass));
  assert_eq!(route_press(&saga, &held_at("c"), Answer::Reject(String::from("no"))), Ok(Press::Reject(String::from("no"))));
  assert_eq!(route_press(&saga, &held_at("c"), Answer::SendBack), Err("a held user step takes approve or reject"));
  assert_eq!(route_press(&saga, &held_at("c"), Answer::Escalate(String::from("x"))), Err("a held step takes approve or reject"));
}

fn retrying(saga: &Saga) -> State {
  Progression::new(saga, begun(saga))
    .apply(Event::Checked {
      answer: Answer::Reject(String::from("boom")),
      cap: 1,
    })
    .unwrap()
    .state
}

#[test]
fn a_passing_retry_passes_the_held_step() {
  let saga = saga();
  let applied = Progression::new(&saga, retrying(&saga))
    .apply(Event::Retried {
      entry: String::from("a"),
      inner: 0,
      answer: Answer::Approve,
    })
    .unwrap();
  assert_eq!(applied.line, "passed step 1");
  assert!(applied.state.held.is_empty());
  assert_eq!(applied.rekey, None);
}

#[test]
fn a_failing_retry_keeps_the_hold_with_its_reason_and_asks_for_a_fresh_key() {
  let saga = saga();
  let applied = Progression::new(&saga, retrying(&saga))
    .apply(Event::Retried {
      entry: String::from("a"),
      inner: 0,
      answer: Answer::Reject(String::from("again")),
    })
    .unwrap();
  assert_eq!(applied.line, "not yet: again");
  assert_eq!((applied.code, applied.failed), (1, 1));
  assert_eq!(applied.state.held[0].reason, "again");
  assert_eq!(applied.rekey, Some(0));
}

#[test]
fn a_retry_of_a_step_no_longer_held_or_sent_back_is_refused() {
  let saga = saga();
  let gone = Progression::new(&saga, retrying(&saga)).apply(Event::Retried {
    entry: String::from("b"),
    inner: 0,
    answer: Answer::Approve,
  });
  assert_eq!(gone.err().map(|error| error.to_string()).as_deref(), Some("the held step this retry checks is no longer held"));
  let sent = Progression::new(&saga, retrying(&saga)).apply(Event::Retried {
    entry: String::from("a"),
    inner: 0,
    answer: Answer::SendBack,
  });
  assert_eq!(sent.err().map(|error| error.to_string()).as_deref(), Some("a check gate takes approve or reject"));
}

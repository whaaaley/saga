use crate::format::saga::Saga;
use crate::gates::outcome::Answer;
use crate::output::message::{self, Message};
use crate::output::print::{Seen, Shown};
use crate::progression::machine::{self, Applied, Decision, Event, Progression, Ready, Stop};
use crate::progression::types::{Attempt, Gate, Judged, State, Stopped};
use crate::requests::pin;

const SAGA: &str = r#"
name = "Machine"
version = 1

[[step]]
id = "a"
prompt = "Write a"
check = { gate = "command_succeed", run = "true" }

[[step]]
id = "b"
prompt = "Review a"
check = { gate = "agent_review" }

[[step]]
id = "c"
prompt = "Sign a off"
check = { gate = "user_review", user_only = true }

[[step]]
id = "d"
prompt = "Write d"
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

fn reviewable() -> Saga {
  saga_of("reviewable.toml", &SAGA.replace(", user_only = true", ""))
}

fn fixed() -> Saga {
  let fix = |prompt: &str| format!("[[step]]\nprompt = \"{prompt}\"\ncheck = {{ gate = \"command_succeed\", run = \"true\" }}\n");
  let fixes = written("fixes.toml", &format!("version = 1\nname = \"Fixes\"\n\n{}\n{}", fix("Prove it"), fix("Fix it")));
  let text = SAGA.replace("{ gate = \"agent_review\" }", &format!("{{ gate = \"agent_review\" }}\non_dirty = \"{}\"", fixes.0.display()));
  saga_of("fixed.toml", &text)
}

fn apply(saga: &Saga, state: State, event: Event) -> Applied {
  Progression::new(saga, state).apply(event).unwrap()
}

fn begun(saga: &Saga) -> State {
  let waiting = State {
    run: 7,
    hash: pin::saga_hash(saga),
    ..State::default()
  };
  apply(saga, waiting, Event::Begin).state
}

fn working(state: State, counted: bool) -> State {
  let (entry, inner) = (state.entry().unwrap(), state.inner().unwrap());
  let attempt = Attempt {
    number: 1,
    gate: Gate::Check,
    hash: String::new(),
    entry,
    inner,
    fixing: state.fixing(),
    work: String::new(),
    reviewer: String::new(),
    started: 0,
    runner: None,
    driver: None,
    answer: None,
    judged: Judged::default(),
    counted,
  };
  machine::started(state, attempt)
}

fn check(saga: &Saga, state: State, counted: bool, answer: Answer, cap: usize) -> Applied {
  let applied = apply(saga, working(state, counted), Event::Checked { answer, cap });
  Applied {
    state: machine::without_attempt(applied.state, ""),
    ..applied
  }
}

fn fail(why: &str) -> Answer {
  Answer::Reject(String::from(why))
}

fn review(saga: &Saga, state: State, answer: Answer, cap: usize) -> Applied {
  apply(saga, state, Event::Reviewed { answer, cap })
}

fn reviewing(saga: &Saga) -> State {
  check(saga, begun(saga), false, Answer::Approve, 3).state
}

fn signing(saga: &Saga) -> State {
  review(saga, reviewing(saga), Answer::Approve, 3).state
}

fn reject(saga: &Saga, state: State) -> Applied {
  apply(
    saga,
    state,
    Event::Rejected {
      about: String::from("it"),
      reason: String::from("not yet"),
    },
  )
}

fn decided(saga: &Saga, state: &State) -> Decision {
  Progression::new(saga, state.clone()).decide()
}

fn findings(state: &State) -> Vec<(&str, bool)> {
  state.findings().iter().map(|finding| (finding.text.as_str(), finding.answered)).collect()
}

#[test]
fn begin_makes_the_first_step_ready() {
  let saga = saga();
  let state = begun(&saga);

  assert_eq!(state.at(&saga), 0);
  assert_eq!(decided(&saga, &state), Decision::Ready(Ready::Check));
}

#[test]
fn a_passing_check_moves_to_the_next_step_and_says_so() {
  let saga = saga();
  let applied = check(&saga, begun(&saga), false, Answer::Approve, 3);

  assert_eq!(applied.line, "passed step 1");
  assert_eq!(decided(&saga, &applied.state), Decision::Ready(Ready::Review));
}

#[test]
fn a_first_failing_check_stops_for_the_agent_counting_nothing() {
  let saga = saga();
  let applied = check(&saga, begun(&saga), false, fail("boom"), 1);

  assert_eq!(decided(&saga, &applied.state), Decision::Stop(Stop::Failed(String::from("boom"))));
  assert_eq!(applied.state.failures(), 0);
  assert_eq!(applied.events, ["Check failed on step 1: boom"]);
}

#[test]
fn a_failed_check_is_logged_with_its_last_line_or_its_command_when_it_printed_nothing() {
  let saga = saga();
  let logged = |why: &str| check(&saga, begun(&saga), false, fail(why), 3).events;

  let printed = logged("exit status: 1, expected 0\nrunning 2 tests\nsearch: an empty query finds a step\n\n");
  assert_eq!(printed, ["Check failed on step 1: search: an empty query finds a step (exit status: 1, expected 0)"]);
  assert_eq!(logged("exit status: 1, expected 0"), ["Check failed on step 1: `true` (exit status: 1, expected 0)"]);
  assert_eq!(logged("check timed out\nstill running"), ["Check failed on step 1: check timed out"]);
}

#[test]
fn a_check_that_printed_other_output_is_logged_with_both_outputs() {
  let saga = saga();

  let applied = check(&saga, begun(&saga), false, fail("printed other output\nexpected output hello, got helo"), 3);

  assert_eq!(applied.events, ["Check failed on step 1: expected output hello, got helo"]);
}

#[test]
fn a_step_stuck_on_a_silent_check_is_logged_with_the_command() {
  let saga = saga();
  let once = check(&saga, begun(&saga), true, fail("exit status: 1, expected 0"), 2).state;

  let capped = check(&saga, once, true, fail("exit status: 1, expected 0"), 2);

  assert_eq!(capped.events[1], "Step 1 is stuck: failed 2 times, the last: `true` (exit status: 1, expected 0)");
}

#[test]
fn a_failed_fix_is_logged_with_the_fix_s_own_command() {
  let saga = fixed();
  let rejected = review(&saga, reviewing(&saga), fail("src/a.rs:1: wrong"), 3).state;

  let applied = check(&saga, rejected, false, fail("exit status: 1, expected 0"), 3);

  assert_eq!(applied.events, ["Check failed on step 2: `true` (exit status: 1, expected 0)"]);
}

#[test]
fn a_counted_failure_at_the_cap_asks_the_user() {
  let saga = saga();
  let once = check(&saga, begun(&saga), true, fail("boom"), 2).state;
  assert_eq!(decided(&saga, &once), Decision::Stop(Stop::Failed(String::from("boom"))));

  let capped = check(&saga, once, true, fail("boom"), 2);

  assert_eq!(decided(&saga, &capped.state), Decision::Stop(Stop::Stuck(String::from("boom"))));
  assert_eq!(capped.events, ["Check failed on step 1: boom", "Step 1 is stuck: failed 2 times, the last: boom"]);
}

#[test]
fn trying_a_capped_step_again_starts_its_count_over_and_passes_nothing() {
  let saga = saga();
  let capped = check(&saga, begun(&saga), true, fail("boom"), 1).state;

  let state = machine::uncapped(capped);

  assert_eq!((state.at(&saga), state.failures()), (0, 0));
  assert_eq!(decided(&saga, &state), Decision::Ready(Ready::Check));
}

#[test]
fn a_rejected_review_opens_its_findings_and_the_next_round() {
  let saga = saga();
  let state = review(&saga, reviewing(&saga), fail("1. one\n2. two"), 5).state;

  assert_eq!(decided(&saga, &state), Decision::Stop(Stop::Rejected { by_user: false }));
  assert_eq!(state.rejected(), 1);
  assert_eq!(findings(&state), [("one", false), ("two", false)]);
}

#[test]
fn issuing_the_next_review_answers_the_open_findings() {
  let saga = saga();
  let rejected = review(&saga, reviewing(&saga), fail("1. one"), 5).state;

  let state = machine::review_begun(rejected);

  assert_eq!(findings(&state), [("one", true)]);
  assert_eq!(state.stopped(), None);
}

#[test]
fn a_review_rejected_at_the_cap_is_stuck_and_starts_no_fix() {
  let saga = fixed();
  let state = review(&saga, reviewing(&saga), fail("1. one"), 1).state;

  assert!(matches!(decided(&saga, &state), Decision::Stop(Stop::Stuck(_))));
  assert_eq!(state.fixing(), None);
}

#[test]
fn an_escalated_review_is_stuck_and_reviewed_again_when_tried_again() {
  let saga = saga();
  let asked = review(&saga, reviewing(&saga), Answer::Escalate(String::from("which one")), 5).state;
  assert_eq!(asked.stopped(), Some(&Stopped::Escalated { reason: String::from("which one") }));
  assert_eq!(decided(&saga, &asked), Decision::Stop(Stop::Stuck(String::from("which one"))));

  assert_eq!(decided(&saga, &machine::uncapped(asked)), Decision::Ready(Ready::Review));
}

#[test]
fn a_passing_fix_moves_to_the_next_fix_then_back_to_the_review() {
  let saga = fixed();
  let rejected = review(&saga, reviewing(&saga), fail("1. one"), 5).state;
  assert_eq!(rejected.fixing(), Some(0));

  let first = check(&saga, rejected, true, Answer::Approve, 5);
  assert_eq!((first.line.as_str(), first.state.fixing()), ("passed fix 1", Some(1)));
  assert_eq!(findings(&first.state), [("one", false)]);

  let second = check(&saga, first.state, true, Answer::Approve, 5);
  assert_eq!((second.line.as_str(), second.state.fixing()), ("passed fix 2", None));
  assert_eq!(decided(&saga, &second.state), Decision::Ready(Ready::Review));
}

#[test]
fn a_failing_fix_stays_on_its_fix() {
  let saga = fixed();
  let rejected = review(&saga, reviewing(&saga), fail("1. one"), 5).state;

  let state = check(&saga, rejected, true, fail("boom"), 5).state;

  assert_eq!((state.fixing(), state.failures()), (Some(0), 2));
  assert_eq!(decided(&saga, &state), Decision::Stop(Stop::Failed(String::from("boom"))));
}

#[test]
fn an_approved_review_reaching_a_user_step_asks_at_once() {
  let saga = saga();
  let applied = review(&saga, reviewing(&saga), Answer::Approve, 5);

  assert_eq!(decided(&saga, &applied.state), Decision::Stop(Stop::Asks));
  assert_eq!(applied.events.last().unwrap(), "Step 3 waits for the user: sign-off: Sign a off");
}

#[test]
fn an_accepted_sign_off_makes_the_next_check_ready_and_starts_none() {
  let saga = saga();
  let applied = apply(&saga, signing(&saga), Event::Accepted);

  assert_eq!(applied.line, "passed step 3");
  assert!(applied.state.running().is_none());
  assert_eq!(decided(&saga, &applied.state), Decision::Ready(Ready::Check));
}

#[test]
fn a_rejected_sign_off_stops_for_the_agent_then_asks_again() {
  let saga = saga();
  let applied = reject(&saga, signing(&saga));
  assert_eq!(applied.line, "rejected step 3: not yet");
  assert_eq!(decided(&saga, &applied.state), Decision::Stop(Stop::Rejected { by_user: true }));
  assert_eq!(applied.state.rejected(), 1);

  let again = machine::asking_again(applied.state);

  assert_eq!(decided(&saga, &again), Decision::Stop(Stop::Asks));
  assert_eq!(findings(&again), [("not yet", true)]);
}

#[test]
fn a_reviewer_s_approval_of_a_user_step_says_it_was_for_the_user() {
  let saga = reviewable();

  let applied = review(&saga, signing(&saga), Answer::Approve, 3);

  assert_eq!(applied.events[0], "Step 3 passed: Sign a off (approved for the user)");
  assert_eq!(decided(&saga, &applied.state), Decision::Ready(Ready::Check));
}

#[test]
fn a_reviewer_who_escalates_or_times_out_leaves_a_user_step_to_the_user() {
  let saga = reviewable();
  let escalated = Answer::Escalate(String::from("a matter\nof taste"));
  for (answer, why) in [(escalated, "a matter of taste"), (fail("review timed out"), "review timed out")] {
    let applied = review(&saga, machine::review_begun(signing(&saga)), answer, 3);

    assert_eq!(decided(&saga, &applied.state), Decision::Stop(Stop::Asks));
    assert_eq!(applied.events, ["Step 3 waits for the user: sign-off: Sign a off"]);
    let state = serde_json::to_value(&applied.state).unwrap();
    assert_eq!((state["left"].as_str(), state.get("failures")), (Some(why), None));
  }
}

#[test]
fn a_reviewer_s_rejection_of_a_user_step_goes_to_the_agent_until_the_cap_leaves_it_to_the_user() {
  let saga = reviewable();

  let first = review(&saga, machine::review_begun(signing(&saga)), fail("1. too wide"), 2);
  assert_eq!(decided(&saga, &first.state), Decision::Stop(Stop::Rejected { by_user: false }));
  assert_eq!(first.events, ["Review rejected on step 3: 1. too wide"]);

  let second = review(&saga, machine::review_begun(first.state), fail("1. still too wide"), 2);
  assert_eq!(decided(&saga, &second.state), Decision::Stop(Stop::Asks));
  assert_eq!(second.events, ["Review rejected on step 3: 1. still too wide", "Step 3 waits for the user: sign-off: Sign a off"]);
  assert_eq!(serde_json::to_value(&second.state).unwrap()["left"], "failed 2 times, the last: review rejected: still too wide");
  assert!(second.state.findings().is_empty());
  assert_eq!(second.state.kept.len(), 2);
}

#[test]
fn a_step_made_user_only_during_its_review_asks_the_user() {
  let saga = saga();

  assert_eq!(decided(&saga, &machine::review_begun(signing(&saga))), Decision::Stop(Stop::Asks));
}

#[test]
fn a_pause_sits_over_the_stop_beneath_it() {
  let saga = saga();
  let asking = signing(&saga);

  let paused = machine::paused(asking.clone(), true);

  assert_eq!(decided(&saga, &paused), Decision::Stop(Stop::Paused));
  assert_eq!(decided(&saga, &machine::paused(paused, false)), decided(&saga, &asking));
}

#[test]
fn an_edit_leaves_the_step_s_question() {
  let saga = saga();
  let edited = State {
    hash: String::from("other"),
    ..signing(&saga)
  };

  assert_eq!(decided(&saga, &edited), Decision::Stop(Stop::Asks));
}

#[test]
fn passing_the_last_step_completes_the_saga() {
  let saga = saga();
  let last = apply(&saga, signing(&saga), Event::Accepted).state;

  let state = check(&saga, last, false, Answer::Approve, 5).state;

  assert!(state.complete());
  assert_eq!(decided(&saga, &state), Decision::Stop(Stop::Complete));
}

#[test]
fn an_entry_whose_need_has_not_passed_stops_for_the_agent_and_starts_no_gate() {
  let saga = saga();
  let state = State { passed: Vec::new(), ..reviewing(&saga) };

  let decision = decided(&saga, &state);

  assert!(matches!(&decision, Decision::Stop(stop) if stop.agent()), "{:?}", decision);
  let shown = Shown { name: "machine", saga: &saga, state: &state };
  let block = shown.block(&Seen { decision, question: None }).unwrap();
  let lines = message::render(&Message::Block(Box::new(block)));
  assert_eq!(lines[..2], ["Machine: stopped at step 2 of 4, for the agent", "stop: entry b needs a, which has not passed"]);
  assert!(lines.contains(&String::from("hint: saga checks the needs again when you go")), "{:?}", lines);
  assert!(lines.contains(&String::from("next: fix what failed, then run saga go")), "{:?}", lines);
}

#[test]
fn a_sign_off_whose_need_has_not_passed_is_never_asked() {
  let saga = saga();
  let state = State { passed: Vec::new(), ..signing(&saga) };

  assert!(matches!(decided(&saga, &state), Decision::Stop(stop) if stop.agent()));
}

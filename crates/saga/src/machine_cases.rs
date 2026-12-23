use crate::format::saga::Saga;
use crate::gates::outcome::Answer;
use crate::output::message::{self, Message};
use crate::output::print::{Seen, Shown};
use crate::progression::machine::{self, Applied, Decision, Event, Progression, Ready, Stop};
use crate::progression::types::{Attempt, Gate, Identity, Judged, Kind, State, Stopped};
use crate::requests::pin;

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

fn fixed() -> Saga {
  let fix = |goal: &str| format!("[[step]]\ngoal = \"{goal}\"\ncheck = {{ gate = \"command_succeed\", run = \"true\" }}\n");
  let fixes = written("fixes.toml", &format!("version = 1\nname = \"Fixes\"\n\n{}\n{}", fix("Prove it"), fix("Fix it")));
  let text = SAGA.replace("{ gate = \"agent_review\" }", &format!("{{ gate = \"agent_review\" }}\non_dirty = \"{}\"", fixes.0.display()));
  saga_of("fixed.toml", &text)
}

fn apply(saga: &Saga, state: State, event: Event) -> Applied {
  Progression::new(saga, state).apply(event).unwrap()
}

fn begun(saga: &Saga) -> State {
  let waiting = State {
    waiting: true,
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
    supervisor: Identity { pid: 1, start: 1, boot: String::new() },
    runner: None,
    ballots: Vec::new(),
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

fn reject(saga: &Saga, state: State, kind: Kind) -> Applied {
  apply(
    saga,
    state,
    Event::Rejected {
      kind,
      about: String::from("it"),
      reason: String::from("not yet"),
    },
  )
}

fn decided(saga: &Saga, state: &State) -> Decision {
  Progression::new(saga, state.clone()).decide(false)
}

fn findings(state: &State) -> Vec<(&str, bool)> {
  state.findings().iter().map(|finding| (finding.text.as_str(), finding.answered)).collect()
}

#[test]
fn begin_makes_the_first_step_ready() {
  let saga = saga();
  let state = begun(&saga);

  assert_eq!((state.waiting, state.at(&saga)), (false, 0));
  assert_eq!(decided(&saga, &state), Decision::Ready(Ready::Check));
}

#[test]
fn a_rejected_begin_still_waits_to_begin() {
  let saga = saga();
  let waiting = State { waiting: true, ..State::default() };

  let state = reject(&saga, waiting, Kind::Begin).state;

  assert_eq!(decided(&saga, &state), Decision::Stop(Stop::Asks(Kind::Begin)));
  assert_eq!(state.refused.unwrap().reason, "not yet");
}

#[test]
fn an_accept_about_the_whole_saga_clears_the_rejection_and_moves_no_step() {
  let saga = saga();
  for kind in [Kind::Begin, Kind::End, Kind::Restore] {
    let rejected = reject(&saga, begun(&saga), kind).state;
    assert!(rejected.refused.is_some());

    let applied = apply(&saga, rejected, Event::Accepted(kind));

    assert_eq!((applied.line.as_str(), applied.events.len()), ("", 0));
    assert_eq!((applied.state.refused.is_none(), applied.state.at(&saga)), (true, 0));
    assert_eq!(decided(&saga, &applied.state), Decision::Ready(Ready::Check));
  }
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
fn a_counted_failure_at_the_cap_asks_the_user() {
  let saga = saga();
  let once = check(&saga, begun(&saga), true, fail("boom"), 2).state;
  assert_eq!(decided(&saga, &once), Decision::Stop(Stop::Failed(String::from("boom"))));

  let capped = check(&saga, once, true, fail("boom"), 2);

  assert_eq!(decided(&saga, &capped.state), Decision::Stop(Stop::Asks(Kind::Capped)));
  assert_eq!(capped.events, ["Check failed on step 1: boom", "Step 1 waits for the user: capped: failed 2 times: boom"]);
}

#[test]
fn accepting_a_capped_question_runs_the_gate_again_and_passes_nothing() {
  let saga = saga();
  let capped = check(&saga, begun(&saga), true, fail("boom"), 1).state;

  let applied = apply(&saga, capped, Event::Accepted(Kind::Capped));

  assert_eq!(applied.line, "step 1 runs again");
  assert_eq!((applied.state.at(&saga), applied.state.failures(), applied.state.answers), (0, 0, 2));
  assert_eq!(decided(&saga, &applied.state), Decision::Ready(Ready::Check));
}

#[test]
fn rejecting_a_capped_question_stops_for_the_agent_with_the_reason() {
  let saga = saga();
  let capped = check(&saga, begun(&saga), true, fail("boom"), 1).state;

  let state = reject(&saga, capped, Kind::Capped).state;

  assert_eq!(decided(&saga, &state), Decision::Stop(Stop::Rejected { by_user: true }));
  assert_eq!(state.failures(), 0);
  assert_eq!(findings(&state), [("not yet", false)]);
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

  let state = machine::with_issued(rejected, vec![String::from("review")]);

  assert_eq!(findings(&state), [("one", true)]);
  assert_eq!(state.stopped(), None);
}

#[test]
fn a_review_rejected_at_the_cap_asks_the_user_and_starts_no_fix() {
  let saga = fixed();
  let state = review(&saga, reviewing(&saga), fail("1. one"), 1).state;

  assert_eq!(decided(&saga, &state), Decision::Stop(Stop::Asks(Kind::Capped)));
  assert_eq!(state.fixing(), None);

  assert_eq!(reject(&saga, state, Kind::Capped).state.fixing(), Some(0));
}

#[test]
fn an_escalated_review_asks_the_user_and_passes_on_accept() {
  let saga = saga();
  let asked = review(&saga, reviewing(&saga), Answer::Escalate(String::from("which one")), 5).state;
  assert_eq!(asked.stopped(), Some(&Stopped::Escalated { reason: String::from("which one") }));
  assert_eq!(decided(&saga, &asked), Decision::Stop(Stop::Asks(Kind::Escalated)));

  let applied = apply(&saga, asked, Event::Accepted(Kind::Escalated));

  assert_eq!(applied.line, "passed step 2");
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

  assert_eq!(decided(&saga, &applied.state), Decision::Stop(Stop::Asks(Kind::SignOff)));
  assert_eq!(applied.events.last().unwrap(), "Step 3 waits for the user: sign-off: Sign a off");
}

#[test]
fn an_accepted_sign_off_makes_the_next_check_ready_and_starts_none() {
  let saga = saga();
  let applied = apply(&saga, signing(&saga), Event::Accepted(Kind::SignOff));

  assert_eq!(applied.line, "passed step 3");
  assert!(applied.state.running().is_none());
  assert_eq!(decided(&saga, &applied.state), Decision::Ready(Ready::Check));
}

#[test]
fn a_rejected_sign_off_stops_for_the_agent_then_asks_again() {
  let saga = saga();
  let applied = reject(&saga, signing(&saga), Kind::SignOff);
  assert_eq!(applied.line, "rejected step 3: not yet");
  assert_eq!(decided(&saga, &applied.state), Decision::Stop(Stop::Rejected { by_user: true }));
  assert_eq!(applied.state.rejected(), 1);

  let again = machine::asking_again(&saga, applied.state);

  assert_eq!(decided(&saga, &again), Decision::Stop(Stop::Asks(Kind::SignOff)));
  assert_eq!(findings(&again), [("not yet", true)]);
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
fn an_edit_leaves_the_step_s_question_and_an_end_is_asked_ahead_of_it() {
  let saga = saga();
  let edited = State {
    hash: String::from("other"),
    ..signing(&saga)
  };

  assert_eq!(decided(&saga, &edited), Decision::Stop(Stop::Asks(Kind::SignOff)));
  assert_eq!(Progression::new(&saga, edited).decide(true), Decision::Stop(Stop::Asks(Kind::End)));
}

#[test]
fn passing_the_last_step_completes_the_saga() {
  let saga = saga();
  let last = apply(&saga, signing(&saga), Event::Accepted(Kind::SignOff)).state;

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

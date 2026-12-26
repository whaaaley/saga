use crate::format::saga::{Check, Saga};
use crate::gates::review::Reviewed;
use crate::progression::machine::{self, Decision, Ready, Stop};
use crate::progression::run::{Acted, Driver};
use crate::progression::types::{State, Stopped};
use crate::requests::question;
use crate::state::signed;
use lib::counts::counted;

#[derive(Clone, Copy)]
pub(crate) struct Manner {
  pub(crate) chained: bool,
  pub(crate) answering: bool,
}

pub(crate) trait Gates {
  type Guard;
  fn lock(&self) -> anyhow::Result<Self::Guard>;
  fn load(&self, name: &str) -> anyhow::Result<(Saga, State)>;
  fn wait(&self, guard: Self::Guard, name: &str);
  fn check(&self, guard: Self::Guard, name: &str, saga: &Saga, state: State, manner: Manner) -> anyhow::Result<(String, Option<usize>)>;
  fn review(&self, guard: Self::Guard, name: &str, saga: &Saga, state: State) -> anyhow::Result<Reviewed>;
  fn write(&self, guard: Self::Guard, name: &str, state: State, events: Vec<String>) -> anyhow::Result<()>;
  fn note(&self, events: Vec<String>);
}

pub(crate) struct Live<'a, G: Gates> {
  gates: &'a G,
  name: &'a str,
  chained: bool,
  pub(crate) reviewed: bool,
  decided: Option<(G::Guard, Saga, State)>,
}

impl<'a, G: Gates> Live<'a, G> {
  pub(crate) fn new(gates: &'a G, name: &'a str) -> Self {
    Live {
      gates,
      name,
      chained: false,
      reviewed: false,
      decided: None,
    }
  }

  pub(crate) fn settled(self) -> Option<(G::Guard, Saga, State)> {
    self.decided
  }

  fn taken(&mut self) -> anyhow::Result<(G::Guard, Saga, State)> {
    self.decided.take().ok_or_else(|| anyhow::Error::msg("the run acted without deciding"))
  }

  fn review(&mut self, (guard, saga, state): (G::Guard, Saga, State)) -> anyhow::Result<Acted> {
    let at = state.at(&saga);
    let rounds = state.rejected() + 1;
    self.reviewed = true;
    self.gates.note(machine::closing_event(&saga, &state).into_iter().collect());
    let Reviewed { told, passed, skipped } = self.gates.review(guard, self.name, &saga, state)?;
    let skipped = skipped.map_or_else(String::new, |skipped| format!(", {} skipped", skipped));
    let rounds = if rounds > 1 { format!(", {}", counted(rounds, "round", "rounds")) } else { String::new() };
    let for_user = if saga.chapter[at].by_user { " for the user" } else { "" };
    let reviewed = passed.map(|_| format!("reviewed {}. {} (approved{}{}{})", at + 1, saga.chapter[at].title, for_user, skipped, rounds));
    Ok(Acted {
      told: told_lines(&told),
      passed: reviewed.into_iter().collect(),
    })
  }

  fn check(&mut self, (guard, saga, state): (G::Guard, Saga, State), answering: bool) -> anyhow::Result<Acted> {
    let manner = Manner { chained: self.chained, answering };
    let asks = machine::pending(&saga, &state).is_some();
    let (told, passed) = self.gates.check(guard, self.name, &saga, state, manner)?;
    self.chained |= !asks;
    let told = told_lines(&told);
    let fixes = told.iter().filter(|line| line.starts_with("passed fix ") || line.starts_with("skipped step")).cloned();
    let passed = fixes.chain(passed.map(|at| format!("passed {}. {}", at + 1, saga.chapter[at].title))).collect();
    Ok(Acted { told, passed })
  }
}

fn told_lines(told: &str) -> Vec<String> {
  told.lines().take_while(|line| !line.starts_with("not yet: ")).map(String::from).collect()
}

impl<G: Gates> Driver for Live<'_, G> {
  fn decide(&mut self) -> anyhow::Result<Decision> {
    let guard = self.gates.lock()?;
    let (saga, state) = self.gates.load(self.name)?;
    let decision = question::decision(&saga, &state);
    if decision == Decision::Stop(Stop::Asks) && state.stopped().is_none() {
      let (state, events) = machine::asked(&saga, state);
      self.gates.write(guard, self.name, state, events)?;
      return self.decide();
    }
    if decision == Decision::Stop(Stop::Asks)
      && let Some(applied) = machine::past_question(&saga, &state)?
    {
      if let Some(index) = machine::passed_by(&saga, &state, &applied.state).filter(|_| state.reply.is_some()) {
        signed::keep(self.name, &saga, &applied.state, index);
      }
      self.gates.write(guard, self.name, applied.state, applied.events)?;
      return self.decide();
    }
    self.decided = Some((guard, saga, state));
    Ok(decision)
  }

  fn wait(&mut self) {
    if let Some((guard, _, _)) = self.decided.take() {
      self.gates.wait(guard, self.name);
    }
  }

  fn act(&mut self, ready: Ready) -> anyhow::Result<Acted> {
    let taken = self.taken()?;
    match ready {
      Ready::Check | Ready::When => self.check(taken, false),
      Ready::Review => self.review(taken),
    }
  }

  fn answer(&mut self) -> anyhow::Result<Option<Acted>> {
    let (guard, saga, state) = self.taken()?;
    if state.unshown {
      self.gates.write(guard, self.name, State { unshown: false, ..state }, Vec::new())?;
      return Ok(None);
    }
    let closed = machine::closing_event(&saga, &state);
    let stuck = matches!(state.stopped(), Some(Stopped::Escalated { .. } | Stopped::Capped { .. }));
    let (state, asks) = machine::asked(&saga, machine::asking_again(if stuck { machine::uncapped(state) } else { state }));
    if !asks.is_empty() {
      let events = closed.into_iter().chain(asks).collect();
      self.gates.write(guard, self.name, state, events)?;
      return Ok(None);
    }
    self.gates.note(closed.into_iter().collect());
    let reviews = state.fixing().is_none() && machine::pending(&saga, &state).is_none() && matches!(saga.chapter[state.at(&saga)].check, Check::Verdict {});
    let taken = (guard, saga, state);
    if reviews { self.review(taken).map(Some) } else { self.check(taken, true).map(Some) }
  }

  fn lift(&mut self) -> anyhow::Result<()> {
    let (guard, saga, state) = self.taken()?;
    let resumed = format!("Resumed at step {}", state.at(&saga) + 1);
    self.gates.write(guard, self.name, machine::paused(state, false), vec![resumed])
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::progression::machine::{Event, Progression};
  use crate::progression::run::{Mode, Run, Step};
  use std::cell::RefCell;

  const CHECK: &str = "{ gate = \"command_succeed\", run = \"true\" }";
  const REVIEW: &str = "{ gate = \"agent_review\" }";
  const USER: &str = "{ gate = \"user_review\", user_only = true }";

  fn read(check: &str) -> Saga {
    let text = format!("name = \"Drive\"\nversion = 1\n\n[[step]]\nid = \"a\"\nprompt = \"Write a\"\ncheck = {}\n", check);
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!("saga-drive-{}-{}.toml", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    std::fs::write(&path, text).unwrap();
    let saga = crate::format::include::read_saga(&path.display().to_string()).unwrap();
    std::fs::remove_file(&path).unwrap();
    saga
  }

  struct Fake {
    check: &'static str,
    state: RefCell<State>,
    next: RefCell<usize>,
    log: RefCell<Vec<String>>,
    passes: bool,
  }

  fn begun(check: &str) -> State {
    Progression::new(&read(check), State { run: 1, ..machine::fresh() }).apply(Event::Begin).unwrap().state
  }

  impl Fake {
    fn new(check: &'static str, passes: bool) -> Fake {
      Fake {
        check,
        state: RefCell::new(begun(check)),
        next: RefCell::new(0),
        log: RefCell::new(Vec::new()),
        passes,
      }
    }

    fn rejected(check: &'static str) -> Fake {
      let fake = Fake::new(check, true);
      let event = Event::Rejected {
        about: String::new(),
        reason: String::from("no"),
      };
      let state = Progression::new(&read(check), begun(check)).apply(event).unwrap().state;
      *fake.state.borrow_mut() = state;
      fake
    }
  }

  impl Gates for Fake {
    type Guard = usize;
    fn lock(&self) -> anyhow::Result<usize> {
      let guard = *self.next.borrow() + 1;
      *self.next.borrow_mut() = guard;
      self.log.borrow_mut().push(format!("lock {}", guard));
      Ok(guard)
    }
    fn load(&self, _: &str) -> anyhow::Result<(Saga, State)> {
      Ok((read(self.check), self.state.borrow().clone()))
    }
    fn wait(&self, guard: usize, _: &str) {
      self.log.borrow_mut().push(format!("wait {}", guard));
    }
    fn check(&self, guard: usize, _: &str, _: &Saga, _: State, manner: Manner) -> anyhow::Result<(String, Option<usize>)> {
      self.log.borrow_mut().push(format!("check {} {} {}", guard, manner.chained, manner.answering));
      Ok(match self.passes {
        true => (String::from("passed step 1"), Some(0)),
        false => (String::from("not yet: boom"), None),
      })
    }
    fn review(&self, guard: usize, _: &str, _: &Saga, state: State) -> anyhow::Result<Reviewed> {
      let open = state.findings().iter().filter(|finding| !finding.answered).count();
      self.log.borrow_mut().push(format!("review {} {} open", guard, open));
      Ok(Reviewed {
        told: String::from("passed step 1"),
        passed: Some(0),
        skipped: None,
      })
    }
    fn write(&self, guard: usize, _: &str, state: State, events: Vec<String>) -> anyhow::Result<()> {
      self.log.borrow_mut().push(format!("write {} {:?}", guard, events));
      *self.state.borrow_mut() = state;
      Ok(())
    }
    fn note(&self, events: Vec<String>) {
      self.log.borrow_mut().extend(events);
    }
  }

  #[test]
  fn a_decision_keeps_its_lock_into_the_act_it_decided() {
    let fake = Fake::new(CHECK, true);
    let mut live = Live::new(&fake, "drive");

    assert_eq!(live.decide().unwrap(), Decision::Ready(Ready::Check));
    let acted = live.act(Ready::Check).unwrap();

    assert_eq!(acted.told, ["passed step 1"]);
    assert_eq!(acted.passed, ["passed 1. Write a"]);
    assert_eq!(*fake.log.borrow(), ["lock 1", "check 1 false false"]);
  }

  #[test]
  fn a_second_check_in_one_run_is_chained() {
    let fake = Fake::new(CHECK, false);
    let mut live = Live::new(&fake, "drive");
    live.decide().unwrap();
    live.act(Ready::Check).unwrap();
    live.decide().unwrap();

    assert_eq!(live.act(Ready::Check).unwrap(), Acted::default());
    assert_eq!(fake.log.borrow()[3], "check 2 true false");
  }

  #[test]
  fn a_review_is_listed_with_its_rounds_once_it_took_more_than_one() {
    let first = Fake::new(REVIEW, true);
    let mut live = Live::new(&first, "drive");
    live.decide().unwrap();
    assert_eq!(live.act(Ready::Review).unwrap().passed, ["reviewed 1. Write a (approved)"]);

    let second = Fake::rejected(REVIEW);
    let mut live = Live::new(&second, "drive");
    live.decide().unwrap();
    let acted = live.answer().unwrap().unwrap();

    assert_eq!(acted.told, ["passed step 1"]);
    assert_eq!(acted.passed, ["reviewed 1. Write a (approved, 2 rounds)"]);
    assert_eq!(*second.log.borrow(), ["lock 1", "Findings answered on step 1", "review 1 0 open"]);
  }

  #[test]
  fn answering_a_check_runs_it_as_an_answer() {
    let fake = Fake::rejected(CHECK);
    let mut live = Live::new(&fake, "drive");
    live.decide().unwrap();

    live.answer().unwrap();

    assert_eq!(*fake.log.borrow(), ["lock 1", "Findings answered on step 1", "check 1 false true"]);
  }

  #[test]
  fn answering_a_rejected_user_step_asks_the_user_again() {
    let fake = Fake::rejected(USER);
    let mut live = Live::new(&fake, "drive");

    let steps: Vec<Step> = Run::new(&mut live, Mode::Named).collect::<anyhow::Result<_>>().unwrap();

    assert_eq!(steps, [Step::Stopped(Stop::Asks)]);
    assert_eq!(*fake.log.borrow(), ["lock 1", "write 1 [\"Findings answered on step 1\", \"Step 1 waits for the user: sign-off: Write a\"]", "lock 2"]);
  }

  #[test]
  fn lifting_a_pause_writes_the_state_without_it() {
    let fake = Fake::new(CHECK, true);
    *fake.state.borrow_mut() = machine::paused(begun(CHECK), true);
    let mut live = Live::new(&fake, "drive");

    assert_eq!(live.decide().unwrap(), Decision::Stop(Stop::Paused));
    live.lift().unwrap();

    assert!(!fake.state.borrow().paused);
    assert_eq!(fake.log.borrow()[1], "write 1 [\"Resumed at step 1\"]");
  }

  #[test]
  fn an_in_flight_wait_hands_its_lock_to_the_wait() {
    let fake = Fake::new(CHECK, true);
    let mut live = Live::new(&fake, "drive");
    live.decide().unwrap();
    live.wait();
    live.wait();

    assert_eq!(*fake.log.borrow(), ["lock 1", "wait 1"]);
  }

  #[test]
  fn acting_without_a_decision_is_refused() {
    let fake = Fake::new(CHECK, true);
    let mut live = Live::new(&fake, "drive");

    assert_eq!(live.act(Ready::Check).unwrap_err().to_string(), "the run acted without deciding");
  }

  #[test]
  fn the_settled_state_is_the_one_decided_and_still_holds_its_lock() {
    let fake = Fake::new(USER, false);
    let mut live = Live::new(&fake, "drive");
    Run::new(&mut live, Mode::Alone).for_each(drop);

    let (guard, _, settled) = live.settled().unwrap();

    assert_eq!(guard, 1);
    assert_eq!(settled.stopped(), Some(&Stopped::SignOff));
  }

  #[test]
  fn going_on_a_need_that_has_not_passed_starts_no_gate_and_counts_no_failure() {
    const TWO: &str = "{ gate = \"agent_review\" }\n\n[[step]]\nid = \"b\"\nprompt = \"Review b\"\ncheck = { gate = \"agent_review\" }";
    let rejected = || {
      let event = Event::Reviewed {
        answer: crate::gates::outcome::Answer::Reject(String::from("1. boom")),
        cap: 5,
      };
      Progression::new(&read(TWO), begun(TWO)).apply(event).unwrap().state
    };
    for (mode, reached) in [(Mode::Named, begun(TWO)), (Mode::Named, rejected()), (Mode::Alone, rejected()), (Mode::Driving, begun(TWO))] {
      let fake = Fake::new(TWO, true);
      let text = toml::to_string(&reached).unwrap().replace("entry = \"a\"", "entry = \"b\"");
      *fake.state.borrow_mut() = toml::from_str(&text).unwrap();
      let before = fake.state.borrow().clone();
      let mut live = Live::new(&fake, "drive");

      let step = Run::new(&mut live, mode).next().unwrap().unwrap();

      let (saga, state) = fake.load("drive").unwrap();
      let decision = question::decision(&saga, &state);
      assert!(matches!((&step, &decision), (Step::Stopped(left), Decision::Stop(stop)) if left == stop && stop.agent()), "{:?} {:?}", step, decision);
      assert_eq!(*fake.log.borrow(), ["lock 1"]);
      assert_eq!(toml::to_string(&state).unwrap(), toml::to_string(&before).unwrap());
    }
  }
}

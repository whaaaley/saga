use crate::format::saga::Saga;
use crate::output::message::{self, Message};
use crate::progression::machine::{Decision, Progression, Ready};
use crate::progression::run::Driver;
use crate::progression::types::State;

pub(crate) trait Gates {
  type Guard;
  fn lock(&self) -> anyhow::Result<Self::Guard>;
  fn load(&self, name: &str) -> anyhow::Result<(Saga, State)>;
  fn wait(&self, guard: Self::Guard);
  fn check(&self, guard: Self::Guard, name: &str, saga: &Saga, state: State, chained: bool) -> anyhow::Result<(String, Option<usize>)>;
  fn review(&self, guard: Self::Guard, name: &str, saga: &Saga, state: State) -> anyhow::Result<(String, Option<usize>)>;
  fn hold(&self, guard: Self::Guard, name: &str, saga: &Saga, state: State) -> anyhow::Result<()>;
}

pub(crate) struct Live<'a, G: Gates> {
  gates: &'a G,
  name: &'a str,
  chained: bool,
  decided: Option<(G::Guard, Saga, State)>,
}

impl<'a, G: Gates> Live<'a, G> {
  pub(crate) fn new(gates: &'a G, name: &'a str) -> Self {
    Live { gates, name, chained: false, decided: None }
  }

  pub(crate) fn settled(self) -> Option<(Saga, State)> {
    self.decided.map(|(_, saga, state)| (saga, state))
  }

  fn taken(&mut self) -> anyhow::Result<(G::Guard, Saga, State)> {
    self.decided.take().ok_or_else(|| anyhow::Error::msg("the run acted without deciding"))
  }

  fn review(&mut self) -> anyhow::Result<Vec<String>> {
    let (guard, saga, state) = self.taken()?;
    let at = state.at(&saga);
    let rounds = state.rejected() + 1;
    let goal = saga.chapter[at].goal.clone();
    let (told, passed) = self.gates.review(guard, self.name, &saga, state)?;
    for line in told.lines().take_while(|line| !line.starts_with("not yet: ")) {
      match passed {
        Some(_) if line == format!("passed step {}", at + 1) => message::print(&Message::Passed(format!("reviewed {}. {} (approved, {} rounds)", at + 1, goal, rounds))),
        _ => message::print(&Message::Passed(String::from(line))),
      }
    }
    Ok(passed.map(|_| format!("reviewed {}. {}", at + 1, goal)).into_iter().collect())
  }

  fn check(&mut self) -> anyhow::Result<Vec<String>> {
    let (guard, saga, state) = self.taken()?;
    let (told, passed) = self.gates.check(guard, self.name, &saga, state, self.chained)?;
    self.chained = true;
    for line in told.lines().take_while(|line| !line.starts_with("not yet: ")) {
      message::print(&Message::Passed(String::from(line)));
    }
    Ok(passed.map(|at| format!("passed {}. {}", at + 1, saga.chapter[at].goal)).into_iter().collect())
  }

  fn hold(&mut self) -> anyhow::Result<Vec<String>> {
    let (guard, saga, state) = self.taken()?;
    self.gates.hold(guard, self.name, &saga, state)?;
    Ok(Vec::new())
  }
}

impl<G: Gates> Driver for Live<'_, G> {
  fn decide(&mut self) -> anyhow::Result<Decision> {
    let guard = self.gates.lock()?;
    let (saga, state) = self.gates.load(self.name)?;
    let decision = Progression::new(&saga, state.clone()).decide();
    self.decided = Some((guard, saga, state));
    Ok(decision)
  }

  fn wait(&mut self) {
    if let Some((guard, _, _)) = self.decided.take() {
      self.gates.wait(guard);
    }
  }

  fn act(&mut self, ready: Ready) -> anyhow::Result<Vec<String>> {
    match ready {
      Ready::Check => self.check(),
      Ready::Review => self.review(),
      Ready::Hold => self.hold(),
    }
  }

  fn step(&self) -> Option<usize> {
    self.decided.as_ref().map(|(_, saga, state)| state.at(saga))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::progression::machine::{Event, Stop};
  use std::cell::RefCell;

  const ONE: &str = "name = \"Drive\"\nversion = 1\n\n[[step]]\nid = \"a\"\ngoal = \"Write a\"\ncheck = { gate = \"command_succeed\", run = \"true\" }\n";

  fn read() -> Saga {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!("saga-drive-{}-{}.toml", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
    std::fs::write(&path, ONE).unwrap();
    let saga = crate::format::include::read_saga(&path.display().to_string()).unwrap();
    std::fs::remove_file(&path).unwrap();
    saga
  }

  fn waiting() -> State {
    State {
      run: 1,
      config: crate::gates::review::config_fingerprint(),
      ..crate::progression::machine::fresh(true)
    }
  }

  struct Fake {
    state: State,
    next: RefCell<usize>,
    log: RefCell<Vec<String>>,
    passes: bool,
  }

  impl Fake {
    fn new(passes: bool) -> Fake {
      let state = Progression::new(&read(), waiting()).apply(Event::Begin).unwrap().state;
      Fake {
        state,
        next: RefCell::new(0),
        log: RefCell::new(Vec::new()),
        passes,
      }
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
      Ok((read(), self.state.clone()))
    }
    fn wait(&self, guard: usize) {
      self.log.borrow_mut().push(format!("wait {}", guard));
    }
    fn check(&self, guard: usize, _: &str, _: &Saga, _: State, chained: bool) -> anyhow::Result<(String, Option<usize>)> {
      self.log.borrow_mut().push(format!("check {} {}", guard, chained));
      Ok(match self.passes {
        true => (String::from("passed step 1"), Some(0)),
        false => (String::from("not yet: boom"), None),
      })
    }
    fn review(&self, guard: usize, _: &str, _: &Saga, _: State) -> anyhow::Result<(String, Option<usize>)> {
      self.log.borrow_mut().push(format!("review {}", guard));
      Ok((String::from("passed step 1"), Some(0)))
    }
    fn hold(&self, guard: usize, _: &str, _: &Saga, _: State) -> anyhow::Result<()> {
      self.log.borrow_mut().push(format!("hold {}", guard));
      Ok(())
    }
  }

  #[test]
  fn a_decision_keeps_its_lock_into_the_act_it_decided() {
    let fake = Fake::new(true);
    let mut live = Live::new(&fake, "drive");

    assert_eq!(live.decide().unwrap(), Decision::Ready(Ready::Check));
    let passes = live.act(Ready::Check).unwrap();

    assert_eq!(passes, ["passed 1. Write a"]);
    assert_eq!(*fake.log.borrow(), ["lock 1", "check 1 false"]);
  }

  #[test]
  fn a_second_check_in_one_run_is_chained() {
    let fake = Fake::new(false);
    let mut live = Live::new(&fake, "drive");
    live.decide().unwrap();
    live.act(Ready::Check).unwrap();
    live.decide().unwrap();

    assert!(live.act(Ready::Check).unwrap().is_empty());
    assert_eq!(fake.log.borrow()[3], "check 2 true");
  }

  #[test]
  fn a_review_and_a_hold_each_take_the_decided_lock() {
    let fake = Fake::new(true);
    let mut live = Live::new(&fake, "drive");
    live.decide().unwrap();
    assert_eq!(live.act(Ready::Review).unwrap(), ["reviewed 1. Write a"]);
    live.decide().unwrap();
    assert!(live.act(Ready::Hold).unwrap().is_empty());

    assert_eq!(*fake.log.borrow(), ["lock 1", "review 1", "lock 2", "hold 2"]);
  }

  #[test]
  fn an_in_flight_wait_hands_its_lock_to_the_wait() {
    let fake = Fake::new(true);
    let mut live = Live::new(&fake, "drive");
    live.decide().unwrap();
    live.wait();
    live.wait();

    assert_eq!(*fake.log.borrow(), ["lock 1", "wait 1"]);
  }

  #[test]
  fn acting_without_a_decision_is_refused() {
    let fake = Fake::new(true);
    let mut live = Live::new(&fake, "drive");

    assert_eq!(live.act(Ready::Check).unwrap_err().to_string(), "the run acted without deciding");
  }

  #[test]
  fn a_run_through_the_live_driver_stops_where_progression_decides() {
    let waiting = Fake { state: waiting(), ..Fake::new(false) };

    let (passes, stop) = crate::progression::run::run(&mut Live::new(&waiting, "drive"), None).unwrap();

    assert!(passes.is_empty());
    assert_eq!(stop, Stop::Waiting);
  }
}

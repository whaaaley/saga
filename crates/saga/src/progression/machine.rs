use crate::format::saga::Saga;
use crate::gates::outcome::Answer;
use crate::progression::answers;
pub(crate) use crate::progression::answers::asking_again;
pub(crate) use crate::progression::editing::{shared_edit, take, taken};
use crate::progression::next::{self, Count, Settled};
pub(crate) use crate::progression::next::{Decision, Ready, Stop};
use crate::progression::passing::{self, Passing};
use crate::progression::progress;
pub(crate) use crate::progression::progress::{breaks, index_of, is_worked_past, passed_by, place_of, settle, settle_for, with_attempt, with_phase, without_attempt};
use crate::progression::types::{Attempt, Kind, State, Stopped};
use crate::requests::question;

pub(crate) enum Event {
  Begin,
  Checked { answer: Answer, cap: usize },
  Reviewed { answer: Answer, cap: usize },
  Accepted(Kind),
  Rejected { kind: Kind, about: String, reason: String },
}

pub(crate) struct Applied {
  pub(crate) state: State,
  pub(crate) line: String,
  pub(crate) events: Vec<String>,
}

pub(crate) struct Progression<'a> {
  saga: &'a Saga,
  state: State,
}

impl<'a> Progression<'a> {
  pub(crate) fn new(saga: &'a Saga, state: State) -> Self {
    Progression { saga, state }
  }

  pub(crate) fn decide(&self, ending: bool) -> Decision {
    next::decide(next::facts(self.saga, &self.state, ending))
  }

  pub(crate) fn apply(self, event: Event) -> anyhow::Result<Applied> {
    let Progression { saga, state } = self;
    match event {
      Event::Begin => {
        let state = progress::open_next(saga, State { waiting: false, ..answers::accepted(state) });
        let events = asks_event(saga, &state).into_iter().collect();
        Ok(Applied { events, ..silent(state) })
      }
      Event::Checked { answer, cap } => checked(saga, State { refused: None, ..state }, answer, cap),
      Event::Reviewed { answer, cap } => reviewed(saga, State { refused: None, ..state }, answer, cap),
      Event::Accepted(kind) => Ok(user_accepted(saga, state, kind)),
      Event::Rejected { kind, about, reason } => Ok(user_rejected(saga, state, kind, &about, &reason)),
    }
  }
}

fn silent(state: State) -> Applied {
  Applied {
    state,
    line: String::new(),
    events: Vec::new(),
  }
}

fn moved(saga: &Saga, passing: Passing) -> Applied {
  let asks = asks_event(saga, &passing.state);
  Applied {
    line: passing.line,
    events: passing.events.into_iter().chain(asks).collect(),
    state: passing.state,
  }
}

fn user_accepted(saga: &Saga, state: State, kind: Kind) -> Applied {
  match kind {
    Kind::SignOff | Kind::Escalated => moved(saga, passing::pass_answered(saga, answers::accepted(state))),
    Kind::Capped => Applied {
      line: format!("step {} runs again", state.at(saga) + 1),
      state: answers::uncapped(state),
      events: Vec::new(),
    },
    Kind::Begin | Kind::End | Kind::Restore => silent(answers::accepted(state)),
  }
}

fn user_rejected(saga: &Saga, state: State, kind: Kind, about: &str, reason: &str) -> Applied {
  let number = state.at(saga) + 1;
  let (line, events) = match kind.on_step() {
    true => (format!("rejected step {}: {}", number, reason), vec![format!("Rejected by the user on step {}: {}", number, reason)]),
    false => (String::new(), Vec::new()),
  };
  Applied {
    state: answers::rejected(saga, state, kind, about, reason),
    line,
    events,
  }
}

fn first_line(why: &str) -> &str {
  why.lines().next().unwrap_or_default()
}

fn checked(saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Applied> {
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  let (verdict, why) = next::verdict_of(answer, false)?;
  let count = Count {
    failures: state.failures(),
    counted: state.running().as_ref().is_some_and(|attempt| attempt.counted),
    cap,
  };
  let failed = format!("Check failed on step {}: {}", number, first_line(&why));
  Ok(match next::settle(verdict, count, state.fixing(), chapter.steps.len()) {
    Settled::NextFix(fixing) => {
      let line = format!("passed fix {}", state.fixing().unwrap_or_default() + 1);
      let mut state = state;
      state.active.iter_mut().for_each(|active| {
        progress::on_fix(saga, active, fixing);
        active.stopped = None;
      });
      Applied { state, line, events: Vec::new() }
    }
    Settled::Pass => moved(saga, passing::pass_active(saga, state)),
    Settled::Cap => Applied {
      line: format!("not yet: {}", why),
      events: vec![failed, asked(number, Kind::Capped, &question::failed_times(count.after(), &why))],
      state: stopped(state, count.after(), Stopped::Capped { why }),
    },
    Settled::Fail | Settled::Escalate => Applied {
      line: format!("not yet: {}", why),
      state: stopped(state, count.after(), Stopped::Failed { why }),
      events: vec![failed],
    },
  })
}

pub(crate) fn asks_event(saga: &Saga, state: &State) -> Option<String> {
  let index = state.at(saga);
  let asks = state.stopped() == Some(&Stopped::SignOff);
  asks.then(|| asked(index + 1, Kind::SignOff, &saga.chapter[index].goal))
}

fn asked(number: usize, kind: Kind, title: &str) -> String {
  format!("Step {} waits for the user: {}: {}", number, kind.word(), title)
}

pub(crate) fn closing_event(saga: &Saga, state: &State) -> Option<String> {
  let closes = state.fixing().is_none() && state.findings().iter().any(|finding| !finding.answered);
  closes.then(|| format!("Findings answered on step {}", state.at(saga) + 1))
}

pub(crate) fn pause_event(saga: &Saga, state: &State) -> Option<String> {
  let pauses = state.paused && state.running().is_none() && !state.complete();
  pauses.then(|| format!("Paused at step {}", state.at(saga) + 1))
}

fn stopped(state: State, failures: usize, stop: Stopped) -> State {
  let mut state = state;
  state.active.iter_mut().for_each(|active| {
    active.failures = failures;
    active.stopped = Some(stop.clone());
  });
  state
}

fn reviewed(saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Applied> {
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  let (verdict, text) = next::verdict_of(answer, true)?;
  let count = Count {
    failures: state.failures(),
    counted: true,
    cap,
  };
  let line = format!("not yet: {}", text);
  let settled = next::settle(verdict, count, None, chapter.steps.len());
  Ok(match settled {
    Settled::Pass | Settled::NextFix(_) => moved(saga, passing::pass_active(saga, state)),
    Settled::Escalate => Applied {
      line,
      events: vec![asked(number, Kind::Escalated, &text)],
      state: stopped(progress::keep_last_round(progress::keep_findings(state)), count.failures, Stopped::Escalated { reason: text }),
    },
    Settled::Cap | Settled::Fail => {
      let capped = settled == Settled::Cap;
      let mut rejected = progress::keep_findings(state);
      let findings = progress::split_findings(&text);
      let first = findings.first().map(|finding| finding.text.clone()).unwrap_or_default();
      for active in rejected.active.iter_mut() {
        active.findings = findings.clone();
        active.judged = active.running.as_ref().map(|attempt| attempt.judged.clone()).unwrap_or_default();
        active.rejected += 1;
        active.round_reviewers = active.issued.clone();
        if !capped && !chapter.steps.is_empty() {
          progress::on_fix(saga, active, Some(0));
          active.fixes = chapter.steps.iter().map(|fix| fix.goal.clone()).collect();
        }
      }
      let why = format!("review rejected: {}", first);
      let waits = capped.then(|| asked(number, Kind::Capped, &question::failed_times(count.after(), &why)));
      let stop = if capped { Stopped::Capped { why } } else { Stopped::Rejected { by_user: false } };
      Applied {
        line,
        state: stopped(rejected, count.after(), stop),
        events: std::iter::once(format!("Review rejected on step {}: {}", number, text)).chain(waits).collect(),
      }
    }
  })
}

pub(crate) fn fresh() -> State {
  State { waiting: true, ..State::default() }
}

pub(crate) fn started(state: State, attempt: Attempt) -> State {
  let mut next = State { attempts: attempt.number, ..state };
  next.active.iter_mut().for_each(|active| active.running = Some(attempt.clone()));
  next
}

pub(crate) fn paused(state: State, paused: bool) -> State {
  State { paused, ..state }
}

pub(crate) fn with_issued(state: State, reviewers: Vec<String>) -> State {
  let mut state = state;
  for active in state.active.iter_mut() {
    active.stopped = None;
    active.findings.iter_mut().for_each(|finding| finding.answered = true);
  }
  progress::with_issued(state, reviewers)
}

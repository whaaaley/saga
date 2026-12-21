use crate::format::saga::Saga;
use crate::gates::outcome::Answer;
pub(crate) use crate::progression::holding::set_aside_user_steps;
use crate::progression::next::{self, Settled, Verdict};
pub(crate) use crate::progression::next::{Decision, Ready, Stop};
pub(crate) use crate::progression::passing::pass_held;
pub(crate) use crate::progression::progress::{
  all_attempts, breaks, held_index, held_places, index_of, is_active, is_blocked, is_dropped, is_worked_past, lifecycle, needs_suffix, passed_by, passed_entry, place_of, settle, settle_for, split_findings, waiting, with_active,
  with_attempt, with_phase, without_attempt,
};

use crate::progression::types::{Active, Attempt, Began, Dropped, Gate, Held, Kept, Passed, Rounds, Signed, State};
use crate::progression::{dropping, holding, passing, progress};

pub(crate) enum Event {
  Begin,
  Checked { answer: Answer, cap: usize },
  Reviewed { answer: Answer, cap: usize },
  DropChapters { ids: Vec<String>, reason: String },
  Retried { entry: String, inner: usize, answer: Answer },
}

pub(crate) struct Applied {
  pub(crate) state: State,
  pub(crate) line: String,
  pub(crate) events: Vec<String>,
  pub(crate) code: i32,
  pub(crate) failed: i32,
  pub(crate) holds_from: usize,
  pub(crate) rekey: Option<usize>,
}

pub(crate) struct Progression<'a> {
  saga: &'a Saga,
  state: State,
}

impl<'a> Progression<'a> {
  pub(crate) fn new(saga: &'a Saga, state: State) -> Self {
    Progression { saga, state }
  }

  pub(crate) fn decide(&self) -> Decision {
    next::decide(next::facts(self.saga, &self.state))
  }

  pub(crate) fn apply(self, event: Event) -> anyhow::Result<Applied> {
    let saga = self.saga;
    let holds_from = match &event {
      Event::DropChapters { ids, .. } => self.state.held.iter().filter(|held| !ids.contains(&held.id)).count(),
      _ => self.state.held.len(),
    };
    let (state, line, events, code, failed) = match event {
      Event::Begin => (progress::open_next(saga, State { waiting: false, ..self.state }), String::new(), Vec::new(), 0, 0),
      Event::Checked { answer, cap: _ } if !matches!(answer, Answer::Approve) && self.state.running().as_ref().is_some_and(|attempt| attempt.auto) => (withdraw(self.state), String::new(), Vec::new(), 0, 0),
      Event::Checked { answer, cap } => checked(saga, self.state, answer, cap)?,
      Event::Reviewed { answer, cap } => reviewed(saga, self.state, answer, cap)?,
      Event::Retried { entry, inner, answer } => {
        let (moved, rekey) = retried(saga, self.state, &entry, inner, answer)?;
        let (state, held_steps) = holding::set_aside_user_steps(saga, moved.0);
        return Ok(Applied {
          rekey,
          ..with_holds(state, moved.1, moved.2, (moved.3, moved.4), holds_from, &held_steps)
        });
      }
      Event::DropChapters { ids, reason } => {
        let (state, held_steps) = dropping::drop_entries(saga, self.state, &ids, &reason);
        return Ok(with_holds(state, String::new(), Vec::new(), (0, 0), holds_from, &held_steps));
      }
    };
    let (state, held_steps) = holding::set_aside_user_steps(saga, state);
    Ok(with_holds(state, line, events, (code, failed), holds_from, &held_steps))
  }
}

fn with_holds(state: State, line: String, events: Vec<String>, (code, failed): (i32, i32), holds_from: usize, held_steps: &[(usize, String)]) -> Applied {
  let lines = std::iter::once(line).chain(held_steps.iter().map(|(number, _)| format!("held step {}: by user", number)));
  let line = lines.filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n");
  let events = [events, held_steps.iter().map(|(number, goal)| format!("Step {} held: {}", number, goal)).collect()].concat();
  Applied {
    state,
    line,
    events,
    code,
    failed,
    holds_from,
    rekey: None,
  }
}

type Moved = (State, String, Vec<String>, i32, i32);

fn passed(saga: &Saga, state: State) -> Moved {
  let (state, line, events, code, failed, _) = passing::pass_active(saga, state);
  (state, line, events, code, failed)
}

fn held(saga: &Saga, state: State, reason: &str, failed: usize) -> State {
  let place = saga.entries.iter().position(|found| Some(&found.id) == state.entry().as_ref()).unwrap_or_default();
  let inner = state.inner().unwrap_or_default();
  let mut aside = holding::set_aside(saga, progress::record_rounds(state), String::from(reason));
  aside.held.iter_mut().last().into_iter().for_each(|newest| newest.failed = failed);
  holding::past_hold(saga, aside, place, inner)
}

pub(crate) fn withdraw(state: State) -> State {
  let hash = state.running().as_ref().map(|attempt| attempt.hash.clone()).unwrap_or_default();
  progress::without_attempt(state, &hash)
}

fn checked(saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Moved> {
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  let (verdict, why) = next::verdict_of(answer, false)?;
  let failed_event = format!("Check failed on step {}: {}", number, why);
  Ok(match next::settle(false, verdict, state.failures(), cap, state.fixing(), chapter.steps.len()) {
    Settled::NextFix(fixing) => {
      let line = format!("passed fix {}", state.fixing().unwrap_or_default() + 1);
      let mut moved = state;
      moved.active.iter_mut().for_each(|active| {
        active.fixing = fixing;
        active.failed = None;
      });
      (moved, line, Vec::new(), 0, 0)
    }
    Settled::Pass => passed(saga, state),
    Settled::Hold => {
      let failures = state.failures() + 1;
      let events = vec![failed_event, format!("Step {} held: {}", number, chapter.goal)];
      let resume = state.fixing().and(state.active.clone()).map(|active| Active { failures: 0, failed: None, ..active });
      let reason = resume.as_ref().and_then(|active| active.fixing).map_or(why.clone(), |fix| fix_reason(chapter, fix, &why));
      let mut aside = held(saga, progress::keep_findings(state), &reason, failures);
      aside.held.iter_mut().last().into_iter().for_each(|newest| newest.resume = resume.clone());
      (aside, format!("held step {}: {}", number, reason), events, 0, 0)
    }
    Settled::Fail | Settled::EnterFixes => {
      let failures = state.failures() + 1;
      let mut moved = state;
      moved.active.iter_mut().for_each(|active| {
        active.failures = failures;
        active.failed = Some(why.clone());
      });
      (moved, format!("not yet: {}", why), vec![failed_event], 0, 1)
    }
  })
}

fn reviewed(saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Moved> {
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  let held_event = format!("Step {} held: {}", number, chapter.goal);
  let (verdict, text) = next::verdict_of(answer, true)?;
  let rejected_event = format!("Review rejected on step {}: {}", number, text);
  let line = format!("held step {}: {}", number, text);
  Ok(match next::settle(true, verdict, state.failures(), cap, None, chapter.steps.len()) {
    Settled::Pass | Settled::NextFix(_) => passed(saga, state),
    Settled::Hold if verdict == Verdict::Escalate => (held(saga, progress::keep_last_round(progress::keep_findings(state)), &text, 0), line, vec![held_event], 0, 0),
    Settled::Hold => {
      let mut kept = progress::keep_findings(state);
      let round = Kept {
        id: kept.entry().clone().unwrap_or_default(),
        inner: kept.inner().unwrap_or_default(),
        round: kept.rejected() + 1,
        findings: progress::split_findings(&text),
        reviewers: kept.active.as_ref().map(|active| active.issued.clone()).unwrap_or_default(),
        fixes: Vec::new(),
      };
      kept.kept.push(round);
      (held(saga, kept, &text, 0), line, vec![rejected_event, held_event], 0, 0)
    }
    settled @ (Settled::Fail | Settled::EnterFixes) => {
      let entering = settled == Settled::EnterFixes;
      let mut rejected = progress::keep_findings(state);
      for active in rejected.active.iter_mut() {
        active.findings = progress::split_findings(&text);
        active.failures += 1;
        active.rejected += 1;
        active.fixing = if entering { Some(0) } else { None };
        active.round_reviewers = active.issued.clone();
        active.fixes = if entering { chapter.steps.iter().map(|fix| fix.goal.clone()).collect() } else { Vec::new() };
      }
      (rejected, format!("not yet: {}", text), vec![rejected_event], 0, 1)
    }
  })
}

pub(crate) fn fresh(waiting: bool) -> State {
  State { waiting, ..State::default() }
}

pub(crate) fn started(state: State, attempt: Attempt) -> State {
  let mut next = State { attempts: attempt.number, ..state };
  if attempt.gate == Gate::Retry {
    next.detached.push(attempt);
  } else {
    next.active.iter_mut().for_each(|active| active.running = Some(attempt.clone()));
  }
  next
}

pub(crate) fn holds_mut(state: &mut State) -> std::slice::IterMut<'_, Held> {
  state.held.iter_mut()
}

pub(crate) fn with_held(state: State, held: Vec<Held>) -> State {
  State { held, ..state }
}

pub(crate) fn retry_cancelled<'a>(state: &'a mut State, entry: &str, inner: usize, reason: &str) -> Option<&'a mut Held> {
  let held = state.held.iter_mut().find(|held| held.id == entry && held.inner == inner)?;
  held.reason = String::from(reason);
  Some(held)
}

pub(crate) fn sent_back(saga: &Saga, state: State, place: usize, entry: usize) -> State {
  let held = state.held[place].clone();
  let rest = progress::without(&state.held, place);
  let passed = state.passed.iter().filter(|record| record.id != held.id).cloned().collect();
  State {
    held: rest,
    passed,
    active: Some(progress::fresh_active(saga, entry, held.inner)),
    ..state
  }
}

pub(crate) fn closed_finding(state: State, place: usize, declined: Option<&str>) -> State {
  let mut next = state;
  for finding in next.active.iter_mut().filter_map(|active| active.findings.get_mut(place)) {
    match declined {
      Some(reason) => finding.declined = Some(String::from(reason)),
      None => finding.resolved = true,
    }
  }
  next
}

pub(crate) fn with_passed(state: State, passed: Vec<Passed>) -> State {
  State { passed, ..state }
}

pub(crate) fn with_attempts(state: State, attempts: usize) -> State {
  State { attempts, ..state }
}

pub(crate) fn renamed(state: &State, renamed: &dyn Fn(String) -> String, restamp_attempt: &dyn Fn(Attempt) -> Attempt) -> State {
  State {
    passed: state.passed.iter().cloned().map(|entry| Passed { id: renamed(entry.id.clone()), ..entry }).collect(),
    held: state
      .held
      .iter()
      .cloned()
      .map(|chapter| Held {
        id: renamed(chapter.id.clone()),
        resume: chapter.resume.clone().map(|active| Active {
          entry: renamed(active.entry.clone()),
          ..active
        }),
        ..chapter
      })
      .collect(),
    rounds: state
      .rounds
      .iter()
      .map(|record| Rounds {
        id: renamed(record.id.clone()),
        ..record.clone()
      })
      .collect(),
    kept: state
      .kept
      .iter()
      .map(|round| Kept {
        id: renamed(round.id.clone()),
        ..round.clone()
      })
      .collect(),
    paused: state
      .paused
      .iter()
      .cloned()
      .map(|active| Active {
        entry: renamed(active.entry.clone()),
        ..active
      })
      .collect(),
    dropped: state.dropped.iter().cloned().map(|dropped| Dropped { id: renamed(dropped.id.clone()), ..dropped }).collect(),
    began: state.began.iter().map(|began| Began { id: renamed(began.id.clone()), at: began.at }).collect(),
    signed: state
      .signed
      .iter()
      .map(|signed| Signed {
        id: renamed(signed.id.clone()),
        ..signed.clone()
      })
      .collect(),
    active: state.active.clone().map(|active| Active {
      entry: renamed(active.entry.clone()),
      running: active.running.clone().map(restamp_attempt),
      ..active
    }),
    detached: state.detached.iter().cloned().map(restamp_attempt).collect(),
    ..state.clone()
  }
}

pub(crate) fn stale_hold(saga: &Saga, held: &Held, entry: usize) -> Option<String> {
  let changed = crate::trust::pin::fingerprint(saga, entry, held.inner + 1) != held.work;
  changed.then(|| format!("step {} changed since its key was issued; run saga accept", progress::held_index(saga, held) + 1))
}

#[derive(PartialEq, Debug)]
pub(crate) enum Press {
  SendBack,
  Retry,
  Pass,
  Reject(String),
}

pub(crate) fn route_press(saga: &Saga, held: &Held, answer: Answer) -> Result<Press, &'static str> {
  let chapter = &saga.chapter[progress::held_index(saga, held)];
  let command = !matches!(chapter.check, crate::format::saga::Check::Verdict {});
  match answer {
    Answer::Escalate(_) => Err("a held step takes approve or reject"),
    Answer::SendBack if chapter.by_user => Err("a held user step takes approve or reject"),
    Answer::SendBack if held.resume.is_some() => Err("a review held by its failing fix takes accept or reject"),
    Answer::Reject(_) | Answer::SendBack if command && !chapter.by_user => Ok(Press::SendBack),
    Answer::SendBack => Ok(Press::SendBack),
    Answer::Approve if command || held.resume.is_some() => Ok(Press::Retry),
    Answer::Approve => Ok(Press::Pass),
    Answer::Reject(reason) => Ok(Press::Reject(reason)),
  }
}

pub(crate) fn rejected_hold(state: State, place: usize, reason: &str) -> State {
  let mut kept = state;
  kept.held.get_mut(place).into_iter().for_each(|held| held.reason = String::from(reason));
  kept
}

fn fix_reason(chapter: &crate::format::saga::Chapter, fix: usize, why: &str) -> String {
  let goal = chapter.steps.get(fix).map(|step| step.goal.as_str()).unwrap_or_default();
  format!("fix {}, {}: {}", fix + 1, goal, why)
}

fn resumed(saga: &Saga, state: State, place: usize, resume: Active) -> Moved {
  let held = state.held[place].clone();
  let chapter = &saga.chapter[progress::held_index(saga, &held)];
  let fix = resume.fixing.unwrap_or_default();
  let next = (fix + 1 < chapter.steps.len()).then_some(fix + 1);
  let round = resume.rejected;
  let kept = state.kept.iter().filter(|kept| !(kept.id == held.id && kept.inner == held.inner && kept.round == round)).cloned().collect();
  let rounds = state.rounds.iter().filter(|rounds| !(rounds.id == held.id && rounds.inner == held.inner)).cloned().collect();
  let passed = state.passed.iter().filter(|record| record.id != held.id).cloned().collect();
  let event = format!("Step {} fix {} passed on the user's Accept", progress::held_index(saga, &held) + 1, fix + 1);
  let active = Active { fixing: next, ..resume };
  let paused = state.paused.iter().filter(|paused| paused.entry != held.id).cloned().collect();
  let reopened = State {
    held: progress::without(&state.held, place),
    passed,
    kept,
    rounds,
    paused,
    active: Some(active),
    ..state
  };
  (reopened, format!("passed fix {}", fix + 1), vec![event], 0, 0)
}

fn retried(saga: &Saga, state: State, entry: &str, inner: usize, answer: Answer) -> anyhow::Result<(Moved, Option<usize>)> {
  let Some(place) = state.held.iter().position(|held| held.id == entry && held.inner == inner) else {
    return Err(anyhow::Error::msg("the held step this retry checks is no longer held"));
  };
  let resume = state.held[place].resume.clone();
  match (answer, resume) {
    (Answer::Approve, Some(resume)) => Ok((resumed(saga, state, place, resume), None)),
    (Answer::Approve, None) => Ok((passed_held(saga, state, place), None)),
    (Answer::Reject(why) | Answer::Escalate(why), Some(resume)) => {
      let chapter = &saga.chapter[progress::held_index(saga, &state.held[place])];
      let reason = fix_reason(chapter, resume.fixing.unwrap_or_default(), &why);
      Ok(((rejected_hold(state, place, &reason), format!("not yet: {}", reason), Vec::new(), 1, 1), Some(place)))
    }
    (Answer::Reject(why) | Answer::Escalate(why), None) => Ok(((rejected_hold(state, place, &why), format!("not yet: {}", why), Vec::new(), 1, 1), Some(place))),
    (Answer::SendBack, _) => Err(anyhow::Error::msg("a check gate takes approve or reject")),
  }
}

fn passed_held(saga: &Saga, state: State, place: usize) -> Moved {
  let (state, line, events, code, failed, _) = passing::pass_held(saga, state, place);
  (state, line, events, code, failed)
}

pub(crate) fn with_issued(state: State, reviewers: Vec<String>) -> State {
  progress::with_issued(state, reviewers)
}

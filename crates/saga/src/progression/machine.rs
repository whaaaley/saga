use crate::format::saga::{Check, Saga};
use crate::gates::check::{EXPECTED, OTHER_OUTPUT};
use crate::gates::findings;
use crate::gates::outcome::Answer;
use crate::progression::answers;
pub(crate) use crate::progression::answers::{asking_again, uncapped};
pub(crate) use crate::progression::editing::{shared_edit, take, taken};
use crate::progression::next::{self, Count, Settled, Verdict};
pub(crate) use crate::progression::next::{Decision, Ready, Stop};
use crate::progression::passing::{self, Passing};
use crate::progression::progress;
pub(crate) use crate::progression::progress::{breaks, index_of, is_skipped, is_worked_past, left_waiting, passed_by, pending, place_of, settle, settle_for, since, why_skipped, with_attempt, with_phase, without_attempt};
use crate::progression::types::{Active, Aside, Attempt, Reply, State, Stopped};
use crate::requests::question;

pub(crate) enum Event {
  Begin,
  Asked { answer: Answer, cap: usize },
  Checked { answer: Answer, cap: usize },
  Reviewed { answer: Answer, cap: usize },
  Accepted,
  Rejected { about: String, reason: String },
}

impl From<Reply> for Event {
  fn from(reply: Reply) -> Event {
    match reply {
      Reply::Accepted => Event::Accepted,
      Reply::Rejected { about, reason } => Event::Rejected { about, reason },
    }
  }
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

  pub(crate) fn decide(&self) -> Decision {
    next::decide(next::facts(self.saga, &self.state))
  }

  pub(crate) fn apply(self, event: Event) -> anyhow::Result<Applied> {
    let Progression { saga, state } = self;
    match event {
      Event::Begin => {
        let state = progress::open_next(saga, answers::accepted(state));
        let (state, events) = asked(saga, state);
        Ok(Applied { events, ..silent(state) })
      }
      Event::Asked { answer, cap } => Ok(answered(saga, state, answer, cap)),
      Event::Checked { answer, cap } => checked(saga, State { refused: None, ..state }, answer, cap),
      Event::Reviewed { answer, cap } => reviewed(saga, State { refused: None, ..state }, answer, cap),
      Event::Accepted => Ok(user_accepted(saga, state)),
      Event::Rejected { about, reason } => Ok(user_rejected(saga, state, &about, &reason)),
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
  let (state, asks) = asked(saga, passing.state);
  Applied {
    line: passing.line,
    events: passing.events.into_iter().chain(asks).collect(),
    state,
  }
}

fn user_accepted(saga: &Saga, state: State) -> Applied {
  moved(saga, passing::pass_answered(saga, answers::accepted(state)))
}

fn user_rejected(saga: &Saga, state: State, about: &str, reason: &str) -> Applied {
  let number = state.at(saga) + 1;
  Applied {
    line: format!("rejected step {}: {}", number, reason),
    events: vec![format!("Rejected by the user on step {}: {}", number, reason)],
    state: answers::rejected(saga, state, about, reason),
  }
}

fn told(saga: &Saga, state: &State, why: &str) -> String {
  let first = first_line(why);
  if let Some((OTHER_OUTPUT, compared)) = why.split_once('\n') {
    return String::from(first_line(compared));
  }
  let chapter = &saga.chapter[state.at(saga)];
  let working = state.fixing().and_then(|fix| chapter.steps.get(fix)).unwrap_or(chapter);
  if let Check::Command { run, .. } | Check::Build { run, .. } = &working.check
    && first.ends_with(EXPECTED)
  {
    let last = why.split_once('\n').and_then(|(_, printed)| printed.lines().map(str::trim).rfind(|line| !line.is_empty()));
    return last.map_or_else(|| format!("`{}` ({})", first_line(run), first), |last| format!("{} ({})", last, first));
  }
  String::from(first)
}

fn first_line(why: &str) -> &str {
  why.lines().next().unwrap_or_default()
}

fn counting(state: &State, cap: usize) -> Count {
  Count {
    failures: state.failures(),
    counted: state.running().as_ref().is_some_and(|attempt| attempt.counted),
    cap,
  }
}

fn not_yet(saga: &Saga, state: State, why: String, told: &str, count: Count) -> Applied {
  let number = state.at(saga) + 1;
  let line = format!("not yet: {}", why);
  let failed = format!("Check failed on step {}: {}", number, told);
  if next::settle(Verdict::Reject, count, None, 0) == Settled::Cap {
    return Applied {
      line,
      events: vec![failed, stuck(number, &question::failed_times(count.after(), told))],
      state: stopped(state, count.after(), Stopped::Capped { why }),
    };
  }
  Applied {
    line,
    events: vec![failed],
    state: stopped(state, count.after(), Stopped::Failed { why }),
  }
}

fn answered(saga: &Saga, state: State, answer: Answer, cap: usize) -> Applied {
  match answer {
    Answer::Nothing => moved(saga, passing::skip_active(saga, state)),
    Answer::Reject(why) | Answer::Escalate(why) => {
      let count = counting(&state, cap);
      let told = String::from(first_line(&why));
      not_yet(saga, state, why, &told, count)
    }
    Answer::Approve => {
      let whens = saga.chapter[state.at(saga)].whens.len();
      let mut state = progress::cleared(state);
      state.active.iter_mut().for_each(|active| active.ask = active.ask.map(|ask| ask + 1).filter(|ask| *ask < whens));
      let (state, events) = asked(saga, state);
      Applied { events, ..silent(state) }
    }
  }
}

fn checked(saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Applied> {
  let chapter = &saga.chapter[state.at(saga)];
  let (verdict, why) = next::verdict_of(answer, false)?;
  let count = counting(&state, cap);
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
    Settled::Cap | Settled::Fail | Settled::Escalate => {
      let told = told(saga, &state, &why);
      not_yet(saga, state, why, &told, count)
    }
  })
}

pub(crate) fn asked(saga: &Saga, state: State) -> (State, Vec<String>) {
  if state.stopped().is_some() || !progress::asks_user(saga, &state) {
    return (state, Vec::new());
  }
  let index = state.at(saga);
  let failures = state.failures();
  let event = format!("Step {} waits for the user: sign-off: {}", index + 1, saga.chapter[index].title);
  (stopped(state, failures, Stopped::SignOff), vec![event])
}

/// Past a question of the user: takes up the reply they gave while the saga went on, or else goes on with a chapter that needs nothing from it.
pub(crate) fn past_question(saga: &Saga, state: &State) -> anyhow::Result<Option<Applied>> {
  if let Some(reply) = state.reply.clone() {
    let state = State { reply: None, ..state.clone() };
    return Progression::new(saga, state).apply(Event::from(reply)).map(Some);
  }
  let asking = state.at(saga) + 1;
  Ok(progress::go_past(saga, state.clone()).map(|state| {
    let gone_on = format!("Went on to step {} while step {} waits for the user", state.at(saga) + 1, asking);
    let (state, asks) = asked(saga, state);
    Applied {
      events: std::iter::once(gone_on).chain(asks).collect(),
      ..silent(state)
    }
  }))
}

pub(crate) fn aside_step(saga: &Saga, aside: &Active) -> usize {
  index_of(saga, &aside.entry, aside.inner).unwrap_or_default() + 1
}

/// Keeps the user's reply to a question the saga went on past, until the chapter it went on with has ended.
pub(crate) fn replied(saga: &Saga, state: State, reply: Reply) -> Applied {
  let step = state.aside.as_ref().map_or(0, |aside| aside_step(saga, &aside.active));
  let said = match &reply {
    Reply::Accepted => format!("accepted step {}", step),
    Reply::Rejected { reason, .. } => format!("rejected step {}: {}", step, reason),
  };
  let aside = state.aside.map(|aside| Aside { reply: Some(reply), ..aside });
  let line = format!("{}, taken up once this chapter ends", said);
  let event = format!("Answered by the user: {}", said);
  Applied {
    state: State { aside, ..state },
    line,
    events: vec![event],
  }
}

fn stuck(number: usize, why: &str) -> String {
  format!("Step {} is stuck: {}", number, why)
}

pub(crate) fn closing_event(saga: &Saga, state: &State) -> Option<String> {
  let closes = state.fixing().is_none() && state.findings().iter().any(|finding| !finding.answered);
  closes.then(|| format!("Findings answered on step {}", state.at(saga) + 1))
}

pub(crate) fn pause_event(saga: &Saga, state: &State) -> Option<String> {
  let words = if state.held.is_some() { "Stopped by the user" } else { "Paused" };
  let pauses = (state.paused || state.held.is_some()) && state.running().is_none() && !state.complete();
  pauses.then(|| format!("{} at step {}", words, state.at(saga) + 1))
}

fn stopped(state: State, failures: usize, stop: Stopped) -> State {
  let mut state = state;
  state.active.iter_mut().for_each(|active| {
    active.failures = failures;
    active.stopped = Some(stop.clone());
  });
  state
}

pub(crate) fn left_to_user(saga: &Saga, state: State, why: &str) -> (State, Vec<String>) {
  let mut state = progress::keep_findings(state);
  let why = why.split_whitespace().collect::<Vec<&str>>().join(" ");
  for active in state.active.iter_mut() {
    active.failures = 0;
    active.stopped = None;
    active.left = Some(why.clone());
  }
  asked(saga, state)
}

pub(crate) const APPROVED_FOR_THE_USER: &str = " (approved for the user)";

fn approved(saga: &Saga, state: State, for_user: bool) -> Applied {
  let mut applied = moved(saga, passing::pass_active(saga, state));
  if let Some(passed) = applied.events.first_mut().filter(|_| for_user) {
    passed.push_str(APPROVED_FOR_THE_USER);
  }
  applied
}

fn reviewed(saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Applied> {
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  let (verdict, text) = match next::verdict_of(answer, true)? {
    (Verdict::Reject, text) if chapter.by_user && text == findings::TIMED_OUT => (Verdict::Escalate, text),
    judged => judged,
  };
  let count = Count {
    failures: state.failures(),
    counted: true,
    cap,
  };
  let line = format!("not yet: {}", text);
  let settled = next::settle(verdict, count, None, chapter.steps.len());
  Ok(match settled {
    Settled::Pass | Settled::NextFix(_) => approved(saga, state, chapter.by_user),
    Settled::Escalate if chapter.by_user => {
      let (state, events) = left_to_user(saga, progress::keep_last_round(progress::keep_findings(state)), &text);
      Applied { state, line, events }
    }
    Settled::Escalate => Applied {
      line,
      events: vec![stuck(number, &text)],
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
        if !capped && !chapter.steps.is_empty() {
          progress::on_fix(saga, active, Some(0));
          active.fixes = chapter.steps.iter().map(|fix| fix.title.clone()).collect();
        }
      }
      let why = format!("review rejected: {}", first);
      let raised = format!("Review rejected on step {}: {}", number, text);
      if capped && chapter.by_user {
        let (state, events) = left_to_user(saga, rejected, &question::failed_times(count.after(), &why));
        let events = std::iter::once(raised).chain(events).collect();
        return Ok(Applied { state, line, events });
      }
      let waits = capped.then(|| stuck(number, &question::failed_times(count.after(), &why)));
      let stop = if capped { Stopped::Capped { why } } else { Stopped::Rejected { by_user: false } };
      Applied {
        line,
        state: stopped(rejected, count.after(), stop),
        events: std::iter::once(raised).chain(waits).collect(),
      }
    }
  })
}

pub(crate) fn fresh() -> State {
  State::default()
}

pub(crate) fn started(state: State, attempt: Attempt) -> State {
  let mut next = State { attempts: attempt.number, ..state };
  next.active.iter_mut().for_each(|active| active.running = Some(attempt.clone()));
  next
}

pub(crate) fn paused(state: State, paused: bool) -> State {
  State { paused, ..state }
}

/// The user lets a stopped or paused saga go on. It counts as an answer, so a driver wakes the agent even for a stop it reported before.
pub(crate) fn resumed(state: State) -> State {
  State {
    paused: false,
    held: None,
    answers: state.answers + 1,
    ..state
  }
}

pub(crate) fn review_begun(state: State) -> State {
  let mut state = state;
  for active in state.active.iter_mut() {
    active.stopped = None;
    active.reviewed = true;
    active.findings.iter_mut().for_each(|finding| finding.answered = true);
  }
  state
}

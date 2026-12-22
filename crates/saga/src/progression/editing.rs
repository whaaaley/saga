use crate::format::saga::Saga;
use crate::progression::progress;
use crate::progression::types::{Active, Began, Mark, State, Stopped};
use crate::requests::pin;

fn count_of(saga: &Saga, id: &str) -> Option<usize> {
  saga.entries.iter().find(|entry| entry.id == id).map(|entry| entry.count)
}

pub(crate) fn kept(saga: &Saga, stored: State) -> State {
  let stays = |id: &str| count_of(saga, id).is_some();
  let mut state = stored;
  state.passed.retain(|passed| stays(&passed.id));
  state.rounds.retain(|record| stays(&record.id));
  state.kept.retain(|round| stays(&round.id));
  state.shelved.retain(|active| stays(&active.entry));
  state.began.retain(|began| stays(&began.id));
  state.signed.retain(|signed| stays(&signed.id));
  state.active = state.active.filter(|active| stays(&active.entry));
  state
}

pub(crate) fn removed(saga: &Saga, stored: &State) -> Vec<String> {
  stored.began.iter().map(|began| began.id.clone()).filter(|id| count_of(saga, id).is_none()).collect()
}

pub(crate) fn known(stored: &State) -> Vec<String> {
  stored.began.iter().map(|began| began.id.clone()).collect()
}

fn worked(stored: &State, id: &str) -> Option<&'static str> {
  let asks = |active: &Active| matches!(active.stopped, Some(Stopped::SignOff | Stopped::Escalated { .. } | Stopped::Capped { .. }));
  if stored.active.iter().any(|active| active.entry == id && asks(active)) {
    Some("waiting on you")
  } else if progress::is_active(stored, id) || progress::is_shelved(stored, id) {
    Some("in progress")
  } else {
    progress::is_worked_past(stored, id).then_some("passed")
  }
}

pub(crate) fn losses(saga: &Saga, stored: &State) -> Vec<String> {
  let lost = |began: &Began| match count_of(saga, &began.id) {
    None => worked(stored, &began.id).map(|word| format!("removes {}: {}", began.title, word)),
    Some(1) if began.steps > 1 => Some(format!("shortens {}: 1 step, was {}", began.title, began.steps)),
    Some(count) if count < began.steps => Some(format!("shortens {}: {} steps, was {}", began.title, count, began.steps)),
    Some(_) => None,
  };
  stored.began.iter().filter_map(lost).collect()
}

fn marks(stored: &State) -> Vec<(&str, usize, Option<usize>, &Mark)> {
  let working = stored.active.iter().chain(&stored.shelved);
  working.map(|active| (active.entry.as_str(), active.inner, active.fixing, &active.mark)).collect()
}

pub(crate) fn disturbed(saga: &Saga, stored: &State) -> Vec<String> {
  let refusal = |(id, inner, fixing, mark): (&str, usize, Option<usize>, &Mark)| {
    let entry = saga.entries.iter().find(|entry| entry.id == id)?;
    let title = stored.began.iter().find(|began| began.id == id).map_or_else(|| progress::title(saga, entry), |began| began.title.clone());
    let steps = progress::steps(saga, entry);
    if mark.repeating.as_ref().is_some_and(|repeating| *repeating != pin::whole(steps)) {
      return Some(format!("{} repeats a step, so its steps cannot change until it is done", title));
    }
    let moved = pin::mark(steps, inner, fixing).before != mark.before;
    moved.then(|| format!("step {} is being worked: put back the steps before it in {}", entry.first + inner + 1, title))
  };
  marks(stored).into_iter().filter_map(refusal).collect()
}

pub(crate) fn accepted(saga: &Saga, stored: State, hash: String) -> State {
  let mut state = State { hash, ..kept(saga, stored) };
  let count = |id: &str| count_of(saga, id).unwrap_or_default();
  for passed in &mut state.passed {
    passed.steps = passed.steps.min(count(&passed.id));
  }
  let ended: Vec<Active> = state.shelved.iter().filter(|active| active.inner >= count(&active.entry)).cloned().collect();
  state.shelved.retain(|active| active.inner < count(&active.entry));
  for active in ended {
    let entry = saga.entries.iter().position(|entry| entry.id == active.entry).unwrap_or_default();
    state.passed.push(progress::passed_entry(saga, entry));
  }
  state.rounds.retain(|record| record.inner < count(&record.id));
  state.kept.retain(|round| round.inner < count(&round.id));
  state.signed.retain(|signed| signed.inner < count(&signed.id));
  state
}

pub(crate) fn recorded(saga: &Saga, state: State) -> State {
  let mut state = state;
  let entry = |id: &str| saga.entries.iter().find(|entry| entry.id == id);
  for began in &mut state.began {
    let Some(found) = entry(&began.id) else { continue };
    began.title = progress::title(saga, found);
    began.steps = found.count;
  }
  for active in state.active.iter_mut().chain(&mut state.shelved) {
    active.mark = progress::mark(saga, &active.entry, active.inner, active.fixing);
    active.stopped = still_stopped(saga, active);
  }
  state
}

fn still_stopped(saga: &Saga, active: &Active) -> Option<Stopped> {
  let chapter = progress::index_of(saga, &active.entry, active.inner).and_then(|index| saga.chapter.get(index))?;
  let reviews = matches!(chapter.check, crate::format::saga::Check::Verdict {}) && !chapter.by_user;
  match active.stopped.clone() {
    Some(Stopped::Rejected { by_user }) => Some(Stopped::Rejected { by_user }),
    _ if chapter.by_user => Some(Stopped::SignOff),
    Some(Stopped::SignOff) => None,
    Some(Stopped::Escalated { .. }) if !reviews => None,
    stopped => stopped,
  }
}

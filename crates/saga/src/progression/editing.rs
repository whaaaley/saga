use crate::format::saga::Saga;
use crate::format::{ids, include};
use crate::progression::progress;
use crate::progression::types::{Active, Began, Mark, State, Stopped};
use crate::requests::pin;

fn count_of(saga: &Saga, id: &str) -> Option<usize> {
  saga.entries.iter().find(|entry| entry.id == id).map(|entry| entry.count)
}

pub(crate) fn kept(saga: &Saga, stored: State) -> State {
  let mut state = stored;
  let here = |id: &str| count_of(saga, id).is_some();
  state.active = state.active.filter(|active| here(&active.entry));
  state.aside = state.aside.filter(|aside| here(&aside.active.entry));
  state.ahead.retain(|id| here(id));
  state.passed.retain(|passed| here(&passed.id));
  state.skipped.retain(|skip| here(&skip.id));
  state.rounds.retain(|record| here(&record.id));
  state.kept.retain(|round| here(&round.id));
  state.signed.retain(|signed| here(&signed.id));
  state.began.retain(|began| here(&began.id));
  state
}

fn known(stored: &State) -> Vec<String> {
  stored.began.iter().map(|began| began.id.clone()).collect()
}

fn worked(stored: &State, id: &str) -> Option<&'static str> {
  let asks = |active: &Active| matches!(active.stopped, Some(Stopped::SignOff | Stopped::Escalated { .. } | Stopped::Capped { .. }));
  if stored.active.iter().chain(progress::aside(stored)).any(|active| active.entry == id && asks(active)) {
    Some("waiting on you")
  } else if progress::is_active(stored, id) {
    Some("in progress")
  } else {
    let skipped = stored.began.iter().any(|began| began.id == id && (0..began.steps).all(|inner| progress::why_skipped(stored, id, inner).is_some()));
    progress::is_worked_past(stored, id).then_some(if skipped { "skipped" } else { "passed" })
  }
}

fn counted(count: usize) -> String {
  format!("{} {}", count, if count == 1 { "step" } else { "steps" })
}

fn changes(saga: &Saga, stored: &State) -> Vec<String> {
  let lost = |began: &Began| match count_of(saga, &began.id) {
    None => worked(stored, &began.id).map(|word| (began.at, format!("removes {}: {}", began.title, word))),
    Some(count) if count < began.steps => Some((began.at, format!("shortens {}: {}, was {}", began.title, counted(count), began.steps))),
    Some(_) => None,
  };
  let mut found: Vec<(u64, String)> = stored.began.iter().filter_map(lost).collect();
  found.sort_by_key(|(at, _)| *at);
  found.into_iter().map(|(_, line)| line).collect()
}

pub(crate) fn disturbed(saga: &Saga, stored: &State) -> Vec<String> {
  let refusal = |active: &Active| {
    let Mark { before, fixes, repeating } = &active.mark;
    let entry = saga.entries.iter().find(|entry| entry.id == active.entry)?;
    let began = stored.began.iter().find(|began| began.id == active.entry);
    let steps = progress::steps(saga, entry);
    let now = pin::mark(steps, active.inner, active.fixing);
    if began.is_some_and(|began| began.steps == entry.count) && now.fixes == *fixes {
      return None;
    }
    let title = began.map_or_else(|| progress::title(saga, entry), |began| began.title.clone());
    if repeating.as_ref().is_some_and(|repeating| *repeating != pin::whole(steps)) {
      return Some(format!("{} repeats a step, so its steps cannot change until it is done", title));
    }
    let moved = now.before != *before;
    moved.then(|| format!("step {} is being worked: put back the steps before it in {}", entry.first + active.inner + 1, title))
  };
  stored.active.iter().chain(progress::aside(stored)).filter_map(refusal).collect()
}

pub(crate) fn shared_edit(stored: &State) -> anyhow::Result<Option<String>> {
  let edited = stored.shared.is_some() && ids::shared_text(&stored.saga)? != stored.shared;
  Ok(edited.then(|| format!("{} is shared by every project: copy it into this project to edit it", stored.saga)))
}

fn trimmed(saga: &Saga, stored: State) -> State {
  let mut state = kept(saga, stored);
  let count = |id: &str| count_of(saga, id).unwrap_or_default();
  for passed in &mut state.passed {
    passed.steps = passed.steps.min(count(&passed.id));
  }
  state.skipped.retain(|skip| skip.inner < count(&skip.id));
  state.rounds.retain(|record| record.inner < count(&record.id));
  state.kept.retain(|round| round.inner < count(&round.id));
  state.signed.retain(|signed| signed.inner < count(&signed.id));
  state
}

pub(crate) fn taken(saga: &Saga, stored: State) -> anyhow::Result<State> {
  if let Some(refusal) = shared_edit(&stored)?.or_else(|| disturbed(saga, &stored).into_iter().next()) {
    return Err(anyhow::Error::msg(refusal));
  }
  let settled = progress::settle(saga, trimmed(saga, stored))?;
  Ok(State {
    hash: pin::saga_hash(saga),
    ..recorded(saga, settled)
  })
}

pub(crate) struct Taken {
  pub(crate) state: State,
  pub(crate) file: Option<String>,
  pub(crate) changes: Vec<String>,
}

pub(crate) fn take(edited: &Saga, stored: State) -> anyhow::Result<Taken> {
  taken(edited, stored.clone())?;
  let changes = changes(edited, &stored);
  let file = ids::stamp(&stored.saga, &known(&stored))?;
  let stamped = file.as_ref().map(|text| include::saga_from(&stored.saga, text)).transpose()?;
  let state = taken(stamped.as_ref().unwrap_or(edited), stored)?;
  Ok(Taken { state, file, changes })
}

fn recorded(saga: &Saga, state: State) -> State {
  let mut state = state;
  let entry = |id: &str| saga.entries.iter().find(|entry| entry.id == id);
  for began in &mut state.began {
    let Some(found) = entry(&began.id) else { continue };
    began.title = progress::title(saga, found);
    began.steps = found.count;
  }
  for active in state.active.iter_mut().chain(state.aside.iter_mut().map(|aside| &mut aside.active)) {
    active.mark = progress::mark(saga, &active.entry, active.inner, active.fixing);
    if active.ask.is_some_and(|ask| ask >= whens(saga, active)) {
      (active.ask, active.stopped, active.failures) = (None, None, 0);
    }
    active.stopped = still_stopped(saga, active);
  }
  state
}

fn whens(saga: &Saga, active: &Active) -> usize {
  let chapter = progress::index_of(saga, &active.entry, active.inner).and_then(|index| saga.chapter.get(index));
  chapter.map_or(0, |chapter| chapter.whens.len())
}

fn still_stopped(saga: &Saga, active: &Active) -> Option<Stopped> {
  let chapter = progress::index_of(saga, &active.entry, active.inner).and_then(|index| saga.chapter.get(index))?;
  let reviews = matches!(chapter.check, crate::format::saga::Check::Verdict {}) && !chapter.by_user;
  match active.stopped.clone() {
    Some(Stopped::Rejected { by_user }) => Some(Stopped::Rejected { by_user }),
    Some(Stopped::SignOff) => chapter.by_user.then_some(Stopped::SignOff),
    _ if chapter.by_user => None,
    Some(Stopped::Escalated { .. }) if !reviews => None,
    stopped => stopped,
  }
}

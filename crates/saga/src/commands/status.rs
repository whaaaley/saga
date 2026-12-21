use crate::format::include;
use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::router;
use crate::output::texts::NO_SAGA;
use crate::progression::machine;
use crate::progression::types::{Finding, Lifecycle, State};
use crate::state::agents::Count;
use crate::state::{agents, history, store};
use crate::{Outcome, USAGE};
use anyhow::Context;
use std::fs;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum View {
  Steps,
  Marks,
  Tokens,
}

pub(crate) fn status(chosen: Option<String>, view: View) -> Outcome {
  let names = match chosen {
    Some(name) => {
      store::check_started(&name)?;
      vec![name]
    }
    None => store::started()?,
  };
  if names.is_empty() {
    return Err(anyhow::Error::msg(NO_SAGA));
  }
  store::refresh_waiting(&names);

  let mut lifecycles = Vec::new();
  for (index, name) in names.iter().enumerate() {
    let (saga, state) = store::load(name)?;
    if view == View::Marks {
      print_marks(&saga, name);
    } else if view == View::Tokens {
      let counted = agents::tokens(name);
      let numbering = |(entry, inner, round, new, cached): Count| Some((machine::index_of(&saga, &entry, inner)? + 1, round, new, cached));
      let mut numbered: Vec<(usize, usize, u64, u64)> = counted.into_iter().filter_map(numbering).collect();
      numbered.sort_unstable();
      for (step, round, new, cached) in numbered {
        println!("{} {} {} {}", step, round, new, cached);
      }
    } else {
      if index > 0 {
        println!();
      }
      print_status(&saga, &state);
    }
    lifecycles.push(machine::lifecycle(&state));
  }
  if lifecycles.contains(&Lifecycle::InProgress) {
    return Ok(1);
  }
  if lifecycles.contains(&Lifecycle::Held) || lifecycles.contains(&Lifecycle::Waiting) {
    return Ok(3);
  }
  Ok(0)
}

pub(crate) fn print_marks(saga: &Saga, name: &str) {
  for (index, chapter) in saga.chapter.iter().enumerate() {
    println!("{} {} {}", name, index + 1, router::gate_name(chapter));
  }
}

pub(crate) fn passed_places(saga: &Saga, state: &State) -> Vec<usize> {
  let held: Vec<usize> = machine::held_places(saga, state).into_iter().map(|(index, _)| index).collect();
  let list = state.active.iter().cloned().collect::<Vec<_>>();
  let mut passed = Vec::new();
  for entry in &saga.entries {
    let worked_past = machine::is_worked_past(state, &entry.id);
    let reached = list.iter().chain(state.paused.iter()).find(|active| active.entry == entry.id).map_or(0, |active| active.inner);
    let count = if worked_past { entry.count } else { reached };
    passed.extend((entry.first..entry.first + count).filter(|index| !held.contains(index)));
  }
  passed
}

pub(crate) fn inputs(chosen: Option<String>) -> Outcome {
  let Some(name) = chosen else { return Err(anyhow::Error::msg(USAGE)) };
  store::check_started(&name)?;
  let state = store::read_state(&name)?;
  print_inputs(&state.saga)
}

pub(crate) fn print_inputs(path: &str) -> Outcome {
  include::tried_inputs();
  let read = include::read_saga(path);
  let here = std::env::current_dir().and_then(fs::canonicalize).with_context(|| "cannot read the working folder")?;
  for path in include::tried_inputs() {
    println!("{}", fs::canonicalize(&path).unwrap_or_else(|_| here.join(&path)).display());
  }
  read?;
  for input in crate::config::inputs() {
    println!("{}", input.display());
  }
  Ok(0)
}

pub(crate) fn agent_output(chosen: Option<String>, step: Option<&str>) -> Outcome {
  let Some(name) = chosen else { return Err(anyhow::Error::msg(USAGE)) };
  store::check_started(&name)?;
  if !crate::features::window_enabled(crate::features::SIDEBAR)? {
    println!("sidebar off");
    return Ok(0);
  }
  let Some(step) = step else {
    print!("{}", agents::output(&name));
    return Ok(0);
  };
  let (saga, _) = store::load(&name)?;
  let place = step.parse::<usize>().ok().and_then(|number| machine::place_of(&saga, number.checked_sub(1)?));
  let Some((entry, inner)) = place else {
    return Err(anyhow::anyhow!("no step {} in {}", step, name));
  };
  print!("{}", agents::kept_output(&name, &entry, inner));
  Ok(0)
}

pub(crate) fn screens(chosen: Option<String>, step: &str) -> Outcome {
  let (Some(name), Ok(number)) = (chosen, step.parse::<usize>()) else { return Err(anyhow::Error::msg(USAGE)) };
  store::check_started(&name)?;
  let (saga, state) = store::load(&name)?;
  let holding = number.checked_sub(1).and_then(|index| saga.entries.iter().position(|entry| entry.first <= index && index < entry.first + entry.count));
  let Some(at) = holding else {
    return Err(anyhow::anyhow!("{} holds no step {}", name, number));
  };
  let chapter = saga.entries[..=at].iter().rev().find(|entry| entry.group.is_some());
  let Some(began) = chapter.and_then(|chapter| state.began.iter().find(|began| began.id == chapter.id)) else {
    return Ok(0);
  };
  let here = std::env::current_dir().and_then(fs::canonicalize).with_context(|| "cannot read the working folder")?;
  let since = std::time::UNIX_EPOCH + std::time::Duration::from_millis(began.at);
  let opens = |id: &str| saga.entries.iter().any(|entry| entry.id == id && entry.group.is_some());
  let next = state.began.iter().filter(|other| opens(&other.id)).map(|other| other.at).filter(|at| *at > began.at).min();
  let inner = number - 1 - saga.entries[at].first;
  let signed = state.signed.iter().find(|signed| signed.id == saga.entries[at].id && signed.inner == inner).map(|signed| signed.at);
  let until = signed.into_iter().chain(next).min().map(|at| std::time::UNIX_EPOCH + std::time::Duration::from_millis(at));
  let mut found: Vec<std::path::PathBuf> = [".saga/design", ".saga/screens"]
    .into_iter()
    .filter_map(|folder| fs::read_dir(folder).ok())
    .flatten()
    .filter_map(Result::ok)
    .map(|file| file.path())
    .filter(|path| path.extension().is_some_and(|extension| extension == "png"))
    .filter(|path| fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.modified().is_ok_and(|written| written >= since && until.is_none_or(|until| written < until))))
    .collect();
  found.sort();
  for path in found {
    println!("{}", here.join(path).display());
  }
  Ok(0)
}

pub(crate) fn events(chosen: Option<String>, cursor: &str) -> Outcome {
  let Some(name) = chosen else { return Err(anyhow::Error::msg(USAGE)) };
  store::check_started(&name)?;
  let parsed = cursor.split_once(':').and_then(|(run, seq)| Some((run.parse::<u64>().ok()?, seq.parse::<usize>().ok()?)));
  let Some((run, after)) = parsed else {
    return Err(anyhow::anyhow!("{} is not a <run>:<seq> cursor", cursor));
  };
  let state = store::read_state(&name)?;
  if state.run != run {
    return Err(anyhow::anyhow!("{} was restarted since run {}; it acts on no other run", name, run));
  }
  for (seq, event) in history::events_after(&name, &state, after)? {
    println!("{} {}", seq, event);
  }
  Ok(0)
}

pub(crate) fn print_status(saga: &Saga, state: &State) {
  if state.waiting {
    println!("{}: waits for the user to begin it", saga.name);
  } else {
    println!("{}", saga.name);
  }
  print_listing(saga, state);
  if machine::lifecycle(state) == Lifecycle::Complete {
    println!("complete");
  }
}

pub(crate) fn print_listing(saga: &Saga, state: &State) {
  let held: Vec<usize> = machine::held_places(saga, state).into_iter().map(|(index, _)| index).collect();
  let passed = passed_places(saga, state);
  let waits = machine::waiting(saga, state);
  let list = state.active.iter().cloned().collect::<Vec<_>>();
  let mut labeled = 0;
  let mut milestones = 0;
  let chapter_of: Vec<usize> = saga
    .entries
    .iter()
    .scan(0, |seen, entry| {
      *seen += usize::from(entry.group.is_some());
      Some(*seen)
    })
    .collect();
  for (place, entry) in saga.entries.iter().enumerate() {
    let active = list.iter().find(|active| active.entry == entry.id);
    let blocked = machine::is_blocked(state, entry, &waits[place]);
    if let Some(label) = &entry.milestone {
      milestones += 1;
      println!("milestone {}: {}", milestones, label);
    }
    if let Some(group) = &entry.group {
      labeled += 1;
      match &entry.kind {
        Some((kind, color)) => println!("chapter {} / {} {}: {}", labeled, kind, color, group),
        None => println!("chapter {}: {}", labeled, group),
      }
      if let Some(began) = state.began.iter().find(|began| began.id == entry.id) {
        println!("    began {}", began.at);
      }
      if entry.written && !entry.needs.is_empty() {
        let named: Vec<String> = entry
          .needs
          .iter()
          .map(|need| match saga.entries.iter().position(|found| &found.id == need).map(|at| chapter_of[at]) {
            Some(0) | None => format!("id:{}", need),
            Some(number) => number.to_string(),
          })
          .collect();
        println!("    needs {}", named.join(", "));
      }
    }
    for (index, chapter) in saga.chapter.iter().enumerate().skip(entry.first).take(entry.count) {
      if let Some(dropped) = state.dropped.iter().find(|dropped| dropped.id == entry.id) {
        println!("  dropped {}. {} ({})", index + 1, chapter.goal, dropped.reason);
        continue;
      }
      let inner = index - entry.first;
      let label = match active {
        _ if held.contains(&index) => "held",
        _ if passed.contains(&index) => "passed",
        Some(found) if inner == found.inner => "active",
        None if blocked => "blocked",
        _ => "locked",
      };
      let needs = if label == "blocked" { machine::needs_suffix(&waits[place]) } else { String::new() };
      let rounds = round_suffix(saga, state, index, label);
      println!("  {:<7} {}. {}{}{}", label, index + 1, chapter.goal, rounds, needs);
      if label == "active" {
        print_steps(chapter, state);
      }
      let reviewed = matches!(chapter.check, Check::Verdict {}) && !chapter.by_user;
      let why = state.held.iter().find(|held| machine::index_of(saga, &held.id, held.inner) == Some(index) && held.reason != "by user" && !reviewed);
      if let Some(held) = why.filter(|_| label == "held") {
        match held.failed {
          0 => println!("    {:<7} {}", if chapter.by_user { "rejected" } else { "failed" }, held.reason),
          count => println!("    failed  {} times: {}", count, held.reason),
        }
      }
      for round in state.kept.iter().filter(|round| machine::index_of(saga, &round.id, round.inner) == Some(index)) {
        print_round(round.round, &round.reviewers, &round.findings);
        for fix in &round.fixes {
          println!("    {:<7} {}", if fix.done { "done" } else { "stopped" }, fix.goal);
        }
      }
      if label == "active" && !state.findings().is_empty() {
        print_round(state.rejected(), &state.active.as_ref().map(|active| active.round_reviewers.clone()).unwrap_or_default(), state.findings());
      }
    }
  }
}

pub(crate) fn print_round(round: usize, reviewers: &[String], findings: &[Finding]) {
  let heading: Vec<String> = std::iter::once(round.to_string()).chain((!reviewers.is_empty()).then(|| reviewers.join(", "))).collect();
  println!("    round {}", heading.join(" / "));
  for (number, finding) in findings.iter().enumerate() {
    match &finding.declined {
      Some(reason) => println!("    declined {}. {}: {}", number + 1, finding.text, reason),
      None => println!("    {:<7} {}. {}", if finding.resolved { "fixed" } else { "open" }, number + 1, finding.text),
    }
  }
}

pub(crate) fn round_suffix(saga: &Saga, state: &State, index: usize, label: &str) -> String {
  let goal = &saga.chapter[index].goal;
  let forced = ends_like_rounds(goal);
  if label == "active" {
    if state.rejected() == 0 && !forced {
      return String::new();
    }
    return format!(" (round {})", state.rejected() + 1);
  }
  let found = state.rounds.iter().find(|record| machine::index_of(saga, &record.id, record.inner) == Some(index));
  match found {
    Some(record) => format!(" ({} rounds)", record.rounds),
    None if forced => String::from(" (1 rounds)"),
    None => String::new(),
  }
}

pub(crate) fn ends_like_rounds(text: &str) -> bool {
  let Some((_, suffix)) = text.rsplit_once(" (") else { return false };
  let Some(inside) = suffix.strip_suffix(')') else { return false };
  let counted = inside.strip_prefix("round ").or_else(|| inside.strip_suffix(" rounds"));
  counted.is_some_and(|count| count.parse::<usize>().is_ok())
}

pub(crate) fn print_steps(chapter: &Chapter, state: &State) {
  let Some(running) = state.fixing() else { return };
  for (index, step) in chapter.steps.iter().enumerate() {
    let label = match index.cmp(&running) {
      std::cmp::Ordering::Less => "done",
      std::cmp::Ordering::Equal => "active",
      std::cmp::Ordering::Greater => "locked",
    };
    println!("    {:<7} {}", label, step.goal);
  }
}

use crate::format::include;
use crate::format::saga::{Chapter, Check, Entry, Saga};
use crate::gates::router;
use crate::output::texts::NO_SAGA;
use crate::progression::progress;
use crate::state::types::{Finding, Lifecycle, State};
use crate::state::{history, store};
use crate::{Outcome, USAGE};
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
    return Err(String::from(NO_SAGA));
  }
  store::refresh_waiting(&names);

  // Work an agent can still do outranks work waiting on the user, which outranks none.
  let mut lifecycles = Vec::new();
  for (index, name) in names.iter().enumerate() {
    let (saga, state) = store::load(name)?;
    if view == View::Marks {
      print_marks(&saga, name);
    } else if view == View::Tokens {
      let counted = crate::state::agents::tokens(name);
      let mut numbered: Vec<(usize, u64, u64)> = counted.into_iter().filter_map(|(entry, inner, new, cached)| Some((progress::index_of(&saga, &entry, inner)? + 1, new, cached))).collect();
      numbered.sort_unstable();
      for (step, new, cached) in numbered {
        println!("{} {} {}", step, new, cached);
      }
    } else {
      if index > 0 {
        println!();
      }
      print_status(&saga, &state);
    }
    lifecycles.push(progress::lifecycle(&state));
  }
  if lifecycles.contains(&Lifecycle::InProgress) {
    return Ok(1);
  }
  if lifecycles.contains(&Lifecycle::Held) || lifecycles.contains(&Lifecycle::Waiting) {
    return Ok(3);
  }
  Ok(0)
}

// One line per chapter naming its own gate, held or not.
pub(crate) fn print_marks(saga: &Saga, name: &str) {
  for (index, chapter) in saga.chapter.iter().enumerate() {
    println!("{} {} {}", name, index + 1, router::gate_name(chapter));
  }
}

// The steps a run has passed: each step of a worked-past entry and each before an active one's step, held ones excluded.
pub(crate) fn passed_places(saga: &Saga, state: &State) -> Vec<usize> {
  let held: Vec<usize> = progress::held_places(saga, state).into_iter().map(|(index, _)| index).collect();
  let list = progress::actives(state);
  let mut passed = Vec::new();
  for entry in &saga.entries {
    let worked_past = progress::is_worked_past(state, &entry.id);
    // A paused entry stopped at a held step keeps its place beside the active ones, so the steps before the hold stay passed.
    let reached = list.iter().chain(state.paused.iter()).find(|active| active.entry == entry.id).map_or(0, |active| active.inner);
    let count = if worked_past { entry.count } else { reached };
    passed.extend((entry.first..entry.first + count).filter(|index| !held.contains(index)));
  }
  passed
}

// Prints each file the named saga reads as an absolute path, the saga file, its includes in splice order, then the tools
// config, listing even an include that fails before refusing, so a watcher can wait for it to appear.
pub(crate) fn inputs(chosen: Option<String>) -> Outcome {
  let Some(name) = chosen else { return Err(String::from(USAGE)) };
  store::check_started(&name)?;
  let state = store::read_state(&name)?;
  include::tried_inputs();
  let read = include::read_saga(&state.saga);
  let here = std::env::current_dir().and_then(fs::canonicalize).map_err(|error| format!("cannot read the working folder: {}", error))?;
  for path in include::tried_inputs() {
    println!("{}", fs::canonicalize(&path).unwrap_or_else(|_| here.join(&path)).display());
  }
  read?;
  println!("{}", here.join("tools.config.json").display());
  Ok(0)
}

// Prints the named saga's agent log as it stands, or nothing when no builder or reviewer has run in this run.
pub(crate) fn agent_output(chosen: Option<String>) -> Outcome {
  let Some(name) = chosen else { return Err(String::from(USAGE)) };
  store::check_started(&name)?;
  if !crate::features::enabled(crate::features::SIDEBAR)? {
    println!("sidebar off");
    return Ok(0);
  }
  print!("{}", crate::state::agents::output(&name));
  Ok(0)
}

// Prints each event of the named saga's run after the `<run>:<seq>` cursor, refusing a run the saga has moved past.
pub(crate) fn events(chosen: Option<String>, cursor: &str) -> Outcome {
  let Some(name) = chosen else { return Err(String::from(USAGE)) };
  store::check_started(&name)?;
  let parsed = cursor.split_once(':').and_then(|(run, seq)| Some((run.parse::<u64>().ok()?, seq.parse::<usize>().ok()?)));
  let Some((run, after)) = parsed else {
    return Err(format!("{} is not a <run>:<seq> cursor", cursor));
  };
  let state = store::read_state(&name)?;
  if state.run != run {
    return Err(format!("{} was restarted since run {}; it acts on no other run", name, run));
  }
  for (seq, event) in history::events_after(&name, &state, after)? {
    println!("{} {}", seq, event);
  }
  Ok(0)
}

pub(crate) fn print_status(saga: &Saga, state: &State) {
  let held: Vec<usize> = progress::held_places(saga, state).into_iter().map(|(index, _)| index).collect();
  let passed = passed_places(saga, state);
  let waits = progress::waiting(saga, state);
  let list = progress::actives(state);
  let mut labeled = 0;
  let mut milestones = 0;
  // The chapter each entry sits in, 0 for one before any labeled chapter, so a need names the chapter that shows it.
  let chapter_of: Vec<usize> = saga
    .entries
    .iter()
    .scan(0, |seen, entry| {
      *seen += usize::from(entry.group.is_some());
      Some(*seen)
    })
    .collect();
  if state.waiting {
    println!("{}: waits for the user to begin it", saga.name);
  } else {
    println!("{}", saga.name);
  }
  for (place, entry) in saga.entries.iter().enumerate() {
    let active = list.iter().find(|active| active.entry == entry.id);
    let blocked = progress::is_blocked(state, entry, &waits[place]);
    let focused = active.map(|found| progress::focus(saga, state.clone(), &found.entry));
    if let Some(label) = &entry.milestone {
      milestones += 1;
      println!("milestone {}: {}", milestones, label);
    }
    if let Some(group) = &entry.group {
      labeled += 1;
      println!("chapter {}: {}", labeled, group);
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
      let replaced = state.superseded.iter().find(|record| progress::index_of(saga, &record.id, record.inner) == Some(index));
      if let Some(record) = replaced {
        let by = saga.entries.iter().find(|found| found.id == record.by).map_or(0, |found| found.first + found.count);
        println!("  superseded {}. {} (by {})", index + 1, chapter.goal, by);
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
      let shown = focused.as_ref().unwrap_or(state);
      let needs = if label == "blocked" { progress::needs_suffix(&waits[place]) } else { String::new() };
      let rounds = round_suffix(saga, shown, index, label);
      let resolves = resolves_suffix(saga, state, entry, index);
      println!("  {:<7} {}. {}{}{}{}", label, index + 1, chapter.goal, rounds, resolves, needs);
      if label == "active" {
        print_steps(chapter, shown);
      }
      // A held step the user rejected, or a check held by its failures, names why under it; a review's last round
      // already lists what held it.
      let reviewed = matches!(chapter.check, Check::Verdict {}) && !chapter.by_user;
      let why = state.held.iter().find(|held| progress::index_of(saga, &held.id, held.inner) == Some(index) && held.reason != "by user" && !reviewed);
      if let Some(held) = why.filter(|_| label == "held") {
        match held.failed {
          0 => println!("    {:<7} {}", if chapter.by_user { "rejected" } else { "failed" }, held.reason),
          count => println!("    failed  {} times: {}", count, held.reason),
        }
      }
      for round in state.kept.iter().filter(|round| progress::index_of(saga, &round.id, round.inner) == Some(index)) {
        print_round(round.round, &round.findings);
      }
      if label == "active" && !shown.findings.is_empty() {
        print_round(shown.rejected, &shown.findings);
      }
    }
  }
  if progress::lifecycle(state) == Lifecycle::Complete {
    println!("complete");
  }
}

pub(crate) fn print_round(round: usize, findings: &[Finding]) {
  println!("    round {}", round);
  for (number, finding) in findings.iter().enumerate() {
    match &finding.declined {
      Some(reason) => println!("    declined {}. {}: {}", number + 1, finding.text, reason),
      None => println!("    {:<7} {}. {}", if finding.resolved { "fixed" } else { "open" }, number + 1, finding.text),
    }
  }
}

// ` (round <k>)` on the active chapter past its first round, ` (<k> rounds)` on a chapter worked past in more than one,
// and always one of them on a goal that itself ends like one, so a reader taking off one suffix keeps the whole goal.
pub(crate) fn round_suffix(saga: &Saga, state: &State, index: usize, label: &str) -> String {
  let goal = &saga.chapter[index].goal;
  let forced = ends_like_rounds(goal);
  if label == "active" {
    if state.rejected == 0 && !forced {
      return String::new();
    }
    return format!(" (round {})", state.rejected + 1);
  }
  let found = state.rounds.iter().find(|record| progress::index_of(saga, &record.id, record.inner) == Some(index));
  match found {
    Some(record) => format!(" ({} rounds)", record.rounds),
    None if forced => String::from(" (1 rounds)"),
    None => String::new(),
  }
}

// ` (resolves <n>, ...)` on a resolving entry's last chapter, naming the chapters its passing superseded.
pub(crate) fn resolves_suffix(saga: &Saga, state: &State, entry: &Entry, index: usize) -> String {
  if index + 1 != entry.first + entry.count {
    return String::new();
  }
  let mut numbers: Vec<usize> = state
    .superseded
    .iter()
    .filter(|record| record.by == entry.id)
    .filter_map(|record| progress::index_of(saga, &record.id, record.inner))
    .map(|found| found + 1)
    .collect();
  if numbers.is_empty() {
    return String::new();
  }
  numbers.sort();
  let listed: Vec<String> = numbers.iter().map(|number| number.to_string()).collect();
  format!(" (resolves {})", listed.join(", "))
}

// Whether text ends in ` (round <k>)` or ` (<k> rounds)`, as a round suffix does.
pub(crate) fn ends_like_rounds(text: &str) -> bool {
  let Some((_, suffix)) = text.rsplit_once(" (") else { return false };
  let Some(inside) = suffix.strip_suffix(')') else { return false };
  let counted = inside.strip_prefix("round ").or_else(|| inside.strip_suffix(" rounds"));
  counted.is_some_and(|count| count.parse::<usize>().is_ok())
}

pub(crate) fn print_steps(chapter: &Chapter, state: &State) {
  let Some(running) = state.fixing else { return };
  for (index, step) in chapter.steps.iter().enumerate() {
    let label = match index.cmp(&running) {
      std::cmp::Ordering::Less => "done",
      std::cmp::Ordering::Equal => "active",
      std::cmp::Ordering::Greater => "locked",
    };
    println!("    {:<7} {}", label, step.goal);
  }
}

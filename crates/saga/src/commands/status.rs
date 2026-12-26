use crate::format::saga::{Chapter, Saga};
use crate::format::{include, lint, version};
use crate::gates::{outcome, router};
use crate::output::message::{self, Message};
use crate::output::print::{self, Seen, Shown};
use crate::output::texts::NO_SAGA;
use crate::progression::machine::{self, Decision, Stop};
use crate::progression::types::{Finding, Judged, State};
use crate::requests::question;
use crate::state::agents::Spent;
use crate::state::{agents, history, owners, signed, store};
use crate::{Outcome, usage};
use anyhow::Context;
use std::fs;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum View {
  Blocks,
  Steps,
  Marks,
  Tokens,
}

pub(crate) fn word(decision: &Decision) -> &'static str {
  match decision {
    Decision::Ready(_) | Decision::InFlight => "running",
    Decision::Stop(Stop::Asks) => "user",
    Decision::Stop(Stop::Held) => "held",
    Decision::Stop(Stop::Paused) => "paused",
    Decision::Stop(Stop::Complete) => "complete",
    Decision::Stop(_) => "agent",
  }
}

fn code(words: &[&str]) -> i32 {
  if words.iter().any(|word| matches!(*word, "running" | "agent" | "paused")) {
    return 1;
  }
  if words.iter().any(|word| matches!(*word, "user" | "held")) { 3 } else { 0 }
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
  view_all(&names, view)
}

fn view_all(names: &[String], view: View) -> Outcome {
  Ok(code(&view_words(names, view)?))
}

fn view_words(names: &[String], view: View) -> anyhow::Result<Vec<&'static str>> {
  let mut words = Vec::new();
  for (index, name) in names.iter().enumerate() {
    let (saga, state) = store::load(name)?;
    let state = outcome::as_it_stands(name, state);
    let shown = Shown { name, saga: &saga, state: &state };
    let seen = shown.seen();
    if index > 0 && matches!(view, View::Blocks | View::Steps) {
      println!();
    }
    match view {
      View::Blocks => print::print_block(shown.block(&seen)?),
      View::Steps => print_steps(&shown, &seen)?,
      View::Marks => print_marks(&saga, name)?,
      View::Tokens => print_tokens(&shown),
    }
    words.push(word(&seen.decision));
  }
  Ok(words)
}

fn print_tokens(shown: &Shown) {
  let (saga, state) = (shown.saga, shown.state);
  let under_way = state.running().as_ref().map(|_| (state.at(saga) + 1, state.rejected() + 1));
  let runs = agents::runs(shown.name);
  let numbered = runs.iter().filter_map(|run| {
    let (entry, inner) = run.place();
    Some((machine::index_of(saga, entry, inner)? + 1, run))
  });
  let mut numbered: Vec<(usize, &Spent)> = numbered.filter(|(step, run)| under_way != Some((*step, run.round())) || !run.said_nothing()).collect();
  numbered.sort_by_key(|(step, run)| (*step, run.round(), run.agent()));
  for (step, run) in numbered {
    println!("{} {} {} {} {} {}", step, run.round(), run.agent(), run.new, run.cached, run.model.as_deref().unwrap_or(agents::UNNAMED));
  }
}

pub(crate) fn session(session: &str) -> Outcome {
  let found = owners::places(session)?;
  let mut words = Vec::new();
  let mut printed = false;
  if let Some(here) = &found.here {
    owners::enter(here)?;
    let names = store::started()?;
    printed = !names.is_empty();
    words = session_here(session, names)?;
  }
  for project in &found.elsewhere {
    owners::enter(project)?;
    let unfinished = unfinished(session);
    if unfinished.as_ref().is_ok_and(Vec::is_empty) {
      continue;
    }
    if printed {
      println!();
    }
    printed = true;
    message::print(&Message::Project(project.clone()));
    match unfinished.and_then(|names| view_words(&names, View::Blocks)) {
      Ok(more) => words.extend(more),
      Err(error) => println!("cannot be read: {:#}", error),
    }
  }
  if !printed {
    return Err(anyhow::Error::msg(NO_SAGA));
  }
  Ok(code(&words))
}

fn unfinished(session: &str) -> anyhow::Result<Vec<String>> {
  let mut names = Vec::new();
  for name in store::started()?.into_iter().filter(|name| owners::owner(name).as_deref() == Some(session)) {
    let (saga, state) = store::load(&name)?;
    if word(&question::decision(&saga, &state)) != "complete" {
      names.push(name);
    }
  }
  Ok(names)
}

fn session_here(session: &str, names: Vec<String>) -> anyhow::Result<Vec<&'static str>> {
  let (mine, others): (Vec<String>, Vec<String>) = names.into_iter().partition(|name| owners::drives(name, session));
  let words = view_words(&mine, View::Blocks)?;
  let owned: Vec<(String, String)> = others.into_iter().filter_map(|name| owners::owner(&name).map(|owner| (name, owner))).collect();
  if owned.is_empty() {
    return Ok(words);
  }
  if !mine.is_empty() {
    println!();
  }
  for (name, owner) in &owned {
    println!("owned by {}: {}", owner, name);
  }
  let name = if let [(name, _)] = owned.as_slice() { name.as_str() } else { "<name>" };
  println!("\nnext: saga go --saga {} --session {} to take it", name, session);
  Ok(words)
}

pub(crate) fn listed() -> anyhow::Result<Vec<String>> {
  let project = std::env::current_dir()?;
  Ok(store::started()?.into_iter().filter(|name| version::is_listed(&project, name)).collect())
}

pub(crate) fn list() -> Outcome {
  for name in listed()? {
    let Ok(stored) = store::read_state(&name) else { continue };
    let word = match store::load(&name) {
      Ok((saga, state)) => word(&question::decision(&saga, &state)),
      Err(_) => "agent",
    };
    println!("{} {} run {}", name, word, stored.run);
  }
  Ok(0)
}

pub(crate) fn preview(view: Option<&str>, saga: &str) -> Outcome {
  let path = include::resolve_saga(saga)?;
  if view == Some("--inputs") {
    return print_inputs(&path);
  }
  let read = include::read_saga(&path)?;
  if view == Some("--marks") {
    print_marks(&read, &include::stem(&path))?;
    return Ok(0);
  }
  println!("{}", read.name);
  print_listing(&read, &machine::fresh(), &[]);
  let mut lines = lint::warnings(&read, &[]);
  lines.extend(print::hint_lines("saga start <name> begins it"));
  print::print_lines(lines);
  Ok(0)
}

pub(crate) fn print_marks(saga: &Saga, name: &str) -> anyhow::Result<()> {
  let builder = crate::features::enabled(crate::features::BUILDER)?;
  for (index, chapter) in saga.chapter.iter().enumerate() {
    println!("{} {} {}", name, index + 1, router::gate_name(chapter, builder));
  }
  Ok(())
}

pub(crate) fn passed_places(saga: &Saga, state: &State) -> Vec<usize> {
  let mut passed = Vec::new();
  for entry in &saga.entries {
    let reached = state
      .active
      .iter()
      .chain(state.aside.iter().map(|aside| &aside.active))
      .find(|active| active.entry == entry.id)
      .map_or(0, |active| active.inner);
    let count = if machine::is_worked_past(state, &entry.id) { entry.count } else { reached };
    passed.extend(entry.first..entry.first + count);
  }
  passed
}

pub(crate) fn inputs(chosen: Option<String>) -> Outcome {
  let Some(name) = chosen else { return Err(anyhow::Error::msg(usage())) };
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
  let Some(name) = chosen else { return Err(anyhow::Error::msg(usage())) };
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
  let (Some(name), Ok(number)) = (chosen, step.parse::<usize>()) else { return Err(anyhow::Error::msg(usage())) };
  store::check_started(&name)?;
  let (saga, state) = store::load(&name)?;
  let Some(index) = number.checked_sub(1).filter(|index| signed::place(&saga, *index).is_some()) else {
    return Err(anyhow::anyhow!("{} holds no step {}", name, number));
  };
  let here = std::env::current_dir().and_then(fs::canonicalize).with_context(|| "cannot read the working folder")?;
  let found = signed::kept(&name, &saga, &state, index).unwrap_or_else(|| signed::listed(&saga, &state, index));
  for path in found {
    println!("{}", here.join(path).display());
  }
  Ok(0)
}

pub(crate) fn events(chosen: Option<String>, cursor: &str) -> Outcome {
  let Some(name) = chosen else { return Err(anyhow::Error::msg(usage())) };
  store::check_started(&name)?;
  let parsed = cursor.split_once(':').and_then(|(run, seq)| Some((run.parse::<u64>().ok()?, seq.parse::<usize>().ok()?)));
  let Some((run, after)) = parsed else {
    return Err(anyhow::anyhow!("{} is not a <run>:<seq> cursor", cursor));
  };
  let state = store::read_state(&name)?;
  if state.run != run {
    return Err(anyhow::anyhow!("{} was restarted since run {}; it acts on no other run", name, run));
  }
  for (seq, at, event) in history::events_after(&name, &state, after)? {
    println!("{} {} {}", seq, at, event);
  }
  Ok(0)
}

fn print_steps(shown: &Shown, seen: &Seen) -> anyhow::Result<()> {
  println!("{}", shown.saga.name);
  let stop = shown.stop_words(seen)?.map(|stop| format!("    {:<8} {}", "stop", stop));
  let asks = seen.question.as_ref().map(|question| format!("    {:<8} sign-off {}", "asks", question.id));
  let lines: Vec<String> = stop.into_iter().chain(asks).collect();
  print_listing(shown.saga, shown.state, &lines);
  if seen.decision == Decision::Stop(Stop::Complete) {
    println!("complete");
  }
  Ok(())
}

pub(crate) fn print_listing(saga: &Saga, state: &State, stop: &[String]) {
  let passed = passed_places(saga, state);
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
  for entry in &saga.entries {
    let active = state.active.as_ref().filter(|active| active.entry == entry.id);
    let aside = state.aside.as_ref().filter(|aside| aside.active.entry == entry.id && aside.reply.is_none());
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
      let inner = index - entry.first;
      let why = machine::why_skipped(state, &entry.id, inner);
      let label = match active {
        _ if why.is_some() => "skipped",
        _ if passed.contains(&index) => "passed",
        Some(found) if inner == found.inner => "active",
        _ if aside.is_some_and(|aside| aside.active.inner == inner) => "waiting",
        _ => "locked",
      };
      println!("  {:<7} {}. {}{}", label, index + 1, chapter.title, round_suffix(saga, state, index, label));
      print::print_lines(why.map(|why| format!("    {:<8} {}", "reason", why)).into_iter().collect());
      if label == "active" {
        print_fixes(chapter, state);
        print::print_lines(stop.to_vec());
      }
      for round in state.kept.iter().filter(|round| machine::index_of(saga, &round.id, round.inner) == Some(index)) {
        print_round(round.round, round.by_user, &round.findings);
        print_skipped(&round.judged);
        for fix in &round.fixes {
          println!("      {:<8} {}", if fix.done { "done" } else { "stopped" }, fix.title);
        }
      }
      if let Some(active) = state.active.as_ref().filter(|active| label == "active" && !active.findings.is_empty()) {
        print_round(active.rejected, active.by_user, &active.findings);
        print_skipped(&active.judged);
      }
    }
  }
}

fn print_skipped(judged: &Judged) {
  for (number, skipped) in judged.skipped.iter().enumerate() {
    println!("      skipped  {}. {}: {}", number + 1, skipped.finding, skipped.reason);
  }
  if let Some(why) = &judged.failed {
    println!("      failed   asking again: {}", why);
  }
}

pub(crate) fn print_round(round: usize, by_user: bool, findings: &[Finding]) {
  println!("    round {}{}", round, if by_user { " / user" } else { "" });
  for (number, finding) in findings.iter().enumerate() {
    let label = if finding.answered { "answered" } else { "open" };
    println!("      {:<8} {}. {}", label, number + 1, finding.text);
  }
}

pub(crate) fn round_suffix(saga: &Saga, state: &State, index: usize, label: &str) -> String {
  let forced = ends_like_rounds(&saga.chapter[index].title);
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

fn print_fixes(chapter: &Chapter, state: &State) {
  let Some(running) = state.fixing() else { return };
  for (index, step) in chapter.steps.iter().enumerate() {
    let label = match index.cmp(&running) {
      std::cmp::Ordering::Less => "done",
      std::cmp::Ordering::Equal => "active",
      std::cmp::Ordering::Greater => "locked",
    };
    println!("    {:<8} {}", label, step.title);
  }
}

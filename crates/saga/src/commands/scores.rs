use crate::Outcome;
use crate::commands::costs::{self, Chapter, Ended, Step};
use crate::format::include;
use lib::counts::compact;
use std::collections::BTreeMap;

const WEEK: u64 = 7 * 24 * 60 * 60 * 1000;

const HEADS: [&str; 11] = ["done", "was", "rounds", "was", "first", "was", "new", "was", "time", "was", "chapter"];

#[derive(Default)]
struct Score {
  done: u128,
  reviewed: u128,
  first: u128,
  reviews: u128,
  priced: u128,
  new: u128,
  time: u128,
}

fn rounds(step: &Step) -> Vec<&str> {
  let outcomes = step.runs.iter().filter(|run| run.agent == "reviewer").map(|run| run.outcome.as_str());
  outcomes.filter(|outcome| matches!(*outcome, "approved" | "rejected" | "escalated")).collect()
}

impl Score {
  fn add(&mut self, chapter: &Chapter) {
    self.done += 1;
    for step in &chapter.steps {
      let rounds = rounds(step);
      self.reviewed += u128::from(!rounds.is_empty());
      self.first += u128::from(!step.rejected && matches!(rounds[..], ["approved" | "rejected"]));
      self.reviews += rounds.len() as u128;
      self.time += u128::from(step.time);
    }
    let runs: Vec<&Ended> = chapter.steps.iter().flat_map(|step| &step.runs).collect();
    if !runs.is_empty() && runs.iter().all(|run| run.tokens_logged) {
      self.priced += 1;
      self.new += runs.iter().map(|run| run.spent.new).sum::<u128>();
    }
  }

  fn cells(&self) -> [String; 5] {
    let mean = |sum: u128, of: u128, told: &dyn Fn(u128) -> String| sum.checked_div(of).map_or_else(|| String::from("-"), told);
    [
      self.done.to_string(),
      mean(self.reviews * 10, self.reviewed, &|tenths| format!("{}.{}", tenths / 10, tenths % 10)),
      mean(self.first * 100, self.reviewed, &|share| format!("{}%", share)),
      mean(self.new, self.priced, &compact),
      mean(self.time, self.done, &costs::time),
    ]
  }
}

/// The titles of each shared chapter's steps. An include is looked up from the current folder first, so this moves to the
/// shared one, or a project's own chapter of the same name would take a shared one's place.
fn shared() -> Vec<(String, Vec<String>)> {
  let global = crate::config::global_dir().and_then(|global| std::path::absolute(global).ok());
  let Some(global) = global.filter(|global| std::env::set_current_dir(global).is_ok()) else { return Vec::new() };
  let folder = global.join("chapters");
  let files = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path().display().to_string());
  let mut found: Vec<(String, Vec<String>)> = files
    .filter(|path| path.ends_with(".toml"))
    .filter_map(|path| {
      let as_included = vec![folder.clone()];
      let steps = include::spliced_chapters(&path, as_included).ok()?;
      Some((include::stem(&path), steps.into_iter().map(|step| step.title).collect()))
    })
    .collect();
  found.sort_by(|(name, titles), (other, others)| titles.len().cmp(&others.len()).then_with(|| name.cmp(other)));
  found
}

fn made_from<'a>(steps: &[Step], shared: &'a [(String, Vec<String>)]) -> Option<&'a str> {
  let common = |titles: &[String]| steps.iter().filter(|step| step.title.as_ref().is_some_and(|title| titles.contains(title))).count();
  let best = shared.iter().rev().max_by_key(|(_, titles)| common(titles))?;
  (common(&best.1) * 2 > steps.len()).then_some(best.0.as_str())
}

pub(crate) fn scores() -> Outcome {
  let (runs, now) = (costs::every_run(), lib::process::now_millis());
  let shared = shared();
  let mut scored: BTreeMap<&str, [Score; 2]> = BTreeMap::new();
  let chapters = runs.iter().flat_map(|events| costs::chapters(events));
  for chapter in chapters {
    let age = chapter.passed_at.and_then(|at| now.checked_sub(at));
    let week = age.map(|age| age / WEEK).and_then(|week| usize::try_from(week).ok());
    let place = week.filter(|week| *week < 2).zip(made_from(&chapter.steps, &shared));
    if let Some((week, name)) = place {
      scored.entry(name).or_default()[week].add(&chapter);
    }
  }
  if scored.is_empty() {
    println!("no shared chapter passed in the last 14 days");
    return Ok(0);
  }
  let mut ranked: Vec<(&str, [Score; 2])> = scored.into_iter().collect();
  ranked.sort_by_key(|(_, [now, _])| std::cmp::Reverse(now.done));
  let row = |(name, [now, was]): &(&str, [Score; 2])| {
    let (now, was) = (now.cells(), was.cells());
    std::array::from_fn(|column| match (column / 2, column % 2) {
      (5, _) => String::from(*name),
      (pair, 0) => now[pair].clone(),
      (pair, _) => was[pair].clone(),
    })
  };
  let rows: Vec<[String; HEADS.len()]> = std::iter::once(HEADS.map(String::from)).chain(ranked.iter().map(row)).collect();
  for line in costs::aligned(&rows) {
    println!("{}", line);
  }
  Ok(0)
}

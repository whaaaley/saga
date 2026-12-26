use lib::local_time::{Day, Moment};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) const DAYS_COMMAND: [&str; 2] = ["status", "--days"];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Measure {
  Step,
  Chapter,
  Commit,
  Saga,
}

impl Measure {
  pub(crate) const ALL: [Measure; 4] = [Measure::Step, Measure::Chapter, Measure::Commit, Measure::Saga];

  pub(crate) fn title(self) -> &'static str {
    match self {
      Measure::Step => "Steps passed",
      Measure::Chapter => "Chapters passed",
      Measure::Commit => "Commits",
      Measure::Saga => "Sagas completed",
    }
  }

  fn one(self) -> &'static str {
    match self {
      Measure::Step => "step",
      Measure::Chapter => "chapter",
      Measure::Commit => "commit",
      Measure::Saga => "saga",
    }
  }

  pub(crate) fn words(self, count: usize) -> String {
    format!("{} {}{}", grouped(count), self.one(), if count == 1 { "" } else { "s" })
  }
}

pub(crate) fn grouped(count: usize) -> String {
  let digits = count.to_string();
  let parts: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|part| std::str::from_utf8(part).unwrap_or_default()).collect();
  parts.join(",")
}

/// One thing done, in the hour of the local day it was done in. A commit keeps its line, which tells its copies.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Done {
  at: (i32, i32),
  measure: Measure,
  commit: Option<String>,
}

pub(crate) fn parsed(text: &str) -> Vec<Done> {
  let done = |line: &str| {
    let (at, what) = line.split_once(' ')?;
    let when = Moment::at(at.parse().ok()?);
    let word = what.split(' ').next()?;
    let measure = Measure::ALL.into_iter().find(|measure| measure.one() == word)?;
    Some(Done {
      at: (when.day.number(), when.hour),
      measure,
      commit: (measure == Measure::Commit).then(|| String::from(line)),
    })
  };
  text.lines().filter_map(done).collect()
}

#[derive(Debug, PartialEq, Default, Clone)]
pub(crate) struct Count {
  pub(crate) total: usize,
  by: BTreeMap<Rc<Path>, usize>,
}

const NAMED_PROJECTS: usize = 4;

impl Count {
  fn add(&mut self, project: &Rc<Path>) {
    self.total += 1;
    *self.by.entry(project.clone()).or_default() += 1;
  }

  /// The projects with the most, and how many more there are with what they did together.
  pub(crate) fn shares(&self) -> Vec<(String, usize)> {
    let mut most: Vec<(&Rc<Path>, usize)> = self.by.iter().map(|(project, count)| (project, *count)).collect();
    most.sort_by_key(|(_, count)| Reverse(*count));
    let rest = most.split_off(most.len().min(NAMED_PROJECTS));
    let name = |project: &Path| project.file_name().unwrap_or(project.as_os_str()).to_string_lossy().into_owned();
    let mut shares: Vec<(String, usize)> = most.into_iter().map(|(project, count)| (name(project), count)).collect();
    if !rest.is_empty() {
      shares.push((format!("{} more", rest.len()), rest.iter().map(|(_, count)| count).sum()));
    }
    shares
  }
}

#[derive(Debug, PartialEq, Default)]
pub(crate) struct Counted {
  pub(crate) total: usize,
  days: HashMap<i32, Count>,
  hours: HashMap<(i32, i32), Count>,
  busiest_day: usize,
  busiest_hour: usize,
}

/// Which quarter of the busiest `count` lies in, from 1 to 4, and 0 for none.
fn shade(count: usize, busiest: usize) -> usize {
  (count * 4).div_ceil(busiest.max(1))
}

impl Counted {
  fn add(&mut self, at: (i32, i32), project: &Rc<Path>) {
    let (day, hour) = (self.days.entry(at.0).or_default(), self.hours.entry(at).or_default());
    day.add(project);
    hour.add(project);
    self.total += 1;
    self.busiest_day = self.busiest_day.max(day.total);
    self.busiest_hour = self.busiest_hour.max(hour.total);
  }

  pub(crate) fn count(&self, day: i32, hour: Option<i32>) -> Option<&Count> {
    match hour {
      Some(hour) => self.hours.get(&(day, hour)),
      None => self.days.get(&day),
    }
  }

  pub(crate) fn shade(&self, day: i32, hour: Option<i32>) -> usize {
    let busiest = if hour.is_some() { self.busiest_hour } else { self.busiest_day };
    self.count(day, hour).map_or(0, |count| shade(count.total, busiest))
  }
}

#[derive(Debug, PartialEq, Default)]
pub(crate) struct Tally([Counted; 4]);

impl Tally {
  pub(crate) fn of(&self, measure: Measure) -> &Counted {
    &self.0[measure as usize]
  }

  pub(crate) fn from(projects: &BTreeMap<PathBuf, Vec<Done>>) -> Tally {
    let mut tally = Tally::default();
    let mut commits: HashSet<&str> = HashSet::new();
    for (project, done) in projects {
      let project: Rc<Path> = Rc::from(project.as_path());
      for one in done {
        if one.commit.as_deref().is_none_or(|commit| commits.insert(commit)) {
          tally.0[one.measure as usize].add(one.at, &project);
        }
      }
    }
    tally
  }
}

/// What each project the window reads has done, and the grid drawn from it.
#[derive(Default)]
pub(crate) struct Days {
  asked: HashMap<PathBuf, u64>,
  done: BTreeMap<PathBuf, Vec<Done>>,
  tally: Rc<Tally>,
  stale: bool,
}

impl Days {
  /// Whether to read `project`: on its first poll, and after it did something new. The number tells a read from a later one.
  pub(crate) fn ask(&mut self, project: &Path, news: bool) -> Option<u64> {
    let asked = self.asked.get(project).copied();
    if asked.is_some() && !news {
      return None;
    }
    let next = asked.unwrap_or_default() + 1;
    self.asked.insert(project.to_path_buf(), next);
    Some(next)
  }

  pub(crate) fn landed(&mut self, project: PathBuf, asked: u64, done: Vec<Done>) -> bool {
    let newest = self.asked.get(&project) == Some(&asked);
    if newest {
      self.stale |= self.done.get(&project) != Some(&done);
      self.done.insert(project, done);
    }
    newest
  }

  pub(crate) fn keep(&mut self, open: &[PathBuf]) {
    self.asked.retain(|project, _| open.contains(project));
    let before = self.done.len();
    self.done.retain(|project, _| open.contains(project));
    self.stale |= self.done.len() != before;
  }

  pub(crate) fn tally(&mut self) -> Rc<Tally> {
    if std::mem::take(&mut self.stale) {
      self.tally = Rc::new(Tally::from(&self.done));
    }
    self.tally.clone()
  }
}

/// A square: a day, or an hour of it.
pub(crate) type Spot = (i32, Option<i32>);

/// What the grid shows: a year of days, or the hours of the week that begins on the Sunday with this number.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) struct Shown {
  pub(crate) measure: Measure,
  pub(crate) week: Option<i32>,
  pub(crate) pointed: Option<Spot>,
}

impl Default for Shown {
  fn default() -> Shown {
    Shown {
      measure: Measure::Step,
      week: None,
      pointed: None,
    }
  }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Press {
  Measure(Measure),
  Year,
  Week(i32),
  Hour(i32, i32),
  Point(Option<Spot>),
}

impl Shown {
  pub(crate) fn after(self, press: Press) -> Shown {
    match press {
      Press::Measure(measure) => Shown { measure, ..self },
      Press::Year => Shown { week: None, ..self },
      Press::Week(day) => Shown {
        week: Some(Day::numbered(day).week()),
        ..self
      },
      Press::Point(pointed) => Shown { pointed, ..self },
      Press::Hour(..) => Shown { pointed: None, ..self },
    }
  }
}

fn long(day: Day) -> String {
  format!("{} {}", day.month(), day.of_month())
}

pub(crate) fn week_named(sunday: i32) -> String {
  let (first, last) = (Day::numbered(sunday), Day::numbered(sunday + 6));
  let end = if first.month() == last.month() { last.of_month().to_string() } else { long(last) };
  format!("{} to {}", long(first), end)
}

pub(crate) fn place_named(day: i32, hour: Option<i32>) -> String {
  let day = Day::numbered(day);
  let hour = hour.map(|hour| format!(", {:02}:00", hour)).unwrap_or_default();
  format!("{}, {}{}", day.weekday(), long(day), hour)
}

#[cfg(test)]
mod tests {
  use super::*;

  const AT: u64 = 1_766_500_000_000;

  fn projects(printed: &[(&str, &str)]) -> BTreeMap<PathBuf, Vec<Done>> {
    printed.iter().map(|(project, text)| (PathBuf::from(project), parsed(text))).collect()
  }

  #[test]
  fn a_shade_is_a_quarter_of_the_busiest() {
    assert_eq!([0, 1, 25, 26, 50, 51, 75, 76, 100].map(|count| shade(count, 100)), [0, 1, 1, 2, 2, 3, 3, 4, 4]);
    assert_eq!([0, 1, 2, 3].map(|count| shade(count, 3)), [0, 2, 3, 4]);
    assert_eq!(shade(0, 0), 0);
  }

  #[test]
  fn the_copies_of_a_commit_in_two_folders_count_once() {
    let line = format!("{AT} commit a@example.com fix: a\n");
    let other = format!("{line}{AT} commit a@example.com fix: b\n");

    let tally = Tally::from(&projects(&[("/a", &line), ("/b", &other)]));

    assert_eq!(tally.of(Measure::Commit).total, 2);
  }

  #[test]
  fn a_count_names_four_projects_and_sums_the_rest() {
    let printed = |count: usize| format!("{AT} step\n").repeat(count);
    let texts = [("/w/a", 3), ("/w/b", 9), ("/w/c", 1), ("/w/d", 5), ("/w/e", 2), ("/w/f", 4)].map(|(project, count)| (project, printed(count)));
    let listed: Vec<(&str, &str)> = texts.iter().map(|(project, text)| (*project, text.as_str())).collect();
    let tally = Tally::from(&projects(&listed));
    let when = Moment::at(AT);

    let shares = tally.of(Measure::Step).count(when.day.number(), Some(when.hour)).map(Count::shares);

    let named = [("b", 9), ("d", 5), ("f", 4), ("a", 3), ("2 more", 3)];
    assert_eq!(shares, Some(named.map(|(name, count)| (String::from(name), count)).to_vec()));
  }

  #[test]
  fn a_line_that_is_none_of_the_four_is_passed_over() {
    assert_eq!(parsed("step\nx step\n1 stepped\n1\n"), []);
  }

  #[test]
  fn a_week_names_its_second_month_only_when_it_ends_in_one() {
    assert_eq!([20_807, 20_814].map(week_named), ["December 20 to 26", "December 27 to January 2"]);
    assert_eq!([Some(9), None].map(|hour| place_named(20_808, hour)), ["Mon, December 21, 09:00", "Mon, December 21"]);
  }

  #[test]
  fn a_count_over_a_thousand_has_its_commas() {
    assert_eq!([7, 999, 1_000, 11_459, 1_234_567].map(grouped), ["7", "999", "1,000", "11,459", "1,234,567"]);
    assert_eq!([Measure::Saga.words(1), Measure::Step.words(1_383)], ["1 saga", "1,383 steps"]);
  }

  #[test]
  fn a_read_that_lands_after_a_later_one_changes_nothing() {
    let (mut days, project) = (Days::default(), PathBuf::from("/a"));
    let [first, second] = [(); 2].map(|()| days.ask(&project, true).unwrap());
    assert_eq!(days.ask(&project, false), None);

    assert!(days.landed(project.clone(), second, parsed(&format!("{AT} step\n{AT} step\n"))));
    assert!(!days.landed(project.clone(), first, parsed(&format!("{AT} step\n"))));

    assert_eq!(days.tally().of(Measure::Step).total, 2);
    days.keep(&[]);
    assert_eq!(days.tally().of(Measure::Step).total, 0);
    assert_eq!(days.ask(&project, false), Some(1));
  }
}

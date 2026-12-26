use crate::components::scroll::Scroll;
use crate::list_rows::{Estimate, OVERDRAW, changed_range, splice_in_place};
use crate::notices::{Heard, RunKey};
use crate::parse::ChapterLine;
use crate::sound::Ding;
use crate::style::LINE;
use crate::tabs::Row;
use gpui::{ListAlignment, ListOffset, ListState, px, rgb};
use lib::local_time::{Day, Moment};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Kind {
  Step,
  Chapter,
  Complete,
  Rejected,
  Answered,
  Waiting,
  Stuck,
  Skipped,
}

impl Kind {
  pub(crate) fn ding(self) -> Option<Ding> {
    match self {
      Kind::Complete => Some(Ding::Saga),
      Kind::Waiting => Some(Ding::Waiting),
      Kind::Chapter => Some(Ding::Chapter),
      Kind::Step | Kind::Rejected | Kind::Answered => Some(Ding::Step),
      Kind::Stuck | Kind::Skipped => None,
    }
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Said {
  pub(crate) kind: Kind,
  pub(crate) about: Option<Row>,
  pub(crate) text: String,
}

fn first_sentence(text: &str) -> &str {
  let end = [". ", "? ", "! "].iter().filter_map(|stop| text.find(stop)).min().unwrap_or(text.len());
  text[..end].trim_end_matches('.')
}

const NOTHING_FROM: &str = ": nothing from: ";

const FOR_THE_USER: &str = " (approved for the user)";

fn passed(title: &str) -> String {
  match title.strip_suffix(FOR_THE_USER) {
    Some(title) => format!("{}{}", first_sentence(title), FOR_THE_USER),
    None => String::from(first_sentence(title)),
  }
}

fn first_finding(findings: &str) -> &str {
  let first = findings.strip_prefix("1. ").map_or(findings, |rest| rest.split(" 2. ").next().unwrap_or(rest));
  first_sentence(first)
}

pub(crate) fn said(event: &str) -> Option<Said> {
  let line = |kind, about, text: String| Some(Said { kind, about, text });
  let numbered = |rest: &str, after: &str| {
    let (number, text) = rest.split_once(after)?;
    Some((number.parse::<usize>().ok()?, String::from(text)))
  };
  if event == "Saga complete" {
    return line(Kind::Complete, None, String::from(event));
  }
  if let Some(rest) = event.strip_prefix("Step ") {
    if let Some((step, title)) = numbered(rest, " passed: ") {
      return line(Kind::Step, Some(Row::Step(step)), passed(&title));
    }
    if let Some((step, asked)) = numbered(rest, " waits for the user: ") {
      let title = asked.strip_prefix("sign-off: ").unwrap_or(&asked);
      return line(Kind::Waiting, Some(Row::Step(step)), format!("Waits for you: {}", first_sentence(title)));
    }
    if let Some((step, skipped)) = numbered(rest, " skipped: ") {
      let (title, when) = skipped.split_once(NOTHING_FROM)?;
      return line(Kind::Skipped, Some(Row::Step(step)), format!("Skipped: {}{}{}", first_sentence(title), NOTHING_FROM, when));
    }
    let (step, why) = numbered(rest, " is stuck: ")?;
    return line(Kind::Stuck, Some(Row::Step(step)), format!("Stuck: {}", first_sentence(&why)));
  }
  if let Some(rest) = event.strip_prefix("Review rejected on step ") {
    let (step, findings) = numbered(rest, ": ")?;
    return line(Kind::Rejected, Some(Row::Step(step)), format!("Review found something: {}", first_finding(&findings)));
  }
  if let Some(step) = event.strip_prefix("Findings answered on step ") {
    return line(Kind::Answered, Some(Row::Step(step.parse().ok()?)), String::from("Fixed what the review found"));
  }
  if let Some(rest) = event.strip_prefix("Chapter ") {
    let (chapter, label) = numbered(rest, " passed: ")?;
    return line(Kind::Chapter, Some(Row::Chapter(chapter)), label);
  }
  let (milestone, label) = numbered(event.strip_prefix("Milestone ")?, " passed: ")?;
  line(Kind::Chapter, Some(Row::Milestone(milestone)), label)
}

pub(crate) fn step_of(chapters: &[ChapterLine], about: Option<Row>) -> Option<usize> {
  let last_from = |heads: &dyn Fn(&ChapterLine) -> Option<bool>| {
    let start = chapters.iter().position(|line| heads(line) == Some(true))?;
    let after = chapters[start + 1..].iter().position(|line| heads(line).is_some());
    Some(chapters[after.map_or(chapters.len(), |after| start + 1 + after) - 1].number)
  };
  match about {
    Some(Row::Step(number)) => Some(number),
    Some(Row::Chapter(number)) => last_from(&|line| line.group.as_ref().map(|(at, _, _)| *at == number)),
    Some(Row::Milestone(number)) => last_from(&|line| line.milestone.as_ref().map(|(at, _)| *at == number)),
    None => chapters.last().map(|line| line.number),
  }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Entry {
  pub(crate) key: RunKey,
  pub(crate) seq: u64,
  pub(crate) at: u64,
  pub(crate) when: Moment,
  pub(crate) name: String,
  pub(crate) said: Said,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum LogRow {
  Grid,
  Hour { at: (Day, i32), label: String, count: Count },
  Entry(Rc<Entry>),
}

#[derive(Debug, PartialEq, Clone, Copy, Default)]
pub(crate) struct Count {
  chapters: usize,
  steps: usize,
}

impl Count {
  fn add(&mut self, said: &Said) {
    self.chapters += usize::from(matches!(said.about, Some(Row::Chapter(_))));
    self.steps += usize::from(said.kind == Kind::Step);
  }

  pub(crate) fn words(self) -> String {
    let counted = |count: usize, one: &str| format!("{} {}{}", count, one, if count == 1 { "" } else { "s" });
    format!("{}, {}", counted(self.chapters, "chapter"), counted(self.steps, "step"))
  }
}

#[derive(Default)]
struct Kept {
  heard: u64,
  entries: Vec<Rc<Entry>>,
}

#[derive(Default)]
pub(crate) struct Log {
  runs: HashMap<RunKey, Kept>,
  stale: bool,
}

pub(crate) fn short_name(name: &str) -> &str {
  name.split(": ").next().unwrap_or(name)
}

impl Log {
  /// Whether it heard anything new.
  pub(crate) fn hear(&mut self, key: &RunKey, name: &str, events: &[Heard]) -> bool {
    let mut news = false;
    let kept = self.runs.entry(key.clone()).or_default();
    for event in events.iter().filter(|event| event.seq > kept.heard) {
      let Some(said) = said(&event.text) else { continue };
      kept.entries.push(Rc::new(Entry {
        key: key.clone(),
        seq: event.seq,
        at: event.at,
        when: Moment::at(event.at),
        name: String::from(short_name(name)),
        said,
      }));
      news = true;
    }
    kept.heard = events.iter().map(|event| event.seq).max().unwrap_or_default().max(kept.heard);
    self.stale |= news;
    news
  }

  pub(crate) fn newest(&self, key: &RunKey) -> Option<u64> {
    self.runs.get(key)?.entries.last().map(|entry| entry.seq)
  }

  pub(crate) fn is_empty(&self) -> bool {
    self.runs.values().all(|kept| kept.entries.is_empty())
  }

  fn rows(&self, today: Day) -> (Vec<LogRow>, Count) {
    let mut entries: Vec<Rc<Entry>> = self.runs.values().flat_map(|kept| kept.entries.iter().cloned()).collect();
    entries.sort_by(|a, b| {
      let place = |entry: &Rc<Entry>| (entry.at, entry.key.run, entry.seq);
      Reverse(place(a)).cmp(&Reverse(place(b)))
    });
    let mut done = Count::default();
    let mut rows = vec![LogRow::Grid];
    for hour in entries.chunk_by(|a, b| (a.when.day, a.when.hour) == (b.when.day, b.when.hour)) {
      let when = hour[0].when;
      let mut count = Count::default();
      for entry in hour {
        count.add(&entry.said);
        if when.day == today {
          done.add(&entry.said);
        }
      }
      let time = format!("{:02}:00", when.hour);
      let label = if when.day == today { time } else { format!("{}, {}", when.day.short(), time) };
      rows.push(LogRow::Hour { at: (when.day, when.hour), label, count });
      rows.extend(hour.iter().cloned().map(LogRow::Entry));
    }
    (rows, done)
  }
}

const ROW_ESTIMATE: f32 = 28.;

pub(crate) struct LogList {
  pub(crate) state: ListState,
  pub(crate) scroll: Scroll,
  pub(crate) rows: Rc<Vec<LogRow>>,
  pub(crate) today: Count,
  day: Option<Day>,
  estimate: Estimate,
}

#[derive(PartialEq)]
enum Spot<'a> {
  Grid,
  Hour((Day, i32)),
  Entry(&'a RunKey, u64),
}

fn spot(row: &LogRow) -> Spot<'_> {
  match row {
    LogRow::Grid => Spot::Grid,
    LogRow::Hour { at, .. } => Spot::Hour(*at),
    LogRow::Entry(entry) => Spot::Entry(&entry.key, entry.seq),
  }
}

fn hour_of(row: &LogRow) -> Option<(i32, i32)> {
  match row {
    LogRow::Hour { at: (day, hour), .. } => Some((day.number(), *hour)),
    LogRow::Grid | LogRow::Entry(_) => None,
  }
}

impl LogList {
  pub(crate) fn new() -> LogList {
    let state = ListState::new(0, ListAlignment::Top, px(OVERDRAW));
    LogList {
      scroll: Scroll::over_list(state.clone(), rgb(LINE)),
      state,
      rows: Rc::new(Vec::new()),
      today: Count::default(),
      day: None,
      estimate: Estimate::new(ROW_ESTIMATE),
    }
  }

  /// Moves the list to the hour, its newest line first under its heading.
  pub(crate) fn go_to(&self, day: i32, hour: i32) {
    if let Some(index) = self.rows.iter().position(|row| hour_of(row) == Some((day, hour))) {
      self.state.scroll_to(ListOffset { item_ix: index, offset_in_item: px(0.) });
    }
  }

  pub(crate) fn hours(&self) -> HashSet<(i32, i32)> {
    self.rows.iter().filter_map(hour_of).collect()
  }

  pub(crate) fn sync(&mut self, log: &mut Log, today: Day) {
    if !std::mem::take(&mut log.stale) && self.day == Some(today) {
      return self.estimate.keep(&self.state, false);
    }
    self.day = Some(today);
    let (rows, count) = log.rows(today);
    self.today = count;
    let top = self.state.logical_scroll_top();
    let at_top = top.item_ix == 0 && top.offset_in_item <= px(0.);
    let (range, count) = changed_range(&self.rows, &rows);
    let place_after = |index: usize| self.rows.get(index).and_then(|was| rows.iter().position(|row| spot(row) == spot(was))).unwrap_or(index);
    splice_in_place(&self.state, range, count, place_after);
    if at_top {
      self.state.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
    }
    self.estimate.keep(&self.state, true);
    self.rows = Rc::new(rows);
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;

  const AT: u64 = 1_766_500_000_000;

  fn labels(log: &Log, today: u64) -> Vec<String> {
    let label = |row: &LogRow| match row {
      LogRow::Hour { label, .. } => Some(label.clone()),
      LogRow::Grid | LogRow::Entry(_) => None,
    };
    log.rows(Moment::at(today).day).0.iter().filter_map(label).collect()
  }

  #[test]
  fn an_hour_names_its_day_once_that_day_is_over() {
    let mut log = Log::default();
    let passed = Heard {
      seq: 1,
      at: AT,
      text: String::from("Step 1 passed: Write it"),
    };
    log.hear(&fixtures::plan_run(7), "Plan", &[passed]);
    let when = Moment::at(AT);
    let hour = format!("{:02}:00", when.hour);

    assert_eq!(labels(&log, AT), [hour.as_str()]);
    assert_eq!(labels(&log, AT + 86_400_000), [format!("{}, {}", when.day.short(), hour)]);
  }

  #[test]
  fn an_hour_the_log_has_no_line_for_leaves_the_list_in_its_place() {
    let (mut log, mut list) = (Log::default(), LogList::new());
    let passed = Heard {
      seq: 1,
      at: AT,
      text: String::from("Step 1 passed: Write it"),
    };
    log.hear(&fixtures::plan_run(7), "Plan", &[passed]);
    let when = Moment::at(AT);
    list.sync(&mut log, when.day);
    let (day, hour) = (when.day.number(), when.hour);

    let tops = [(day, hour), (day - 1, hour)].map(|(day, hour)| {
      list.go_to(day, hour);
      list.state.logical_scroll_top().item_ix
    });

    assert_eq!(tops, [1, 1]);
  }

  #[test]
  fn an_event_the_log_does_not_know_says_nothing() {
    for event in [
      "Saga restarted: two",
      "Step 2 skipped: Write it",
      "Step two passed: Write it",
      "Findings answered on step two",
      "Review rejected on step 2",
      "Chapter 2 began",
    ] {
      assert_eq!(said(event), None, "{event}");
    }
  }

  #[test]
  fn a_step_the_reviewer_approved_for_the_user_says_so_after_its_first_sentence() {
    let texts = ["Show it", "Show it. Then stop"].map(|title| said(&format!("Step 2 passed: {title} (approved for the user)")).map(|said| said.text));

    assert_eq!(texts, [(); 2].map(|()| Some(String::from("Show it (approved for the user)"))));
  }

  #[test]
  fn a_stuck_step_has_a_line_and_no_sound() {
    let stuck = said("Step 2 is stuck: the check failed 7 times").map(|said| (said.kind, said.kind.ding()));

    assert_eq!(stuck, Some((Kind::Stuck, None)));
  }

  #[test]
  fn an_event_about_a_step_the_saga_no_longer_has_leads_to_no_step() {
    assert_eq!(step_of(&[], Some(Row::Chapter(2))), None);
    assert_eq!(step_of(&[], None), None);
  }

  #[test]
  fn a_skipped_step_has_a_line_with_its_reason_and_no_sound() {
    let skipped = said("Step 4 skipped: Run it. Then stop: nothing from: git diff").map(|said| (said.about, said.text, said.kind.ding()));

    assert_eq!(skipped, Some((Some(Row::Step(4)), String::from("Skipped: Run it: nothing from: git diff"), None)));
    assert_eq!(said("Chapter 2 skipped: Benchmarks"), None);
  }
}

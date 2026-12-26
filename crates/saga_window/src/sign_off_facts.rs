use crate::parse::{ChapterLine, Label, Mark, StepLabel};
use lib::counts::counted;
use std::path::PathBuf;

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct ChapterFacts {
  pub(crate) number: usize,
  pub(crate) label: String,
  pub(crate) step: String,
  pub(crate) changed: Option<String>,
  pub(crate) reviews: Option<String>,
  pub(crate) screenshot: Option<PathBuf>,
  pub(crate) design: Option<PathBuf>,
  pub(crate) on_accept: String,
}

pub(crate) fn chapter_of(chapters: &[ChapterLine], held: usize) -> Option<(usize, String)> {
  let upto = chapters.iter().take_while(|line| line.number <= held);
  let started = upto.filter_map(|line| line.group.as_ref()).last();
  started.map(|(number, label, _)| (*number, label.clone()))
}

pub(crate) fn shortstat(line: &str) -> Option<(usize, usize, usize)> {
  let mut read = (0, 0, 0);
  let mut found = false;
  for part in line.split(',') {
    let mut words = part.split_whitespace();
    let (Some(count), Some(kind)) = (words.next(), words.next()) else { continue };
    let Ok(count) = count.parse::<usize>() else { continue };
    found = true;
    match kind {
      "file" | "files" => read.0 = count,
      kind if kind.starts_with("insertion") => read.1 = count,
      _ => read.2 = count,
    }
  }
  found.then_some(read)
}

pub(crate) fn changed(tracked: Option<(usize, usize, usize)>, untracked: &[usize]) -> Option<String> {
  if tracked.is_none() && untracked.is_empty() {
    return None;
  }
  let (files, added, removed) = tracked.unwrap_or_default();
  let new_lines: usize = untracked.iter().sum();
  Some(format!("{}, +{} -{}", counted(files + untracked.len(), "file", "files"), added + new_lines, removed))
}

fn chapter_steps(chapters: &[ChapterLine], group: usize) -> &[ChapterLine] {
  let starts = |line: &ChapterLine| line.group.as_ref().is_some_and(|(number, _, _)| *number == group);
  let Some(start) = chapters.iter().position(starts) else { return &[] };
  let rest = &chapters[start + 1..];
  let end = rest.iter().position(|line| line.group.is_some()).map_or(chapters.len(), |at| start + 1 + at);
  &chapters[start..end]
}

pub(crate) fn reviews(chapters: &[ChapterLine], group: usize) -> Option<String> {
  let passed: Vec<&ChapterLine> = chapter_steps(chapters, group).iter().filter(|line| line.label == Label::Passed && line.mark == Some(Mark::Review)).collect();
  if passed.is_empty() {
    return None;
  }
  let resolved = passed.iter().flat_map(|line| &line.steps).filter(|step| step.label == StepLabel::Answered).count();
  Some(format!("{} passed, {} resolved", passed.len(), counted(resolved, "finding", "findings")))
}

pub(crate) fn newest(files: &[(String, u64)], since: u64) -> Option<String> {
  let written = files.iter().filter(|(_, at)| *at >= since);
  written.max_by_key(|(_, at)| *at).map(|(name, _)| name.clone())
}

pub(crate) fn on_accept(chapters: &[ChapterLine], held: usize) -> String {
  let next = chapters.iter().find(|line| line.number == held + 1);
  next.map_or_else(|| String::from("the saga is complete"), |line| line.title.clone())
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::parse::Step;

  fn step(number: usize, label: Label, mark: Mark, group: Option<usize>, fixed: usize) -> ChapterLine {
    let finding = |index: usize| Step {
      label: StepLabel::Answered,
      title: format!("{}. finding", index),
    };
    ChapterLine {
      label,
      number,
      title: format!("step {}", number),
      group: group.map(|group| (group, format!("chapter {}", group), Label::Active)),
      needs: Vec::new(),
      began: None,
      rounds: 1,
      steps: (1..=fixed).map(finding).collect(),
      mark: Some(mark),
      running: false,
      runs: Vec::new(),
      milestone: None,
    }
  }

  fn chapters() -> Vec<ChapterLine> {
    vec![
      step(1, Label::Passed, Mark::Review, Some(1), 2),
      step(2, Label::Passed, Mark::Review, None, 1),
      step(3, Label::Passed, Mark::Check, None, 0),
      step(4, Label::Waiting, Mark::User, None, 0),
      step(5, Label::Locked, Mark::Review, Some(2), 0),
      step(6, Label::Locked, Mark::User, None, 0),
    ]
  }

  #[test]
  fn a_waiting_step_belongs_to_the_last_chapter_starting_at_or_before_it() {
    assert_eq!(chapter_of(&chapters(), 4), Some((1, String::from("chapter 1"))));
  }

  #[test]
  fn a_step_before_any_labeled_chapter_has_no_chapter() {
    let mut lines = chapters();
    lines[0].group = None;

    assert_eq!(chapter_of(&lines, 4), None);
  }

  #[test]
  fn a_shortstat_line_reads_as_files_added_and_removed() {
    let read = shortstat(" 3 files changed, 10 insertions(+), 2 deletions(-)");

    assert_eq!(read, Some((3, 10, 2)));
  }

  #[test]
  fn a_shortstat_line_with_no_deletions_reads_as_none_removed() {
    let read = shortstat(" 1 file changed, 4 insertions(+)");

    assert_eq!(read, Some((1, 4, 0)));
  }

  #[test]
  fn an_empty_shortstat_reads_as_no_change() {
    assert_eq!(shortstat(""), None);
  }

  #[test]
  fn the_changed_row_adds_each_untracked_file_to_the_tracked_change() {
    let row = changed(Some((3, 10, 2)), &[5, 7]);

    assert_eq!(row.as_deref(), Some("5 files, +22 -2"));
  }

  #[test]
  fn the_changed_row_counts_untracked_files_alone() {
    let row = changed(None, &[5]);

    assert_eq!(row.as_deref(), Some("1 file, +5 -0"));
  }

  #[test]
  fn the_changed_row_is_left_out_with_no_change_at_all() {
    assert_eq!(changed(None, &[]), None);
  }

  #[test]
  fn the_reviews_row_counts_the_chapter_s_passed_reviews_and_their_resolved_findings() {
    let row = reviews(&chapters(), 1);

    assert_eq!(row.as_deref(), Some("2 passed, 3 findings resolved"));
  }

  #[test]
  fn the_reviews_row_says_one_finding_when_one_was_resolved() {
    let both = [step(1, Label::Passed, Mark::Review, Some(1), 1), step(2, Label::Passed, Mark::Review, None, 0)];

    assert_eq!(reviews(&both[..1], 1).as_deref(), Some("1 passed, 1 finding resolved"));
    assert_eq!(reviews(&both, 1).as_deref(), Some("2 passed, 1 finding resolved"));
    assert_eq!(reviews(&[step(1, Label::Passed, Mark::Review, Some(1), 0)], 1).as_deref(), Some("1 passed, 0 findings resolved"));
  }

  #[test]
  fn the_reviews_row_is_left_out_for_a_chapter_with_no_passed_review() {
    assert_eq!(reviews(&chapters(), 2), None);
  }

  #[test]
  fn the_newest_file_written_since_the_chapter_began_is_picked() {
    let files = [(String::from("old.png"), 100), (String::from("a.png"), 200), (String::from("b.png"), 300), (String::from("c.png"), 250)];

    assert_eq!(newest(&files, 150).as_deref(), Some("b.png"));
  }

  #[test]
  fn no_file_is_picked_when_none_was_written_since_the_chapter_began() {
    let files = [(String::from("old.png"), 100)];

    assert_eq!(newest(&files, 150), None);
  }

  #[test]
  fn on_accept_names_the_title_of_the_step_after_the_held_one() {
    assert_eq!(on_accept(&chapters(), 4), "step 5");
  }

  #[test]
  fn on_accept_after_the_last_step_says_the_saga_is_complete() {
    assert_eq!(on_accept(&chapters(), 6), "the saga is complete");
  }
}

use crate::style::{GREEN, RED};

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
  Prose(Vec<String>),
  Diff(Vec<Row>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
  Hunk(String),
  Line(Kind, String, Option<Vec<super::highlight::Span>>),
  NoNewline(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
  Added,
  Removed,
  Context,
}

const TINT_ALPHA: u32 = 0x14;

pub fn split(lines: &[String], project: &std::path::Path) -> Vec<Piece> {
  let mut pieces = Vec::new();
  let mut prose: Vec<String> = Vec::new();
  let mut at = 0;
  let highlighted = super::highlight::log_spans(lines, project);
  while at < lines.len() {
    let start = headers_end(lines, at).unwrap_or(at);
    match hunks(lines, start, &highlighted) {
      Some((rows, end)) => {
        if !prose.is_empty() {
          pieces.push(Piece::Prose(std::mem::take(&mut prose)));
        }
        pieces.push(Piece::Diff(rows));
        at = end;
      }
      None => {
        prose.push(lines[at].clone());
        at += 1;
      }
    }
  }
  if !prose.is_empty() {
    pieces.push(Piece::Prose(prose));
  }
  pieces
}

fn headers_end(lines: &[String], at: usize) -> Option<usize> {
  let line = &lines[at];
  if line.starts_with("diff --git ") {
    let mut end = at + 1;
    while lines.get(end).is_some_and(|line| metadata(line)) {
      end += 1;
    }
    return Some(end);
  }
  let follows = lines.get(at + 1).is_some_and(|next| next.starts_with("+++ "));
  (line.starts_with("--- ") && follows).then_some(at + 2)
}

fn metadata(line: &str) -> bool {
  const PREFIXES: [&str; 14] = [
    "index ",
    "old mode ",
    "new mode ",
    "deleted file mode ",
    "new file mode ",
    "similarity index ",
    "dissimilarity index ",
    "rename from ",
    "rename to ",
    "copy from ",
    "copy to ",
    "Binary files ",
    "--- ",
    "+++ ",
  ];
  PREFIXES.iter().any(|prefix| line.starts_with(prefix))
}

pub fn header(line: &str) -> Option<(usize, usize)> {
  let rest = line.strip_prefix("@@ -")?;
  let (ranges, _) = rest.split_once(" @@")?;
  let (old, new) = ranges.split_once(" +")?;
  Some((count(old)?, count(new)?))
}

fn count(range: &str) -> Option<usize> {
  match range.split_once(',') {
    Some((start, count)) => {
      start.parse::<usize>().ok()?;
      count.parse().ok()
    }
    None => range.parse::<usize>().ok().map(|_| 1),
  }
}

fn hunks(lines: &[String], at: usize, highlighted: &[Option<Vec<super::highlight::Span>>]) -> Option<(Vec<Row>, usize)> {
  let mut rows = Vec::new();
  let mut at = at;
  while let Some((mut old, mut new)) = lines.get(at).and_then(|line| header(line)) {
    rows.push(Row::Hunk(lines[at].clone()));
    at += 1;
    while let Some(line) = lines.get(at) {
      let (sign, text) = line.split_at(line.chars().next().map_or(0, char::len_utf8));
      let kind = match sign {
        "\\" => {
          rows.push(Row::NoNewline(line.clone()));
          at += 1;
          continue;
        }
        _ if old == 0 && new == 0 => break,
        " " if old > 0 && new > 0 => Kind::Context,
        "-" if old > 0 => Kind::Removed,
        "+" if new > 0 => Kind::Added,
        _ => break,
      };
      if kind != Kind::Added {
        old -= 1;
      }
      if kind != Kind::Removed {
        new -= 1;
      }
      rows.push(Row::Line(kind, String::from(text), highlighted[at].clone()));
      at += 1;
    }
  }
  (!rows.is_empty()).then_some((rows, at))
}

pub fn color(kind: Kind) -> u32 {
  match kind {
    Kind::Added => GREEN,
    Kind::Removed => RED,
    Kind::Context => 0,
  }
}

pub fn tint(kind: Kind) -> Option<u32> {
  match kind {
    Kind::Context => None,
    _ => Some(color(kind) << 8 | TINT_ALPHA),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn lines(text: &str) -> Vec<String> {
    text.lines().map(String::from).collect()
  }

  fn prose(text: &str) -> Piece {
    Piece::Prose(lines(text))
  }

  fn plain(pieces: Vec<Piece>) -> Vec<Piece> {
    let unhighlighted = |row: Row| match row {
      Row::Line(kind, text, _) => Row::Line(kind, text, None),
      row => row,
    };
    pieces
      .into_iter()
      .map(|piece| match piece {
        Piece::Diff(rows) => Piece::Diff(rows.into_iter().map(unhighlighted).collect()),
        piece => piece,
      })
      .collect()
  }

  fn added(text: &str) -> Row {
    Row::Line(Kind::Added, String::from(text), None)
  }

  fn removed(text: &str) -> Row {
    Row::Line(Kind::Removed, String::from(text), None)
  }

  fn context(text: &str) -> Row {
    Row::Line(Kind::Context, String::from(text), None)
  }

  fn hunk(text: &str) -> Row {
    Row::Hunk(String::from(text))
  }

  #[test]
  fn a_git_diff_drops_its_file_headers_and_keeps_its_hunks() {
    let text = "Edit src/a.rs\ndiff --git a/src/a.rs b/src/a.rs\nindex 1234567..89abcde 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@ fn main\n keep\n-old\n+new\nDone.";

    let pieces = plain(split(&lines(text), std::path::Path::new("")));

    assert_eq!(
      pieces,
      vec![prose("Edit src/a.rs"), Piece::Diff(vec![hunk("@@ -1,2 +1,2 @@ fn main"), context("keep"), removed("old"), added("new")]), prose("Done.")]
    );
  }

  #[test]
  fn prose_after_a_git_diff_line_stays_prose_before_a_later_hunk() {
    let text = "diff --git a/src/a.rs b/src/a.rs\nImportant explanation\n@@ -1 +1 @@\n-old\n+new";

    let pieces = plain(split(&lines(text), std::path::Path::new("")));

    assert_eq!(
      pieces,
      vec![
        Piece::Prose(vec![String::from("diff --git a/src/a.rs b/src/a.rs"), String::from("Important explanation")]),
        Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("old"), added("new")])
      ]
    );
  }

  #[test]
  fn a_plain_diff_u_header_with_timestamps_starts_a_diff() {
    let text = "--- src/a.rs\t2026-12-08 09:00\n+++ src/a.rs\t2026-12-08 10:00\n@@ -1 +1 @@\n-a != b\n+a == b";

    let pieces = plain(split(&lines(text), std::path::Path::new("")));

    assert_eq!(pieces, vec![Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("a != b"), added("a == b")])]);
  }

  #[test]
  fn a_bare_hunk_under_an_edit_line_is_a_diff() {
    let text = "Edit src/a.rs\n@@ -3,1 +3,2 @@\n x\n+y";

    let pieces = plain(split(&lines(text), std::path::Path::new("")));

    assert_eq!(pieces, vec![prose("Edit src/a.rs"), Piece::Diff(vec![hunk("@@ -3,1 +3,2 @@"), context("x"), added("y")])]);
  }

  #[test]
  fn a_counted_hunk_ends_after_its_count_and_the_rest_is_prose() {
    let text = "@@ -1,1 +1,1 @@\n-a\n+b\n- not part of it\nprose";

    let pieces = plain(split(&lines(text), std::path::Path::new("")));

    assert_eq!(pieces, vec![Piece::Diff(vec![hunk("@@ -1,1 +1,1 @@"), removed("a"), added("b")]), prose("- not part of it\nprose")]);
  }

  #[test]
  fn a_no_newline_line_after_the_count_still_belongs_to_the_hunk() {
    let text = "@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\nafter";

    let pieces = plain(split(&lines(text), std::path::Path::new("")));

    assert_eq!(
      pieces,
      vec![Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("a"), added("b"), Row::NoNewline(String::from("\\ No newline at end of file"))]), prose("after")]
    );
  }

  #[test]
  fn two_hunks_run_in_one_block() {
    let text = "@@ -1 +1 @@\n-a\n+b\n@@ -9 +9 @@\n-c\n+d";

    let pieces = plain(split(&lines(text), std::path::Path::new("")));

    assert_eq!(pieces, vec![Piece::Diff(vec![hunk("@@ -1 +1 @@"), removed("a"), added("b"), hunk("@@ -9 +9 @@"), removed("c"), added("d")])]);
  }

  #[test]
  fn a_hunk_header_that_does_not_parse_leaves_the_lines_as_prose() {
    let text = "@@ not a hunk @@\n-a\n+b";

    assert_eq!(split(&lines(text), std::path::Path::new("")), vec![prose(text)]);
  }

  #[test]
  fn signed_lines_before_any_hunk_header_stay_prose() {
    let text = "- a bullet\n+ a plus\n--- a rule";

    assert_eq!(split(&lines(text), std::path::Path::new("")), vec![prose(text)]);
  }

  #[test]
  fn added_and_removed_lines_take_their_colors_on_an_eight_percent_tint() {
    let parts = |kind: Kind| tint(kind).map(|tint| (tint >> 8, ((tint & 0xFF) as f32 / 2.55).round()));

    assert_eq!((color(Kind::Added), parts(Kind::Added)), (GREEN, Some((GREEN, 8.))));
    assert_eq!((color(Kind::Removed), parts(Kind::Removed)), (RED, Some((RED, 8.))));
    assert_eq!(tint(Kind::Context), None);
  }
}

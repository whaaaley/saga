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

pub const ADDED: u32 = 0x3dd68c;
pub const REMOVED: u32 = 0xf2555a;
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
    Kind::Added => ADDED,
    Kind::Removed => REMOVED,
    Kind::Context => 0,
  }
}

pub fn tint(kind: Kind) -> Option<u32> {
  match kind {
    Kind::Context => None,
    _ => Some(color(kind) << 8 | TINT_ALPHA),
  }
}

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const PRESS_LOG: &str = "presses.log";

#[derive(Clone, Debug, PartialEq)]
pub struct Press {
  pub millis: u128,
  pub tool: String,
  pub id: String,
  pub kind: String,
  pub title: String,
  pub answer: String,
  pub outcome: String,
}

impl Press {
  pub fn new(millis: u128, [tool, id, kind, title, answer, outcome]: [&str; 6]) -> Press {
    let owned = |field: &str| field.chars().map(|character| if matches!(character, '\t' | '\r' | '\n') { ' ' } else { character }).collect();
    Press {
      millis,
      tool: owned(tool),
      id: owned(id),
      kind: owned(kind),
      title: owned(title),
      answer: owned(answer),
      outcome: owned(outcome),
    }
  }

  pub fn line(&self) -> String {
    let fields = [&self.tool, &self.id, &self.kind, &self.title, &self.answer, &self.outcome];
    format!("{}\t{}\n", self.millis, fields.map(String::as_str).join("\t"))
  }

  pub fn parse(line: &str) -> Option<Press> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [millis, tool, id, kind, title, answer, outcome] = fields.as_slice() else { return None };
    Some(Press::new(millis.parse().unwrap_or_default(), [tool, id, kind, title, answer, outcome]))
  }

  pub fn acted(&self) -> bool {
    self.outcome == "acted"
  }
}

pub struct EventLog {
  path: PathBuf,
}

impl EventLog {
  pub fn in_folder(folder: &Path) -> EventLog {
    EventLog { path: folder.join(PRESS_LOG) }
  }

  pub fn append(&self, press: &Press) -> std::io::Result<()> {
    if let Some(folder) = self.path.parent() {
      fs::create_dir_all(folder)?;
    }
    fs::OpenOptions::new().create(true).append(true).open(&self.path)?.write_all(press.line().as_bytes())
  }

  pub fn end(&self) -> u64 {
    fs::metadata(&self.path).map_or(0, |metadata| metadata.len())
  }

  pub fn read_from(&self, cursor: &mut u64) -> Vec<Result<Press, String>> {
    let mut bytes = Vec::new();
    let read = fs::File::open(&self.path).and_then(|mut file| file.seek(SeekFrom::Start(*cursor)).and_then(|_| file.read_to_end(&mut bytes)));
    if read.is_err() {
      return Vec::new();
    }
    let mut records = Vec::new();
    let mut start = 0;
    while let Some(offset) = bytes[start..].iter().position(|&byte| byte == b'\n') {
      let line = String::from_utf8_lossy(&bytes[start..start + offset]).into_owned();
      start += offset + 1;
      *cursor += u64::try_from(offset + 1).unwrap_or(u64::MAX);
      records.push(Press::parse(&line).ok_or(line));
    }
    records
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("saga-stream-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    folder
  }

  #[test]
  fn a_press_written_reads_back_the_same() {
    let press = Press::new(5, ["saga", "ab12", "sign-off", "a\tb\nc", "accept", "acted"]);

    assert_eq!(press.line(), "5\tsaga\tab12\tsign-off\ta b c\taccept\tacted\n");
    assert_eq!(Press::parse(press.line().trim_end_matches('\n')), Some(press));
  }

  #[test]
  fn a_line_without_seven_fields_is_no_press() {
    assert_eq!(Press::parse("1\tsaga\tbroken"), None);
  }

  #[test]
  fn only_an_acted_press_acted() {
    assert!(Press::new(1, ["saga", "a", "k", "t", "accept", "acted"]).acted());
    assert!(!Press::new(1, ["saga", "a", "k", "t", "accept", "stale"]).acted());
  }

  #[test]
  fn a_log_reads_each_complete_line_past_its_cursor() {
    let folder = folder("read");
    let log = EventLog::in_folder(&folder);
    let first = Press::new(1, ["saga", "a", "sign-off", "t", "accept", "acted"]);
    log.append(&first).unwrap();
    let mut cursor = 0;
    assert_eq!(log.read_from(&mut cursor), [Ok(first.clone())]);
    assert_eq!(cursor, log.end());
    fs::OpenOptions::new().append(true).open(folder.join(PRESS_LOG)).unwrap().write_all(b"2\tbroken\n3\tsaga\tb").unwrap();

    let records = log.read_from(&mut cursor);

    assert_eq!(records, [Err(String::from("2\tbroken"))]);
    assert_eq!(cursor, u64::try_from(first.line().len() + "2\tbroken\n".len()).unwrap());
    fs::remove_dir_all(&folder).unwrap();
  }

  #[test]
  fn a_missing_log_reads_nothing_and_ends_at_zero() {
    let log = EventLog::in_folder(&folder("missing"));
    let mut cursor = 0;

    assert!(log.read_from(&mut cursor).is_empty());
    assert_eq!(log.end(), 0);
  }

  #[test]
  fn a_log_it_cannot_create_refuses_the_append() {
    let folder = folder("blocked");
    fs::create_dir_all(folder.parent().unwrap()).unwrap();
    fs::write(&folder, "").unwrap();

    assert!(EventLog::in_folder(&folder.join("inner")).append(&Press::new(1, ["s", "a", "k", "t", "accept", "acted"])).is_err());
    fs::remove_file(&folder).unwrap();
  }
}

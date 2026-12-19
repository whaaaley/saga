use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::marker::PhantomData;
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
  pub fn saga(&self) -> Option<&str> {
    if self.tool != "saga" {
      return None;
    }
    if self.kind == "restore" {
      return self.title.strip_prefix("restore ")?.split(' ').next().filter(|name| !name.is_empty());
    }
    self.title.split_once(": ").map(|(name, _)| name).filter(|name| !name.is_empty() && !name.contains(' '))
  }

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

  pub fn acted(&self) -> bool {
    self.outcome == "acted"
  }
}

pub trait Line: Sized {
  fn to_line(&self) -> String;
  fn from_line(line: &str) -> Option<Self>;
}

impl Line for Press {
  fn to_line(&self) -> String {
    let fields = [&self.tool, &self.id, &self.kind, &self.title, &self.answer, &self.outcome];
    format!("{}\t{}\n", self.millis, fields.map(String::as_str).join("\t"))
  }

  fn from_line(line: &str) -> Option<Press> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [millis, tool, id, kind, title, answer, outcome] = fields.as_slice() else { return None };
    Some(Press::new(millis.parse().unwrap_or_default(), [tool, id, kind, title, answer, outcome]))
  }
}

pub struct EventLog<E> {
  path: PathBuf,
  records: PhantomData<E>,
}

impl EventLog<Press> {
  pub fn in_folder(folder: &Path) -> EventLog<Press> {
    EventLog::at(folder.join(PRESS_LOG))
  }
}

impl<E: Line> EventLog<E> {
  pub fn at(path: PathBuf) -> EventLog<E> {
    EventLog { path, records: PhantomData }
  }

  pub fn append(&self, record: &E) -> std::io::Result<()> {
    fs::create_dir_all(self.path.parent().unwrap_or(Path::new(".")))?;
    fs::OpenOptions::new().create(true).append(true).open(&self.path)?.write_all(record.to_line().as_bytes())
  }

  pub fn end(&self) -> u64 {
    fs::metadata(&self.path).map_or(0, |metadata| metadata.len())
  }

  pub fn read_from<'a>(&self, cursor: &'a mut u64) -> impl Iterator<Item = Result<E, String>> + use<'a, E> {
    let mut bytes = Vec::new();
    let read = fs::File::open(&self.path).and_then(|mut file| file.seek(SeekFrom::Start(*cursor)).and_then(|_| file.read_to_end(&mut bytes)));
    if read.is_err() {
      bytes.clear();
    }
    let mut start = 0;
    std::iter::from_fn(move || {
      let offset = bytes[start..].iter().position(|&byte| byte == b'\n')?;
      let line = String::from_utf8_lossy(&bytes[start..start + offset]).into_owned();
      start += offset + 1;
      *cursor += u64::try_from(offset + 1).unwrap_or(u64::MAX);
      Some(E::from_line(&line).ok_or(line))
    })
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

  fn titled(kind: &str, title: &str) -> Press {
    Press::new(1, ["saga", "ab12", kind, title, "accept", "acted"])
  }

  #[test]
  fn a_saga_press_names_its_saga_by_its_title() {
    for kind in ["sign-off", "accept", "drop", "drop-chapter", "begin"] {
      assert_eq!(titled(kind, "work: step 250. Run it").saga(), Some("work"), "{}", kind);
    }
  }

  #[test]
  fn a_restore_press_names_its_saga() {
    assert_eq!(titled("restore", "restore work run 7").saga(), Some("work"));
  }

  #[test]
  fn a_press_naming_no_saga_names_none() {
    assert_eq!(titled("sign-off", "no colon here").saga(), None);
    assert_eq!(Press::new(1, ["other", "p-1", "accept", "work: x", "accept", "acted"]).saga(), None);
  }

  #[test]
  fn a_press_written_reads_back_the_same() {
    let press = Press::new(5, ["saga", "ab12", "sign-off", "a\tb\nc", "accept", "acted"]);

    assert_eq!(press.to_line(), "5\tsaga\tab12\tsign-off\ta b c\taccept\tacted\n");
    assert_eq!(Press::from_line(press.to_line().trim_end_matches('\n')), Some(press));
  }

  #[test]
  fn a_line_without_seven_fields_is_no_press() {
    assert_eq!(Press::from_line("1\tsaga\tbroken"), None);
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
    assert_eq!(log.read_from(&mut cursor).collect::<Vec<_>>(), [Ok(first.clone())]);
    assert_eq!(cursor, log.end());
    fs::OpenOptions::new().append(true).open(folder.join(PRESS_LOG)).unwrap().write_all(b"2\tbroken\n3\tsaga\tb").unwrap();

    let records: Vec<_> = log.read_from(&mut cursor).collect();

    assert_eq!(records, [Err(String::from("2\tbroken"))]);
    assert_eq!(cursor, u64::try_from(first.to_line().len() + "2\tbroken\n".len()).unwrap());
    fs::remove_dir_all(&folder).unwrap();
  }

  #[test]
  fn a_missing_log_reads_nothing_and_ends_at_zero() {
    let log = EventLog::in_folder(&folder("missing"));
    let mut cursor = 0;

    assert!(log.read_from(&mut cursor).next().is_none());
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

  #[test]
  fn two_cursors_each_read_the_same_acted_press() {
    let folder = folder("cursors");
    let log = EventLog::in_folder(&folder);
    let press = Press::new(1, ["saga", "a", "sign-off", "t", "accept", "acted"]);
    log.append(&press).unwrap();
    let (mut first, mut second) = (0, 0);

    let read_first: Vec<_> = log.read_from(&mut first).collect();
    let read_second: Vec<_> = log.read_from(&mut second).collect();

    assert_eq!(read_first, [Ok(press.clone())]);
    assert_eq!(read_second, [Ok(press)]);
    assert_eq!((first, second), (log.end(), log.end()));
    fs::remove_dir_all(&folder).unwrap();
  }

  #[test]
  fn a_partial_last_line_is_read_once_it_completes() {
    let folder = folder("partial");
    let log = EventLog::in_folder(&folder);
    let press = Press::new(3, ["saga", "b", "sign-off", "t", "accept", "acted"]);
    let line = press.to_line();
    let (head, tail) = line.split_at(5);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(PRESS_LOG), head).unwrap();
    let mut cursor = 0;

    assert!(log.read_from(&mut cursor).next().is_none());
    assert_eq!(cursor, 0);
    fs::OpenOptions::new().append(true).open(folder.join(PRESS_LOG)).unwrap().write_all(tail.as_bytes()).unwrap();
    let read: Vec<_> = log.read_from(&mut cursor).collect();

    assert_eq!(read, [Ok(press)]);
    assert_eq!(cursor, log.end());
    fs::remove_dir_all(&folder).unwrap();
  }
}

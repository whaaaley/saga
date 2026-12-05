use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

// One decided record any tool wrote for a project: the project, the tool, the request id, its answer and the window
// code it got.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Decided {
  pub(crate) project: PathBuf,
  pub(crate) tool: String,
  pub(crate) id: String,
  pub(crate) answer: String,
  pub(crate) window: String,
}

// What the window knows about decided records: each one already judged or there before it watched, and the codes it
// issued.
#[derive(Default)]
pub(crate) struct Detection {
  seen: HashSet<(PathBuf, String, String)>,
  // Each code given to one press, with the tool and request id it was given for, so a code copied into another
  // record never vouches for it.
  issued: HashMap<String, (String, String)>,
}

impl Detection {
  // Notes records already there when a project is first watched, so only those written after are judged.
  pub(crate) fn baseline(&mut self, records: &[Decided]) {
    self.seen.extend(records.iter().map(|record| (record.project.clone(), record.tool.clone(), record.id.clone())));
  }

  // A fresh code of 32 random hex digits for one press of `tool`'s request `id`, kept only here.
  pub(crate) fn issue(&mut self, tool: &str, id: &str) -> String {
    let mut bytes = [0u8; 16];
    if let Ok(mut random) = fs::File::open("/dev/urandom") {
      let _ = random.read_exact(&mut bytes);
    }
    let code: String = bytes.iter().map(|byte| format!("{:02x}", byte)).collect();
    self.issued.insert(code.clone(), (String::from(tool), String::from(id)));
    code
  }

  // Each record new since its baseline whose code the window never issued, once; a record judged once keeps its verdict
  // when a recovery rewrites it.
  pub(crate) fn review(&mut self, records: &[Decided]) -> Vec<Decided> {
    let mut found = Vec::new();
    for record in records {
      let name = (record.project.clone(), record.tool.clone(), record.id.clone());
      if !self.seen.insert(name) {
        continue;
      }
      let pressed = (record.tool.clone(), record.id.clone());
      if self.issued.get(&record.window) == Some(&pressed) {
        self.issued.remove(&record.window);
      } else {
        found.push(record.clone());
      }
    }
    found
  }
}

// One desktop notification through notify-send, waited on apart from the window, and nothing where it is missing.
pub(crate) fn notify(text: &str) {
  let text = text.to_string();
  std::thread::spawn(move || {
    let _ = std::process::Command::new("notify-send").args(["saga", &text]).stdin(std::process::Stdio::null()).status();
  });
}

// Every decided record each tool keeps for a project under the state home, as `<tool>/<project>/decided/<id>.toml`.
pub(crate) fn read_decided(state_home: &Path, project: &Path) -> Vec<Decided> {
  let relative = project.strip_prefix("/").unwrap_or(project);
  let Ok(tools) = fs::read_dir(state_home) else { return Vec::new() };
  let mut found = Vec::new();
  for tool in tools.flatten() {
    let tool_name = tool.file_name().to_string_lossy().into_owned();
    let Ok(records) = fs::read_dir(tool.path().join(relative).join("decided")) else { continue };
    for record in records.flatten() {
      // The id is the file's name, which the tool chose, never a field the file's text could set.
      let path = record.path();
      let Some(id) = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()) else { continue };
      let Ok(text) = fs::read_to_string(&path) else { continue };
      let Ok(table) = text.parse::<toml::Table>() else { continue };
      let field = |name: &str| table.get(name).and_then(|value| value.as_str()).unwrap_or_default().to_string();
      let answer = match table.get("accepted").and_then(|value| value.as_bool()) {
        Some(true) => String::from("accept"),
        Some(false) => String::from("reject"),
        None => field("answer"),
      };
      found.push(Decided {
        project: project.to_path_buf(),
        tool: tool_name.clone(),
        id,
        answer,
        window: field("window"),
      });
    }
  }
  found
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  fn record(tool: &str, id: &str, window: &str) -> Decided {
    in_project("/work/demo", tool, id, window)
  }

  fn in_project(project: &str, tool: &str, id: &str, window: &str) -> Decided {
    Decided {
      project: PathBuf::from(project),
      tool: String::from(tool),
      id: String::from(id),
      answer: String::from("accept"),
      window: String::from(window),
    }
  }

  fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("saga-detection-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    folder
  }

  #[test]
  fn issued_codes_are_fresh_hex() {
    let mut detection = Detection::default();

    let (first, second) = (detection.issue("saga", "aa"), detection.issue("saga", "aa"));

    assert_eq!(first.len(), 32);
    assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()), "{}", first);
    assert_ne!(first, second);
  }

  #[test]
  fn a_record_with_a_code_never_issued_is_reported() {
    let mut detection = Detection::default();
    detection.baseline(&[]);

    let found = detection.review(&[record("parity", "aa", "beef")]);

    assert_eq!(found, vec![record("parity", "aa", "beef")]);
  }

  #[test]
  fn a_record_with_an_issued_code_is_not_reported() {
    let mut detection = Detection::default();
    detection.baseline(&[]);
    let code = detection.issue("saga", "aa");

    let found = detection.review(&[record("saga", "aa", &code)]);

    assert!(found.is_empty(), "{:?}", found);
  }

  #[test]
  fn an_issued_code_copied_into_another_requests_record_is_reported() {
    let mut detection = Detection::default();
    detection.baseline(&[]);
    let code = detection.issue("saga", "aa");

    let found = detection.review(&[record("saga", "aa", &code), record("saga", "bb", &code)]);

    assert_eq!(found, vec![record("saga", "bb", &code)]);
  }

  #[test]
  fn a_record_there_before_the_window_watched_is_not_reported() {
    let mut detection = Detection::default();
    detection.baseline(&[record("saga", "aa", "")]);

    let found = detection.review(&[record("saga", "aa", "")]);

    assert!(found.is_empty(), "{:?}", found);
  }

  #[test]
  fn a_record_rewritten_by_a_recovery_keeps_the_verdict_its_id_first_got() {
    let mut detection = Detection::default();
    detection.baseline(&[]);
    let code = detection.issue("saga", "aa");
    detection.review(&[record("saga", "aa", &code)]);

    let found = detection.review(&[record("saga", "aa", "")]);

    assert!(found.is_empty(), "{:?}", found);
  }

  #[test]
  fn an_unknown_record_is_reported_once() {
    let mut detection = Detection::default();
    detection.baseline(&[]);

    let first = detection.review(&[record("saga", "aa", "")]);
    let second = detection.review(&[record("saga", "aa", "")]);

    assert_eq!(first, vec![record("saga", "aa", "")]);
    assert!(second.is_empty(), "{:?}", second);
  }

  #[test]
  fn a_project_watched_later_adds_its_records_to_the_baseline() {
    let mut detection = Detection::default();
    detection.baseline(&[]);
    detection.baseline(&[record("parity", "bb", "")]);

    let found = detection.review(&[record("parity", "bb", ""), record("parity", "cc", "")]);

    assert_eq!(found, vec![record("parity", "cc", "")]);
  }

  #[test]
  fn a_record_in_another_project_with_a_baselined_id_is_reported() {
    let mut detection = Detection::default();
    detection.baseline(&[in_project("/work/a", "saga", "aa", "")]);

    let found = detection.review(&[in_project("/work/b", "saga", "aa", "")]);

    assert_eq!(found, vec![in_project("/work/b", "saga", "aa", "")]);
  }

  #[test]
  fn every_tools_decided_folder_is_read() {
    let home = folder("read");
    let project = Path::new("/work/demo");
    let saga = home.join("saga/work/demo/decided");
    let parity = home.join("parity/work/demo/decided");
    fs::create_dir_all(&saga).unwrap();
    fs::create_dir_all(&parity).unwrap();
    fs::write(saga.join("aa.toml"), "# seal = 00\nid = \"zz\"\nanswer = \"accept\"\nwindow = \"beef\"\n").unwrap();
    fs::write(parity.join("bb.toml"), "id = \"bb\"\naccepted = false\nwindow = \"\"\n").unwrap();

    let mut found = read_decided(&home, project);
    found.sort_by(|a, b| a.id.cmp(&b.id));

    let rejected = Decided {
      project: PathBuf::from("/work/demo"),
      tool: String::from("parity"),
      id: String::from("bb"),
      answer: String::from("reject"),
      window: String::new(),
    };
    assert_eq!(found, vec![record("saga", "aa", "beef"), rejected]);
  }
}

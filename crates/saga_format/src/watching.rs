use std::path::{Path, PathBuf};

pub const WINDOWS_SOCKET: &str = "saga-window-windows.sock";

#[derive(Debug, PartialEq, Clone)]
pub enum Ask {
  Watch(PathBuf),
  Done(PathBuf),
  Taken,
}

#[derive(Debug, PartialEq, Clone)]
pub enum Event {
  Ready,
  Joined,
  Changed { folder: PathBuf, name: String },
  Lost,
  Sent(PathBuf),
  All,
  Preview { project: PathBuf, saga: String },
}

fn escaped(text: &str) -> String {
  text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

fn unescaped(text: &str) -> Option<String> {
  let mut found = String::new();
  let mut characters = text.chars();
  while let Some(character) = characters.next() {
    let plain = match character {
      '\\' => match characters.next()? {
        '\\' => '\\',
        't' => '\t',
        'n' => '\n',
        _ => return None,
      },
      other => other,
    };
    found.push(plain);
  }
  Some(found)
}

fn path_of(text: &str) -> Option<PathBuf> {
  unescaped(text).filter(|path| path.starts_with('/')).map(PathBuf::from)
}

pub fn ask_line(ask: &Ask) -> Option<String> {
  let (word, folder) = match ask {
    Ask::Watch(folder) => ("watch", folder),
    Ask::Done(folder) => ("done", folder),
    Ask::Taken => return Some(String::from("taken")),
  };
  folder.to_str().filter(|folder| folder.starts_with('/')).map(|folder| format!("{} {}", word, escaped(folder)))
}

pub fn ask_of(line: &str) -> Option<Ask> {
  if line == "taken" {
    return Some(Ask::Taken);
  }
  match line.split_once(' ')? {
    ("watch", folder) => path_of(folder).map(Ask::Watch),
    ("done", folder) => path_of(folder).map(Ask::Done),
    _ => None,
  }
}

pub fn event_line(event: &Event) -> Option<String> {
  let written = |path: &Path| path.to_str().map(escaped);
  match event {
    Event::Ready => Some(String::from("ready")),
    Event::Joined => Some(String::from("joined")),
    Event::Lost => Some(String::from("lost")),
    Event::All => Some(String::from("all")),
    Event::Changed { folder, name } => Some(format!("changed {}\t{}", written(folder)?, escaped(name))),
    Event::Sent(project) => Some(format!("sent {}", written(project)?)),
    Event::Preview { project, saga } => Some(format!("preview {}\t{}", written(project)?, escaped(saga))),
  }
}

pub fn event_of(line: &str) -> Option<Event> {
  match line {
    "ready" => return Some(Event::Ready),
    "joined" => return Some(Event::Joined),
    "lost" => return Some(Event::Lost),
    "all" => return Some(Event::All),
    _ => {}
  }
  let (word, rest) = line.split_once(' ')?;
  if word == "sent" {
    return path_of(rest).map(Event::Sent);
  }
  let (path, field) = rest.split_once('\t')?;
  let (path, field) = (path_of(path)?, unescaped(field)?);
  match word {
    "changed" => Some(Event::Changed { folder: path, name: field }),
    "preview" => Some(Event::Preview { project: path, saga: field }),
    _ => None,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn path(text: &str) -> PathBuf {
    PathBuf::from(text)
  }

  #[test]
  fn each_event_is_written_as_its_line_and_read_back() {
    let changed = |folder: &str, name: &str| Event::Changed {
      folder: path(folder),
      name: String::from(name),
    };
    let preview = Event::Preview {
      project: path("/a b"),
      saga: String::from("sagas/one.toml"),
    };
    let lines = [
      (Event::Ready, "ready"),
      (Event::Joined, "joined"),
      (Event::Lost, "lost"),
      (Event::All, "all"),
      (changed("/a b", "c.log"), "changed /a b\tc.log"),
      (changed("/a", ""), "changed /a\t"),
      (changed("/a\tb\\c\nd", "e\tf"), "changed /a\\tb\\\\c\\nd\te\\tf"),
      (Event::Sent(path("/a b")), "sent /a b"),
      (preview, "preview /a b\tsagas/one.toml"),
    ];

    for (event, line) in lines {
      assert_eq!(event_line(&event).as_deref(), Some(line));
      assert_eq!(event_of(line), Some(event));
    }
  }

  #[test]
  fn each_request_is_written_as_its_line_and_read_back() {
    for (ask, line) in [(Ask::Watch(path("/a b")), "watch /a b"), (Ask::Done(path("/a\\n")), "done /a\\\\n"), (Ask::Taken, "taken")] {
      assert_eq!(ask_line(&ask).as_deref(), Some(line));
      assert_eq!(ask_of(line), Some(ask));
    }
  }

  #[test]
  fn a_line_of_neither_kind_is_read_as_nothing() {
    for line in ["", "watch", "watch a", "look /a", "done /a\\x", "watch /a\\"] {
      assert_eq!(ask_of(line), None, "{:?}", line);
    }
    for line in ["", "readyy", "changed /a", "changed a\tb", "sent a", "sent /a\\x", "told /a\tb"] {
      assert_eq!(event_of(line), None, "{:?}", line);
    }
  }

  #[cfg(unix)]
  #[test]
  fn a_path_that_is_not_utf_8_has_no_line() {
    use std::os::unix::ffi::OsStrExt;
    let odd = PathBuf::from(std::ffi::OsStr::from_bytes(b"/a\xff"));

    assert_eq!(event_line(&Event::Sent(odd.clone())), None);
    assert_eq!(event_line(&Event::Changed { folder: odd.clone(), name: String::new() }), None);
    assert_eq!(ask_line(&Ask::Watch(odd)), None);
    assert_eq!(ask_line(&Ask::Watch(PathBuf::from("."))), None);
  }
}

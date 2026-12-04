use crate::*;

pub(crate) fn history_path(name: &str) -> String {
  format!("{}/history/{}.log", STATE_FOLDER, name)
}

// Appends the events a command caused to its saga's history, each stamped with the time it is written; a failure warns
// and changes nothing else, since the history only reports what the state already records.
pub(crate) fn record(name: &str, events: &[String]) {
  use std::io::Write;
  let append = || -> std::io::Result<()> {
    fs::create_dir_all(format!("{}/history", STATE_FOLDER))?;
    let mut file = fs::OpenOptions::new().create(true).append(true).open(history_path(name))?;
    let mut lines = String::new();
    for event in events {
      let millis = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis()).unwrap_or_default();
      lines.push_str(&format!("{} {}\n", millis, event.replace('\n', " ")));
    }
    file.write_all(lines.as_bytes())
  };
  if let Err(error) = append() {
    warn(format!("cannot write {}: {}", history_path(name), error));
  }
}

// The pass of one chapter, followed by the completion it brings when no chapter is left.
pub(crate) fn passed_events(number: usize, goal: &str, after: &State) -> Vec<String> {
  let mut events = vec![format!("Step {} passed: {}", number, goal)];
  if lifecycle(after) == Lifecycle::Complete {
    events.push(String::from("Saga complete"));
  }
  events
}

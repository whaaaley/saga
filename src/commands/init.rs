use crate::*;
use std::io::Write;

// The library `saga init` copies, each folder's files in name order, as this repository holds them.
include!(concat!(env!("OUT_DIR"), "/library.rs"));

const AGENT_REVIEW_PROMPT: &str = "agent review command (the reviewer saga review runs, such as codex exec resume <session-id> -): ";

// Moves an old `reviewer` key to `agent_review`, then asks for the command when none is set, writing the tools config
// only when either changed it.
fn ask_agent_review() -> Result<(), String> {
  let path = "tools.config.json";
  let unreadable = |reason: &str| format!("cannot read {}: {}", path, reason);
  let config = match fs::read_to_string(path) {
    Ok(text) => serde_json::from_str::<serde_json::Value>(&text).map_err(|error| unreadable(&error.to_string()))?,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
    Err(error) => return Err(unreadable(&error.to_string())),
  };
  let serde_json::Value::Object(root) = config else { return Err(unreadable("it is not a JSON object")) };
  let saga = match root.get("saga").cloned() {
    None => serde_json::Map::new(),
    Some(serde_json::Value::Object(saga)) => saga,
    Some(_) => return Err(unreadable("saga is not an object")),
  };
  for key in ["agent_review", "reviewer"] {
    if saga.get(key).is_some_and(|value| !value.is_string()) {
      return Err(unreadable(&format!("saga.{} is not a string", key)));
    }
  }
  if saga.contains_key("reviewer") && saga.contains_key("agent_review") {
    return Err(unreadable("saga.reviewer is now saga.agent_review"));
  }
  let moved = saga.get("reviewer").cloned();
  let saga: serde_json::Map<String, serde_json::Value> = match &moved {
    Some(old) => saga.into_iter().filter(|(key, _)| key != "reviewer").chain([(String::from("agent_review"), old.clone())]).collect(),
    None => saga,
  };
  if moved.is_some() {
    println!("moved saga.reviewer to saga.agent_review in {}", path);
  }
  let with_saga = |saga: serde_json::Map<String, serde_json::Value>| {
    let root: serde_json::Map<String, serde_json::Value> = root.clone().into_iter().filter(|(key, _)| key != "saga").chain([(String::from("saga"), serde_json::Value::Object(saga))]).collect();
    serde_json::Value::Object(root)
  };
  let set = saga.get("agent_review").and_then(|value| value.as_str()).is_some_and(|command| !command.trim().is_empty());
  if set {
    if moved.is_some() {
      return write_config(path, &with_saga(saga));
    }
    println!("kept {}", path);
    return Ok(());
  }
  print!("{}", AGENT_REVIEW_PROMPT);
  std::io::stdout().flush().map_err(|error| error.to_string())?;
  let answer = std::io::stdin().lines().next().transpose().map_err(|error| format!("cannot read the answer: {}", error))?.unwrap_or_default();
  println!();
  let answer = answer.trim();
  if answer.is_empty() {
    if moved.is_some() {
      write_config(path, &with_saga(saga))?;
    }
    println!("hint: add saga.agent_review to {} before saga review", path);
    return Ok(());
  }
  let answered = saga
    .into_iter()
    .filter(|(key, _)| key != "agent_review")
    .chain([(String::from("agent_review"), serde_json::Value::String(answer.to_string()))])
    .collect();
  write_config(path, &with_saga(answered))?;
  println!("wrote {}", path);
  Ok(())
}

fn write_config(path: &str, config: &serde_json::Value) -> Result<(), String> {
  let text = serde_json::to_string_pretty(config).map_err(|error| error.to_string())?;
  fs::write(path, format!("{}\n", text)).map_err(|error| format!("cannot write {}: {}", path, error))
}

pub(crate) fn init() -> Outcome {
  for folder in ["chapters", "sagas"] {
    fs::create_dir_all(folder).map_err(|error| format!("cannot create {}: {}", folder, error))?;
  }
  for (path, text) in LIBRARY {
    if Path::new(path).exists() {
      println!("kept {}", path);
      continue;
    }
    fs::write(path, text).map_err(|error| format!("cannot write {}: {}", path, error))?;
    println!("wrote {}", path);
  }
  ask_agent_review()?;
  print_lines(hint_lines("saga start <name> begins one of the sagas in sagas/", &[]));
  Ok(0)
}

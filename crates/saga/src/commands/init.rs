use crate::Outcome;
use crate::output::print;
use std::fs;
use std::io::Write;
use std::path::Path;

// The library `saga init` copies, each folder's files in name order, as this repository holds them.
include!(concat!(env!("OUT_DIR"), "/library.rs"));

const AGENT_REVIEW_PROMPT: &str = "agent review command (the reviewer saga review runs, such as sh scripts/review --agent codex, which prints its progress for the window): ";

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
  if saga.get("agent_review").is_some_and(|value| !value.is_string()) {
    return Err(unreadable("saga.agent_review is not a string"));
  }
  if saga.contains_key("reviewer") {
    return Err(unreadable("saga.reviewer is now saga.agent_review"));
  }
  let set = saga.get("agent_review").and_then(|value| value.as_str()).is_some_and(|command| !command.trim().is_empty());
  if set {
    println!("kept {}", path);
    return Ok(());
  }
  print!("{}", AGENT_REVIEW_PROMPT);
  std::io::stdout().flush().map_err(|error| error.to_string())?;
  let answer = std::io::stdin().lines().next().transpose().map_err(|error| format!("cannot read the answer: {}", error))?.unwrap_or_default();
  println!();
  let answer = answer.trim();
  if answer.is_empty() {
    println!("hint: add saga.agent_review to {} before saga review", path);
    return Ok(());
  }
  let value = serde_json::Value::String(answer.to_string()).to_string();
  let written = match fs::read_to_string(path) {
    Ok(text) => with_agent_review(&text, &value).ok_or_else(|| unreadable("it is not a JSON object"))?,
    Err(_) => format!("{{\n  \"saga\": {{ \"agent_review\": {} }}\n}}\n", value),
  };
  fs::write(path, written).map_err(|error| format!("cannot write {}: {}", path, error))?;
  println!("wrote {}", path);
  Ok(())
}

// The config text with `saga.agent_review` set to the JSON `value`, every other byte as the user wrote it: an empty
// value replaced where it stands, else the key added at the end of the `saga` object, else a `saga` object added at the
// end of the root.
fn with_agent_review(text: &str, value: &str) -> Option<String> {
  let root = members(text, text.find('{')?)?;
  let Some(saga) = root.members.iter().find(|member| member.key == "saga") else {
    return Some(appended(text, &root, &format!("\"saga\": {{ \"agent_review\": {} }}", value)));
  };
  let inner = members(text, saga.start)?;
  if let Some(found) = inner.members.iter().find(|member| member.key == "agent_review") {
    return Some(format!("{}{}{}", &text[..found.start], value, &text[found.end..]));
  }
  Some(appended(text, &inner, &format!("\"agent_review\": {}", value)))
}

// `member` added as the last member of an object, after a comma on the last member's line, or alone in an empty one.
fn appended(text: &str, object: &Object, member: &str) -> String {
  match object.members.last() {
    Some(last) => {
      let multiline = text[last.end..object.close].contains('\n');
      let line = text[..last.key_start].rsplit('\n').next().unwrap_or_default();
      let indent: String = line.chars().take_while(|character| *character == ' ' || *character == '\t').collect();
      let separator = if multiline { format!(",\n{}", indent) } else { String::from(", ") };
      format!("{}{}{}{}", &text[..last.end], separator, member, &text[last.end..])
    }
    // An empty object keeps whatever space it held, with the member after its opening brace.
    None => format!("{} {}{}", &text[..object.open + 1], member, &text[object.open + 1..]),
  }
}

struct Member {
  key: String,
  key_start: usize,
  start: usize,
  end: usize,
}

struct Object {
  open: usize,
  close: usize,
  members: Vec<Member>,
}

// The members of the object opening at byte `open`, each with its key and its value's span, and the object's closing
// brace; none when the text there is not an object.
fn members(text: &str, open: usize) -> Option<Object> {
  let bytes = text.as_bytes();
  if bytes.get(open) != Some(&b'{') {
    return None;
  }
  let mut at = open + 1;
  let mut found = Vec::new();
  loop {
    at = skip_space(bytes, at);
    match bytes.get(at)? {
      b'}' => {
        return Some(Object { open, close: at, members: found });
      }
      b',' => at += 1,
      b'"' => {
        let key_start = at;
        let key_end = value_end(bytes, at)?;
        let key: String = serde_json::from_str(&text[key_start..key_end]).ok()?;
        at = skip_space(bytes, key_end);
        if bytes.get(at) != Some(&b':') {
          return None;
        }
        let start = skip_space(bytes, at + 1);
        let end = value_end(bytes, start)?;
        found.push(Member { key, key_start, start, end });
        at = end;
      }
      _ => return None,
    }
  }
}

fn skip_space(bytes: &[u8], from: usize) -> usize {
  let mut at = from;
  while bytes.get(at).is_some_and(|byte| byte.is_ascii_whitespace()) {
    at += 1;
  }
  at
}

// The byte after the JSON value starting at `start`: a string to its closing quote, an object or array to its matching
// bracket, any other value to the next comma, bracket or space.
fn value_end(bytes: &[u8], start: usize) -> Option<usize> {
  let mut depth = 0;
  let mut quoted = false;
  let mut at = start;
  while let Some(&byte) = bytes.get(at) {
    at += 1;
    if quoted {
      match byte {
        b'\\' => at += 1,
        b'"' => {
          quoted = false;
          if depth == 0 {
            return Some(at);
          }
        }
        _ => {}
      }
      continue;
    }
    match byte {
      b'"' => quoted = true,
      b'{' | b'[' => depth += 1,
      b'}' | b']' if depth > 0 => {
        depth -= 1;
        if depth == 0 {
          return Some(at);
        }
      }
      b',' | b'}' | b']' if depth == 0 => return Some(at - 1),
      _ if depth == 0 && byte.is_ascii_whitespace() => return Some(at - 1),
      _ => {}
    }
  }
  (depth == 0 && !quoted).then_some(at)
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
  print::print_lines(print::hint_lines("saga start <name> begins one of the sagas in sagas/", &[]));
  Ok(0)
}

use crate::gates::{drop, process, review};
use crate::state::store;
use anyhow::Context;
use serde_json::{Map, Value};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub(crate) const ISSUES_TIMEOUT: Duration = Duration::from_secs(30);

const KEYS: [&str; 7] = ["id", "title", "status", "priority", "labels", "deps", "link"];

pub(crate) fn issues() -> anyhow::Result<i32> {
  let (path, read) = crate::config::load();
  let path = path.as_path();
  let not_a_command = || format!("cannot read {}: saga.issues is not a command", path.display());
  let tools = review::tools_config_of(path, &read)?.unwrap_or_default();
  let Some(setting) = tools.get("issues") else {
    println!("issues off");
    return Ok(0);
  };
  let Some(command) = setting.as_str().filter(|command| !command.trim().is_empty()) else {
    return Err(anyhow::Error::msg(not_a_command()));
  };
  let started = store::started()?;
  if started.is_empty() {
    println!("issues off");
    return Ok(0);
  }
  let pinned = review::pin_config(path, &read, Some(&review::copy_folder()?));
  let mut checked = 0;
  for name in &started {
    let stored = store::read_state(name)?;
    if !Path::new(&stored.saga).exists() {
      let _lock = store::lock()?;
      drop::request_drop(name, &format!("its saga file {} is gone", stored.saga))?;
      continue;
    }
    if stored.config != pinned.fingerprint && !record_at_once(name, &pinned.fingerprint)? {
      return Err(anyhow::Error::msg(review::CONFIG_CHANGED));
    }
    checked += 1;
  }
  if checked == 0 {
    println!("issues off");
    return Ok(0);
  }
  let Some(command) = pinned.issues.filter(|_| !command.is_empty()) else {
    return Err(anyhow::Error::msg("cannot copy saga.issues' scripts into saga's state"));
  };
  let printed = run(&command)?;
  let issues = printed
    .lines()
    .enumerate()
    .filter(|(_, line)| !line.trim().is_empty())
    .map(|(index, line)| issue(line).with_context(|| format!("saga.issues line {} is not an issue", index + 1)))
    .collect::<Result<Vec<_>, _>>()?;
  for issue in issues {
    println!("{}", issue);
  }
  Ok(0)
}

fn run(issues: &str) -> anyhow::Result<String> {
  let mut command = Command::new("sh");
  command.args(["-c", issues]).process_group(0).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
  let mut child = command.spawn().with_context(|| "could not start saga.issues")?;
  let pid = child.id();
  let drain = |stream: Option<Box<dyn Read + Send>>| {
    thread::spawn(move || {
      let mut bytes = Vec::new();
      if let Some(mut stream) = stream {
        let _ = stream.read_to_end(&mut bytes);
      }
      bytes
    })
  };
  let stdout = drain(child.stdout.take().map(|stream| Box::new(stream) as Box<dyn Read + Send>));
  let stderr = drain(child.stderr.take().map(|stream| Box::new(stream) as Box<dyn Read + Send>));
  let (sender, receiver) = mpsc::channel();
  thread::spawn(move || {
    let status = child.wait();
    let out = stdout.join().unwrap_or_default();
    let err = stderr.join().unwrap_or_default();
    let _ = sender.send((status, out, err));
  });
  let Ok((status, out, err)) = receiver.recv_timeout(ISSUES_TIMEOUT) else {
    process::stop_group(pid);
    return Err(anyhow::Error::msg("saga.issues timed out"));
  };
  let status = status.with_context(|| "saga.issues could not be waited on")?;
  let err = String::from_utf8_lossy(&err);
  let out = String::from_utf8(out).map_err(|_| String::from("saga.issues printed text that is not UTF-8")).map_err(anyhow::Error::msg)?;
  if !status.success() {
    let code = status.code().map_or_else(|| String::from("by a signal"), |code| code.to_string());
    return Err(anyhow::anyhow!("saga.issues exited {}: {}", code, err.lines().next().unwrap_or_default()));
  }
  Ok(out)
}

fn issue(line: &str) -> anyhow::Result<String> {
  let value: Value = serde_json::from_str(line).map_err(anyhow::Error::from)?;
  let Some(object) = value.as_object() else { return Err(anyhow::Error::msg("it is not a JSON object")) };
  if let Some(unknown) = object.keys().find(|key| !KEYS.contains(&key.as_str())) {
    return Err(anyhow::anyhow!("{} is not an issue key", unknown));
  }
  let mut shaped: Vec<(&str, Value)> = Vec::new();
  for key in ["id", "title"] {
    shaped.push((key, Value::from(text(object, key)?.ok_or_else(|| format!("{} is missing", key)).map_err(anyhow::Error::msg)?)));
  }
  let status = text(object, "status")?.ok_or("status is missing").map_err(anyhow::Error::msg)?;
  if !matches!(status.as_str(), "open" | "in_progress" | "closed") {
    return Err(anyhow::anyhow!("status {} is not open, in_progress or closed", status));
  }
  shaped.push(("status", Value::from(status)));
  if let Some(priority) = object.get("priority") {
    let Some(priority) = priority.as_u64().filter(|priority| *priority <= 4) else {
      return Err(anyhow::Error::msg("priority is not a whole number from 0 to 4"));
    };
    shaped.push(("priority", Value::from(priority)));
  }
  for key in ["labels", "deps"] {
    if let Some(list) = object.get(key) {
      let Some(items) = list.as_array() else { return Err(anyhow::anyhow!("{} is not a list", key)) };
      let not_text = || format!("{} holds an item that is not a nonempty one-line string", key);
      let texts = items.iter().map(|item| item.as_str().filter(|item| clean(item)).map(String::from).ok_or_else(not_text));
      shaped.push((key, Value::from(texts.collect::<Result<Vec<_>, _>>().map_err(anyhow::Error::msg)?)));
    }
  }
  if let Some(link) = text(object, "link")? {
    shaped.push(("link", Value::from(link)));
  }
  let fields = shaped.iter().map(|(key, value)| format!("{}:{}", Value::from(*key), value));
  Ok(format!("{{{}}}", fields.collect::<Vec<_>>().join(",")))
}

fn text(object: &Map<String, Value>, key: &str) -> anyhow::Result<Option<String>> {
  let Some(value) = object.get(key) else { return Ok(None) };
  let not_text = || format!("{} is not a nonempty one-line string", key);
  value.as_str().filter(|value| clean(value)).map(|value| Some(String::from(value))).ok_or_else(not_text).map_err(anyhow::Error::msg)
}

fn clean(value: &str) -> bool {
  !value.is_empty() && !value.chars().any(char::is_control)
}

fn record_at_once(name: &str, fingerprint: &str) -> anyhow::Result<bool> {
  let _lock = store::lock()?;
  let stored = store::read_state(name)?;
  if stored.config == fingerprint {
    return Ok(true);
  }
  let Some(recorded) = crate::features::record_config_at_once(&stored).filter(|recorded| recorded.config == fingerprint) else {
    return Ok(false);
  };
  store::write_state(name, &recorded)?;
  Ok(true)
}

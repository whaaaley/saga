use crate::gates::review;
use std::path::Path;

pub(crate) const BUILDER: &str = "builder";
pub(crate) const SIDEBAR: &str = "sidebar";
pub(crate) const SOUND: &str = "sound";

const KNOWN: [&str; 1] = [BUILDER];

const WINDOW: [&str; 2] = [SIDEBAR, SOUND];

pub(crate) fn enabled(name: &str) -> anyhow::Result<bool> {
  let (path, read) = crate::config::load();
  let Some(tools) = review::tools_config_of(&path, &read)? else { return Ok(true) };
  Ok(tools.get("features").and_then(|features| features.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(true))
}

pub(crate) const APPROVE_FOR_ME: &str = "approve_for_me";

fn approves(tools: Option<&serde_json::Map<String, serde_json::Value>>) -> bool {
  tools.and_then(|tools| tools.get(APPROVE_FOR_ME)).and_then(serde_json::Value::as_bool).unwrap_or(false)
}

pub(crate) fn approves_for_user() -> bool {
  let (path, read) = crate::config::load();
  review::tools_config_of(&path, &read).is_ok_and(|tools| approves(tools.as_ref()))
}

pub(crate) fn refuse_bad_approval(path: &Path, tools: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  if tools.get(APPROVE_FOR_ME).is_some_and(|value| !value.is_boolean()) {
    return Err(anyhow::anyhow!("{} in {} takes true or false", APPROVE_FOR_ME, path.display()));
  }
  Ok(())
}

pub(crate) fn window_enabled(name: &str) -> anyhow::Result<bool> {
  let (path, read) = crate::config::load();
  review::tools_config_of(&path, &read)?;
  let config: serde_json::Value = read.ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
  Ok(config.get("saga-window").and_then(|window| window.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(true))
}

pub(crate) fn refuse_bad_window(path: &Path, config: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  let Some(window) = config.get("saga-window") else { return Ok(()) };
  let Some(window) = window.as_object() else {
    return Err(anyhow::anyhow!("cannot read {}: saga-window is not an object", path.display()));
  };
  for (setting, value) in window {
    if !WINDOW.contains(&setting.as_str()) {
      return Err(anyhow::anyhow!("cannot read {}: saga-window.{} is not a saga-window setting", path.display(), setting));
    }
    if !value.is_boolean() {
      return Err(anyhow::anyhow!("cannot read {}: saga-window.{} takes true or false", path.display(), setting));
    }
  }
  Ok(())
}

pub(crate) fn refuse_unknown(path: &Path, tools: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  let Some(features) = tools.get("features") else { return Ok(()) };
  let Some(features) = features.as_object() else {
    return Err(anyhow::anyhow!("cannot read {}: saga.features is not an object", path.display()));
  };
  for (feature, value) in features {
    if !KNOWN.contains(&feature.as_str()) {
      return Err(anyhow::anyhow!("unknown feature {} in {}; known: {}", feature, path.display(), KNOWN.join(", ")));
    }
    if !value.is_boolean() {
      return Err(anyhow::anyhow!("feature {} in {} takes true or false", feature, path.display()));
    }
  }
  Ok(())
}

const KIND_COLORS: [&str; 5] = ["blue", "green", "red", "amber", "muted"];

pub(crate) fn kinds() -> anyhow::Result<std::collections::HashMap<String, String>> {
  let (path, read) = crate::config::load();
  let path = path.as_path();
  let text = read.unwrap_or_default();
  let config: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
  let Some(tools) = config.get("saga").and_then(serde_json::Value::as_object) else { return Ok(Default::default()) };
  refuse_bad_kinds(path, tools)?;
  let Some(kinds) = tools.get("kinds").and_then(serde_json::Value::as_object) else { return Ok(Default::default()) };
  Ok(kinds.iter().filter_map(|(kind, color)| Some((kind.clone(), String::from(color.as_str()?)))).collect())
}

#[must_use]
pub(crate) fn names_a_kind(word: &str) -> bool {
  !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'-')
}

pub(crate) fn refuse_bad_kinds(path: &Path, tools: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  let Some(kinds) = tools.get("kinds") else { return Ok(()) };
  let Some(kinds) = kinds.as_object() else {
    return Err(anyhow::anyhow!("cannot read {}: saga.kinds is not an object", path.display()));
  };
  for (kind, color) in kinds {
    if !names_a_kind(kind) {
      return Err(anyhow::anyhow!("cannot read {}: saga.kinds names {:?}, which is not lowercase letters and dashes", path.display(), kind));
    }
    if !color.as_str().is_some_and(|color| KIND_COLORS.contains(&color)) {
      return Err(anyhow::anyhow!("cannot read {}: saga.kinds gives {} a color other than {}", path.display(), kind, KIND_COLORS.join(", ")));
    }
  }
  Ok(())
}

pub(crate) fn list() -> crate::Outcome {
  let (path, read) = crate::config::load();
  let approves = approves(review::tools_config_of(&path, &read)?.as_ref());
  println!("{} {}", APPROVE_FOR_ME, if approves { "on" } else { "off" });
  for name in KNOWN {
    println!("{} {}", name, if enabled(name)? { "on" } else { "off" });
  }
  for name in WINDOW {
    println!("{} {}", name, if window_enabled(name)? { "on" } else { "off" });
  }
  Ok(0)
}

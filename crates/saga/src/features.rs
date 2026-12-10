use crate::gates::review;
use std::path::Path;

pub(crate) const AUTO_ADVANCE: &str = "auto_advance";
pub(crate) const BUILDER: &str = "builder";
pub(crate) const SIDEBAR: &str = "sidebar";
pub(crate) const SOUND: &str = "sound";

const KNOWN: [&str; 4] = [AUTO_ADVANCE, BUILDER, SIDEBAR, SOUND];

// The features off until the tools config turns them on, every other being on until turned off.
const OFF_BY_DEFAULT: [&str; 1] = [AUTO_ADVANCE];

// Whether the feature `name` is on, as the tools config's `saga.features` sets it, else as its default; the config reader has already refused an unknown feature or a value other than true or false.
pub(crate) fn enabled(name: &str) -> Result<bool, String> {
  let path = Path::new("tools.config.json");
  let default = !OFF_BY_DEFAULT.contains(&name);
  let Some(tools) = review::tools_config_of(path, &std::fs::read_to_string(path))? else { return Ok(default) };
  Ok(tools.get("features").and_then(|features| features.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(default))
}

// Refuses a `saga.features` that is not an object, names a feature saga does not know, or holds a value other than true
// or false, so every read of the tools config refuses it before anything runs.
pub(crate) fn refuse_unknown(path: &Path, tools: &serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
  let Some(features) = tools.get("features") else { return Ok(()) };
  let Some(features) = features.as_object() else {
    return Err(format!("cannot read {}: saga.features is not an object", path.display()));
  };
  for (feature, value) in features {
    if !KNOWN.contains(&feature.as_str()) {
      return Err(format!("unknown feature {} in {}; known: {}", feature, path.display(), KNOWN.join(", ")));
    }
    if !value.is_boolean() {
      return Err(format!("feature {} in {} takes true or false", feature, path.display()));
    }
  }
  Ok(())
}

// The window's colors a chapter kind may take.
const KIND_COLORS: [&str; 5] = ["blue", "green", "red", "amber", "muted"];

// The chapter kinds the tools config names, each with its color, none when it names none.
pub(crate) fn kinds() -> Result<std::collections::HashMap<String, String>, String> {
  let path = Path::new("tools.config.json");
  // Only the kinds decide how a saga file reads, so any other fault in the config is left to the command that reads it.
  let text = std::fs::read_to_string(path).unwrap_or_default();
  let config: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
  let Some(tools) = config.get("saga").and_then(serde_json::Value::as_object) else { return Ok(Default::default()) };
  refuse_bad_kinds(path, tools)?;
  let Some(kinds) = tools.get("kinds").and_then(serde_json::Value::as_object) else { return Ok(Default::default()) };
  Ok(kinds.iter().filter_map(|(kind, color)| Some((kind.clone(), String::from(color.as_str()?)))).collect())
}

// Refuses a `saga.kinds` that is not an object, a kind named with anything but lowercase letters and dashes, or a color
// that is not one of the window's own.
pub(crate) fn refuse_bad_kinds(path: &Path, tools: &serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
  let Some(kinds) = tools.get("kinds") else { return Ok(()) };
  let Some(kinds) = kinds.as_object() else {
    return Err(format!("cannot read {}: saga.kinds is not an object", path.display()));
  };
  for (kind, color) in kinds {
    let named = !kind.is_empty() && kind.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'-');
    if !named {
      return Err(format!("cannot read {}: saga.kinds names {:?}, which is not lowercase letters and dashes", path.display(), kind));
    }
    if !color.as_str().is_some_and(|color| KIND_COLORS.contains(&color)) {
      return Err(format!("cannot read {}: saga.kinds gives {} a color other than {}", path.display(), kind, KIND_COLORS.join(", ")));
    }
  }
  Ok(())
}

// Prints each known feature as on or off, in name order, so the window reads the flags without reading the config.
pub(crate) fn list() -> crate::Outcome {
  for name in KNOWN {
    println!("{} {}", name, if enabled(name)? { "on" } else { "off" });
  }
  Ok(0)
}

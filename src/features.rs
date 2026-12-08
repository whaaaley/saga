use crate::gates::review;
use std::path::Path;

pub(crate) const BUILDER: &str = "builder";
pub(crate) const SIDEBAR: &str = "sidebar";

const KNOWN: [&str; 2] = [BUILDER, SIDEBAR];

// Whether the feature `name` is on, as the tools config's `saga.features` sets it, every feature being on unless turned
// off; the config reader has already refused an unknown feature or a value other than true or false.
pub(crate) fn enabled(name: &str) -> Result<bool, String> {
  let path = Path::new("tools.config.json");
  let Some(tools) = review::tools_config_of(path, &std::fs::read_to_string(path))? else { return Ok(true) };
  Ok(tools.get("features").and_then(|features| features.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(true))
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

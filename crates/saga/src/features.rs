use crate::gates::review;
use std::path::Path;

pub(crate) const AUTO_ADVANCE: &str = "auto_advance";
pub(crate) const BUILDER: &str = "builder";
pub(crate) const SIDEBAR: &str = "sidebar";
pub(crate) const SOUND: &str = "sound";
const AUTO_ACCEPT: &str = "auto_accept";

const KNOWN: [&str; 2] = [AUTO_ADVANCE, BUILDER];

// The settings of the tools config's `saga-window` section, each on until turned off.
const WINDOW: [&str; 2] = [SIDEBAR, SOUND];

// The features off until the tools config turns them on, every other being on until turned off.
const OFF_BY_DEFAULT: [&str; 1] = [AUTO_ADVANCE];

// Whether the feature `name` is on, as the tools config's `saga.features` sets it, else as its default; the config reader has already refused an unknown feature or a value other than true or false.
pub(crate) fn enabled(name: &str) -> anyhow::Result<bool> {
  let path = Path::new("tools.config.json");
  let default = !OFF_BY_DEFAULT.contains(&name);
  let Some(tools) = review::tools_config_of(path, &std::fs::read_to_string(path))? else { return Ok(default) };
  Ok(tools.get("features").and_then(|features| features.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(default))
}

// Whether the window setting `name` is on, as the tools config's `saga-window` section sets it, else on; the config
// reader has already refused an unknown setting or a value other than true or false.
pub(crate) fn window_enabled(name: &str) -> anyhow::Result<bool> {
  let path = Path::new("tools.config.json");
  let read = std::fs::read_to_string(path);
  // The reader refuses a broken `saga-window` before the section is read here.
  review::tools_config_of(path, &read)?;
  let config: serde_json::Value = read.ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
  Ok(config.get("saga-window").and_then(|window| window.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(true))
}

// Refuses a `saga-window` section that is not an object, names a setting the window does not have, holds a switch
// other than true or false, or an `auto_accept` that is not a map of `<tool>:<kind>` keys to always or ask.
pub(crate) fn refuse_bad_window(path: &Path, config: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  let Some(window) = config.get("saga-window") else { return Ok(()) };
  let Some(window) = window.as_object() else {
    return Err(anyhow::anyhow!("cannot read {}: saga-window is not an object", path.display()));
  };
  for (setting, value) in window {
    if setting == AUTO_ACCEPT {
      refuse_bad_auto_accept(path, value)?;
      continue;
    }
    if !WINDOW.contains(&setting.as_str()) {
      return Err(anyhow::anyhow!("cannot read {}: saga-window.{} is not a saga-window setting", path.display(), setting));
    }
    if !value.is_boolean() {
      return Err(anyhow::anyhow!("cannot read {}: saga-window.{} takes true or false", path.display(), setting));
    }
  }
  Ok(())
}

fn refuse_bad_auto_accept(path: &Path, value: &serde_json::Value) -> anyhow::Result<()> {
  let Some(map) = value.as_object() else {
    return Err(anyhow::anyhow!("cannot read {}: saga-window.auto_accept is not an object", path.display()));
  };
  for (key, answer) in map {
    let part = |text: &str| !text.is_empty() && text.chars().all(|letter| letter.is_ascii_graphic() && letter != ':');
    let named = key.split_once(':').is_some_and(|(tool, kind)| part(tool) && part(kind));
    if !named {
      return Err(anyhow::anyhow!("cannot read {}: saga-window.auto_accept key {} is not <tool>:<kind>", path.display(), key));
    }
    if !matches!(answer.as_str(), Some("always" | "ask")) {
      return Err(anyhow::anyhow!("cannot read {}: saga-window.auto_accept.{} takes always or ask", path.display(), key));
    }
  }
  Ok(())
}

// The `<tool>:<kind>` keys the tools config maps to always, in key order, as one line each, empty when it maps none;
// the config reader has already refused a broken map.
pub(crate) fn auto_accept_always() -> String {
  let path = Path::new("tools.config.json");
  let text = std::fs::read_to_string(path).unwrap_or_default();
  let config: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
  let Some(map) = config.get("saga-window").and_then(|window| window.get(AUTO_ACCEPT)).and_then(serde_json::Value::as_object) else {
    return String::new();
  };
  let mut keys: Vec<&String> = map.iter().filter(|(_, answer)| answer.as_str() == Some("always")).map(|(key, _)| key).collect();
  keys.sort();
  keys.iter().map(|key| format!("{} always\n", key)).collect()
}

// Prints the approved map's always keys: only when every begun saga recorded the same map, its tools config pin still
// matching the file, so a change waiting on the user's Accept auto-presses nothing.
pub(crate) fn auto_accept() -> crate::Outcome {
  let path = Path::new("tools.config.json");
  review::tools_config_of(path, &std::fs::read_to_string(path))?;
  let config = review::config_fingerprint();
  let current = auto_accept_always();
  let mut begun = 0;
  for name in crate::state::store::started()? {
    let Ok(state) = crate::state::store::read_state(&name) else { return Ok(0) };
    if state.waiting {
      continue;
    }
    if state.config != config || state.auto_accept != current {
      return Ok(0);
    }
    begun += 1;
  }
  if begun > 0 {
    print!("{}", current);
  }
  Ok(0)
}

// Refuses a `saga.features` that is not an object, names a feature saga does not know, or holds a value other than true
// or false, so every read of the tools config refuses it before anything runs.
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

// The window's colors a chapter kind may take.
const KIND_COLORS: [&str; 5] = ["blue", "green", "red", "amber", "muted"];

// The chapter kinds the tools config names, each with its color, none when it names none.
pub(crate) fn kinds() -> anyhow::Result<std::collections::HashMap<String, String>> {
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
pub(crate) fn refuse_bad_kinds(path: &Path, tools: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  let Some(kinds) = tools.get("kinds") else { return Ok(()) };
  let Some(kinds) = kinds.as_object() else {
    return Err(anyhow::anyhow!("cannot read {}: saga.kinds is not an object", path.display()));
  };
  for (kind, color) in kinds {
    let named = !kind.is_empty() && kind.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'-');
    if !named {
      return Err(anyhow::anyhow!("cannot read {}: saga.kinds names {:?}, which is not lowercase letters and dashes", path.display(), kind));
    }
    if !color.as_str().is_some_and(|color| KIND_COLORS.contains(&color)) {
      return Err(anyhow::anyhow!("cannot read {}: saga.kinds gives {} a color other than {}", path.display(), kind, KIND_COLORS.join(", ")));
    }
  }
  Ok(())
}

// Prints each known feature and window setting as on or off, in name order, so the window reads the flags without
// reading the config.
pub(crate) fn list() -> crate::Outcome {
  for name in KNOWN {
    println!("{} {}", name, if enabled(name)? { "on" } else { "off" });
  }
  for name in WINDOW {
    println!("{} {}", name, if window_enabled(name)? { "on" } else { "off" });
  }
  Ok(0)
}

// Each name `saga.agents` gives an agent, with whether it names a list and the placeholders its commands hold, so a saga
// file naming an agent reads against the config; any other fault in the config is left to the command that reads it.
pub(crate) fn agents() -> anyhow::Result<std::collections::HashMap<String, (bool, Vec<String>)>> {
  let path = Path::new("tools.config.json");
  let text = std::fs::read_to_string(path).unwrap_or_default();
  let config: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
  let Some(tools) = config.get("saga").and_then(serde_json::Value::as_object) else { return Ok(Default::default()) };
  refuse_bad_agents(path, tools)?;
  let Some(agents) = tools.get("agents").and_then(serde_json::Value::as_object) else { return Ok(Default::default()) };
  let commands = |value: &serde_json::Value| match value {
    serde_json::Value::Array(listed) => listed.iter().filter_map(serde_json::Value::as_str).map(String::from).collect(),
    other => other.as_str().map(String::from).into_iter().collect::<Vec<_>>(),
  };
  let held = |value: &serde_json::Value| commands(value).iter().flat_map(|command| crate::gates::placeholders::names(command)).collect();
  Ok(agents.iter().map(|(name, value)| (name.clone(), (value.is_array(), held(value)))).collect())
}

// Refuses a `saga.agents` that is not an object, a name of anything but lowercase letters, digits and dashes, or a value
// that is neither a nonblank command nor a nonempty list of them.
pub(crate) fn refuse_bad_agents(path: &Path, tools: &serde_json::Map<String, serde_json::Value>) -> anyhow::Result<()> {
  let Some(agents) = tools.get("agents") else { return Ok(()) };
  let Some(agents) = agents.as_object() else {
    return Err(anyhow::anyhow!("cannot read {}: saga.agents is not an object", path.display()));
  };
  for (name, value) in agents {
    let named = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !named {
      return Err(anyhow::anyhow!("cannot read {}: saga.agents.{} is not a name of lowercase letters, digits and dashes", path.display(), name));
    }
    let command = |item: &serde_json::Value| item.as_str().is_some_and(|command| !command.trim().is_empty());
    let valid = match value {
      serde_json::Value::Array(listed) => !listed.is_empty() && listed.iter().all(command),
      single => command(single),
    };
    if !valid {
      return Err(anyhow::anyhow!("cannot read {}: saga.agents.{} must name at least one command", path.display(), name));
    }
  }
  Ok(())
}

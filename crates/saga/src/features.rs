use crate::gates::review;
use std::path::Path;

pub(crate) const AUTO_ADVANCE: &str = "auto_advance";
pub(crate) const BUILDER: &str = "builder";
pub(crate) const CONFIG_APPROVAL: &str = "config_approval";
pub(crate) const SIDEBAR: &str = "sidebar";
pub(crate) const SOUND: &str = "sound";
const AUTO_ACCEPT: &str = "auto_accept";

const KNOWN: [&str; 3] = [AUTO_ADVANCE, BUILDER, CONFIG_APPROVAL];

const WINDOW: [&str; 2] = [SIDEBAR, SOUND];

const OFF_BY_DEFAULT: [&str; 2] = [AUTO_ADVANCE, CONFIG_APPROVAL];

pub(crate) fn enabled(name: &str) -> anyhow::Result<bool> {
  let (path, read) = crate::config::load();
  let default = !OFF_BY_DEFAULT.contains(&name);
  let Some(tools) = review::tools_config_of(&path, &read)? else { return Ok(default) };
  Ok(tools.get("features").and_then(|features| features.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(default))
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

pub(crate) fn auto_accept_always() -> String {
  let text = crate::config::load().1.unwrap_or_default();
  always_of(&serde_json::from_str(&text).unwrap_or_default())
}

pub(crate) fn always_of(config: &serde_json::Value) -> String {
  let Some(map) = config.get("saga-window").and_then(|window| window.get(AUTO_ACCEPT)).and_then(serde_json::Value::as_object) else {
    return String::new();
  };
  let mut keys: Vec<&String> = map.iter().filter(|(_, answer)| answer.as_str() == Some("always")).map(|(key, _)| key).collect();
  keys.sort();
  keys.iter().map(|key| format!("{} always\n", key)).collect()
}

pub(crate) fn strict() -> bool {
  enabled(CONFIG_APPROVAL).unwrap_or(true)
}

pub(crate) fn record_config_at_once(state: &crate::progression::types::State) -> Option<crate::progression::types::State> {
  let (path, read) = crate::config::load();
  record_config_of(state, &path, &read)
}

pub(crate) fn record_config_of(state: &crate::progression::types::State, path: &Path, read: &std::io::Result<String>) -> Option<crate::progression::types::State> {
  review::tools_config_of(path, read).ok()?;
  let parsed: serde_json::Value = read.as_ref().ok().and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default();
  let strict = parsed.pointer("/saga/features/config_approval") == Some(&serde_json::Value::Bool(true));
  let config = review::fingerprint_of_config(path, read);
  if state.config == config || state.config_approval || strict || state.auto_accept != always_of(&parsed) {
    return None;
  }
  Some(crate::progression::types::State {
    config,
    reviewer: review::reviewer_command_of(path, read),
    ..state.clone()
  })
}

pub(crate) fn auto_accept() -> crate::Outcome {
  let (path, read) = crate::config::load();
  review::tools_config_of(&path, &read)?;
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

pub(crate) fn list() -> crate::Outcome {
  for name in KNOWN {
    println!("{} {}", name, if enabled(name)? { "on" } else { "off" });
  }
  for name in WINDOW {
    println!("{} {}", name, if window_enabled(name)? { "on" } else { "off" });
  }
  Ok(0)
}

pub(crate) fn agents() -> anyhow::Result<std::collections::HashMap<String, (bool, Vec<String>)>> {
  let (path, read) = crate::config::load();
  let path = path.as_path();
  let text = read.unwrap_or_default();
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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_snapshot_with_a_new_always_key_is_never_recorded_at_once() {
    let path = std::path::PathBuf::from("/nowhere/.saga/config.toml");
    let read = Ok(String::from("{\"saga\": {\"hooks.review\": \"sh scripts/review\"}, \"saga-window\": {\"auto_accept\": {\"saga:sign-off\": \"always\"}}}"));
    let state = crate::progression::types::State {
      config: String::from("old"),
      ..Default::default()
    };

    assert!(record_config_of(&state, &path, &read).is_none());
  }

  #[test]
  fn a_snapshot_with_no_reviewer_is_recorded_at_once_from_that_snapshot() {
    let path = std::path::PathBuf::from("/nowhere/.saga/config.toml");
    let read = Ok(String::from("{\"saga\": {\"round_cap\": 3}}"));
    let state = crate::progression::types::State {
      config: String::from("old"),
      reviewer: String::from("sh scripts/review"),
      ..Default::default()
    };

    let recorded = record_config_of(&state, &path, &read).unwrap();

    assert_eq!(recorded.reviewer, "");
    assert_eq!(recorded.config, review::fingerprint_of_config(&path, &read));
  }
}

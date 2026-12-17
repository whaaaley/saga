pub const SAGA_VERSION: i64 = 1;

pub fn declares_current_version(project: &std::path::Path, name: &str) -> bool {
  let path = project.join(".saga/state").join(format!("{}.toml", name));
  let Ok(state) = std::fs::read_to_string(path) else { return false };
  let Ok(state) = state.parse::<toml::Table>() else { return false };
  let Some(toml::Value::String(file)) = state.get("saga") else { return false };
  let Ok(text) = std::fs::read_to_string(project.join(file)) else { return false };
  let Ok(saga) = text.parse::<toml::Table>() else { return false };
  saga.get("version") == Some(&toml::Value::Integer(SAGA_VERSION))
}

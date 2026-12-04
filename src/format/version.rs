// The saga file format this saga reads; a file declaring another is refused, and the window shows only sagas whose
// file declares this one.
pub(crate) const SAGA_VERSION: i64 = 1;

// Whether a started saga's file declares the format this saga reads, so a file written for an older or newer saga is
// left out of the window and `saga list` rather than refusing the rest; an unreadable state or file declares nothing.
pub(crate) fn declares_current_version(project: &std::path::Path, name: &str) -> bool {
  let path = project.join(".saga/state").join(format!("{}.toml", name));
  let Ok(state) = std::fs::read_to_string(path) else { return false };
  let Ok(state) = state.parse::<toml::Table>() else { return false };
  let Some(toml::Value::String(file)) = state.get("saga") else { return false };
  let Ok(text) = std::fs::read_to_string(project.join(file)) else { return false };
  let Ok(saga) = text.parse::<toml::Table>() else { return false };
  saga.get("version") == Some(&toml::Value::Integer(SAGA_VERSION))
}

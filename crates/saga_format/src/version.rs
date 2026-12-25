pub const SAGA_VERSION: i64 = 1;

pub fn is_listed(project: &std::path::Path, name: &str) -> bool {
  let path = project.join(".saga/state").join(format!("{}.toml", name));
  let Ok(state) = std::fs::read_to_string(path) else { return false };
  let Ok(state) = state.parse::<toml::Table>() else { return false };
  let Some(toml::Value::String(file)) = state.get("saga") else { return false };
  let Ok(text) = std::fs::read_to_string(project.join(file)) else { return false };
  let Ok(saga) = text.parse::<toml::Table>() else { return true };
  saga.get("version").is_none_or(|version| *version == toml::Value::Integer(SAGA_VERSION))
}

pub fn build_version(tag: Option<&str>) -> String {
  match tag {
    Some(tag) if !tag.is_empty() => String::from(tag),
    _ => format!("{} (devel)", env!("CARGO_PKG_VERSION")),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_release_build_prints_its_tag_alone() {
    assert_eq!(build_version(Some("v0.1.54")), "v0.1.54");
  }

  #[test]
  fn a_build_with_no_tag_prints_the_workspace_version_as_devel() {
    assert_eq!(build_version(None), format!("{} (devel)", env!("CARGO_PKG_VERSION")));
  }

  #[test]
  fn a_blank_tag_reads_as_no_tag() {
    assert_eq!(build_version(Some("")), format!("{} (devel)", env!("CARGO_PKG_VERSION")));
  }
}

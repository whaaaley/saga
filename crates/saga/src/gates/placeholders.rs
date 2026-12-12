use std::path::Path;

// Each `{name}` a configured command holds, in order, a name being lowercase letters, digits and underscores.
pub(crate) fn names(command: &str) -> Vec<String> {
  let mut found = Vec::new();
  let mut rest = command;
  while let Some(open) = rest.find('{') {
    let after = &rest[open + 1..];
    let Some(close) = after.find('}') else { break };
    let name = &after[..close];
    if !name.is_empty() && name.chars().all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '_') {
      found.push(String::from(name));
      rest = &after[close + 1..];
    } else {
      rest = after;
    }
  }
  found
}

// The refusal for the first placeholder `allowed` does not hold, as `saga.<key> uses {<name>}, which is not <names>`.
pub(crate) fn unknown(command: &str, key: &str, allowed: &[&str]) -> Option<String> {
  let name = names(command).into_iter().find(|name| !allowed.contains(&name.as_str()))?;
  let takes = match allowed.is_empty() {
    true => String::from("nothing"),
    false => allowed.join(" or "),
  };
  Some(format!("saga.{} uses {{{}}}, which is not {}", key, name, takes))
}

// The command with each placeholder written as a plain word naming it, so the script check reads it as an argument.
pub(crate) fn neutral(command: &str) -> String {
  names(command).iter().fold(String::from(command), |text, name| text.replace(&format!("{{{}}}", name), &word(name)))
}

// The plain word `neutral` writes for a placeholder.
pub(crate) fn word(name: &str) -> String {
  format!("saga-placeholder-{}", name)
}

// The command with `{name}` written as `value` single-quoted, as one shell word whatever it holds.
pub(crate) fn expand(command: &str, name: &str, value: &Path) -> String {
  let quoted = format!("'{}'", value.to_string_lossy().replace('\'', "'\\''"));
  command.replace(&format!("{{{}}}", name), &quoted)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn names_reads_each_braced_name_and_skips_other_braces() {
    assert_eq!(names("sh r {review_dir} {x y} {} {build_dir}"), vec![String::from("review_dir"), String::from("build_dir")]);
  }

  #[test]
  fn expand_single_quotes_a_value_holding_a_quote() {
    assert_eq!(expand("sh r {review_dir}", "review_dir", Path::new("/a b/it's")), "sh r '/a b/it'\\''s'");
  }
}

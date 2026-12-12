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

// The refusal for the first placeholder `allowed` does not hold, as `saga.<key> uses {<name>}, which is not <names>`, else
// for the first one inside quotes or a larger word, where the value saga writes single-quoted would not stay one word.
pub(crate) fn refused(command: &str, key: &str, allowed: &[&str]) -> Option<String> {
  if let Some(name) = names(command).into_iter().find(|name| !allowed.contains(&name.as_str())) {
    let takes = match allowed.is_empty() {
      true => String::from("nothing"),
      false => allowed.join(" or "),
    };
    return Some(format!("saga.{} uses {{{}}}, which is not {}", key, name, takes));
  }
  let name = inside_a_word(command)?;
  Some(format!("saga.{} uses {{{}}} inside quotes or a larger word, which saga writes only as a whole word", key, name))
}

// The first placeholder that is not a whole word of its own outside every quote.
fn inside_a_word(command: &str) -> Option<String> {
  let bytes = command.as_bytes();
  let separates = |at: Option<&u8>| at.is_none_or(|byte| byte.is_ascii_whitespace() || b";|&".contains(byte));
  let mut quote: Option<u8> = None;
  let mut at = 0;
  while at < bytes.len() {
    let byte = bytes[at];
    // A backslash outside single quotes makes the next byte literal, so an escaped quote opens and closes nothing, while
    // an escaped brace is still read, so the backslash before it keeps that placeholder from passing as a whole word.
    if byte == b'\\' && quote != Some(b'\'') && bytes.get(at + 1) != Some(&b'{') {
      at += 2;
      continue;
    }
    match quote {
      Some(open) if byte == open => quote = None,
      Some(_) => {}
      None if byte == b'\'' || byte == b'"' => quote = Some(byte),
      None => {}
    }
    if byte == b'{'
      && let Some(name) = names(&command[at..]).first().filter(|name| command[at..].starts_with(&format!("{{{}}}", name)))
    {
      let end = at + name.len() + 2;
      let whole = quote.is_none() && separates(at.checked_sub(1).map(|before| &bytes[before])) && separates(bytes.get(end));
      if !whole {
        return Some(name.clone());
      }
      at = end;
      continue;
    }
    at += 1;
  }
  None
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
  fn a_placeholder_standing_as_its_own_word_is_kept() {
    assert_eq!(refused("sh r {review_dir};sh s {review_dir}", "agent_review", &["review_dir"]), None);
  }

  #[test]
  fn a_placeholder_inside_quotes_is_refused() {
    let refusal = "saga.agent_review uses {review_dir} inside quotes or a larger word, which saga writes only as a whole word";

    assert_eq!(refused("sh r \"{review_dir}\"", "agent_review", &["review_dir"]).as_deref(), Some(refusal));
    assert_eq!(refused("sh r '{review_dir}'", "agent_review", &["review_dir"]).as_deref(), Some(refusal));
  }

  #[test]
  fn an_escaped_quote_opens_and_closes_no_quote() {
    assert!(refused(r#"sh r "a\" {build_dir} \"c""#, "agent_build", &["build_dir"]).is_some());
    assert_eq!(refused(r#"sh r "a\"b" {build_dir}"#, "agent_build", &["build_dir"]), None);
    assert!(refused(r#"sh r 'a'\'' {review_dir} '\'''"#, "agent_review", &["review_dir"]).is_some());
  }

  #[test]
  fn an_escaped_brace_is_refused() {
    assert!(refused(r#"sh r \{review_dir}"#, "agent_review", &["review_dir"]).is_some());
    assert!(refused(r#"sh b "\{build_dir}""#, "agent_build", &["build_dir"]).is_some());
  }

  #[test]
  fn a_placeholder_inside_a_larger_word_is_refused() {
    assert!(refused("sh r --dir={build_dir}", "agent_build", &["build_dir"]).is_some());
    assert!(refused("sh r {build_dir}x", "agent_build", &["build_dir"]).is_some());
  }

  #[test]
  fn expand_single_quotes_a_value_holding_a_quote() {
    assert_eq!(expand("sh r {review_dir}", "review_dir", Path::new("/a b/it's")), "sh r '/a b/it'\\''s'");
  }
}

use anyhow::Context;
use std::path::Path;
use toml_edit::TableLike;

fn is_shared(path: &str) -> bool {
  let global = crate::config::global_dir().and_then(|folder| std::fs::canonicalize(folder).ok());
  let file = std::fs::canonicalize(Path::new(path)).ok();
  global.zip(file).is_some_and(|(global, file)| file.starts_with(global))
}

fn entries(document: &mut toml_edit::DocumentMut) -> Vec<&mut dyn TableLike> {
  match document.get_mut("step") {
    Some(toml_edit::Item::ArrayOfTables(tables)) => tables.iter_mut().map(|table| table as &mut dyn TableLike).collect(),
    Some(toml_edit::Item::Value(toml_edit::Value::Array(tables))) => tables.iter_mut().filter_map(|value| value.as_inline_table_mut()).map(|table| table as &mut dyn TableLike).collect(),
    _ => Vec::new(),
  }
}

fn stamped(path: &str, text: &str, known: &[String]) -> anyhow::Result<Option<String>> {
  let mut document: toml_edit::DocumentMut = text.parse().with_context(|| format!("{} is not valid TOML", path))?;
  let mut tables = entries(&mut document);
  let written = tables.iter().filter_map(|table| table.get("id").and_then(|id| id.as_str()).map(String::from));
  let taken: Vec<String> = written.chain(known.iter().cloned()).collect();
  let mut free = (1..).map(|number: usize| format!("c{}", number)).filter(|id| !taken.contains(id));
  let mut added = false;
  for table in tables.iter_mut().filter(|table| !table.contains_key("milestone") && !table.contains_key("id")) {
    let Some(id) = free.next() else { break };
    table.insert("id", toml_edit::value(id));
    added = true;
  }
  drop(tables);
  Ok(added.then(|| document.to_string()))
}

pub(crate) fn shared_text(path: &str) -> anyhow::Result<Option<String>> {
  if !is_shared(path) {
    return Ok(None);
  }
  let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path))?;
  let table: toml::Table = text.parse().with_context(|| format!("{} is not valid TOML", path))?;
  Ok(Some(crate::requests::pin::hash_fields(&[table.to_string()])))
}

pub(crate) fn stamp(path: &str, known: &[String]) -> anyhow::Result<Option<String>> {
  if is_shared(path) {
    return Ok(None);
  }
  let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path))?;
  stamped(path, &text, known)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_saga_with_no_steps_takes_no_id() {
    assert_eq!(stamped("plan.toml", "name = \"Plan\"\n", &[]).unwrap(), None);
  }
}

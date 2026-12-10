use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};

// The folders no decision governs, since they hold builds, dependencies and saga's own state rather than the project.
const SKIPPED: [&str; 4] = [".git", ".saga", "target", "node_modules"];

fn root() -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn files(folder: &Path, root: &Path, found: &mut Vec<String>) {
  for entry in fs::read_dir(folder).unwrap().flatten() {
    let path = entry.path();
    let name = entry.file_name().to_string_lossy().into_owned();
    if SKIPPED.contains(&name.as_str()) {
      continue;
    }
    if path.is_dir() {
      files(&path, root, found);
    } else {
      found.push(path.strip_prefix(root).unwrap().to_string_lossy().into_owned());
    }
  }
}

// A glob as decide reads it: `**` spans folders, `*` stays inside one name, and every other character is itself.
fn glob(pattern: &str) -> Regex {
  let mut expression = String::from("^");
  let mut characters = pattern.chars().peekable();
  while let Some(character) = characters.next() {
    if character == '*' && characters.peek() == Some(&'*') {
      characters.next();
      expression.push_str(".*");
    } else if character == '*' {
      expression.push_str("[^/]*");
    } else {
      expression.push_str(&regex::escape(&character.to_string()));
    }
  }
  expression.push('$');
  Regex::new(&expression).unwrap()
}

fn globs(decision: &toml::Table, key: &str) -> Vec<Regex> {
  let Some(list) = decision.get(key).and_then(|value| value.as_array()) else { return Vec::new() };
  list.iter().map(|pattern| glob(pattern.as_str().unwrap())).collect()
}

#[test]
fn every_file_a_decision_governs_holds_its_claims() {
  let root = root();
  let log: toml::Table = fs::read_to_string(root.join("decisions.toml")).unwrap().parse().unwrap();
  let mut paths = Vec::new();
  files(&root, &root, &mut paths);
  let mut broken = Vec::new();
  for decision in log["decision"].as_array().unwrap().iter().map(|decision| decision.as_table().unwrap()) {
    if decision.contains_key("superseded_by") {
      continue;
    }
    let id = decision["id"].as_str().unwrap();
    let governed = globs(decision, "files");
    let excepted = globs(decision, "except");
    let claims = decision.get("claims").and_then(|claims| claims.as_array()).cloned().unwrap_or_default();
    for claim in claims.iter().map(|claim| claim.as_table().unwrap()) {
      let op = claim["op"].as_str().unwrap();
      let value = claim["value"].as_str().unwrap();
      // A contains claim is a matches claim on its text taken literally, as decide reads it.
      let pattern = match op {
        "contains" | "not contains" => Regex::new(&regex::escape(value)).unwrap(),
        "matches" | "not matches" => Regex::new(&format!("(?m){}", value)).unwrap(),
        _ => panic!("{} holds a claim op this test cannot check: {}", id, op),
      };
      let checked = paths.iter().filter(|path| governed.iter().any(|glob| glob.is_match(path)) && !excepted.iter().any(|glob| glob.is_match(path)));
      let texts: Vec<(&String, String)> = checked.filter_map(|path| fs::read_to_string(root.join(path)).ok().map(|text| (path, text))).collect();
      if op.starts_with("not ") {
        for (path, text) in &texts {
          if let Some(found) = pattern.find(text) {
            broken.push(format!("{} {}: {:?} matches {:?}", id, path, pattern.as_str(), found.as_str()));
          }
        }
      } else if !texts.iter().any(|(_, text)| pattern.is_match(text)) {
        broken.push(format!("{}: no governed file holds {:?}", id, value));
      }
    }
  }
  assert!(broken.is_empty(), "{}", broken.join("\n"));
}

use std::fs;
use std::path::{Path, PathBuf};

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
  for entry in fs::read_dir(folder).unwrap() {
    let path = entry.unwrap().path();
    if path.is_dir() {
      sources(&path, found);
    } else if path.extension().is_some_and(|extension| extension == "rs") {
      found.push(path);
    }
  }
}

fn src() -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

#[test]
fn no_module_outside_progression_reaches_past_the_progression_interface() {
  let mut found = Vec::new();
  sources(&src(), &mut found);
  let inside = src().join("progression");
  let mut reaching = Vec::new();
  for path in found.iter().filter(|path| !path.starts_with(&inside)) {
    let text = fs::read_to_string(path).unwrap();
    for module in ["progress::", "answers::", "passing::", "editing::", "next::facts", "next::decide", "next::settle"] {
      if text.contains(module) {
        reaching.push(format!("{} uses {}", path.strip_prefix(src()).unwrap().display(), module));
      }
    }
  }
  assert!(reaching.is_empty(), "{}", reaching.join("\n"));
}

#[test]
fn the_progress_state_types_live_in_progression() {
  assert!(src().join("progression/types.rs").is_file());
  assert!(!src().join("state/types.rs").exists());
}

#[test]
fn the_inner_progression_modules_are_private_to_progression() {
  let main = fs::read_to_string(src().join("main.rs")).unwrap();
  let start = main.find("mod progression {").unwrap();
  let block = &main[start..start + main[start..].find("\n}").unwrap()];
  for module in ["progress", "answers", "passing", "editing", "next"] {
    assert!(block.contains(&format!("\n  mod {};", module)), "progression::{} is not private:\n{}", module, block);
  }
}

#[test]
fn no_module_outside_progression_changes_a_step_s_progress_itself() {
  let fields = "active|stopped|passed|paused|kept|rounds|running|failures|rejected|fixing|findings|attempts|waiting|answers|refused|signed|shelved";
  let bound = regex::Regex::new(r"\b(active|running|attempt)\.(running|stopped|reason|failures|rejected|fixing|findings|answered|counted|inner|entry)\s*(=[^=>]|\+=|-=)").unwrap();
  let rebuilt = regex::Regex::new(&format!(r"State \{{[^}}]*\b({})\b", fields)).unwrap();
  let field = regex::Regex::new(&format!(r"^({})\b", fields)).unwrap();
  let changes = regex::Regex::new(&format!(r"\.({})\b(\.[a-z_]+)*\s*(=[^=>]|\+=|-=)|\.({})\.(iter_mut|as_mut|push|retain|clear|insert|remove)\(", fields, fields)).unwrap();
  let scores = regex::Regex::new(r"\b(log|step|steps\[[^\]]*\])\.(kept|rounds|passed|findings)\b").unwrap();
  let mut found = Vec::new();
  sources(&src(), &mut found);
  let inside = src().join("progression");
  let mut changing = Vec::new();
  for path in found.iter().filter(|path| !path.starts_with(&inside) && !path.ends_with("machine_cases.rs")) {
    let text = fs::read_to_string(path).unwrap();
    let mut literal = false;
    for (number, line) in text.lines().enumerate() {
      let trimmed = line.trim();
      literal = literal && !trimmed.starts_with("..") && !trimmed.starts_with('}');
      let set = literal && field.is_match(trimmed);
      literal = literal || line.trim_end().ends_with("State {");
      if (set || changes.is_match(line) || bound.is_match(line) || rebuilt.is_match(line)) && !scores.is_match(line) {
        changing.push(format!("{}:{}: {}", path.strip_prefix(src()).unwrap().display(), number + 1, line.trim()));
      }
    }
  }
  assert!(changing.is_empty(), "{}", changing.join("\n"));
}

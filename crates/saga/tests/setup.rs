use std::fs;

fn setup_doc() -> String {
  fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/setup.md")).unwrap()
}

fn sections(doc: &str) -> Vec<(String, String)> {
  let mut sections: Vec<(String, String)> = Vec::new();
  for line in doc.lines() {
    if let Some(title) = line.strip_prefix("## ") {
      sections.push((title.to_string(), String::new()));
    } else if let Some((_, body)) = sections.last_mut() {
      body.push_str(line);
      body.push('\n');
    }
  }
  sections
}

#[test]
fn the_setup_doc_has_one_section_per_tool_the_readme_names() {
  let titles: Vec<String> = sections(&setup_doc()).into_iter().map(|(title, _)| title).collect();

  assert_eq!(titles, ["Agents through scripts/review and scripts/build", "bubblewrap around every agent", "acpx as a runner", "Claude Code"]);
}

#[test]
fn each_confinement_claim_says_whether_it_was_checked_by_running_it() {
  let confining = sections(&setup_doc()).into_iter().filter(|(title, _)| title != "Claude Code");
  for (title, body) in confining {
    assert!(body.contains("Checked by running it with "), "{title} names no checked versions");
    assert!(body.contains("Unverified: "), "{title} marks nothing unverified");
  }
}

#[test]
fn the_bubblewrap_builder_writes_only_its_folders_and_the_reviewer_writes_no_project_folder() {
  let (_, body) = sections(&setup_doc()).into_iter().find(|(title, _)| title == "bubblewrap around every agent").unwrap();
  let fences: Vec<&str> = body.split("```").skip(1).step_by(2).collect();
  let builder = fences.iter().find(|fence| fence.contains("--bind \"$PWD/src\" \"$PWD/src\"")).unwrap();
  let reviewer = fences.iter().find(|fence| fence.contains("--ro-bind / /") && !fence.contains("--bind \"$PWD")).unwrap();

  assert!(builder.contains("--ro-bind / /"));
  assert!(!builder.contains("--bind \"$PWD/README.md\""));
  assert!(reviewer.contains("$SAGA_REVIEW_DIR"));
}

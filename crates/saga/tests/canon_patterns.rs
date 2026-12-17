use regex::Regex;
use std::fs;
use std::path::PathBuf;

fn repo() -> PathBuf {
  PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn pattern_claims() -> Vec<(String, String, bool)> {
  let canon: toml::Table = toml::from_str(&fs::read_to_string(repo().join("canon.toml")).unwrap()).unwrap();
  let mut claims = Vec::new();
  for rule in canon["rule"].as_array().unwrap() {
    let title = rule["title"].as_str().unwrap().to_string();
    for claim in rule.get("claims").and_then(toml::Value::as_array).into_iter().flatten() {
      let op = claim["op"].as_str().unwrap();
      if op == "matches" || op == "not matches" {
        claims.push((title.clone(), claim["value"].as_str().unwrap().to_string(), op == "matches"));
      }
    }
  }
  claims
}

fn sample_of(title: &str, value: &str) -> Vec<&'static Sample> {
  SAMPLES.iter().filter(|sample| sample.rule == title && sample.value == value).collect()
}

struct Sample {
  rule: &'static str,
  value: &'static str,
  passes: &'static [&'static str],
  fails: &'static [&'static str],
}

const SAMPLES: &[Sample] = &[
  Sample {
    rule: r#"Rust tests test Rust code"#,
    value: r#"\.\./\.\./[^"\n]*\.md""#,
    passes: &[
      r#"project.write("PLAN.md", "");
"#,
      r#"openable("../outside.md", &project)
"#,
      r#"fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../canon.toml"))
"#,
    ],
    fails: &[
      r#"fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md"))
"#,
      r#"fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/setup.md"))
"#,
    ],
  },
  Sample {
    rule: r#"Rust tests test Rust code"#,
    value: r#"repo\(\)\.join\("[^"\n]*\.md""#,
    passes: &[
      r#"repo().join("canon.toml")
"#,
      r#"root.join("README.md")
"#,
    ],
    fails: &[
      r#"repo().join("docs/agent-interface.md")
"#,
      r#"repo().join("SKILL.md")
"#,
    ],
  },
  Sample {
    rule: r#"Rules sit under a category comment"#,
    value: r#"\A[^#]*\[\[rule\]\]"#,
    passes: &[r#"# Agents

[[rule]]
title = "x"
"#],
    fails: &[r#"version = 3

[[rule]]
title = "x"
"#],
  },
  Sample {
    rule: r#"Agnostic of any harness"#,
    value: r#"CLAUDE_"#,
    passes: &[r#"let dir = env::var("SAGA_REVIEW_DIR");
"#],
    fails: &[r#"let id = env::var("CLAUDE_SESSION_ID");
"#],
  },
  Sample {
    rule: r#"Agnostic of any harness"#,
    value: r#"\.claude/"#,
    passes: &[r#"read ~/.config/saga/config.toml
"#],
    fails: &[r#"write ~/.claude/settings.json
"#],
  },
  Sample {
    rule: r#"No knowledge of external tools"#,
    value: r#"(?i)\bparity\b"#,
    passes: &[r#"the disparity in counts
"#],
    fails: &[r#"run Parity before saga
"#],
  },
  Sample {
    rule: r#"No knowledge of external tools"#,
    value: r#"(?i)\bcrush\b"#,
    passes: &[r#"crushed ice
"#],
    fails: &[r#"hand it to Crush
"#],
  },
  Sample {
    rule: r#"No knowledge of external tools"#,
    value: r#"decide (check|decide)"#,
    passes: &[r#"saga decide <id> accept
"#],
    fails: &[r#"run decide check first
"#],
  },
  Sample {
    rule: r#"No knowledge of external tools"#,
    value: r#"(?s)request_folder\(\)[^\n]{0,80}\n?[^\n]{0,80}\.parent\(\)"#,
    passes: &[r#"let folder = request_folder();
let name = folder.join("a");
"#],
    fails: &[r#"let root = request_folder()
  .parent();
"#],
  },
  Sample {
    rule: r#"Sandboxing is a recommended setup, not saga's code"#,
    value: r#"(?i)\b(bwrap|bubblewrap|landlock|seccomp)\b"#,
    passes: &[r#"Command::new("sh")
"#],
    fails: &[r#"Command::new("bwrap")
"#],
  },
  Sample {
    rule: r#"TOML sagas"#,
    value: r#"serde_json::from_str"#,
    passes: &[r#"toml::from_str(&text)
"#],
    fails: &[r#"serde_json::from_str(&text)
"#],
  },
  Sample {
    rule: r#"Checks an observer can see, in a named folder"#,
    value: r#"(?s)pub\(crate\) enum Check \{\s*Command \{ run: String, output: Option<String>, cwd: Option<String> \},\s*Exists \{ path: String, cwd: Option<String> \},\s*Updated \{ path: String, cwd: Option<String> \},\s*Sections \{ path: String, sections: Vec<String>, cwd: Option<String> \},\s*Build \{ run: String, output: Option<String>, cwd: Option<String> \},\s*Verdict \{\},\s*\}"#,
    passes: &[r#"pub(crate) enum Check {
  Command { run: String, output: Option<String>, cwd: Option<String> },
  Exists { path: String, cwd: Option<String> },
  Updated { path: String, cwd: Option<String> },
  Sections { path: String, sections: Vec<String>, cwd: Option<String> },
  Build { run: String, output: Option<String>, cwd: Option<String> },
  Verdict {},
}
"#],
    fails: &[r#"pub(crate) enum Check {
  Command { run: String, output: Option<String>, cwd: Option<String> },
  Exists { path: String, cwd: Option<String> },
  Updated { path: String, cwd: Option<String> },
  Sections { path: String, sections: Vec<String>, cwd: Option<String> },
  Build { run: String, output: Option<String>, cwd: Option<String> },
}
"#],
  },
  Sample {
    rule: r#"A check gate settles its attempt through the same outcome path"#,
    value: r#"Event::Checked \{ answer, cap \}"#,
    passes: &[r#"  let event = if gate == Gate::Review { Event::Reviewed { answer, cap } } else { Event::Checked { answer, cap } };
"#],
    fails: &[r#"  Gate::Check | Gate::Build => check::check_outcome(state, attempt),
"#],
  },
  Sample {
    rule: r#"Progression keeps one active entry as one field"#,
    value: r#"active: Vec<"#,
    passes: &[r#"  active: Option<usize>,
"#],
    fails: &[r#"  active: Vec<usize>,
"#],
  },
  Sample {
    rule: r#"Exit codes, hint and next"#,
    value: r#"let mut lines = hint_lines\(&hint\);\s*lines\.push\(format!\(\"next: \{\}\", next\)\);"#,
    passes: &[r#"  let mut lines = hint_lines(&hint);
  lines.push(format!("next: {}", next));
"#],
    fails: &[r#"  let mut lines = hint_lines(&hint);
  lines.push(next);
"#],
  },
  Sample {
    rule: r#"A Cargo workspace"#,
    value: r#"^\[package\]"#,
    passes: &[r#"[workspace]
members = ["crates/saga"]
"#],
    fails: &[r#"[package]
name = "saga"
"#],
  },
  Sample {
    rule: r#"Files over SQLite for saga's state"#,
    value: r#"(?i)sqlite"#,
    passes: &[r#"state sits in .saga/state/<name>.toml
"#],
    fails: &[r#"state sits in an SQLite database
"#],
  },
  Sample {
    rule: r#"The README first"#,
    value: r#"saga = "contract"[\s\S]*saga = "tdd-checked""#,
    passes: &[r#"saga = "contract"

[[step]]
saga = "tdd-checked"
"#],
    fails: &[r#"saga = "tdd-checked"

[[step]]
saga = "contract"
"#],
  },
  Sample {
    rule: r#"Pinned line formats"#,
    value: r#"saga current --saga <name>`: [^\n]*lines starting `running: `, `round: `, `goal: `, `check: `, `finding: ` and `next: `"#,
    passes: &[
      r#"  - `saga current --saga <name>`: a first line, then lines starting `running: `, `round: `, `goal: `, `check: `, `finding: ` and `next: `, one block.
"#,
    ],
    fails: &[r#"  - `saga current --saga <name>`: a first line, then lines starting `running: `, `round: `, `goal: `, `check: `, `next: `, one block.
"#],
  },
  Sample {
    rule: r#"No legacy handling"#,
    value: r#"(?i)older[ ](saga|version|format)"#,
    passes: &[r#"an older step
"#],
    fails: &[r#"reads an older saga file
"#],
  },
  Sample {
    rule: r#"No legacy handling"#,
    value: r#"(?i)previous[ ](saga|version|format)"#,
    passes: &[r#"the previous step
"#],
    fails: &[r#"keeps the previous format
"#],
  },
  Sample {
    rule: r#"No legacy handling"#,
    value: r#"(?i)legacy"#,
    passes: &[r#"the ledger
"#],
    fails: &[r#"legacy state
"#],
  },
  Sample {
    rule: r#"No legacy handling"#,
    value: r#"(?i)backwards?[ -]compat"#,
    passes: &[r#"compares backward
"#],
    fails: &[r#"backwards compatible
"#],
  },
  Sample {
    rule: r#"No legacy handling"#,
    value: r#"(?i)deprecat"#,
    passes: &[r#"precise
"#],
    fails: &[r#"deprecated flag
"#],
  },
  Sample {
    rule: r#"No legacy handling"#,
    value: r#"(?i)migrat(e|ion)"#,
    passes: &[r#"a migrant bird
"#],
    fails: &[r#"migrate old state
"#],
  },
  Sample {
    rule: r#"No legacy handling"#,
    value: r#"(?i)no longer (written|used|supported)"#,
    passes: &[r#"no longer than a line
"#],
    fails: &[r#"no longer supported
"#],
  },
  Sample {
    rule: r#"No upgrade paths"#,
    value: r#"(?i)upgrade (old|the old|from)"#,
    passes: &[r#"saga update brings the release
"#],
    fails: &[r#"upgrade from version 2
"#],
  },
  Sample {
    rule: r#"No upgrade paths"#,
    value: r#"(?i)convert(s|ed)? (old|the old)"#,
    passes: &[r#"converts each line
"#],
    fails: &[r#"converts old state
"#],
  },
  Sample {
    rule: r#"Code split by area"#,
    value: r#"^mod commands \{"#,
    passes: &[r#"mod config;
mod commands {
"#],
    fails: &[r#"mod config;
  mod commands {
"#],
  },
  Sample {
    rule: r#"Code split by area"#,
    value: r#"^mod trust \{"#,
    passes: &[r#"mod trust {
  pub mod sign;
}
"#],
    fails: &[r#"use trust::sign;
"#],
  },
  Sample {
    rule: r#"Composable domains, each a pure core"#,
    value: r#"std::fs::|std::process::"#,
    passes: &[r#"use crate::store;
"#],
    fails: &[r#"let text = std::fs::read_to_string(path)?;
"#],
  },
  Sample {
    rule: r#"Advance starts every agent, briefed by saga alone"#,
    value: r#"\["review""#,
    passes: &[r#"args(["advance"])
"#],
    fails: &[r#"args(["review", "--saga"])
"#],
  },
  Sample {
    rule: r#"Advance starts every agent, briefed by saga alone"#,
    value: r#""--context""#,
    passes: &[r#"args(["--saga", name])
"#],
    fails: &[r#"args(["--context", brief])
"#],
  },
  Sample {
    rule: r#"The agent gate is a command"#,
    value: r#"None => \(pinned\.review, tools\.as_ref\(\)\.and_then\(\|tools\| tools\.get\(crate::config::REVIEW\)\)\)"#,
    passes: &[r#"    None => (pinned.review, tools.as_ref().and_then(|tools| tools.get(crate::config::REVIEW))),
"#],
    fails: &[r#"    None => (pinned.review, None),
"#],
  },
  Sample {
    rule: r#"The agent gate is a command"#,
    value: r#"Command::new\("(claude|codex|agy|gemini|opencode)""#,
    passes: &[r#"Command::new("sh")
"#],
    fails: &[r#"Command::new("codex")
"#],
  },
  Sample {
    rule: r#"One tab per running saga"#,
    value: r#"for saga in sagas \{\s*listed_tabs\.push\(SagaTab \{ project: project\.clone\(\), saga: saga\.name \}\)"#,
    passes: &[r#"  for saga in sagas {
    listed_tabs.push(SagaTab { project: project.clone(), saga: saga.name })
"#],
    fails: &[r#"  for saga in sagas {
    tabs.push(saga.name)
"#],
  },
  Sample {
    rule: r#"Dialog first, inline after Esc"#,
    value: r#"fn close_dialogs[\s\S]*?sign_off::dismissal\(open\.as_ref\(\)\)[\s\S]*?self\.record_dismissal\(cx\)"#,
    passes: &[r#"fn close_dialogs(&mut self, cx: &mut Context<Self>) {
  if sign_off::dismissal(open.as_ref()) {
    self.record_dismissal(cx);
  }
}
"#],
    fails: &[r#"fn close_dialogs(&mut self, cx: &mut Context<Self>) {
  if sign_off::dismissal(open.as_ref()) {
  }
}
"#],
  },
  Sample {
    rule: r#"Requests open as dialogs too"#,
    value: r#"fn waiting_now[\s\S]*?for \(project, filed\) in &self\.others[\s\S]*?DialogTarget::Request \{[\s\S]*?now\.push\(Waited \{[\s\S]*?target,"#,
    passes: &[r#"fn waiting_now(&self) -> Vec<Waited> {
  for (project, filed) in &self.others {
    let target = DialogTarget::Request { project, filed };
    now.push(Waited {
      target,
"#],
    fails: &[r#"fn waiting_now(&self) -> Vec<Waited> {
  for filed in &self.mine {
    let target = DialogTarget::Request { project, filed };
    now.push(Waited {
      target,
"#],
  },
  Sample {
    rule: r#"Requests open as dialogs too"#,
    value: r#"fn open_new_sign_off[\s\S]*?self\.open_dialog\(opened\.target\.clone\(\), cx\)"#,
    passes: &[r#"fn open_new_sign_off(&mut self, cx: &mut Context<Self>) {
  self.open_dialog(opened.target.clone(), cx);
}
"#],
    fails: &[r#"fn open_new_sign_off(&mut self) {
  self.inline = true;
}
"#],
  },
  Sample {
    rule: r#"Requests open as dialogs too"#,
    value: r#"fn close_dialogs[\s\S]*?sign_off::dismissal\(open\.as_ref\(\)\)[\s\S]*?self\.record_dismissal\(cx\)"#,
    passes: &[r#"fn close_dialogs(&mut self, cx: &mut Context<Self>) {
  if sign_off::dismissal(open.as_ref()) {
    self.record_dismissal(cx);
  }
}
"#],
    fails: &[r#"fn close_dialogs(&mut self, cx: &mut Context<Self>) {
  if true {
    self.record_dismissal(cx);
  }
}
"#],
  },
  Sample {
    rule: r#"The tab bar always shows"#,
    value: r#"fn bar_shown\(tabs: usize\) -> bool \{\s*tabs > 0"#,
    passes: &[r#"fn bar_shown(tabs: usize) -> bool {
  tabs > 0
}
"#],
    fails: &[r#"fn bar_shown(tabs: usize) -> bool {
  tabs > 1
}
"#],
  },
  Sample {
    rule: r#"The sidebar spaces with padding alone"#,
    value: r#"\.m[tblrxy]?\("#,
    passes: &[r#"div().p_2().pt(px(4.))
"#],
    fails: &[r#"div().mt(px(4.))
"#],
  },
  Sample {
    rule: r#"The status bar sits on the dark panel"#,
    value: r#"fn band_shade\(\) -> Rgba \{\s*gpui::rgb\(PANEL\)"#,
    passes: &[r#"fn band_shade() -> Rgba {
  gpui::rgb(PANEL)
}
"#],
    fails: &[r#"fn band_shade() -> Rgba {
  gpui::rgb(SURFACE)
}
"#],
  },
  Sample {
    rule: r#"The screenshot comparison is an agent review"#,
    value: r#"goal = "Compare each screenshot in \.saga/screens/ with its design in \.saga/design/[^\n]*\n(#[^\n]*\n)*check = \{ gate = "agent_review" \}"#,
    passes: &[r#"[[step]]
goal = "Compare each screenshot in .saga/screens/ with its design in .saga/design/, naming each difference"
# the reviewer judges
check = { gate = "agent_review" }
"#],
    fails: &[r#"[[step]]
goal = "Compare each screenshot in .saga/screens/ with its design in .saga/design/, naming each difference"
# the reviewer judges
check = { gate = "user_review" }
"#],
  },
  Sample {
    rule: r#"Agent text draws as printed, while a Markdown file's diff colors as code"#,
    value: r#"(?i)pulldown|comrak|render_?markdown|markdown_?to_|parse_?markdown"#,
    passes: &[r#"let lines = text.lines();
"#],
    fails: &[r#"use pulldown_cmark::Parser;
"#],
  },
  Sample {
    rule: r#"Agent text draws as printed, while a Markdown file's diff colors as code"#,
    value: r#"CODE_RATIO"#,
    passes: &[r#"const CODE_FONT: &str = "JetBrains Mono";
"#],
    fails: &[r#"const CODE_RATIO: f32 = 0.5;
"#],
  },
  Sample {
    rule: r#"The run log takes no markdown renderer"#,
    value: r#"(?i)markdown"#,
    passes: &[r#"draws each line as printed
"#],
    fails: &[r#"renders Markdown
"#],
  },
  Sample {
    rule: r#"Rust code holds no comments but upstream URLs"#,
    value: r#"(^|[^:/"])//($|[^/! \n]| ($|[^h])| h($|[^t])| ht($|[^t])| htt($|[^p])| http($|[^s:])| https($|[^:])| https?:($|[^/]|/($|[^/]))| https?://[^ \t\n]*[ \t]+[^ \t\n]| https?://[^ \t\n]*[^0-9 \t\n][ \t]*$| https?://[ \t]*$| https?://[^ \t\n]*[^/0-9 \t\n][0-9]+[ \t]*$| https?:/[^ \t\n]*(/[^/ \t\n]*[^/ \t\nsl]|/ssues|/[^/ \t\n]*[^/ \t\ni]ssues|/sues|/[^/ \t\n]*[^/ \t\ns]sues|/ues|/[^/ \t\n]*[^/ \t\ns]ues|/es|/[^/ \t\n]*[^/ \t\nu]es|/s|/[^/ \t\n]*[^/ \t\ne]s|/[^/ \t\n]+issues|/ull|/[^/ \t\n]*[^/ \t\np]ull|/ll|/[^/ \t\n]*[^/ \t\nu]ll|/l|/[^/ \t\n]*[^/ \t\nl]l|/[^/ \t\n]+pull)/[0-9]+[ \t]*$)"#,
    passes: &[
      r#"let url = "https://example.com";
"#,
      r#"// https://github.com/zed-industries/zed/issues/123
fn a() {}
"#,
      r#"  // https://github.com/rust-lang/rust/pull/42
"#,
      r#"//! crate docs
"#,
      r#"/// item docs
"#,
    ],
    fails: &[
      r#"// a note
"#,
      r#"// https://example.com/page
"#,
      r#"// https://github.com/a/b/issues/12 explains it
"#,
      r#"// https://github.com/a/b/commit/12
"#,
      r#"// see https://github.com/a/b/issues/1
"#,
      r#"// http
"#,
    ],
  },
];

#[test]
fn every_pattern_claim_in_canon_has_samples_that_pass_and_samples_that_fail() {
  for (title, value, _) in pattern_claims() {
    let found = sample_of(&title, &value);
    assert_eq!(found.len(), 1, "{}: {}", title, value);
    assert!(!found[0].passes.is_empty() && !found[0].fails.is_empty(), "{}: {} needs passes and fails samples", title, value);
  }
}

#[test]
fn every_sample_names_a_pattern_claim_canon_holds() {
  let claims = pattern_claims();
  for sample in SAMPLES {
    assert!(
      claims.iter().any(|(title, value, _)| title == sample.rule && value == sample.value),
      "{}: {} names no claim in canon.toml",
      sample.rule,
      sample.value
    );
  }
}

#[test]
fn every_pattern_accepts_its_passes_samples_and_refuses_its_fails_samples() {
  for (title, value, required) in pattern_claims() {
    let pattern = Regex::new(&format!("(?m){}", value)).unwrap_or_else(|error| panic!("{}: {}", title, error));
    for sample in sample_of(&title, &value) {
      for text in sample.passes {
        assert_eq!(pattern.is_match(text), required, "{}: {} refuses its passes sample {:?}", title, value, text);
      }
      for text in sample.fails {
        assert_eq!(pattern.is_match(text), !required, "{}: {} accepts its fails sample {:?}", title, value, text);
      }
    }
  }
}

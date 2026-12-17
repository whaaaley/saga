use regex::Regex;

struct Pattern {
  value: &'static str,
  matches: &'static [&'static str],
  non_matches: &'static [&'static str],
}

const PATTERNS: &[Pattern] = &[
  Pattern {
    value: "^use (toml|std::fs)",
    matches: &["use toml::Table;", "use std::fs;"],
    non_matches: &["use regex::Regex;", "    value: r\"toml::from_str(&text)\""],
  },
  Pattern {
    value: r#"\.\./\.\./[^"\n]*\.md""#,
    matches: &[
      "fs::read_to_string(Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../README.md\"))\n",
      "fs::read_to_string(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../docs/setup.md\"))\n",
    ],
    non_matches: &[
      "project.write(\"PLAN.md\", \"\");\n",
      "openable(\"../outside.md\", &project)\n",
      "fs::read_to_string(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../canon.toml\"))\n",
    ],
  },
  Pattern {
    value: r#"repo\(\)\.join\("[^"\n]*\.md""#,
    matches: &["repo().join(\"docs/agent-interface.md\")\n", "repo().join(\"SKILL.md\")\n"],
    non_matches: &["repo().join(\"canon.toml\")\n", "root.join(\"README.md\")\n"],
  },
  Pattern {
    value: r"\A[^#]*\[\[rule\]\]",
    matches: &["version = 3\n\n[[rule]]\ntitle = \"x\"\n"],
    non_matches: &["# Agents\n\n[[rule]]\ntitle = \"x\"\n"],
  },
  Pattern {
    value: "CLAUDE_",
    matches: &["let id = env::var(\"CLAUDE_SESSION_ID\");\n"],
    non_matches: &["let dir = env::var(\"SAGA_REVIEW_DIR\");\n"],
  },
  Pattern {
    value: r"\.claude/",
    matches: &["write ~/.claude/settings.json\n"],
    non_matches: &["read ~/.config/saga/config.toml\n"],
  },
  Pattern {
    value: r"(?i)\bparity\b",
    matches: &["run Parity before saga\n"],
    non_matches: &["the disparity in counts\n"],
  },
  Pattern {
    value: r"(?i)\bcrush\b",
    matches: &["hand it to Crush\n"],
    non_matches: &["crushed ice\n"],
  },
  Pattern {
    value: "decide (check|decide)",
    matches: &["run decide check first\n"],
    non_matches: &["saga decide <id> accept\n"],
  },
  Pattern {
    value: r"(?s)request_folder\(\)[^\n]{0,80}\n?[^\n]{0,80}\.parent\(\)",
    matches: &["let root = request_folder()\n  .parent();\n"],
    non_matches: &["let folder = request_folder();\nlet name = folder.join(\"a\");\n"],
  },
  Pattern {
    value: r"(?i)\b(bwrap|bubblewrap|landlock|seccomp)\b",
    matches: &["Command::new(\"bwrap\")\n"],
    non_matches: &["Command::new(\"sh\")\n"],
  },
  Pattern {
    value: "serde_json::from_str",
    matches: &["serde_json::from_str(&text)\n"],
    non_matches: &["toml::from_str(&text)\n"],
  },
  Pattern {
    value: r"(?s)pub\(crate\) enum Check \{\s*Command \{ run: String, output: Option<String>, cwd: Option<String> \},\s*Exists \{ path: String, cwd: Option<String> \},\s*Updated \{ path: String, cwd: Option<String> \},\s*Sections \{ path: String, sections: Vec<String>, cwd: Option<String> \},\s*Build \{ run: String, output: Option<String>, cwd: Option<String> \},\s*Verdict \{\},\s*\}",
    matches: &[
      "pub(crate) enum Check {\n  Command { run: String, output: Option<String>, cwd: Option<String> },\n  Exists { path: String, cwd: Option<String> },\n  Updated { path: String, cwd: Option<String> },\n  Sections { path: String, sections: Vec<String>, cwd: Option<String> },\n  Build { run: String, output: Option<String>, cwd: Option<String> },\n  Verdict {},\n}\n",
    ],
    non_matches: &[
      "pub(crate) enum Check {\n  Command { run: String, output: Option<String>, cwd: Option<String> },\n  Exists { path: String, cwd: Option<String> },\n  Updated { path: String, cwd: Option<String> },\n  Sections { path: String, sections: Vec<String>, cwd: Option<String> },\n  Build { run: String, output: Option<String>, cwd: Option<String> },\n}\n",
    ],
  },
  Pattern {
    value: r"Event::Checked \{ answer, cap \}",
    matches: &["  let event = if gate == Gate::Review { Event::Reviewed { answer, cap } } else { Event::Checked { answer, cap } };\n"],
    non_matches: &["  Gate::Check | Gate::Build => check::check_outcome(state, attempt),\n"],
  },
  Pattern {
    value: "active: Vec<",
    matches: &["  active: Vec<usize>,\n"],
    non_matches: &["  active: Option<usize>,\n"],
  },
  Pattern {
    value: r#"let mut lines = hint_lines\(&hint\);\s*lines\.push\(format!\(\"next: \{\}\", next\)\);"#,
    matches: &["  let mut lines = hint_lines(&hint);\n  lines.push(format!(\"next: {}\", next));\n"],
    non_matches: &["  let mut lines = hint_lines(&hint);\n  lines.push(next);\n"],
  },
  Pattern {
    value: r"^\[package\]",
    matches: &["[package]\nname = \"saga\"\n"],
    non_matches: &["[workspace]\nmembers = [\"crates/saga\"]\n"],
  },
  Pattern {
    value: "(?i)sqlite",
    matches: &["state sits in an SQLite database\n"],
    non_matches: &["state sits in .saga/state/<name>.toml\n"],
  },
  Pattern {
    value: r#"saga = "contract"[\s\S]*saga = "tdd-checked""#,
    matches: &["saga = \"contract\"\n\n[[step]]\nsaga = \"tdd-checked\"\n"],
    non_matches: &["saga = \"tdd-checked\"\n\n[[step]]\nsaga = \"contract\"\n"],
  },
  Pattern {
    value: r"saga current --saga <name>`: [^\n]*lines starting `running: `, `round: `, `goal: `, `check: `, `finding: ` and `next: `",
    matches: &["  - `saga current --saga <name>`: a first line, then lines starting `running: `, `round: `, `goal: `, `check: `, `finding: ` and `next: `, one block.\n"],
    non_matches: &["  - `saga current --saga <name>`: a first line, then lines starting `running: `, `round: `, `goal: `, `check: `, `next: `, one block.\n"],
  },
  Pattern {
    value: "(?i)older[ ](saga|version|format)",
    matches: &["reads an older saga file\n"],
    non_matches: &["an older step\n"],
  },
  Pattern {
    value: "(?i)previous[ ](saga|version|format)",
    matches: &["keeps the previous format\n"],
    non_matches: &["the previous step\n"],
  },
  Pattern {
    value: "(?i)legacy",
    matches: &["legacy state\n"],
    non_matches: &["the ledger\n"],
  },
  Pattern {
    value: "(?i)backwards?[ -]compat",
    matches: &["backwards compatible\n"],
    non_matches: &["compares backward\n"],
  },
  Pattern {
    value: "(?i)deprecat",
    matches: &["deprecated flag\n"],
    non_matches: &["precise\n"],
  },
  Pattern {
    value: "(?i)migrat(e|ion)",
    matches: &["migrate old state\n"],
    non_matches: &["a migrant bird\n"],
  },
  Pattern {
    value: "(?i)no longer (written|used|supported)",
    matches: &["no longer supported\n"],
    non_matches: &["no longer than a line\n"],
  },
  Pattern {
    value: "(?i)upgrade (old|the old|from)",
    matches: &["upgrade from version 2\n"],
    non_matches: &["saga update brings the release\n"],
  },
  Pattern {
    value: "(?i)convert(s|ed)? (old|the old)",
    matches: &["converts old state\n"],
    non_matches: &["converts each line\n"],
  },
  Pattern {
    value: r"^mod commands \{",
    matches: &["mod config;\nmod commands {\n"],
    non_matches: &["mod config;\n  mod commands {\n"],
  },
  Pattern {
    value: r"^mod trust \{",
    matches: &["mod trust {\n  pub mod sign;\n}\n"],
    non_matches: &["use trust::sign;\n"],
  },
  Pattern {
    value: "std::fs::|std::process::",
    matches: &["let text = std::fs::read_to_string(path)?;\n"],
    non_matches: &["use crate::store;\n"],
  },
  Pattern {
    value: r#"\["review""#,
    matches: &["args([\"review\", \"--saga\"])\n"],
    non_matches: &["args([\"advance\"])\n"],
  },
  Pattern {
    value: "\"--context\"",
    matches: &["args([\"--context\", brief])\n"],
    non_matches: &["args([\"--saga\", name])\n"],
  },
  Pattern {
    value: r"None => \(pinned\.review, tools\.as_ref\(\)\.and_then\(\|tools\| tools\.get\(crate::config::REVIEW\)\)\)",
    matches: &["    None => (pinned.review, tools.as_ref().and_then(|tools| tools.get(crate::config::REVIEW))),\n"],
    non_matches: &["    None => (pinned.review, None),\n"],
  },
  Pattern {
    value: r#"Command::new\("(claude|codex|agy|gemini|opencode)""#,
    matches: &["Command::new(\"codex\")\n"],
    non_matches: &["Command::new(\"sh\")\n"],
  },
  Pattern {
    value: r"for saga in sagas \{\s*listed_tabs\.push\(SagaTab \{ project: project\.clone\(\), saga: saga\.name \}\)",
    matches: &["  for saga in sagas {\n    listed_tabs.push(SagaTab { project: project.clone(), saga: saga.name })\n"],
    non_matches: &["  for saga in sagas {\n    tabs.push(saga.name)\n"],
  },
  Pattern {
    value: r"fn close_dialogs[\s\S]*?sign_off::dismissal\(open\.as_ref\(\)\)[\s\S]*?self\.record_dismissal\(cx\)",
    matches: &["fn close_dialogs(&mut self, cx: &mut Context<Self>) {\n  if sign_off::dismissal(open.as_ref()) {\n    self.record_dismissal(cx);\n  }\n}\n"],
    non_matches: &["fn close_dialogs(&mut self, cx: &mut Context<Self>) {\n  if sign_off::dismissal(open.as_ref()) {\n  }\n}\n"],
  },
  Pattern {
    value: r"fn waiting_now[\s\S]*?for \(project, filed\) in &self\.others[\s\S]*?DialogTarget::Request \{[\s\S]*?now\.push\(Waited \{[\s\S]*?target,",
    matches: &["fn waiting_now(&self) -> Vec<Waited> {\n  for (project, filed) in &self.others {\n    let target = DialogTarget::Request { project, filed };\n    now.push(Waited {\n      target,\n"],
    non_matches: &["fn waiting_now(&self) -> Vec<Waited> {\n  for filed in &self.mine {\n    let target = DialogTarget::Request { project, filed };\n    now.push(Waited {\n      target,\n"],
  },
  Pattern {
    value: r"fn open_new_sign_off[\s\S]*?self\.open_dialog\(opened\.target\.clone\(\), cx\)",
    matches: &["fn open_new_sign_off(&mut self, cx: &mut Context<Self>) {\n  self.open_dialog(opened.target.clone(), cx);\n}\n"],
    non_matches: &["fn open_new_sign_off(&mut self) {\n  self.inline = true;\n}\n"],
  },
  Pattern {
    value: r"fn close_dialogs[\s\S]*?sign_off::dismissal\(open\.as_ref\(\)\)[\s\S]*?self\.record_dismissal\(cx\)",
    matches: &["fn close_dialogs(&mut self, cx: &mut Context<Self>) {\n  if sign_off::dismissal(open.as_ref()) {\n    self.record_dismissal(cx);\n  }\n}\n"],
    non_matches: &["fn close_dialogs(&mut self, cx: &mut Context<Self>) {\n  if true {\n    self.record_dismissal(cx);\n  }\n}\n"],
  },
  Pattern {
    value: r"fn bar_shown\(tabs: usize\) -> bool \{\s*tabs > 0",
    matches: &["fn bar_shown(tabs: usize) -> bool {\n  tabs > 0\n}\n"],
    non_matches: &["fn bar_shown(tabs: usize) -> bool {\n  tabs > 1\n}\n"],
  },
  Pattern {
    value: r"\.m[tblrxy]?\(",
    matches: &["div().mt(px(4.))\n"],
    non_matches: &["div().p_2().pt(px(4.))\n"],
  },
  Pattern {
    value: r"fn band_shade\(\) -> Rgba \{\s*gpui::rgb\(PANEL\)",
    matches: &["fn band_shade() -> Rgba {\n  gpui::rgb(PANEL)\n}\n"],
    non_matches: &["fn band_shade() -> Rgba {\n  gpui::rgb(SURFACE)\n}\n"],
  },
  Pattern {
    value: r#"goal = "Compare each screenshot in \.saga/screens/ with its design in \.saga/design/[^\n]*\n(#[^\n]*\n)*check = \{ gate = "agent_review" \}"#,
    matches: &["[[step]]\ngoal = \"Compare each screenshot in .saga/screens/ with its design in .saga/design/, naming each difference\"\n# the reviewer judges\ncheck = { gate = \"agent_review\" }\n"],
    non_matches: &["[[step]]\ngoal = \"Compare each screenshot in .saga/screens/ with its design in .saga/design/, naming each difference\"\n# the reviewer judges\ncheck = { gate = \"user_review\" }\n"],
  },
  Pattern {
    value: "(?i)pulldown|comrak|render_?markdown|markdown_?to_|parse_?markdown",
    matches: &["use pulldown_cmark::Parser;\n"],
    non_matches: &["let lines = text.lines();\n"],
  },
  Pattern {
    value: "CODE_RATIO",
    matches: &["const CODE_RATIO: f32 = 0.5;\n"],
    non_matches: &["const CODE_FONT: &str = \"JetBrains Mono\";\n"],
  },
  Pattern {
    value: "(?i)markdown",
    matches: &["renders Markdown\n"],
    non_matches: &["draws each line as printed\n"],
  },
  Pattern {
    value: r#"(^|[^:/"])//($|[^/! \n]| ($|[^h])| h($|[^t])| ht($|[^t])| htt($|[^p])| http($|[^s:])| https($|[^:])| https?:($|[^/]|/($|[^/]))| https?://[^ \t\n]*[ \t]+[^ \t\n]| https?://[^ \t\n]*[^0-9 \t\n][ \t]*$| https?://[ \t]*$| https?://[^ \t\n]*[^/0-9 \t\n][0-9]+[ \t]*$| https?:/[^ \t\n]*(/[^/ \t\n]*[^/ \t\nsl]|/ssues|/[^/ \t\n]*[^/ \t\ni]ssues|/sues|/[^/ \t\n]*[^/ \t\ns]sues|/ues|/[^/ \t\n]*[^/ \t\ns]ues|/es|/[^/ \t\n]*[^/ \t\nu]es|/s|/[^/ \t\n]*[^/ \t\ne]s|/[^/ \t\n]+issues|/ull|/[^/ \t\n]*[^/ \t\np]ull|/ll|/[^/ \t\n]*[^/ \t\nu]ll|/l|/[^/ \t\n]*[^/ \t\nl]l|/[^/ \t\n]+pull)/[0-9]+[ \t]*$)"#,
    matches: &[
      "// a note\n",
      "// https://example.com/page\n",
      "// https://github.com/a/b/issues/12 explains it\n",
      "// https://github.com/a/b/commit/12\n",
      "// see https://github.com/a/b/issues/1\n",
      "// http\n",
    ],
    non_matches: &[
      "let url = \"https://example.com\";\n",
      "// https://github.com/zed-industries/zed/issues/123\nfn a() {}\n",
      "  // https://github.com/rust-lang/rust/pull/42\n",
      "//! crate docs\n",
      "/// item docs\n",
    ],
  },
];

#[test]
fn every_canon_pattern_matches_its_samples() {
  for pattern in PATTERNS {
    let compiled = Regex::new(&format!("(?m){}", pattern.value)).unwrap_or_else(|error| panic!("{}: {}", pattern.value, error));
    assert!(!pattern.matches.is_empty() && !pattern.non_matches.is_empty(), "{} needs samples it matches and samples it does not", pattern.value);
    for text in pattern.matches {
      assert!(compiled.is_match(text), "{} does not match {:?}", pattern.value, text);
    }
    for text in pattern.non_matches {
      assert!(!compiled.is_match(text), "{} matches {:?}", pattern.value, text);
    }
  }
}

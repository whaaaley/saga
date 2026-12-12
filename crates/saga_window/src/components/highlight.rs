use crate::style::{MUTED, TEXT};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;
use syntect::easy::ScopeRangeIterator;
use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

// A run of a line's text, by byte range, and the palette color it draws in.
pub type Span = (std::ops::Range<usize>, u32);

// One Dark's syntax colors.
const KEYWORD: u32 = 0xC678DD;
const STRING: u32 = 0x98C379;
const COMMENT: u32 = 0x5C6370;
const NUMBER: u32 = 0xD19A66;
const FUNCTION: u32 = 0x61AFEF;
const TYPE: u32 = 0xE5C07B;

// The color a capture or scope name takes by its first part, the text color for any other.
fn tone(name: &str) -> u32 {
  match name.split('.').next().unwrap_or(name) {
    "keyword" | "storage" => KEYWORD,
    "string" => STRING,
    "comment" => COMMENT,
    "number" | "constant" | "boolean" => NUMBER,
    "function" => FUNCTION,
    "type" => TYPE,
    "punctuation" | "operator" => MUTED,
    _ => TEXT,
  }
}

// Each language the window highlights, by the name `language` gives it, and its grammar and queries.
const LANGUAGES: [&str; 5] = ["rust", "typescript", "tsx", "toml", "markdown"];

fn configuration(language: &str) -> Option<HighlightConfiguration> {
  let typescript = [tree_sitter_typescript::HIGHLIGHTS_QUERY, tree_sitter_javascript::HIGHLIGHT_QUERY].join("\n");
  let tsx = [typescript.as_str(), tree_sitter_javascript::JSX_HIGHLIGHT_QUERY].join("\n");
  let (grammar, query): (tree_sitter::Language, &str) = match language {
    "rust" => (tree_sitter_rust::LANGUAGE.into(), tree_sitter_rust::HIGHLIGHTS_QUERY),
    "typescript" => (tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(), &typescript),
    "tsx" => (tree_sitter_typescript::LANGUAGE_TSX.into(), &tsx),
    "toml" => (tree_sitter_toml_ng::LANGUAGE.into(), tree_sitter_toml_ng::HIGHLIGHTS_QUERY),
    "markdown" => (tree_sitter_md::LANGUAGE.into(), tree_sitter_md::HIGHLIGHT_QUERY_BLOCK),
    _ => return None,
  };
  let mut built = HighlightConfiguration::new(grammar, language, query, "", "").ok()?;
  let names: Vec<String> = built.names().iter().map(|name| String::from(*name)).collect();
  built.configure(&names);
  Some(built)
}

// Each language's configuration and its captures' colors, built once on first use.
fn configured(language: &str) -> Option<&'static (HighlightConfiguration, Vec<u32>)> {
  static BUILT: OnceLock<HashMap<&'static str, (HighlightConfiguration, Vec<u32>)>> = OnceLock::new();
  let built = BUILT.get_or_init(|| {
    let each = LANGUAGES.iter().filter_map(|name| {
      let found = configuration(name)?;
      let colors = found.names().iter().map(|capture| tone(capture)).collect();
      Some((*name, (found, colors)))
    });
    each.collect()
  });
  built.get(language)
}

// The language a path's extension names, none for one the window does not know.
pub fn language(path: &str) -> Option<&'static str> {
  let (_, extension) = path.rsplit_once('.')?;
  match extension {
    "rs" => Some("rust"),
    "ts" | "mts" | "cts" => Some("typescript"),
    "tsx" => Some("tsx"),
    "toml" => Some("toml"),
    "md" => Some("markdown"),
    _ => None,
  }
}

// The path a run-log line names: the text after `Edit ` or `+++ `, a leading `b/` dropped, up to a tab.
fn named_path(line: &str) -> Option<&str> {
  let path = line.strip_prefix("Edit ").or_else(|| line.strip_prefix("+++ "))?;
  let path = path.split('\t').next().unwrap_or(path);
  Some(path.strip_prefix("b/").unwrap_or(path))
}

// Adds a span, joining it to the last one when they touch and share a color.
fn push(drawn: &mut Vec<Span>, range: std::ops::Range<usize>, color: u32) {
  if range.is_empty() {
    return;
  }
  match drawn.last_mut() {
    Some(last) if last.1 == color && last.0.end == range.start => last.0.end = range.end,
    _ => drawn.push((range, color)),
  }
}

// A text cut into colored spans covering every byte, the innermost capture deciding each.
pub fn spans(text: &str, language: &str) -> Vec<Span> {
  let mut drawn = Vec::new();
  let Some((found, colors)) = configured(language) else {
    push(&mut drawn, 0..text.len(), TEXT);
    return drawn;
  };
  let mut highlighter = Highlighter::new();
  let mut stack: Vec<u32> = Vec::new();
  let mut covered = 0;
  if let Ok(events) = highlighter.highlight(found, text.as_bytes(), None, None, |_| None) {
    for event in events {
      match event {
        Ok(HighlightEvent::HighlightStart(capture)) => stack.push(colors.get(capture.0).copied().unwrap_or(TEXT)),
        Ok(HighlightEvent::HighlightEnd) => {
          stack.pop();
        }
        Ok(HighlightEvent::Source { start, end }) => {
          push(&mut drawn, start..end, stack.last().copied().unwrap_or(TEXT));
          covered = end;
        }
        Err(_) => break,
      }
    }
  }
  push(&mut drawn, covered..text.len(), TEXT);
  drawn
}

// Each line of a text cut into its colored spans, the text highlighted as a whole.
fn lines_spans(lines: &[&str], language: &str) -> Vec<Vec<Span>> {
  let text = lines.join("\n");
  let drawn = spans(&text, language);
  // The first span that may still reach the current line, so each span is passed over once across all lines.
  let mut first = 0;
  let mut start = 0;
  let mut cut_lines = Vec::new();
  for line in lines {
    let end = start + line.len();
    while drawn.get(first).is_some_and(|(range, _)| range.end <= start) {
      first += 1;
    }
    let mut cut = Vec::new();
    for (range, color) in drawn[first..].iter().take_while(|(range, _)| range.start < end) {
      push(&mut cut, range.start.max(start) - start..range.end.min(end) - start, *color);
    }
    cut_lines.push(cut);
    start = end + 1;
  }
  cut_lines
}

// The text of the file `path` names inside `project`, none for a path leaving it or a file it cannot read.
fn project_file(project: &Path, path: &str) -> Option<String> {
  if project.as_os_str().is_empty() {
    return None;
  }
  let root = project.canonicalize().ok()?;
  let file = root.join(path).canonicalize().ok()?;
  if !file.starts_with(&root) || !file.is_file() {
    return None;
  }
  std::fs::read_to_string(file).ok()
}

// The new side's first line number a hunk header gives, as `+<new>` in `@@ -1,2 +<new>,3 @@`.
fn new_start(header: &str) -> Option<usize> {
  let (_, after) = header.split_once(" +")?;
  let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
  digits.parse().ok()
}

// A file's lines, each with its spans as the whole file highlights.
type FileLines = Vec<(String, Vec<Span>)>;

// A hunk under way: its language, the old and new lines its header counts still to come, the next new line's number,
// and each side's lines by their index in the log.
struct Hunk {
  language: &'static str,
  left: usize,
  right: usize,
  next: usize,
  old: Vec<(usize, String)>,
  new: Vec<(usize, String, usize)>,
}

// Draws a finished hunk's lines: each side highlighted as a whole, and an added or context line the file on disk still
// holds as printed taking the file's own spans at that line.
fn finish(hunk: Hunk, file: Option<&FileLines>, drawn: &mut [Option<Vec<Span>>]) {
  let old: Vec<&str> = hunk.old.iter().map(|(_, code)| code.as_str()).collect();
  for ((at, _), spans) in hunk.old.iter().zip(lines_spans(&old, hunk.language)) {
    drawn[*at] = Some(spans);
  }
  let new: Vec<&str> = hunk.new.iter().map(|(_, code, _)| code.as_str()).collect();
  for ((at, code, number), spans) in hunk.new.iter().zip(lines_spans(&new, hunk.language)) {
    let held = file.and_then(|lines| lines.get(number.wrapping_sub(1))).filter(|(text, _)| text == code);
    drawn[*at] = Some(held.map_or(spans, |(_, spans)| spans.clone()));
  }
}

// Each line of a run's printed text in order: the code spans of a diff line whose file's language is known, from the
// `Edit <path>` or `+++ ` line before its block, and none for prose, a hunk header or a diff of an unknown language.
// Each side of a hunk is highlighted as the file it was, and the file under `project` when it still holds a line.
pub fn log_spans(lines: &[String], project: &Path) -> Vec<Option<Vec<Span>>> {
  let mut drawn: Vec<Option<Vec<Span>>> = vec![None; lines.len()];
  let mut files: HashMap<String, Option<FileLines>> = HashMap::new();
  let mut current: Option<(&'static str, String)> = None;
  let mut hunk: Option<Hunk> = None;
  for (at, line) in lines.iter().enumerate() {
    let (sign, code) = line.split_at(line.chars().next().map_or(0, char::len_utf8));
    let taken = match (sign, hunk.as_mut()) {
      ("\\", Some(_)) => true,
      ("-", Some(open)) if open.left > 0 => {
        open.left -= 1;
        open.old.push((at, String::from(code)));
        true
      }
      ("+", Some(open)) if open.right > 0 => {
        open.right -= 1;
        open.new.push((at, String::from(code), open.next));
        open.next += 1;
        true
      }
      (" ", Some(open)) if open.left > 0 && open.right > 0 => {
        (open.left, open.right) = (open.left - 1, open.right - 1);
        open.old.push((at, String::from(code)));
        open.new.push((at, String::from(code), open.next));
        open.next += 1;
        true
      }
      _ => false,
    };
    if taken {
      continue;
    }
    if let Some(done) = hunk.take() {
      let file = current.as_ref().and_then(|(_, path)| files.get(path)).and_then(Option::as_ref);
      finish(done, file, &mut drawn);
    }
    if line.starts_with("Edit ") || line.starts_with("+++ ") {
      current = named_path(line).and_then(|path| Some((language(path)?, String::from(path))));
      if let Some((found, path)) = &current {
        let read = || {
          let text = project_file(project, path)?;
          let each: Vec<&str> = text.split('\n').collect();
          let spans = lines_spans(&each, found);
          Some(each.into_iter().map(String::from).zip(spans).collect())
        };
        if !files.contains_key(path) {
          let loaded = read();
          files.insert(path.clone(), loaded);
        }
      }
    }
    let counts = super::diff::header(line);
    hunk = current.as_ref().zip(counts).map(|((found, _), (left, right))| Hunk {
      language: found,
      left,
      right,
      next: new_start(line).unwrap_or(1),
      old: Vec::new(),
      new: Vec::new(),
    });
  }
  if let Some(done) = hunk.take() {
    let file = current.as_ref().and_then(|(_, path)| files.get(path)).and_then(Option::as_ref);
    finish(done, file, &mut drawn);
  }
  drawn
}

// The shell syntax bundled in the binary, loaded once on first use.
fn syntaxes() -> &'static SyntaxSet {
  static SET: OnceLock<SyntaxSet> = OnceLock::new();
  SET.get_or_init(SyntaxSet::load_defaults_nonewlines)
}

// A command band's command, after its `$`, cut into shell spans, the innermost scope with a color deciding each.
pub fn command_spans(command: &str) -> Vec<Span> {
  let mut drawn: Vec<Span> = Vec::new();
  let Some(shell) = syntaxes().find_syntax_by_extension("sh") else {
    return drawn;
  };
  let mut parse = ParseState::new(shell);
  let mut stack = ScopeStack::new();
  if let Ok(ops) = parse.parse_line(command, syntaxes()) {
    for (range, op) in ScopeRangeIterator::new(&ops, command) {
      if stack.apply(op).is_err() {
        break;
      }
      let names: Vec<String> = stack.as_slice().iter().map(|scope| scope.build_string()).collect();
      // A comment or string colors everything inside it, its quotes included, and otherwise the innermost colored scope.
      let within = |class: &str| names.iter().any(|name| name.starts_with(class));
      let color = if within("comment") {
        COMMENT
      } else if within("string") {
        STRING
      } else {
        names.iter().rev().map(|name| tone(name)).find(|color| *color != TEXT).unwrap_or(TEXT)
      };
      push(&mut drawn, range, color);
    }
  }
  let covered = drawn.last().map_or(0, |(range, _)| range.end);
  push(&mut drawn, covered..command.len(), TEXT);
  drawn
}

// A line drawn in its spans' colors, the text left in the color around it where no span covers it.
pub fn styled(text: String, spans: &[Span]) -> gpui::StyledText {
  let colored = spans.iter().map(|(range, color)| {
    let style = gpui::HighlightStyle {
      color: Some(gpui::rgb(*color).into()),
      ..gpui::HighlightStyle::default()
    };
    (range.clone(), style)
  });
  let highlights: Vec<_> = colored.collect();
  gpui::StyledText::new(text).with_highlights(highlights)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::{Path, PathBuf};

  // One Dark's syntax colors, as README.md names them.
  const KEYWORD: u32 = 0xC678DD;
  const STRING: u32 = 0x98C379;
  const COMMENT: u32 = 0x5C6370;
  const NUMBER: u32 = 0xD19A66;
  const FUNCTION: u32 = 0x61AFEF;
  const TYPE: u32 = 0xE5C07B;

  fn color_at(drawn: &[Span], at: usize) -> Option<u32> {
    drawn.iter().find(|(range, _)| range.contains(&at)).map(|(_, color)| *color)
  }

  fn color_of(line: &str, language: &str, token: &str) -> Option<u32> {
    color_at(&spans(line, language), line.find(token)?)
  }

  fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|line| String::from(*line)).collect()
  }

  // A project folder of its own holding each file given, by its path under the folder.
  fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("saga-highlight-{}-{}", name, std::process::id()));
    for (path, text) in files {
      let file = folder.join(path);
      std::fs::create_dir_all(file.parent().unwrap_or(&folder)).unwrap();
      std::fs::write(file, text).unwrap();
    }
    std::fs::create_dir_all(&folder).unwrap();
    folder
  }

  fn nowhere() -> &'static Path {
    Path::new("/nonexistent-saga-project")
  }

  #[test]
  fn rust_typescript_toml_and_markdown_paths_name_a_language_and_others_none() {
    let known = ["a.rs", "a.ts", "a.tsx", "a.toml", "a.md"].map(|path| language(path).is_some());
    let unknown = ["a.py", "run.sh", "NOTES", "a.zzq"].map(|path| language(path).is_none());

    assert_eq!((known, unknown), ([true; 5], [true; 4]));
  }

  #[test]
  fn rust_tokens_take_one_dark_colors_by_capture() {
    let rust = language("a.rs").unwrap_or("rust");
    let line = r#"  let label: String = format("round {}", 1); // first"#;

    let drawn = [
      color_of(line, rust, "let"),
      color_of(line, rust, "String"),
      color_of(line, rust, "format"),
      color_of(line, rust, "\"round"),
      color_of(line, rust, "1)"),
      color_of(line, rust, "// first"),
    ];

    assert_eq!(drawn, [Some(KEYWORD), Some(TYPE), Some(FUNCTION), Some(STRING), Some(NUMBER), Some(COMMENT)]);
  }

  #[test]
  fn typescript_tsx_toml_and_markdown_tokens_take_one_dark_colors() {
    let typescript = language("a.ts").unwrap_or("typescript");
    let tsx = language("a.tsx").unwrap_or("tsx");
    let toml = language("a.toml").unwrap_or("toml");
    let markdown = language("a.md").unwrap_or("md");

    let drawn = [
      color_of("const a = 'x'", typescript, "const"),
      color_of("const a = <b>{1}</b>", tsx, "const"),
      color_of(r#"name = "saga""#, toml, "\"saga\""),
      color_of("# Title", markdown, "#"),
    ];

    assert_eq!(drawn, [Some(KEYWORD), Some(KEYWORD), Some(STRING), Some(MUTED)]);
  }

  #[test]
  fn constants_and_booleans_draw_orange_and_operators_muted() {
    let rust = language("a.rs").unwrap_or("rust");
    let line = "let open = *size == 1.5 || true;";

    let drawn = [color_of(line, rust, "1.5"), color_of(line, rust, "true"), color_of(line, rust, "*")];

    assert_eq!(drawn, [Some(NUMBER), Some(NUMBER), Some(MUTED)]);
  }

  #[test]
  fn punctuation_draws_muted_and_a_plain_identifier_in_the_text_color() {
    let rust = language("a.rs").unwrap_or("rust");

    assert_eq!((color_of("  count;", rust, ";"), color_of("  count;", rust, "count")), (Some(MUTED), Some(TEXT)));
  }

  #[test]
  fn every_byte_of_a_line_falls_in_exactly_one_span() {
    for (path, line) in [("a.rs", "fn round(count: usize) -> u32 { 0 }"), ("a.md", "# Title with `code` and *stress*")] {
      let drawn = spans(line, language(path).unwrap_or("none"));
      let ordered = drawn.windows(2).all(|pair| pair[0].0.end == pair[1].0.start);
      let ends = (drawn.first().map(|(range, _)| range.start), drawn.last().map(|(range, _)| range.end));

      assert_eq!((ends, ordered), ((Some(0), Some(line.len())), true), "{}", path);
    }
  }

  #[test]
  fn every_span_of_a_line_holding_multibyte_text_starts_and_ends_on_a_character_boundary() {
    let rust = language("a.rs").unwrap_or("rust");
    let line = r#"let name = "café → ok"; // naïve"#;

    let drawn = spans(line, rust);
    let bounded = drawn.iter().all(|(range, _)| line.is_char_boundary(range.start) && line.is_char_boundary(range.end));

    assert!(bounded, "{:?}", drawn);
  }

  #[test]
  fn a_diff_under_a_rust_edit_line_highlights_its_code_lines_while_the_prose_and_hunk_header_stay_plain() {
    let printed = lines(&["Edit src/a.rs", "@@ -1,1 +1,1 @@", "-let x = 1;", "+let x = 2;", "Done."]);

    let drawn = log_spans(&printed, nowhere());
    let plain: Vec<bool> = drawn.iter().map(Option::is_none).collect();
    let keyword = drawn[3].as_deref().and_then(|spans| color_at(spans, 0));

    assert_eq!((plain, keyword), (vec![true, true, false, false, true], Some(KEYWORD)));
  }

  // The color the first byte of line `at` of the printed lines takes, with the project folder given.
  fn first_color(printed: &[&str], project: &Path, at: usize) -> Option<u32> {
    log_spans(&lines(printed), project)[at].as_deref().and_then(|spans| color_at(spans, 0))
  }

  #[test]
  fn an_added_line_inside_a_block_comment_of_the_file_on_disk_colors_as_a_comment() {
    let folder = project("inside", &[("src/a.rs", "/* opens\nlet x = 1; */\n")]);
    let printed = ["Edit src/a.rs", "@@ -1,0 +2,1 @@", "+let x = 1; */"];

    assert_eq!((first_color(&printed, &folder, 2), first_color(&printed, nowhere(), 2)), (Some(COMMENT), Some(KEYWORD)));
  }

  #[test]
  fn a_context_line_reads_from_the_file_while_a_removed_line_reads_from_the_hunk() {
    let folder = project("sides", &[("src/a.rs", "/* opens\nlet x = 1; */\n")]);
    let printed = ["Edit src/a.rs", "@@ -2,2 +2,1 @@", " let x = 1; */", "-let y = 2;"];

    assert_eq!((first_color(&printed, &folder, 2), first_color(&printed, &folder, 3)), (Some(COMMENT), Some(KEYWORD)));
  }

  #[test]
  fn a_line_the_file_no_longer_holds_as_printed_is_highlighted_from_the_hunk_alone() {
    let folder = project("changed", &[("src/a.rs", "/* opens\nsomething else */\n")]);
    let printed = ["Edit src/a.rs", "@@ -1,0 +2,1 @@", "+let x = 1; */"];

    assert_eq!(first_color(&printed, &folder, 2), Some(KEYWORD));
  }

  #[test]
  fn a_path_through_dot_dot_an_absolute_path_or_a_symlink_leaving_the_project_reads_no_file() {
    let outside = project("outside", &[("a.rs", "/* opens\nlet x = 1; */\n")]);
    let inner = project("inner", &[("keep", "")]);
    std::os::unix::fs::symlink(outside.join("a.rs"), inner.join("linked.rs")).ok();
    let absolute = format!("Edit {}", outside.join("a.rs").display());
    let up = format!("Edit ../saga-highlight-outside-{}/a.rs", std::process::id());

    let drawn = [up.as_str(), absolute.as_str(), "Edit linked.rs"].map(|edit| first_color(&[edit, "@@ -1,0 +2,1 @@", "+let x = 1; */"], &inner, 2));

    assert_eq!(drawn, [Some(KEYWORD); 3]);
  }

  #[test]
  fn a_removed_line_keeps_the_old_side_parse_while_added_lines_keep_the_new_side() {
    let printed = lines(&["Edit src/a.rs", "@@ -1,2 +1,2 @@", "-/* old comment", "+let y = 2;", "-ends */", "+let z = 3;"]);

    let drawn = log_spans(&printed, nowhere());
    let colors: Vec<Option<u32>> = [4, 5].iter().map(|at| drawn[*at].as_deref().and_then(|spans| color_at(spans, 0))).collect();

    assert_eq!(colors, vec![Some(COMMENT), Some(KEYWORD)]);
  }

  #[test]
  fn a_diff_under_an_edit_line_of_an_unknown_language_stays_plain() {
    let printed = lines(&["Edit NOTES", "@@ -1,1 +1,1 @@", "-old", "+new"]);

    assert!(log_spans(&printed, nowhere()).iter().all(Option::is_none));
  }

  #[test]
  fn a_diff_takes_its_language_from_its_file_header_when_no_edit_line_precedes_it() {
    let printed = lines(&["--- a/b.rs", "+++ b/b.rs", "@@ -1,1 +1,1 @@", "+let y = 3;"]);

    assert!(log_spans(&printed, nowhere())[3].is_some());
  }

  #[test]
  fn a_command_band_command_takes_one_dark_colors() {
    let command = r#"if true; then tail "-3"; fi"#;

    let drawn = command_spans(command);

    assert_eq!((color_at(&drawn, 0), color_at(&drawn, command.find('"').unwrap_or(0))), (Some(KEYWORD), Some(STRING)));
  }
}

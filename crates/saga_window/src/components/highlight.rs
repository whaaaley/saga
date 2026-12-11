use super::diff::ADDED;
use crate::style::{AMBER, BLUE, MUTED, TEXT};
use std::sync::OnceLock;
use syntect::easy::ScopeRangeIterator;
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

// A run of a line's text, by byte range, and the palette color it draws in.
pub type Span = (std::ops::Range<usize>, u32);

// The syntaxes bundled in the binary, loaded once on first use, so no grammar is read from the machine.
fn syntaxes() -> &'static SyntaxSet {
  static SET: OnceLock<SyntaxSet> = OnceLock::new();
  SET.get_or_init(SyntaxSet::load_defaults_nonewlines)
}

// The language a path's extension names, none for one the window does not know.
pub fn language(path: &str) -> Option<&'static str> {
  let (_, extension) = path.rsplit_once('.')?;
  syntaxes().find_syntax_by_extension(extension).map(|syntax| syntax.name.as_str())
}

// The language of the file a run-log line names: the path of an `Edit <path>` line or a `+++ ` header.
pub fn file_language(line: &str) -> Option<&'static str> {
  let path = line.strip_prefix("Edit ").or_else(|| line.strip_prefix("+++ "))?;
  let path = path.split('\t').next().unwrap_or(path);
  language(path.strip_prefix("b/").unwrap_or(path))
}

// The palette color a token's scopes give it: a comment or string colors everything inside it, its quotes included,
// and otherwise the innermost scope the window colors decides, the text color when none matches.
fn tone(stack: &ScopeStack) -> u32 {
  let names: Vec<String> = stack.as_slice().iter().map(|scope| scope.build_string()).collect();
  let within = |class: &str| names.iter().any(|name| name.starts_with(class));
  if within("comment") {
    return MUTED;
  }
  if within("string") {
    return ADDED;
  }
  let classes: [(&str, u32); 5] = [("constant", AMBER), ("keyword", BLUE), ("storage", BLUE), ("variable.function", BLUE), ("punctuation", MUTED)];
  let innermost = names.iter().rev().find_map(|name| classes.iter().find(|(class, _)| name.starts_with(class)));
  innermost.map_or(TEXT, |(_, color)| *color)
}

fn syntax(language: &str) -> Option<&'static SyntaxReference> {
  syntaxes().find_syntax_by_name(language)
}

// Adds a span, joining it to the last one when they touch and share a color.
fn push(drawn: &mut Vec<Span>, range: std::ops::Range<usize>, color: u32) {
  match drawn.last_mut() {
    Some(last) if last.1 == color && last.0.end == range.start => last.0.end = range.end,
    _ => drawn.push((range, color)),
  }
}

// One side of a diff's parse, old or new, carried from line to line, so a comment or string opened on one line keeps its
// scope on the lines after it.
struct Side {
  parse: ParseState,
  stack: ScopeStack,
}

impl Side {
  fn new(syntax: &SyntaxReference) -> Side {
    Side {
      parse: ParseState::new(syntax),
      stack: ScopeStack::new(),
    }
  }

  // The line cut into colored spans covering every byte, the parse carried on to the next line.
  fn spans(&mut self, line: &str) -> Vec<Span> {
    let mut drawn: Vec<Span> = Vec::new();
    if let Ok(ops) = self.parse.parse_line(line, syntaxes()) {
      for (range, op) in ScopeRangeIterator::new(&ops, line) {
        if self.stack.apply(op).is_err() {
          break;
        }
        if !range.is_empty() {
          push(&mut drawn, range, tone(&self.stack));
        }
      }
    }
    let covered = drawn.last().map_or(0, |(range, _)| range.end);
    if covered < line.len() {
      push(&mut drawn, covered..line.len(), TEXT);
    }
    drawn
  }
}

// A line of code cut into colored spans covering every byte, in the language `language` names.
pub fn spans(line: &str, language: &str) -> Vec<Span> {
  match syntax(language) {
    Some(found) => Side::new(found).spans(line),
    None => vec![(0..line.len(), TEXT)],
  }
}

// Each line of a run's printed text in order: the code spans of a diff line whose file's language is known, from the
// `Edit <path>` or `+++ ` line before its block, and none for prose, a hunk header or a diff of an unknown language.
// A removed line reads on the old side's parse and an added one on the new side's, a context line advancing both, so
// each side reads as the file it was.
pub fn log_spans(lines: &[String]) -> Vec<Option<Vec<Span>>> {
  let mut language: Option<&'static SyntaxReference> = None;
  // The hunk under way: each side's parse, and the old and new lines its header counts that are still to come.
  let mut hunk: Option<(Side, Side, usize, usize)> = None;
  let mut drawn = Vec::new();
  for line in lines {
    let (sign, code) = line.split_at(line.chars().next().map_or(0, char::len_utf8));
    let shown = match (sign, hunk.as_mut()) {
      ("\\", Some(_)) => None,
      ("-", Some((old, _, left, _))) if *left > 0 => {
        *left -= 1;
        Some(old.spans(code))
      }
      ("+", Some((_, new, _, right))) if *right > 0 => {
        *right -= 1;
        Some(new.spans(code))
      }
      (" ", Some((old, new, left, right))) if *left > 0 && *right > 0 => {
        (*left, *right) = (*left - 1, *right - 1);
        old.spans(code);
        Some(new.spans(code))
      }
      _ => {
        if line.starts_with("Edit ") || line.starts_with("+++ ") {
          language = file_language(line).and_then(syntax);
        }
        let counts = super::diff::header(line);
        hunk = language.zip(counts).map(|(found, (left, right))| (Side::new(found), Side::new(found), left, right));
        None
      }
    };
    drawn.push(shown);
  }
  drawn
}

// A command band's command, after its `$`, cut into shell spans.
pub fn command_spans(command: &str) -> Vec<Span> {
  language("run.sh").map_or_else(Vec::new, |shell| spans(command, shell))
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

  fn color_of(line: &str, language: &str, token: &str) -> Option<u32> {
    let at = line.find(token)?;
    spans(line, language).into_iter().find(|(range, _)| range.contains(&at)).map(|(_, color)| color)
  }

  #[test]
  fn a_rust_path_names_rust_and_a_path_with_no_known_extension_names_none() {
    let named = (language("crates/saga/src/round.rs").is_some(), language("NOTES").is_none(), language("a.zzq").is_none());

    assert_eq!(named, (true, true, true));
  }

  #[test]
  fn rust_keywords_draw_blue_strings_green_numbers_amber_and_comments_muted() {
    let rust = language("a.rs").unwrap_or("rust");
    let line = r#"  let label = format!("round {}", count + 1); // first"#;

    let drawn = [color_of(line, rust, "let"), color_of(line, rust, "\"round"), color_of(line, rust, "1)"), color_of(line, rust, "// first")];

    assert_eq!(drawn, [Some(BLUE), Some(ADDED), Some(AMBER), Some(MUTED)]);
  }

  #[test]
  fn every_byte_of_a_line_falls_in_exactly_one_span() {
    let rust = language("a.rs").unwrap_or("rust");
    let line = "fn round(count: usize) -> u32 { 0 }";

    let drawn = spans(line, rust);
    let ordered = drawn.windows(2).all(|pair| pair[0].0.end == pair[1].0.start);
    let ends = (drawn.first().map(|(range, _)| range.start), drawn.last().map(|(range, _)| range.end));

    assert_eq!((ends, ordered), ((Some(0), Some(line.len())), true));
  }

  #[test]
  fn every_span_of_a_line_holding_multibyte_text_starts_and_ends_on_a_character_boundary() {
    let rust = language("a.rs").unwrap_or("rust");
    let line = r#"let name = "café → ok"; // naïve"#;

    let drawn = spans(line, rust);
    let bounded = drawn.iter().all(|(range, _)| line.is_char_boundary(range.start) && line.is_char_boundary(range.end));
    let ends = (drawn.first().map(|(range, _)| range.start), drawn.last().map(|(range, _)| range.end));

    assert_eq!((bounded, ends), (true, (Some(0), Some(line.len()))));
  }

  #[test]
  fn a_plain_identifier_draws_in_the_text_color() {
    let rust = language("a.rs").unwrap_or("rust");

    assert_eq!(color_of("  count", rust, "count"), Some(TEXT));
  }

  fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|line| String::from(*line)).collect()
  }

  #[test]
  fn a_diff_under_a_rust_edit_line_highlights_its_code_lines_while_the_prose_and_hunk_header_stay_plain() {
    let printed = lines(&["Edit src/a.rs", "@@ -1,1 +1,1 @@", "-let x = 1;", "+let x = 2;", "Done."]);

    let drawn = log_spans(&printed);
    let plain: Vec<bool> = drawn.iter().map(Option::is_none).collect();
    let keyword = drawn[3].as_ref().and_then(|spans| spans.iter().find(|(range, _)| range.contains(&1)).map(|(_, color)| *color));

    assert_eq!((plain, keyword), (vec![true, true, false, false, true], Some(BLUE)));
  }

  #[test]
  fn a_comment_opened_on_one_added_line_still_colors_the_next_added_line_muted() {
    let printed = lines(&["Edit src/a.rs", "@@ -1,1 +1,3 @@", "+/* opens", "+still inside */", " let x = 1;"]);

    let drawn = log_spans(&printed);
    let inside = drawn[3].as_ref().and_then(|spans| spans.first().map(|(_, color)| *color));
    let after = drawn[4].as_ref().and_then(|spans| spans.iter().find(|(range, _)| range.contains(&0)).map(|(_, color)| *color));

    assert_eq!((inside, after), (Some(MUTED), Some(BLUE)));
  }

  #[test]
  fn a_removed_line_keeps_the_old_side_parse_while_added_lines_keep_the_new_side() {
    let printed = lines(&["Edit src/a.rs", "@@ -1,2 +1,2 @@", "-/* old comment", "+let y = 2;", "-ends */", "+let z = 3;"]);

    let drawn = log_spans(&printed);
    let colors: Vec<Option<u32>> = [4, 5].iter().map(|at| drawn[*at].as_ref().and_then(|spans| spans.first().map(|(_, color)| *color))).collect();

    assert_eq!(colors, vec![Some(MUTED), Some(BLUE)]);
  }

  #[test]
  fn an_added_line_reading_like_a_file_header_inside_a_counted_hunk_stays_code() {
    let printed = lines(&["Edit src/a.rs", "@@ -1,0 +1,2 @@", "+++ count;", "+let x = 1;"]);

    let drawn = log_spans(&printed);
    let keyword = drawn[3].as_ref().and_then(|spans| spans.first().map(|(_, color)| *color));

    assert_eq!((drawn[2].is_some(), keyword), (true, Some(BLUE)));
  }

  #[test]
  fn a_diff_under_an_edit_line_of_an_unknown_language_stays_plain() {
    let printed = lines(&["Edit NOTES", "@@ -1,1 +1,1 @@", "-old", "+new"]);

    assert!(log_spans(&printed).iter().all(Option::is_none));
  }

  #[test]
  fn a_diff_takes_its_language_from_its_file_header_when_no_edit_line_precedes_it() {
    let printed = lines(&["--- a/b.rs", "+++ b/b.rs", "@@ -1,1 +1,1 @@", "+let y = 3;"]);

    assert!(log_spans(&printed)[3].is_some());
  }

  #[test]
  fn a_command_band_command_draws_its_quoted_argument_green() {
    let command = r#"cargo test 2>&1 | tail "-3""#;
    let at = command.find('"').unwrap_or(0);

    let color = command_spans(command).into_iter().find(|(range, _)| range.contains(&at)).map(|(_, color)| color);

    assert_eq!(color, Some(ADDED));
  }

  #[test]
  fn a_shell_command_draws_its_quoted_argument_green() {
    let shell = language("run.sh").unwrap_or("shell");

    assert_eq!(color_of(r#"cargo test 2>&1 | tail "-3""#, shell, "\"-3\""), Some(ADDED));
  }
}

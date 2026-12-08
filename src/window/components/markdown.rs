// The markdown an agent writes, read into blocks and styled spans the sidebar draws, never rewording a line: only the
// markers that pair up are dropped, and anything else stays the text it is.

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Style {
  Plain,
  Bold,
  Italic,
  Code,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Span {
  pub text: String,
  pub style: Style,
}

// One drawn piece of the agent's text: a line, a heading, a list item with its marker, or a fenced block's lines.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
  Line(Vec<Span>),
  Heading(Vec<Span>),
  Item { marker: String, spans: Vec<Span> },
  Code(Vec<String>),
}

// The pairs of markers that style the text between them, longest first so `**` is never read as two `*`.
const MARKERS: [(&str, Style); 4] = [("**", Style::Bold), ("*", Style::Italic), ("_", Style::Italic), ("`", Style::Code)];

// The agent's lines split at each closed fence: a run of lines outside any fence, or a fence's lines without its two
// fence lines, a fence never closed staying text.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
  Text(Vec<String>),
  Fence(Vec<String>),
}

pub fn fenced(lines: &[String]) -> Vec<Part> {
  let mut parts = Vec::new();
  let mut text = Vec::new();
  let mut at = 0;
  while at < lines.len() {
    let line = &lines[at];
    let close = line.starts_with("```").then(|| lines[at + 1..].iter().position(|later| later.trim_end() == "```")).flatten();
    let Some(close) = close else {
      text.push(line.clone());
      at += 1;
      continue;
    };
    if !text.is_empty() {
      parts.push(Part::Text(std::mem::take(&mut text)));
    }
    parts.push(Part::Fence(lines[at + 1..at + 1 + close].to_vec()));
    at += close + 2;
  }
  if !text.is_empty() {
    parts.push(Part::Text(text));
  }
  parts
}

// The agent's lines as blocks: each fence one code block, and every other line its own block.
pub fn blocks(lines: &[String]) -> Vec<Block> {
  let mut blocks = Vec::new();
  for part in fenced(lines) {
    match part {
      Part::Fence(code) => blocks.push(Block::Code(code)),
      Part::Text(text) => blocks.extend(text.iter().map(|line| block(line))),
    }
  }
  blocks
}

// One line outside a fence: a heading after its hashes, a list item after its marker, or a line of text.
fn block(line: &str) -> Block {
  for hashes in ["# ", "## ", "### "] {
    if let Some(text) = line.strip_prefix(hashes) {
      return Block::Heading(spans(text));
    }
  }
  for bullet in ["- ", "* "] {
    if let Some(text) = line.strip_prefix(bullet) {
      return Block::Item {
        marker: String::from(bullet.trim_end()),
        spans: spans(text),
      };
    }
  }
  let digits = line.bytes().take_while(u8::is_ascii_digit).count();
  if let Some(text) = line[digits..].strip_prefix(". ").filter(|_| digits > 0) {
    return Block::Item {
      marker: format!("{}.", &line[..digits]),
      spans: spans(text),
    };
  }
  Block::Line(spans(line))
}

// One line's text as styled spans: each marker that closes later on the line styles the text between, and a marker
// with no closing pair stays in the text as written.
pub fn spans(line: &str) -> Vec<Span> {
  let mut spans = Vec::new();
  let mut plain = String::new();
  let mut rest = line;
  while !rest.is_empty() {
    // An underscore inside a word, as in a_b_c, is part of the word, so its pair opens and closes only at a word's edge.
    let inside_word = |before: Option<char>| before.is_some_and(char::is_alphanumeric);
    let styled = MARKERS.iter().find_map(|(marker, style)| {
      let inner = rest.strip_prefix(marker)?;
      let end = inner.find(marker).filter(|&end| end > 0)?;
      let after = &inner[end + marker.len()..];
      if *marker == "_" && (inside_word(plain.chars().last()) || inside_word(after.chars().next())) {
        return None;
      }
      Some((*style, &inner[..end], after))
    });
    if let Some((style, text, after)) = styled {
      if !plain.is_empty() {
        spans.push(Span {
          text: std::mem::take(&mut plain),
          style: Style::Plain,
        });
      }
      spans.push(Span { text: String::from(text), style });
      rest = after;
      continue;
    }
    // A pair of stars with no closing pair stays whole, so it never opens an italic with its second star.
    if rest.starts_with("**") {
      plain.push_str("**");
      rest = &rest[2..];
      continue;
    }
    let Some(next) = rest.chars().next() else { break };
    plain.push(next);
    rest = &rest[next.len_utf8()..];
  }
  if !plain.is_empty() || spans.is_empty() {
    spans.push(Span { text: plain, style: Style::Plain });
  }
  spans
}

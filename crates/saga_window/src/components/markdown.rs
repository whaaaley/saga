// The markdown an agent writes, parsed as CommonMark into an mdast tree by markdown-rs and read into blocks and styled
// spans the sidebar draws. Text is always taken from the source, never from a node's unescaped value, so no line is
// reworded, and a node the sidebar does not draw keeps the source text it spans.

use ::markdown::ParseOptions;
use ::markdown::mdast::Node;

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

// The agent's lines split at each fenced block: a run of lines outside any fence, or a fence's lines without its fence
// lines, a fence never closed running to the end.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
  Text(Vec<String>),
  Fence(Vec<String>),
}

// The lines joined as one source with the root's children; markdown-rs refuses nothing in CommonMark, so no children
// stand in only for a source it cannot read.
fn parsed(lines: &[String]) -> (String, Vec<Node>) {
  let source = lines.join("\n");
  let children = match ::markdown::to_mdast(&source, &ParseOptions::default()) {
    Ok(Node::Root(root)) => root.children,
    _ => Vec::new(),
  };
  (source, children)
}

// The source a node spans, or nothing for a node markdown-rs gave no position.
fn source_of<'a>(source: &'a str, node: &Node) -> &'a str {
  node.position().map_or("", |at| &source[at.start.offset..at.end.offset])
}

// A fenced code block's lines without its fences, or none for any other node, an indented block included, since its
// value drops the indent the agent wrote.
fn fence(source: &str, node: &Node) -> Option<Vec<String>> {
  let Node::Code(code) = node else { return None };
  let written = source_of(source, node).trim_start();
  if !written.starts_with("```") && !written.starts_with("~~~") {
    return None;
  }
  Some(code.value.split('\n').map(String::from).collect())
}

pub fn fenced(lines: &[String]) -> Vec<Part> {
  let (source, children) = parsed(lines);
  let mut parts = Vec::new();
  let mut next = 0;
  // A line starts at `next` at the very start of any lines, and after the line break that ends a fence, even an empty
  // one at the end of the source.
  let mut line_starts = !lines.is_empty();
  // markdown-rs breaks lines at a carriage return as well, so the text around a fence is cut by offset, dropping the
  // one line break on each side of it.
  for node in &children {
    let (Some(code), Some(at)) = (fence(&source, node), node.position()) else { continue };
    let piece = &source[next..at.start.offset];
    if !piece.is_empty() {
      let piece = piece.strip_suffix(['\n', '\r']).unwrap_or(piece);
      parts.push(Part::Text(piece.split('\n').map(String::from).collect()));
    }
    parts.push(Part::Fence(code));
    let after = &source[at.end.offset..];
    line_starts = after.starts_with(['\n', '\r']);
    next = at.end.offset + usize::from(line_starts);
  }
  if line_starts {
    parts.push(Part::Text(source[next..].split('\n').map(String::from).collect()));
  }
  parts
}

// The agent's lines as blocks, each blank line between nodes kept as an empty line and none before or after them.
pub fn blocks(lines: &[String]) -> Vec<Block> {
  let (source, children) = parsed(lines);
  let mut blocks = Vec::new();
  let mut next = None;
  for node in &children {
    let Some(at) = node.position() else { continue };
    // Only blank lines between nodes space the text, since the run's own padding already spaces its ends.
    for _ in next.unwrap_or(at.start.line)..at.start.line {
      blocks.push(Block::Line(Vec::new()));
    }
    next = Some(at.end.line + 1);
    blocks.extend(drawn(&source, node));
  }
  blocks
}

// One top-level node as blocks: a paragraph as one line per source line, a heading, each item of a list, a fence, and
// any other node as the source lines it spans.
fn drawn(source: &str, node: &Node) -> Vec<Block> {
  if let Some(code) = fence(source, node) {
    return vec![Block::Code(code)];
  }
  match node {
    Node::Paragraph(paragraph) => {
      let mut parsed = split_lines(inline(source, &paragraph.children, Style::Plain));
      // CommonMark leaves the whitespace before the first inline node and after the last outside them, so their columns
      // put exactly that back.
      let start = paragraph.children.first().and_then(Node::position);
      let end = paragraph.children.last().and_then(Node::position);
      if let (Some(start), Some(end)) = (start, end) {
        // Columns count a tab as several and line numbers count a carriage return, so the gaps run by byte offset to the
        // nearest line break.
        let breaks = ['\n', '\r'];
        let line_start = source[..start.start.offset].rfind(breaks).map_or(0, |at| at + 1);
        let line_end = source[end.end.offset..].find(breaks).map_or(source.len(), |at| end.end.offset + at);
        let before = &source[line_start..start.start.offset];
        let after = &source[end.end.offset..line_end];
        if let (false, Some(spans)) = (before.is_empty(), parsed.first_mut()) {
          spans.insert(
            0,
            Span {
              text: String::from(before),
              style: Style::Plain,
            },
          );
        }
        if let (false, Some(spans)) = (after.is_empty(), parsed.last_mut()) {
          spans.push(Span {
            text: String::from(after),
            style: Style::Plain,
          });
        }
      }
      parsed.into_iter().map(|spans| Block::Line(merged(spans))).collect()
    }
    Node::Heading(heading) => vec![Block::Heading(inline(source, &heading.children, Style::Plain))],
    Node::List(list) => list.children.iter().map(|item| listed(source, item)).collect(),
    _ => source_of(source, node).split('\n').map(|line| Block::Line(plain(line))).collect(),
  }
}

// A list item with the marker it was written with and the text of its paragraphs.
fn listed(source: &str, item: &Node) -> Block {
  let written = source_of(source, item);
  let marker = written.split_whitespace().next().unwrap_or_default();
  let mut spans = Vec::new();
  let mut end = None;
  for child in item.children().into_iter().flatten() {
    // The source between two child blocks, such as a blank line and an indent, stays between their texts.
    if let (Some(end), Some(at)) = (end, child.position()) {
      spans.push(Span {
        text: String::from(&source[end..at.start.offset]),
        style: Style::Plain,
      });
    }
    end = child.position().map(|at| at.end.offset);
    match child {
      Node::Paragraph(paragraph) => spans.extend(inline(source, &paragraph.children, Style::Plain)),
      other => spans.extend(plain(source_of(source, other))),
    }
  }
  Block::Item {
    marker: String::from(marker),
    spans: merged(spans),
  }
}

// Inline nodes as spans in `style`: strong text bold, emphasis italic, inline code as code, and every other node,
// plain text included, as the source it spans.
fn inline(source: &str, nodes: &[Node], style: Style) -> Vec<Span> {
  let mut spans = Vec::new();
  for node in nodes {
    match node {
      Node::Strong(strong) => spans.extend(inline(source, &strong.children, Style::Bold)),
      Node::Emphasis(emphasis) => spans.extend(inline(source, &emphasis.children, Style::Italic)),
      Node::InlineCode(_) => {
        let written = source_of(source, node);
        let ticks = written.len() - written.trim_start_matches('`').len();
        spans.push(Span {
          text: String::from(&written[ticks..written.len() - ticks]),
          style: Style::Code,
        });
      }
      other => spans.push(Span {
        text: String::from(source_of(source, other)),
        style,
      }),
    }
  }
  merged(spans)
}

// Spans with each run of one style joined, so plain text around an undrawn node reads as one span.
fn merged(spans: Vec<Span>) -> Vec<Span> {
  let mut joined: Vec<Span> = Vec::new();
  for span in spans {
    match joined.last_mut() {
      Some(last) if last.style == span.style => last.text.push_str(&span.text),
      _ => joined.push(span),
    }
  }
  joined
}

// A paragraph's spans cut at each line break, one list of spans per source line.
fn split_lines(spans: Vec<Span>) -> Vec<Vec<Span>> {
  let mut lines = vec![Vec::new()];
  for span in spans {
    let mut pieces = span.text.split('\n').peekable();
    while let Some(piece) = pieces.next() {
      if let (false, Some(line)) = (piece.is_empty(), lines.last_mut()) {
        line.push(Span {
          text: String::from(piece),
          style: span.style,
        });
      }
      if pieces.peek().is_some() {
        lines.push(Vec::new());
      }
    }
  }
  lines
}

// A line as one plain span.
fn plain(line: &str) -> Vec<Span> {
  vec![Span {
    text: String::from(line),
    style: Style::Plain,
  }]
}

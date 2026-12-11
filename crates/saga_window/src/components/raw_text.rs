// One line of raw mode's text: a section's muted label or a line exactly as saga printed it.
#[derive(Debug, Clone, PartialEq)]
pub enum RawLine {
  Label(&'static str),
  Printed(String),
}

// Raw mode's text, top to bottom: `saga current`'s output under `SAGA CURRENT`, then the agent log under `RUN OUTPUT`.
pub fn raw_lines(current: &str, output: &str) -> Vec<RawLine> {
  let mut lines = vec![RawLine::Label("SAGA CURRENT")];
  lines.extend(current.lines().map(|line| RawLine::Printed(String::from(line))));
  lines.push(RawLine::Label("RUN OUTPUT"));
  lines.extend(output.lines().map(|line| RawLine::Printed(String::from(line))));
  lines
}

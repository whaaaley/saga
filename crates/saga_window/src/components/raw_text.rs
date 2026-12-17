#[derive(Debug, Clone, PartialEq)]
pub enum RawLine {
  Label(&'static str),
  Printed(String),
}

pub fn raw_lines(current: &str, output: &str) -> Vec<RawLine> {
  let mut lines = vec![RawLine::Label("SAGA CURRENT")];
  lines.extend(current.lines().map(|line| RawLine::Printed(String::from(line))));
  lines.push(RawLine::Label("RUN OUTPUT"));
  lines.extend(output.lines().map(|line| RawLine::Printed(String::from(line))));
  lines
}

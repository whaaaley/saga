#[derive(Debug, Clone, PartialEq)]
pub enum RawLine {
  Label(&'static str),
  Printed(String),
}

pub fn raw_lines(current: &str, past: &[String], output: &str) -> Vec<RawLine> {
  let mut lines = vec![RawLine::Label("SAGA CURRENT")];
  lines.extend(current.lines().map(|line| RawLine::Printed(String::from(line))));
  lines.push(RawLine::Label("RUN OUTPUT"));
  for printed in past.iter().map(String::as_str).chain([output]) {
    lines.extend(printed.lines().map(|line| RawLine::Printed(String::from(line))));
  }
  lines
}

pub fn shown_lines(show: &str) -> Vec<RawLine> {
  let mut lines = vec![RawLine::Label("SAGA STATUS")];
  lines.extend(show.lines().map(|line| RawLine::Printed(String::from(line))));
  lines
}

#[cfg(test)]
mod tests {
  use super::*;

  fn printed(lines: &[&str]) -> Vec<RawLine> {
    lines.iter().map(|line| RawLine::Printed(String::from(*line))).collect()
  }

  #[test]
  fn a_preview_shows_what_saga_show_printed_under_saga_show_with_no_run_output() {
    let mut expected = vec![RawLine::Label("SAGA STATUS")];
    expected.extend(printed(&["CSV export", "  locked  1. Write it", "warning: step 1: weak"]));

    assert_eq!(shown_lines("CSV export\n  locked  1. Write it\nwarning: step 1: weak\n"), expected);
  }

  #[test]
  fn run_output_holds_each_earlier_step_s_runs_oldest_first_then_the_live_run_with_nothing_between() {
    let past = [String::from("check step 6: Lint\nrun: ended 2 check passed\n"), String::from("reviewer step 7: Review\nrun: ended 4 approved\n")];

    let lines = raw_lines("Work: step 8 of 9", &past, "builder step 8: Build\nrun: started 5 builder");

    let mut expected = vec![RawLine::Label("SAGA CURRENT")];
    expected.extend(printed(&["Work: step 8 of 9"]));
    expected.push(RawLine::Label("RUN OUTPUT"));
    expected.extend(printed(&[
      "check step 6: Lint",
      "run: ended 2 check passed",
      "reviewer step 7: Review",
      "run: ended 4 approved",
      "builder step 8: Build",
      "run: started 5 builder",
    ]));
    assert_eq!(lines, expected);
  }

  #[test]
  fn with_no_earlier_runs_run_output_holds_the_live_run_alone() {
    let lines = raw_lines("complete", &[], "check step 2: Test");

    assert_eq!(
      lines,
      vec![
        RawLine::Label("SAGA CURRENT"),
        RawLine::Printed(String::from("complete")),
        RawLine::Label("RUN OUTPUT"),
        RawLine::Printed(String::from("check step 2: Test"))
      ]
    );
  }
}

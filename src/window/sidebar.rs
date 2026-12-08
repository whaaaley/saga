// The agent output sidebar's switch: whether a project turned it off, as its `--agent-output` read reports.

pub(crate) fn turned_off(printed: &str) -> bool {
  printed == "sidebar off\n"
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_project_with_the_sidebar_off_reads_as_turned_off() {
    assert!(turned_off("sidebar off\n"));
  }

  #[test]
  fn an_empty_agent_log_reads_as_on() {
    assert!(!turned_off(""));
  }
}

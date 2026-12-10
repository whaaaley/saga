// The issues sidebar's logic that needs no display: reading `saga issues`, ordering its groups, and laying out each
// issue's dependencies. The window draws from these.

use crate::parse::Run;
use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IssueStatus {
  Open,
  InProgress,
  Closed,
}

// One issue as `saga issues` prints it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct Issue {
  pub id: String,
  pub title: String,
  pub status: IssueStatus,
  pub priority: Option<u8>,
  #[serde(default)]
  pub labels: Vec<String>,
  #[serde(default)]
  pub deps: Vec<String>,
  pub link: Option<String>,
}

// The backlog `saga issues` printed: none when it printed `issues off`.
pub(crate) fn parse(printed: &str) -> Option<Vec<Issue>> {
  if printed.trim() == "issues off" {
    return None;
  }
  Some(printed.lines().filter(|line| !line.trim().is_empty()).filter_map(|line| serde_json::from_str(line).ok()).collect())
}

// The issues under `ACTIVE` and under `NEXT`, each by priority, an issue with none after those with one, then by id.
pub(crate) fn groups(issues: &[Issue]) -> (Vec<Issue>, Vec<Issue>) {
  let sorted = |status: IssueStatus| {
    let mut found: Vec<Issue> = issues.iter().filter(|issue| issue.status == status).cloned().collect();
    found.sort_by(|a, b| (a.priority.is_none(), a.priority, &a.id).cmp(&(b.priority.is_none(), b.priority, &b.id)));
    found
  };
  (sorted(IssueStatus::InProgress), sorted(IssueStatus::Open))
}

// Whether an open issue waits on a dependency that is not closed; one already under way is never locked.
pub(crate) fn locked(issue: &Issue, issues: &[Issue]) -> bool {
  if issue.status != IssueStatus::Open {
    return false;
  }
  let closed = |id: &String| issues.iter().any(|other| &other.id == id && other.status == IssueStatus::Closed);
  issue.deps.iter().any(|dep| !closed(dep))
}

// The most dependency lines one issue draws, so a backlog of shared dependencies never lays out without end.
pub(crate) const DEP_CAP: usize = 200;

// One dependency line under an issue: its depth below the issue, from 0, its id, and the issue it names when the
// backlog lists it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DepLine {
  pub depth: usize,
  pub id: String,
  pub found: Option<Issue>,
}

// The dependency lines under an issue, every level, at most `DEP_CAP`: each issue's own dependencies are drawn the
// first time it shows in the row, and an issue shown before is drawn again without its own, so a cycle or a shared
// dependency ends.
pub(crate) fn dep_lines(issue: &Issue, issues: &[Issue]) -> Vec<DepLine> {
  let mut lines = Vec::new();
  let mut expanded = HashSet::from([issue.id.clone()]);
  add_deps(issue, issues, 0, &mut expanded, &mut lines);
  lines
}

// One issue's dependencies at `depth`, each followed by its own unless it was expanded before, stopping at the cap.
fn add_deps(issue: &Issue, issues: &[Issue], depth: usize, expanded: &mut HashSet<String>, lines: &mut Vec<DepLine>) {
  for dep in &issue.deps {
    if lines.len() >= DEP_CAP {
      return;
    }
    let found = issues.iter().find(|other| &other.id == dep).cloned();
    lines.push(DepLine {
      depth,
      id: dep.clone(),
      found: found.clone(),
    });
    if let Some(found) = found
      && expanded.insert(dep.clone())
    {
      add_deps(&found, issues, depth + 1, expanded, lines);
    }
  }
}

// A project's backlog as the window last read it: none while `saga issues` prints `issues off`, and the first line of a
// failed read's stderr beside the backlog read before it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Backlog {
  pub issues: Option<Vec<Issue>>,
  pub failure: Option<String>,
}

// The backlog after a `saga issues` read, a failed read keeping the issues `last` held.
pub(crate) fn backlog_after(last: Option<&Backlog>, run: Run) -> Backlog {
  let failed = |failure: String| Backlog {
    issues: last.and_then(|last| last.issues.clone()),
    failure: Some(failure),
  };
  match run {
    Run::Exited { code: 0, stdout, .. } => Backlog { issues: parse(&stdout), failure: None },
    Run::Exited { stderr, .. } => failed(stderr.lines().next().unwrap_or_default().to_string()),
    Run::Failed(reason) => failed(reason),
    Run::NotFound => failed(String::from("saga not found")),
  }
}

// What a click on `link` opens: an http or https URL as written, or a path that resolves to an existing file inside
// `project`, a relative one read from it; any other link opens nothing, so a backlog never hands xdg-open another scheme.
pub(crate) fn openable(link: &str, project: &Path) -> Option<String> {
  if link.starts_with("https://") || link.starts_with("http://") {
    return Some(String::from(link));
  }
  let root = project.canonicalize().ok()?;
  let resolved = project.join(link).canonicalize().ok()?;
  resolved.starts_with(&root).then(|| resolved.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn issue(id: &str, status: IssueStatus, priority: Option<u8>, deps: &[&str]) -> Issue {
    Issue {
      id: String::from(id),
      title: format!("{} title", id),
      status,
      priority,
      labels: Vec::new(),
      deps: deps.iter().map(|dep| String::from(*dep)).collect(),
      link: None,
    }
  }

  fn ids(issues: &[Issue]) -> Vec<&str> {
    issues.iter().map(|issue| issue.id.as_str()).collect()
  }

  #[test]
  fn a_failed_read_keeps_the_backlog_last_read_beside_its_first_stderr_line() {
    let last = Backlog {
      issues: Some(vec![issue("a", IssueStatus::Open, None, &[])]),
      failure: None,
    };
    let run = Run::Exited {
      code: 2,
      stdout: String::new(),
      stderr: String::from("saga.issues timed out\nmore"),
    };

    let after = backlog_after(Some(&last), run);

    let kept = Backlog {
      issues: last.issues.clone(),
      failure: Some(String::from("saga.issues timed out")),
    };
    assert_eq!(after, kept);
  }

  #[test]
  fn a_web_link_opens_as_written_and_another_scheme_opens_nothing() {
    let project = std::env::temp_dir();

    let opened = (openable("https://example.com/1", &project), openable("file:///etc/passwd", &project));

    assert_eq!(opened, (Some(String::from("https://example.com/1")), None));
  }

  #[test]
  fn a_path_opens_only_when_it_resolves_inside_the_project() {
    let root = std::env::temp_dir().join(format!("saga-issues-{}", std::process::id()));
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("note.md"), "").unwrap();
    std::fs::write(root.join("outside.md"), "").unwrap();

    let opened = (openable("note.md", &project), openable("../outside.md", &project));

    let inside: std::path::PathBuf = project.join("note.md").canonicalize().unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(opened, (Some(inside.to_string_lossy().into_owned()), None));
  }

  #[test]
  fn issues_off_reads_as_no_backlog() {
    assert_eq!(parse("issues off\n"), None);
  }

  #[test]
  fn each_line_reads_as_one_issue_with_its_optional_keys() {
    let printed = concat!(
      r#"{"id":"nw-1","title":"One","status":"in_progress","priority":1,"labels":["window"],"deps":["nw-2"],"link":"https://x"}"#,
      "\n",
      r#"{"id":"nw-2","title":"Two","status":"open"}"#,
      "\n"
    );

    let backlog = parse(printed).unwrap();

    let mut first = issue("nw-1", IssueStatus::InProgress, Some(1), &["nw-2"]);
    first.title = String::from("One");
    first.labels = vec![String::from("window")];
    first.link = Some(String::from("https://x"));
    let mut second = issue("nw-2", IssueStatus::Open, None, &[]);
    second.title = String::from("Two");
    assert_eq!(backlog, vec![first, second]);
  }

  #[test]
  fn active_holds_in_progress_and_next_holds_open_with_closed_left_out() {
    let backlog = [issue("a", IssueStatus::Open, Some(1), &[]), issue("b", IssueStatus::InProgress, Some(1), &[]), issue("c", IssueStatus::Closed, Some(0), &[])];

    let (active, next) = groups(&backlog);

    assert_eq!((ids(&active), ids(&next)), (vec!["b"], vec!["a"]));
  }

  #[test]
  fn a_group_sorts_by_priority_with_none_last_then_by_id() {
    let backlog = [
      issue("d", IssueStatus::Open, None, &[]),
      issue("c", IssueStatus::Open, Some(2), &[]),
      issue("b", IssueStatus::Open, Some(0), &[]),
      issue("a", IssueStatus::Open, Some(2), &[]),
    ];

    let (_, next) = groups(&backlog);

    assert_eq!(ids(&next), vec!["b", "a", "c", "d"]);
  }

  #[test]
  fn an_issue_waiting_on_one_not_closed_is_locked_and_one_whose_deps_closed_is_not() {
    let backlog = [
      issue("a", IssueStatus::Open, None, &["b"]),
      issue("b", IssueStatus::Open, None, &[]),
      issue("c", IssueStatus::Open, None, &["d"]),
      issue("d", IssueStatus::Closed, None, &[]),
    ];

    assert_eq!((locked(&backlog[0], &backlog), locked(&backlog[2], &backlog)), (true, false));
  }

  #[test]
  fn an_issue_in_progress_is_never_locked_whatever_it_waits_on() {
    let backlog = [issue("a", IssueStatus::InProgress, None, &["b"]), issue("b", IssueStatus::Open, None, &[])];

    assert!(!locked(&backlog[0], &backlog));
  }

  #[test]
  fn dependencies_list_every_level_one_indent_further() {
    let backlog = [
      issue("a", IssueStatus::InProgress, None, &["b", "e"]),
      issue("b", IssueStatus::Open, None, &["c"]),
      issue("c", IssueStatus::Open, None, &["d"]),
      issue("d", IssueStatus::Open, None, &[]),
      issue("e", IssueStatus::Closed, None, &[]),
    ];

    let lines = dep_lines(&backlog[0], &backlog);

    let shape: Vec<(usize, &str)> = lines.iter().map(|line| (line.depth, line.id.as_str())).collect();
    assert_eq!(shape, vec![(0, "b"), (1, "c"), (2, "d"), (0, "e")]);
  }

  #[test]
  fn a_dependency_the_backlog_does_not_list_is_its_id_alone() {
    let backlog = [issue("a", IssueStatus::Open, None, &["gone"])];

    let lines = dep_lines(&backlog[0], &backlog);

    let gone = DepLine {
      depth: 0,
      id: String::from("gone"),
      found: None,
    };
    assert_eq!(lines, vec![gone]);
  }

  #[test]
  fn a_dependency_two_issues_share_draws_its_own_dependencies_only_the_first_time() {
    let backlog = [
      issue("a", IssueStatus::Open, None, &["b", "c"]),
      issue("b", IssueStatus::Open, None, &["d"]),
      issue("c", IssueStatus::Open, None, &["d"]),
      issue("d", IssueStatus::Open, None, &["e"]),
      issue("e", IssueStatus::Open, None, &[]),
    ];

    let lines = dep_lines(&backlog[0], &backlog);

    let shape: Vec<(usize, &str)> = lines.iter().map(|line| (line.depth, line.id.as_str())).collect();
    assert_eq!(shape, vec![(0, "b"), (1, "d"), (2, "e"), (0, "c"), (1, "d")]);
  }

  #[test]
  fn an_issue_draws_at_most_the_cap_of_dependency_lines() {
    let names: Vec<String> = (0..DEP_CAP + 50).map(|index| format!("d{}", index)).collect();
    let deps: Vec<&str> = names.iter().map(String::as_str).collect();
    let backlog = [issue("a", IssueStatus::Open, None, &deps)];

    let lines = dep_lines(&backlog[0], &backlog);

    assert_eq!(lines.len(), DEP_CAP);
  }

  #[test]
  fn nested_dependencies_draw_at_most_the_cap_of_lines_in_all() {
    let names: Vec<String> = (0..DEP_CAP).map(|index| format!("d{}", index)).collect();
    let deps: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut backlog = vec![issue("a", IssueStatus::Open, None, &["b", "c"]), issue("b", IssueStatus::Open, None, &deps[..DEP_CAP / 2 + 20])];
    backlog.push(issue("c", IssueStatus::Open, None, &deps[DEP_CAP / 2 - 20..]));

    let lines = dep_lines(&backlog[0], &backlog);

    assert_eq!(lines.len(), DEP_CAP);
  }

  #[test]
  fn a_cycle_draws_the_repeated_issue_once_without_its_own_dependencies() {
    let backlog = [issue("a", IssueStatus::Open, None, &["b"]), issue("b", IssueStatus::Open, None, &["a"])];

    let lines = dep_lines(&backlog[0], &backlog);

    let shape: Vec<(usize, &str)> = lines.iter().map(|line| (line.depth, line.id.as_str())).collect();
    assert_eq!(shape, vec![(0, "b"), (1, "a")]);
  }
}

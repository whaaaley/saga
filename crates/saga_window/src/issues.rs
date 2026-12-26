use crate::parse::Run;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IssueStatus {
  Open,
  InProgress,
  Closed,
}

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

pub(crate) fn parse(printed: &str) -> Option<Vec<Issue>> {
  if printed.trim() == "issues off" {
    return None;
  }
  Some(printed.lines().filter(|line| !line.trim().is_empty()).filter_map(|line| serde_json::from_str(line).ok()).collect())
}

fn group(issues: &[Issue], status: IssueStatus) -> Vec<usize> {
  let mut found: Vec<usize> = (0..issues.len()).filter(|&at| issues[at].status == status).collect();
  found.sort_by_key(|&at| (issues[at].priority.is_none(), issues[at].priority, &issues[at].id));
  found
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Row {
  Heading(&'static str),
  Issue(usize),
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Listing {
  issues: Vec<Issue>,
  places: HashMap<String, usize>,
  closed: HashSet<String>,
  pub open: usize,
  pub rows: Vec<Row>,
}

pub(crate) const DEP_CAP: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DepLine<'a> {
  pub depth: usize,
  pub id: &'a str,
  pub found: Option<&'a Issue>,
}

impl Listing {
  pub(crate) fn new(issues: Vec<Issue>) -> Listing {
    let mut places = HashMap::new();
    for (at, issue) in issues.iter().enumerate() {
      places.entry(issue.id.clone()).or_insert(at);
    }
    let closed: HashSet<String> = issues.iter().filter(|issue| issue.status == IssueStatus::Closed).map(|issue| issue.id.clone()).collect();
    let groups = [("ACTIVE", group(&issues, IssueStatus::InProgress)), ("NEXT", group(&issues, IssueStatus::Open))];
    let shown = groups.into_iter().filter(|(_, found)| !found.is_empty());
    Listing {
      open: issues.iter().filter(|issue| issue.status != IssueStatus::Closed).count(),
      rows: shown.flat_map(|(title, found)| std::iter::once(Row::Heading(title)).chain(found.into_iter().map(Row::Issue))).collect(),
      issues,
      places,
      closed,
    }
  }

  pub(crate) fn issue(&self, at: usize) -> &Issue {
    &self.issues[at]
  }

  pub(crate) fn locked(&self, issue: &Issue) -> bool {
    issue.status == IssueStatus::Open && issue.deps.iter().any(|dep| !self.closed.contains(dep))
  }

  pub(crate) fn dep_lines<'a>(&'a self, issue: &'a Issue) -> Vec<DepLine<'a>> {
    let mut lines = Vec::new();
    let mut expanded = HashSet::from([issue.id.as_str()]);
    self.add_deps(issue, 0, &mut expanded, &mut lines);
    lines
  }

  fn add_deps<'a>(&'a self, issue: &'a Issue, depth: usize, expanded: &mut HashSet<&'a str>, lines: &mut Vec<DepLine<'a>>) {
    for dep in &issue.deps {
      if lines.len() >= DEP_CAP {
        return;
      }
      let found = self.places.get(dep).map(|&at| &self.issues[at]);
      lines.push(DepLine { depth, id: dep, found });
      if let Some(found) = found
        && expanded.insert(dep)
      {
        self.add_deps(found, depth + 1, expanded, lines);
      }
    }
  }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Backlog {
  pub issues: Option<Arc<Listing>>,
  pub failure: Option<String>,
}

pub(crate) fn backlog_after(last: Option<&Backlog>, run: Run) -> Backlog {
  let kept = last.and_then(|last| last.issues.clone());
  let failed = |failure: String| Backlog {
    issues: kept.clone(),
    failure: Some(failure),
  };
  match run {
    Run::Exited { code: 0, stdout, .. } => Backlog {
      issues: parse(&stdout).map(|found| kept.filter(|kept| kept.issues == found).unwrap_or_else(|| Arc::new(Listing::new(found)))),
      failure: None,
    },
    Run::Exited { stderr, .. } => failed(stderr.lines().next().unwrap_or_default().to_string()),
    Run::Failed(reason) => failed(reason),
    Run::NotFound => failed(String::from("Saga not found")),
  }
}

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

  fn listing(issues: Vec<Issue>) -> Listing {
    Listing::new(issues)
  }

  fn shown(backlog: &Listing) -> Vec<&str> {
    let name = |row: &Row| match *row {
      Row::Heading(title) => title,
      Row::Issue(at) => backlog.issue(at).id.as_str(),
    };
    backlog.rows.iter().map(name).collect()
  }

  #[test]
  fn a_failed_read_keeps_the_backlog_last_read_beside_its_first_stderr_line() {
    let last = Backlog {
      issues: Some(Arc::new(listing(vec![issue("a", IssueStatus::Open, None, &[])]))),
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
  fn a_read_that_printed_the_same_issues_keeps_the_backlog_already_made() {
    let read = |title: &str| Run::Exited {
      code: 0,
      stdout: format!("{{\"id\":\"a\",\"title\":\"{}\",\"status\":\"open\"}}\n", title),
      stderr: String::new(),
    };
    let first = backlog_after(None, read("One"));

    let (same, changed) = (backlog_after(Some(&first), read("One")), backlog_after(Some(&first), read("Two")));

    let made = |backlog: &Backlog| backlog.issues.clone().expect("a backlog");
    assert!(Arc::ptr_eq(&made(&first), &made(&same)));
    assert_eq!(made(&changed).issue(0).title, "Two");
  }

  #[test]
  fn a_backlog_with_no_saga_to_read_it_says_so() {
    let after = backlog_after(None, Run::NotFound);

    assert_eq!(after.failure.as_deref(), Some("Saga not found"));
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
    let backlog = listing(vec![
      issue("a", IssueStatus::Open, Some(1), &[]),
      issue("b", IssueStatus::InProgress, Some(1), &[]),
      issue("c", IssueStatus::Closed, Some(0), &[]),
    ]);

    assert_eq!((shown(&backlog), backlog.open), (vec!["ACTIVE", "b", "NEXT", "a"], 2));
  }

  #[test]
  fn a_group_sorts_by_priority_with_none_last_then_by_id() {
    let backlog = listing(vec![
      issue("d", IssueStatus::Open, None, &[]),
      issue("c", IssueStatus::Open, Some(2), &[]),
      issue("b", IssueStatus::Open, Some(0), &[]),
      issue("a", IssueStatus::Open, Some(2), &[]),
    ]);

    assert_eq!(shown(&backlog), vec!["NEXT", "b", "a", "c", "d"]);
  }

  #[test]
  fn an_issue_waiting_on_one_not_closed_is_locked_and_one_whose_deps_closed_is_not() {
    let backlog = listing(vec![
      issue("a", IssueStatus::Open, None, &["b"]),
      issue("b", IssueStatus::Open, None, &[]),
      issue("c", IssueStatus::Open, None, &["d"]),
      issue("d", IssueStatus::Closed, None, &[]),
    ]);

    assert_eq!((backlog.locked(backlog.issue(0)), backlog.locked(backlog.issue(2))), (true, false));
  }

  #[test]
  fn an_issue_in_progress_is_never_locked_whatever_it_waits_on() {
    let backlog = listing(vec![issue("a", IssueStatus::InProgress, None, &["b"]), issue("b", IssueStatus::Open, None, &[])]);

    assert!(!backlog.locked(backlog.issue(0)));
  }

  #[test]
  fn dependencies_list_every_level_one_indent_further() {
    let backlog = listing(vec![
      issue("a", IssueStatus::InProgress, None, &["b", "e"]),
      issue("b", IssueStatus::Open, None, &["c"]),
      issue("c", IssueStatus::Open, None, &["d"]),
      issue("d", IssueStatus::Open, None, &[]),
      issue("e", IssueStatus::Closed, None, &[]),
    ]);

    let lines = backlog.dep_lines(backlog.issue(0));

    let shape: Vec<(usize, &str)> = lines.iter().map(|line| (line.depth, line.id)).collect();
    assert_eq!(shape, vec![(0, "b"), (1, "c"), (2, "d"), (0, "e")]);
  }

  #[test]
  fn a_dependency_the_backlog_does_not_list_is_its_id_alone() {
    let backlog = listing(vec![issue("a", IssueStatus::Open, None, &["gone"])]);

    let lines = backlog.dep_lines(backlog.issue(0));

    let gone = DepLine { depth: 0, id: "gone", found: None };
    assert_eq!(lines, vec![gone]);
  }

  #[test]
  fn a_dependency_two_issues_share_draws_its_own_dependencies_only_the_first_time() {
    let backlog = listing(vec![
      issue("a", IssueStatus::Open, None, &["b", "c"]),
      issue("b", IssueStatus::Open, None, &["d"]),
      issue("c", IssueStatus::Open, None, &["d"]),
      issue("d", IssueStatus::Open, None, &["e"]),
      issue("e", IssueStatus::Open, None, &[]),
    ]);

    let lines = backlog.dep_lines(backlog.issue(0));

    let shape: Vec<(usize, &str)> = lines.iter().map(|line| (line.depth, line.id)).collect();
    assert_eq!(shape, vec![(0, "b"), (1, "d"), (2, "e"), (0, "c"), (1, "d")]);
  }

  #[test]
  fn an_issue_draws_at_most_the_cap_of_dependency_lines() {
    let names: Vec<String> = (0..DEP_CAP + 50).map(|index| format!("d{}", index)).collect();
    let deps: Vec<&str> = names.iter().map(String::as_str).collect();
    let backlog = listing(vec![issue("a", IssueStatus::Open, None, &deps)]);

    let lines = backlog.dep_lines(backlog.issue(0));

    assert_eq!(lines.len(), DEP_CAP);
  }

  #[test]
  fn nested_dependencies_draw_at_most_the_cap_of_lines_in_all() {
    let names: Vec<String> = (0..DEP_CAP).map(|index| format!("d{}", index)).collect();
    let deps: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut issues = vec![issue("a", IssueStatus::Open, None, &["b", "c"]), issue("b", IssueStatus::Open, None, &deps[..DEP_CAP / 2 + 20])];
    issues.push(issue("c", IssueStatus::Open, None, &deps[DEP_CAP / 2 - 20..]));
    let backlog = listing(issues);

    let lines = backlog.dep_lines(backlog.issue(0));

    assert_eq!(lines.len(), DEP_CAP);
  }

  #[test]
  fn a_cycle_draws_the_repeated_issue_once_without_its_own_dependencies() {
    let backlog = listing(vec![issue("a", IssueStatus::Open, None, &["b"]), issue("b", IssueStatus::Open, None, &["a"])]);

    let lines = backlog.dep_lines(backlog.issue(0));

    let shape: Vec<(usize, &str)> = lines.iter().map(|line| (line.depth, line.id)).collect();
    assert_eq!(shape, vec![(0, "b"), (1, "a")]);
  }
}

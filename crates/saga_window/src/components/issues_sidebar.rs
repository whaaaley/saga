// The issues sidebar at the window's left, its full height, showing the shown project's backlog: a top bar level with
// the tab bar, the in-progress issues under ACTIVE and the open ones under NEXT, each with its dependencies under it.

use crate::animation;
use crate::icons::{CHECKED_PATH, LOCK_PATH, SPINNER_PATH, UNCHECKED_PATH};
use crate::issues;
use crate::issues::{DepLine, Issue, IssueStatus};
use crate::style::{BLUE, EDGE, GLYPH_SIZE, GREEN, LINE, LINE_RATIO, MARK_SIZE, MUTED, PANEL, RED, TEXT, TOP_BAR_HEIGHT, first_line_icon_top};
use gpui::{AnyElement, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Transformation, div, percentage, px, rgb, svg};

pub(crate) const ISSUES_SIDEBAR_WIDTH: f32 = 380.;

const SMALL_SIZE: f32 = 11.;
const META_SIZE: f32 = 12.;
// How far each level of dependencies sits in from the one above it.
const DEP_INDENT: f32 = 24.;

pub struct IssuesInput<'a> {
  pub issues: &'a [Issue],
  // The shown project, which a path link must resolve inside.
  pub project: &'a std::path::Path,
  // The first line of stderr from a read that failed, shown above the backlog last read.
  pub failure: Option<&'a str>,
}

// An issue's state icon at `size`: a turning spinner in progress, a check once closed, a lock while waiting on an issue
// not closed, and an open circle otherwise.
fn state_icon(issue: Option<&Issue>, all: &[Issue], size: f32) -> AnyElement {
  let (path, color) = match issue {
    Some(issue) if issue.status == IssueStatus::InProgress => (SPINNER_PATH, BLUE),
    Some(issue) if issue.status == IssueStatus::Closed => (CHECKED_PATH, GREEN),
    Some(issue) if issues::locked(issue, all) => (LOCK_PATH, MUTED),
    _ => (UNCHECKED_PATH, MUTED),
  };
  let mut icon = svg().path(String::from(path)).flex_none().size(px(size)).text_color(rgb(color));
  if path == SPINNER_PATH {
    icon = icon.with_transformation(Transformation::rotate(percentage(animation::spinner_turn(animation::animation_step()))));
  }
  icon.into_any_element()
}

// The id, `P<n>` and labels, joined by ` / `.
fn meta(issue: &Issue) -> String {
  let mut parts = vec![issue.id.clone()];
  if let Some(priority) = issue.priority {
    parts.push(format!("P{}", priority));
  }
  if !issue.labels.is_empty() {
    parts.push(issue.labels.join(", "));
  }
  parts.join(" / ")
}

fn dep_line(line: DepLine, all: &[Issue]) -> AnyElement {
  let text = match &line.found {
    Some(found) => format!("{} {}", line.id, found.title),
    None => line.id.clone(),
  };
  div()
    .flex()
    .items_center()
    .gap_2()
    .pl(px(line.depth as f32 * DEP_INDENT))
    .text_size(px(META_SIZE))
    .text_color(rgb(MUTED))
    .child(state_icon(line.found.as_ref(), all, MARK_SIZE))
    .child(div().min_w(px(0.)).truncate().child(text))
    .into_any_element()
}

fn issue_row(index: usize, issue: &Issue, all: &[Issue], project: &std::path::Path) -> AnyElement {
  let locked = issues::locked(issue, all);
  let title_color = rgb(if locked { MUTED } else { TEXT });
  let title = div().whitespace_normal().text_size(px(14.)).line_height(px(14. * LINE_RATIO)).text_color(title_color).child(issue.title.clone());
  let meta = div().text_size(px(META_SIZE)).line_height(px(META_SIZE * LINE_RATIO)).text_color(rgb(MUTED)).child(meta(issue));
  let deps: Vec<AnyElement> = issues::dep_lines(issue, all).into_iter().map(|line| dep_line(line, all)).collect();
  let mut text = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(3.)).child(title).child(meta);
  if !deps.is_empty() {
    text = text.child(div().flex().flex_col().gap_1().pt(px(6.)).children(deps));
  }
  let icon = div().flex_none().mt(px(first_line_icon_top(14., GLYPH_SIZE))).child(state_icon(Some(issue), all, GLYPH_SIZE));
  let mut row = div().id(("issue", index)).flex().items_start().gap_3().px(px(EDGE)).py_2().child(icon).child(text);
  if let Some(link) = issue.link.as_deref().and_then(|link| issues::openable(link, project)) {
    row = row.cursor_pointer().on_click(move |_, _, _| {
      // The link passes to xdg-open as one argument, never through a shell.
      let _ = std::process::Command::new("xdg-open").arg(&link).spawn();
    });
  }
  row.into_any_element()
}

fn group(title: &'static str, found: &[Issue], start: usize, all: &[Issue], project: &std::path::Path) -> Option<AnyElement> {
  if found.is_empty() {
    return None;
  }
  let heading = div().px(px(EDGE)).pt(px(EDGE)).pb_1().text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child(title);
  let rows = found.iter().enumerate().map(|(index, issue)| issue_row(start + index, issue, all, project));
  Some(div().flex().flex_col().child(heading).children(rows).into_any_element())
}

pub fn issues_sidebar(input: IssuesInput) -> AnyElement {
  let all = input.issues;
  let open = all.iter().filter(|issue| issue.status != IssueStatus::Closed).count();
  let label = div().flex_1().text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child("ISSUES");
  let count = div().text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child(format!("{} open", open));
  let top = div()
    .flex_none()
    .flex()
    .items_center()
    .h(px(TOP_BAR_HEIGHT))
    .px(px(EDGE))
    .pt(px(1.))
    .border_b_1()
    .border_color(rgb(LINE))
    .child(label)
    .child(count);
  let (active, next) = issues::groups(all);
  let failure = input.failure.map(|failure| div().px(px(EDGE)).pt(px(EDGE)).text_color(rgb(RED)).child(String::from(failure)));
  let body = div()
    .id("issues")
    .flex_1()
    .min_h(px(0.))
    .overflow_y_scroll()
    .flex()
    .flex_col()
    .pb(px(EDGE))
    .children(failure)
    .children(group("ACTIVE", &active, 0, all, input.project))
    .children(group("NEXT", &next, active.len(), all, input.project));
  div()
    .flex_none()
    .w(px(ISSUES_SIDEBAR_WIDTH))
    .h_full()
    .flex()
    .flex_col()
    .bg(rgb(PANEL))
    .border_r_1()
    .border_color(rgb(LINE))
    .child(top)
    .child(body)
    .into_any_element()
}

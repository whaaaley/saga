use crate::animation;
use crate::components::scroll::Scroll;
use crate::icons::{CHECKED_PATH, LOCK_PATH, SPINNER_PATH, UNCHECKED_PATH};
use crate::issues;
use crate::issues::{DepLine, Issue, IssueStatus, Listing, Row};
use crate::list_rows::{Estimate, OVERDRAW, changed_range, splice_in_place};
use crate::style::{BLUE, EDGE, GLYPH_SIZE, GREEN, LINE, LINE_RATIO, MARK_SIZE, MUTED, PANEL, RED, TEXT, TOP_BAR_HEIGHT, first_line_icon_top};
use crate::system;
use gpui::{AnyElement, InteractiveElement, IntoElement, ListAlignment, ListState, ParentElement, StatefulInteractiveElement, Styled, Transformation, div, list, percentage, px, rgb, svg};
use std::path::Path;
use std::sync::Arc;

pub(crate) const ISSUES_SIDEBAR_WIDTH: f32 = 380.;

const SMALL_SIZE: f32 = 11.;
const META_SIZE: f32 = 12.;
const DEP_INDENT: f32 = 24.;
const ROW_ESTIMATE: f32 = 64.;

pub(crate) struct IssuesInput<'a> {
  pub issues: &'a Arc<Listing>,
  pub project: &'a Path,
  pub failure: Option<&'a str>,
}

#[derive(PartialEq)]
enum Shown<'a> {
  Failure(&'a str),
  Heading(&'static str),
  Issue(&'a Issue, Vec<DepLine<'a>>),
}

impl Shown<'_> {
  fn same_place(&self, other: &Shown) -> bool {
    match (self, other) {
      (Shown::Issue(issue, _), Shown::Issue(other, _)) => issue.id == other.id,
      _ => self == other,
    }
  }
}

fn shown_rows<'a>(listing: &'a Listing, failure: Option<&'a str>) -> Vec<Shown<'a>> {
  let rows = listing.rows.iter().map(|row| match *row {
    Row::Heading(title) => Shown::Heading(title),
    Row::Issue(at) => {
      let issue = listing.issue(at);
      Shown::Issue(issue, listing.dep_lines(issue))
    }
  });
  failure.map(Shown::Failure).into_iter().chain(rows).collect()
}

pub(crate) struct IssuesPane {
  state: ListState,
  pub(crate) scroll: Scroll,
  estimate: Estimate,
  listing: Arc<Listing>,
  failure: Option<String>,
}

impl IssuesPane {
  pub(crate) fn new() -> IssuesPane {
    let state = ListState::new(0, ListAlignment::Top, px(OVERDRAW));
    IssuesPane {
      scroll: Scroll::over_list(state.clone(), rgb(LINE)),
      state,
      estimate: Estimate::new(ROW_ESTIMATE),
      listing: Arc::default(),
      failure: None,
    }
  }

  fn sync(&mut self, listing: &Arc<Listing>, failure: Option<&str>) {
    if Arc::ptr_eq(&self.listing, listing) && self.failure.as_deref() == failure {
      return self.estimate.keep(&self.state, false);
    }
    let (was, now) = (shown_rows(&self.listing, self.failure.as_deref()), shown_rows(listing, failure));
    let (range, count) = changed_range(&was, &now);
    splice_in_place(&self.state, range, count, |at| now.iter().position(|row| row.same_place(&was[at])).unwrap_or(at));
    self.estimate.keep(&self.state, true);
    self.listing = listing.clone();
    self.failure = failure.map(String::from);
  }
}

fn state_icon(issue: Option<&Issue>, locked: bool, size: f32) -> AnyElement {
  let (path, color) = match issue {
    Some(issue) if issue.status == IssueStatus::InProgress => (SPINNER_PATH, BLUE),
    Some(issue) if issue.status == IssueStatus::Closed => (CHECKED_PATH, GREEN),
    Some(_) if locked => (LOCK_PATH, MUTED),
    _ => (UNCHECKED_PATH, MUTED),
  };
  let mut icon = svg().path(String::from(path)).flex_none().size(px(size)).text_color(rgb(color));
  if path == SPINNER_PATH {
    icon = icon.with_transformation(Transformation::rotate(percentage(animation::spinner_turn(animation::animation_step()))));
  }
  icon.into_any_element()
}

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

fn dep_line(line: DepLine, listing: &Listing) -> AnyElement {
  let text = match &line.found {
    Some(found) => format!("{} {}", line.id, found.title),
    None => String::from(line.id),
  };
  div()
    .flex()
    .items_center()
    .gap_2()
    .pl(px(line.depth as f32 * DEP_INDENT))
    .text_size(px(META_SIZE))
    .text_color(rgb(MUTED))
    .child(state_icon(line.found, line.found.is_some_and(|found| listing.locked(found)), MARK_SIZE))
    .child(div().min_w(px(0.)).truncate().child(text))
    .into_any_element()
}

fn issue_row(index: usize, issue: &Issue, listing: &Listing, project: &Path) -> AnyElement {
  let locked = listing.locked(issue);
  let title_color = rgb(if locked { MUTED } else { TEXT });
  let title = div().whitespace_normal().text_size(px(14.)).line_height(px(14. * LINE_RATIO)).text_color(title_color).child(issue.title.clone());
  let meta = div().text_size(px(META_SIZE)).line_height(px(META_SIZE * LINE_RATIO)).text_color(rgb(MUTED)).child(meta(issue));
  let deps: Vec<AnyElement> = listing.dep_lines(issue).into_iter().map(|line| dep_line(line, listing)).collect();
  let mut text = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(3.)).child(title).child(meta);
  if !deps.is_empty() {
    text = text.child(div().flex().flex_col().gap_1().pt(px(6.)).children(deps));
  }
  let icon = div().flex_none().mt(px(first_line_icon_top(14., GLYPH_SIZE))).child(state_icon(Some(issue), locked, GLYPH_SIZE));
  let mut row = div()
    .id(("issue", index))
    .debug_selector(move || format!("issue-{}", index))
    .w_full()
    .flex()
    .items_start()
    .gap_3()
    .px(px(EDGE))
    .py_2()
    .child(icon)
    .child(text);
  if let Some(link) = issue.link.as_deref().and_then(|link| issues::openable(link, project)).filter(|link| system::opens(link)) {
    row = row.cursor_pointer().on_click(move |_, _, _| system::open(link.as_ref()));
  }
  row.into_any_element()
}

fn heading(title: &'static str) -> AnyElement {
  div().px(px(EDGE)).pt(px(EDGE)).pb_1().text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child(title).into_any_element()
}

fn row(at: usize, listing: &Listing, failure: Option<&str>, project: &Path) -> AnyElement {
  let Some(place) = at.checked_sub(usize::from(failure.is_some())) else {
    return div()
      .px(px(EDGE))
      .pt(px(EDGE))
      .text_color(rgb(RED))
      .child(String::from(failure.unwrap_or_default()))
      .debug_selector(|| String::from("issues-failure"))
      .into_any_element();
  };
  match listing.rows[place] {
    Row::Heading(title) => heading(title),
    Row::Issue(issue) => issue_row(issue, listing.issue(issue), listing, project),
  }
}

pub(crate) fn issues_sidebar(input: IssuesInput, pane: &mut IssuesPane) -> AnyElement {
  pane.sync(input.issues, input.failure);
  let label = div().flex_1().text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child("ISSUES");
  let count = div().text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child(format!("{} open", input.issues.open));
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
  let (listing, failure, project) = (pane.listing.clone(), pane.failure.clone(), input.project.to_path_buf());
  let rows = list(pane.state.clone(), move |at, _, _| row(at, &listing, failure.as_deref(), &project)).pb(px(EDGE));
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
    .child(pane.scroll.list_area(rows).flex_1().min_h(px(0.)))
    .into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{Context, Render, TestAppContext, VisualTestContext, Window, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  struct Held {
    listing: Arc<Listing>,
    failure: Option<&'static str>,
    pane: IssuesPane,
  }

  struct Shown(Rc<RefCell<Held>>);

  impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let Held { listing, failure, pane } = &mut *self.0.borrow_mut();
      let input = IssuesInput {
        issues: listing,
        project: Path::new("/"),
        failure: *failure,
      };
      div().size_full().flex().child(issues_sidebar(input, pane))
    }
  }

  fn listing(count: usize) -> Arc<Listing> {
    let issue = |number: usize| Issue {
      id: format!("sg-{:03}", number),
      title: format!("Issue {}", number),
      status: IssueStatus::Open,
      priority: None,
      labels: Vec::new(),
      deps: Vec::new(),
      link: None,
    };
    Arc::new(Listing::new((0..count).map(issue).collect()))
  }

  fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
  }

  fn opened(count: usize, cx: &mut TestAppContext) -> (Rc<RefCell<Held>>, &mut VisualTestContext) {
    let held = Rc::new(RefCell::new(Held {
      listing: listing(count),
      failure: None,
      pane: IssuesPane::new(),
    }));
    let drawn = held.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Shown(drawn));
    cx.simulate_resize(size(px(600.), px(400.)));
    redraw(cx);
    (held, cx)
  }

  #[gpui::test]
  fn a_long_backlog_draws_its_last_issue_only_once_scrolled_to(cx: &mut TestAppContext) {
    let (held, cx) = opened(300, cx);
    let first = (cx.debug_bounds("issue-0").is_some(), cx.debug_bounds("issue-299").is_some());

    for _ in 0..3 {
      let scroll = held.borrow().pane.scroll.clone();
      scroll.jump(scroll.overflow());
      redraw(cx);
    }

    assert_eq!(first, (true, false));
    let last = cx.debug_bounds("issue-299").expect("the last issue");
    assert!(last.bottom() <= px(400.), "{:?}", last);
  }

  #[gpui::test]
  fn a_long_title_wraps_inside_the_sidebar(cx: &mut TestAppContext) {
    let (held, cx) = opened(3, cx);
    let short = cx.debug_bounds("issue-0").expect("the first issue");

    let mut issues: Vec<Issue> = (0..3).map(|at| held.borrow().listing.issue(at).clone()).collect();
    issues[0].title = "Quote a value holding a comma ".repeat(8);
    held.borrow_mut().listing = Arc::new(Listing::new(issues));
    redraw(cx);

    let long = cx.debug_bounds("issue-0").expect("the first issue");
    assert!(long.right() <= px(ISSUES_SIDEBAR_WIDTH) && long.size.height > short.size.height, "{:?} {:?}", short, long);
  }

  #[gpui::test]
  fn a_failed_read_shows_its_failure_above_the_issues_kept(cx: &mut TestAppContext) {
    let (held, cx) = opened(3, cx);
    let before = cx.debug_bounds("issue-0").expect("the first issue");

    held.borrow_mut().failure = Some("saga.hooks.issues timed out");
    redraw(cx);

    let failure = cx.debug_bounds("issues-failure").expect("the failure");
    let after = cx.debug_bounds("issue-0").expect("the first issue");
    assert!(failure.bottom() <= after.top() && after.top() > before.top());
  }

  #[gpui::test]
  fn a_backlog_read_again_shorter_draws_the_issues_it_now_holds(cx: &mut TestAppContext) {
    let (held, cx) = opened(4, cx);

    held.borrow_mut().listing = listing(2);
    redraw(cx);

    assert_eq!((cx.debug_bounds("issue-1").is_some(), cx.debug_bounds("issue-3").is_some()), (true, false));
  }

  fn changed(held: &Rc<RefCell<Held>>, change: impl Fn(&mut Vec<Issue>)) {
    let mut issues: Vec<Issue> = (0..100).map(|at| held.borrow().listing.issue(at).clone()).collect();
    change(&mut issues);
    held.borrow_mut().listing = Arc::new(Listing::new(issues));
  }

  fn scrolled_to_the_middle(cx: &mut TestAppContext) -> (Rc<RefCell<Held>>, &mut VisualTestContext) {
    let (held, cx) = opened(100, cx);
    held.borrow().pane.state.scroll_to(gpui::ListOffset { item_ix: 51, offset_in_item: px(5.) });
    redraw(cx);
    (held, cx)
  }

  #[gpui::test]
  fn a_backlog_changed_above_and_below_keeps_the_issue_being_read_in_place(cx: &mut TestAppContext) {
    let (held, cx) = scrolled_to_the_middle(cx);
    let before = cx.debug_bounds("issue-50").expect("the issue read");

    changed(&held, |issues| {
      issues[0].status = IssueStatus::Closed;
      issues[99].title = String::from("Renamed");
    });
    redraw(cx);

    assert_eq!(cx.debug_bounds("issue-50"), Some(before));
  }

  #[gpui::test]
  fn a_backlog_whose_issue_being_read_closed_stays_near_it(cx: &mut TestAppContext) {
    let (held, cx) = scrolled_to_the_middle(cx);

    changed(&held, |issues| {
      issues[0].title = String::from("Renamed");
      issues[50].status = IssueStatus::Closed;
      issues[99].title = String::from("Renamed");
    });
    redraw(cx);

    assert!(cx.debug_bounds("issue-51").is_some());
  }

  #[gpui::test]
  fn a_backlog_at_its_top_shows_an_issue_added_above(cx: &mut TestAppContext) {
    let (held, cx) = opened(100, cx);

    changed(&held, |issues| {
      issues[60].priority = Some(0);
      issues[99].title = String::from("Renamed");
    });
    redraw(cx);

    assert!(cx.debug_bounds("issue-60").is_some());
  }

  #[test]
  fn an_issue_whose_dependency_gains_one_of_its_own_counts_as_changed() {
    let with = |deps: Vec<String>| {
      let mut issues: Vec<Issue> = (0..3).map(|at| listing(3).issue(at).clone()).collect();
      issues[0].deps = vec![String::from("sg-002")];
      issues[2].status = IssueStatus::Closed;
      issues[2].deps = deps;
      Listing::new(issues)
    };
    let (was, now) = (with(Vec::new()), with(vec![String::from("sg-404")]));

    assert_eq!(changed_range(&shown_rows(&was, None), &shown_rows(&now, None)), (1..2, 1));
  }
}

use crate::detection::Decided;
use crate::sound::{Notices, ProjectPoll};
use crate::tabs;
use crate::tabs::{Lifecycle, SagaTab};
use std::path::Path;
use std::time::{Duration, Instant};

// How long a toast shows before it fades, unless its close button takes it sooner.
pub(crate) const TOAST_FADE: Duration = Duration::from_secs(6);

// How far below the top of the saga's body the toasts start, clear of its header and progress bar.
pub(crate) const TOAST_TOP: f32 = 104.;

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum ToastKind {
  Outside,
  Failed,
  Waiting,
  ChapterDone,
  SagaComplete,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Toast {
  pub(crate) kind: ToastKind,
  pub(crate) title: String,
  pub(crate) body: String,
  // The saga an activity toast is about, so two sagas whose names read alike keep a toast each.
  pub(crate) about: Option<SagaTab>,
}

// The toast for a decided record no press of this window made.
pub(crate) fn outside_toast(record: &Decided) -> Toast {
  Toast {
    kind: ToastKind::Outside,
    title: String::from("Decided outside the window"),
    body: format!("{}, {}: {} on {} was written without a window press", record.tool, tabs::tab_name(&record.project), record.answer, record.id),
    about: None,
  }
}

// The toast for a press whose command failed, naming what was pressed and the command's error.
pub(crate) fn failed_toast(label: &str, tool: &str, project: &Path, error: &str) -> Toast {
  Toast {
    kind: ToastKind::Failed,
    title: format!("{} failed", label),
    body: format!("{}, {}: {}", tool, tabs::tab_name(project), error),
    about: None,
  }
}

// The activity toasts one poll raises against the runs each saga's last successful poll saw, none for the shown tab.
pub(crate) fn activity_toasts(before: &Notices, polls: &[ProjectPoll], shown: Option<&SagaTab>) -> Vec<Toast> {
  let mut toasts = Vec::new();
  for (_, runs) in polls {
    let Some(runs) = runs else { continue };
    for (key, read) in runs {
      let (Some(now), Some(was)) = (read, before.seen.get(key)) else { continue };
      if shown == Some(&key.tab) {
        continue;
      }
      let named = format!("{}: {}", tabs::tab_name(&key.tab.project), key.tab.saga);
      let toast = |kind, title: &str, body: String| Toast {
        kind,
        title: String::from(title),
        body,
        about: Some(key.tab.clone()),
      };
      if was.lifecycle != Lifecycle::Complete && now.lifecycle == Lifecycle::Complete {
        toasts.push(toast(ToastKind::SagaComplete, "Saga complete", named));
        continue;
      }
      if now.chapters > was.chapters {
        toasts.push(toast(ToastKind::ChapterDone, "Chapter done", format!("{}: chapter {}", named, now.last_done)));
      }
      if now.held > was.held {
        toasts.push(toast(ToastKind::Waiting, "Step waiting for you", named));
      }
    }
  }
  toasts
}

// The saga a click on the toast jumps to: only a waiting toast takes the click, to bring its held step into view.
pub(crate) fn jump_target(toast: &Toast) -> Option<&SagaTab> {
  toast.about.as_ref().filter(|_| toast.kind == ToastKind::Waiting)
}

// The toasts showing, newest first, each with when it showed.
#[derive(Default)]
pub(crate) struct Toasts {
  pub(crate) showing: Vec<(u64, Toast, Instant)>,
  next: u64,
}

impl Toasts {
  // A toast saying what one already showing says takes its place, newest, so repeats never stack.
  pub(crate) fn push(&mut self, toast: Toast, now: Instant) {
    self.showing.retain(|(_, shown, _)| shown != &toast);
    self.next += 1;
    self.showing.insert(0, (self.next, toast, now));
  }

  pub(crate) fn dismiss(&mut self, id: u64) {
    self.showing.retain(|(shown, _, _)| *shown != id);
  }

  // Drops each toast shown `TOAST_FADE` or longer before `now`.
  pub(crate) fn expire(&mut self, now: Instant) {
    self.showing.retain(|(_, _, shown)| now.duration_since(*shown) < TOAST_FADE);
  }

  // When the oldest toast showing fades, so an idle window wakes to take it down.
  pub(crate) fn next_fade(&self) -> Option<Instant> {
    self.showing.iter().map(|(_, _, shown)| *shown + TOAST_FADE).min()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::sound::{RunKey, Seen};
  use crate::{parse, sound};
  use std::path::PathBuf;

  fn tab(saga: &str) -> SagaTab {
    SagaTab {
      project: PathBuf::from("/work/demo"),
      saga: String::from(saga),
    }
  }

  fn seen(lifecycle: Lifecycle, held: usize, chapters: usize, last_done: &str) -> Seen {
    Seen {
      lifecycle,
      passed: 0,
      held,
      chapters,
      last_done: String::from(last_done),
    }
  }

  fn poll(saga: &str, run: u64, now: Seen) -> Vec<ProjectPoll> {
    vec![(PathBuf::from("/work/demo"), Some(vec![(RunKey { tab: tab(saga), run }, Some(now))]))]
  }

  fn before(saga: &str, run: u64, was: Seen) -> Notices {
    let mut notices = Notices::default();
    notices.seen.insert(RunKey { tab: tab(saga), run }, was);
    notices
  }

  fn kinds(toasts: &[Toast]) -> Vec<ToastKind> {
    toasts.iter().map(|toast| toast.kind).collect()
  }

  #[test]
  fn a_step_newly_waiting_for_the_user_raises_a_waiting_toast() {
    let was = before("demo", 1, seen(Lifecycle::InProgress, 0, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::Held, 1, 0, "")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::Waiting]);
    assert_eq!(toasts[0].title, "Step waiting for you");
    assert_eq!(toasts[0].body, "demo: demo");
  }

  #[test]
  fn sagas_whose_names_read_alike_in_different_projects_keep_a_toast_each() {
    let mut toasts = Toasts::default();
    let waiting = |project: &str| Toast {
      kind: ToastKind::Waiting,
      title: String::from("Step waiting for you"),
      body: String::from("demo: plan"),
      about: Some(SagaTab {
        project: PathBuf::from(project),
        saga: String::from("plan"),
      }),
    };
    let now = Instant::now();

    toasts.push(waiting("/one/demo"), now);
    toasts.push(waiting("/two/demo"), now);

    assert_eq!(toasts.showing.len(), 2);
  }

  #[test]
  fn a_toast_like_one_already_showing_replaces_it_rather_than_stacking() {
    let mut toasts = Toasts::default();
    let waiting = || Toast {
      kind: ToastKind::Waiting,
      title: String::from("Step waiting for you"),
      body: String::from("demo: demo"),
      about: None,
    };
    let now = Instant::now();

    toasts.push(waiting(), now);
    toasts.push(waiting(), now);

    assert_eq!(toasts.showing.len(), 1);
  }

  #[test]
  fn several_chapters_done_between_polls_raise_one_toast_naming_the_last() {
    let was = before("demo", 1, seen(Lifecycle::InProgress, 0, 1, "1 plan"));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::InProgress, 0, 3, "3 build")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::ChapterDone]);
    assert_eq!(toasts[0].title, "Chapter done");
    assert_eq!(toasts[0].body, "demo: demo: chapter 3 build");
  }

  #[test]
  fn a_saga_completing_raises_saga_complete_alone() {
    let was = before("demo", 1, seen(Lifecycle::InProgress, 0, 2, "2 build"));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::Complete, 0, 3, "3 commit")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::SagaComplete]);
    assert_eq!(toasts[0].body, "demo: demo");
  }

  #[test]
  fn the_first_poll_of_a_run_raises_nothing() {
    let toasts = activity_toasts(&Notices::default(), &poll("demo", 1, seen(Lifecycle::Held, 1, 2, "2 build")), None);

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn a_new_run_under_the_same_name_raises_nothing_on_its_first_poll() {
    let was = before("demo", 1, seen(Lifecycle::InProgress, 0, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 2, seen(Lifecycle::Held, 1, 0, "")), None);

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn the_shown_tab_raises_no_activity_toast() {
    let was = before("demo", 1, seen(Lifecycle::InProgress, 0, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::Held, 1, 0, "")), Some(&tab("demo")));

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn a_failed_poll_raises_nothing() {
    let was = before("demo", 1, seen(Lifecycle::InProgress, 0, 0, ""));
    let failed = vec![(PathBuf::from("/work/demo"), None)];

    let toasts = activity_toasts(&was, &failed, None);

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn the_last_done_chapter_is_the_last_whose_steps_all_passed() {
    let text = "Saga\nchapter 1: plan\n  passed  1. Plan it\nchapter 2: build\n  passed  2. Build it\nchapter 3: ship\n  active  3. Ship it\n";

    let done = parse::last_done(&parse::parse_status(text));

    assert_eq!(done, "2 build");
  }

  #[test]
  fn no_chapter_is_done_before_any_chapters_steps_all_pass() {
    let done = parse::last_done(&parse::parse_status("Saga\nchapter 1: plan\n  active  1. Plan it\n"));

    assert_eq!(done, "");
  }

  #[test]
  fn a_step_passing_raises_no_toast() {
    let mut now = seen(Lifecycle::InProgress, 0, 0, "");
    now.passed = 1;
    let was = before("demo", 1, seen(Lifecycle::InProgress, 0, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 1, now), None);

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn a_held_step_raises_a_waiting_toast_while_other_work_keeps_the_saga_in_progress() {
    let was = before("demo", 1, seen(Lifecycle::InProgress, 0, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::InProgress, 1, 0, "")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::Waiting]);
  }

  #[test]
  fn a_change_after_a_failed_poll_is_judged_against_the_last_successful_poll() {
    let was = before("demo", 1, seen(Lifecycle::InProgress, 0, 0, ""));
    let kept = sound::noticed(&was, &[(PathBuf::from("/work/demo"), None)], None);

    let toasts = activity_toasts(&kept, &poll("demo", 1, seen(Lifecycle::Held, 1, 0, "")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::Waiting]);
  }

  #[test]
  fn a_record_not_from_the_window_names_its_tool_project_answer_and_id() {
    let record = Decided {
      project: PathBuf::from("/work/viewport"),
      tool: String::from("parity"),
      id: String::from("ada1970b"),
      answer: String::from("accept"),
      window: String::new(),
    };

    let toast = outside_toast(&record);

    assert_eq!(toast.title, "Decided outside the window");
    assert_eq!(toast.body, "parity, viewport: accept on ada1970b was written without a window press");
  }

  #[test]
  fn a_failed_press_names_its_label_tool_project_and_error() {
    let toast = failed_toast("Drop", "saga", Path::new("/work/crush"), "no saga named crush-0-2 is started");

    assert_eq!(toast.title, "Drop failed");
    assert_eq!(toast.body, "saga, crush: no saga named crush-0-2 is started");
  }

  #[test]
  fn toasts_show_newest_first() {
    let mut toasts = Toasts::default();
    let now = Instant::now();
    toasts.push(failed_toast("Drop", "saga", Path::new("/a"), "one"), now);
    toasts.push(failed_toast("Drop", "saga", Path::new("/a"), "two"), now);

    let bodies: Vec<&str> = toasts.showing.iter().map(|(_, toast, _)| toast.body.as_str()).collect();

    assert_eq!(bodies, vec!["saga, a: two", "saga, a: one"]);
  }

  #[test]
  fn a_dismissed_toast_is_gone_and_the_others_stay() {
    let mut toasts = Toasts::default();
    toasts.push(failed_toast("Drop", "saga", Path::new("/a"), "one"), Instant::now());
    toasts.push(failed_toast("Drop", "saga", Path::new("/a"), "two"), Instant::now());
    let (id, _, _) = toasts.showing[0].clone();

    toasts.dismiss(id);

    let bodies: Vec<&str> = toasts.showing.iter().map(|(_, toast, _)| toast.body.as_str()).collect();
    assert_eq!(bodies, vec!["saga, a: one"]);
  }

  #[test]
  fn a_done_toast_fades_at_toast_fade() {
    let mut toasts = Toasts::default();
    let shown = Instant::now();
    let done = Toast {
      kind: ToastKind::ChapterDone,
      title: String::from("Chapter done"),
      body: String::new(),
      about: None,
    };
    toasts.push(done, shown);

    toasts.expire(shown + TOAST_FADE - Duration::from_millis(1));
    let before_fade = toasts.showing.len();
    toasts.expire(shown + TOAST_FADE);

    assert_eq!((before_fade, toasts.showing.len()), (1, 0));
  }

  #[test]
  fn the_next_fade_is_the_oldest_toasts() {
    let mut toasts = Toasts::default();
    let first = Instant::now();
    toasts.push(of_kind(ToastKind::Waiting), first);
    toasts.push(of_kind(ToastKind::Failed), first + Duration::from_secs(2));

    assert_eq!(toasts.next_fade(), Some(first + TOAST_FADE));
  }

  #[test]
  fn no_toast_showing_needs_no_wake() {
    assert_eq!(Toasts::default().next_fade(), None);
  }

  fn of_kind(kind: ToastKind) -> Toast {
    Toast {
      kind,
      title: String::new(),
      body: String::new(),
      about: None,
    }
  }

  #[test]
  fn a_saga_complete_toast_fades_at_toast_fade() {
    let mut toasts = Toasts::default();
    let shown = Instant::now();
    toasts.push(of_kind(ToastKind::SagaComplete), shown);

    toasts.expire(shown + TOAST_FADE);

    assert!(toasts.showing.is_empty());
  }

  #[test]
  fn failed_outside_and_waiting_toasts_fade_at_toast_fade() {
    let mut toasts = Toasts::default();
    let shown = Instant::now();
    for kind in [ToastKind::Failed, ToastKind::Outside, ToastKind::Waiting] {
      toasts.push(of_kind(kind), shown);
    }

    toasts.expire(shown + TOAST_FADE - Duration::from_millis(1));
    let before_fade = toasts.showing.len();
    toasts.expire(shown + TOAST_FADE);

    assert_eq!((before_fade, toasts.showing.len()), (3, 0));
  }

  #[test]
  fn a_click_on_a_waiting_toast_jumps_to_the_saga_it_names() {
    let toast = Toast {
      about: Some(tab("ship")),
      ..of_kind(ToastKind::Waiting)
    };

    assert_eq!(jump_target(&toast), Some(&tab("ship")));
  }

  #[test]
  fn a_click_on_any_other_toast_jumps_nowhere() {
    for kind in [ToastKind::Outside, ToastKind::Failed, ToastKind::ChapterDone, ToastKind::SagaComplete] {
      let toast = Toast { about: Some(tab("ship")), ..of_kind(kind) };

      assert_eq!(jump_target(&toast), None);
    }
  }
}

use crate::log;
use crate::log::{Kind, Said};
use crate::parse;
use crate::parse::{Label, Run, Status, View};
use crate::sign_off::SignOffs;
use crate::sound::Ding;
use crate::tabs;
use crate::tabs::{Lifecycle, Listed, Row, SagaTab};
use crate::toasts;
use crate::toasts::{Toast, ToastKind};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) enum Event<'a> {
  Poll {
    polls: &'a [ProjectPoll],
    heard: &'a [HeardPoll],
    muted: &'a HashSet<PathBuf>,
    shown: Option<&'a SagaTab>,
  },
  Failed {
    label: &'a str,
    tool: &'a str,
    project: &'a Path,
    error: &'a str,
  },
}

#[derive(Debug, PartialEq, Default)]
pub(crate) struct Noticed {
  pub(crate) toasts: Vec<Toast>,
  pub(crate) ding: Option<Ding>,
  pub(crate) dinged: Vec<SagaTab>,
  pub(crate) pulsed: Vec<usize>,
}

pub(crate) fn notice(before: &Notices, event: &Event) -> (Notices, Noticed) {
  match *event {
    Event::Poll { polls, heard, muted, shown } => {
      let toasts = activity_toasts(before, polls, shown);
      let (after, ding) = listened(&noticed(before, polls, shown), heard, muted);
      let dinged = after.dinged.iter().filter(|tab| Some(*tab) != shown).cloned().collect();
      let pulsed = after.passed.iter().filter(|(tab, _)| Some(tab) == shown).map(|(_, number)| *number).collect();
      (after, Noticed { toasts, ding, dinged, pulsed })
    }
    Event::Failed { label, tool, project, error } => {
      let toasts = vec![toasts::failed_toast(label, tool, project, error)];
      let noticed = Noticed {
        toasts,
        ding: None,
        dinged: Vec::new(),
        pulsed: Vec::new(),
      };
      (before.clone(), noticed)
    }
  }
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Seen {
  pub(crate) lifecycle: Lifecycle,
  pub(crate) passed: usize,
  pub(crate) waiting: Option<usize>,
  pub(crate) chapters: usize,
  pub(crate) last_done: String,
}

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) struct RunKey {
  pub(crate) tab: SagaTab,
  pub(crate) run: u64,
}

#[derive(Debug, PartialEq, Default, Clone)]
pub(crate) struct Notices {
  pub(crate) seen: HashMap<RunKey, Seen>,
  pub(crate) bells: HashSet<RunKey>,
  pub(crate) cursors: HashMap<RunKey, u64>,
  pub(crate) dinged: Vec<SagaTab>,
  pub(crate) passed: Vec<(SagaTab, usize)>,
}

pub(crate) type ProjectPoll = (PathBuf, Option<Vec<(RunKey, Option<Seen>)>>);

pub(crate) fn noticed(notices: &Notices, polls: &[ProjectPoll], shown: Option<&SagaTab>) -> Notices {
  let mut found = notices.clone();
  for (project, runs) in polls {
    let Some(runs) = runs else { continue };
    let listed: HashSet<&RunKey> = runs.iter().map(|(key, _)| key).collect();
    found.seen.retain(|key, _| key.tab.project != *project || listed.contains(key));
    found.bells.retain(|key| key.tab.project != *project || listed.contains(key));
    for (key, read) in runs {
      let Some(now) = read else { continue };
      let finished = found.seen.get(key).is_some_and(|before| before.lifecycle != Lifecycle::Complete && now.lifecycle == Lifecycle::Complete);
      if finished && shown != Some(&key.tab) {
        found.bells.insert(key.clone());
      }
      found.seen.insert(key.clone(), now.clone());
    }
  }
  found
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Heard {
  pub(crate) seq: u64,
  pub(crate) at: u64,
  pub(crate) text: String,
}

pub(crate) type EventsRead = (RunKey, Option<Vec<Heard>>);

pub(crate) type HeardPoll = (PathBuf, Option<Vec<EventsRead>>);

pub(crate) fn parsed_events(text: &str) -> Option<Vec<Heard>> {
  let parsed = |line: &str| {
    let mut fields = line.splitn(3, ' ');
    Some(Heard {
      seq: fields.next()?.parse().ok()?,
      at: fields.next()?.parse().ok()?,
      text: String::from(fields.next()?),
    })
  };
  text.lines().map(parsed).collect()
}

pub(crate) fn events_read(read: Run) -> Option<Vec<Heard>> {
  match read {
    Run::Exited { code: 0 | 1 | 3, stdout, .. } => parsed_events(&stdout),
    _ => None,
  }
}

pub(crate) fn passed_step(event: &str) -> Option<usize> {
  match log::said(event)? {
    Said {
      kind: Kind::Step,
      about: Some(Row::Step(number)),
      ..
    } => Some(number),
    _ => None,
  }
}

pub(crate) fn event_ding(event: &str) -> Option<Ding> {
  log::said(event)?.kind.ding()
}

pub(crate) fn listened(notices: &Notices, polls: &[HeardPoll], muted: &HashSet<PathBuf>) -> (Notices, Option<Ding>) {
  let mut found = notices.clone();
  found.dinged.clear();
  found.passed.clear();
  let mut ding = None;
  for (project, reads) in polls {
    let Some(reads) = reads else { continue };
    found.cursors.retain(|key, _| key.tab.project != *project || reads.iter().any(|(read, _)| read == key));
    let (heard, sounded) = listened_project(&found, reads);
    found = heard;
    if !muted.contains(project) {
      ding = ding.max(sounded);
    }
  }
  (found, ding)
}

fn listened_project(notices: &Notices, reads: &[EventsRead]) -> (Notices, Option<Ding>) {
  let mut found = notices.clone();
  let mut ding = None;
  for (key, read) in reads {
    let Some(events) = read else { continue };
    let last = events.iter().map(|event| event.seq).max().unwrap_or_default();
    if let Some(cursor) = found.cursors.get(key) {
      let fresh: Vec<&str> = events.iter().filter(|event| event.seq > *cursor).map(|event| event.text.as_str()).collect();
      let passed: Vec<usize> = fresh.iter().filter_map(|event| passed_step(event)).collect();
      if !passed.is_empty() {
        found.dinged.push(key.tab.clone());
      }
      found.passed.extend(passed.into_iter().map(|number| (key.tab.clone(), number)));
      let heard = fresh.into_iter().filter_map(event_ding).max();
      ding = ding.max(heard);
    }
    let cursor = found.cursors.get(key).copied().unwrap_or_default().max(last);
    found.cursors.insert(key.clone(), cursor);
  }
  (found, ding)
}

pub(crate) fn muted_after(last: bool, run: &Run) -> bool {
  match run {
    Run::Exited { code: 0, stdout, .. } => stdout.lines().any(|line| line == "sound off"),
    _ => last,
  }
}

pub(crate) fn acknowledged(notices: &Notices, shown: &SagaTab) -> Notices {
  let mut found = notices.clone();
  found.bells.retain(|key| key.tab != *shown);
  found
}

pub(crate) fn rings(notices: &Notices, tab: &SagaTab) -> bool {
  notices.bells.iter().any(|key| key.tab == *tab)
}

pub(crate) fn waiting_step(status: &Status) -> Option<usize> {
  status.chapters.iter().find(|chapter| chapter.label == Label::Waiting).map(|chapter| chapter.number)
}

pub(crate) type Polled = (PathBuf, Result<Vec<(Listed, View, SignOffs)>, View>);

pub(crate) fn notice_polls(results: &[Polled]) -> Vec<ProjectPoll> {
  let seen_run = |project: &PathBuf, (saga, view, _): &(Listed, View, SignOffs)| {
    let tab = SagaTab {
      project: project.clone(),
      saga: saga.name.clone(),
    };
    let read = match view {
      View::Saga { status, state, .. } => Some(Seen {
        lifecycle: *state,
        passed: parse::passed_count(status),
        waiting: waiting_step(status),
        chapters: parse::chapters_done(status),
        last_done: parse::last_done(status),
      }),
      _ => None,
    };
    (RunKey { tab, run: saga.run }, read)
  };
  let project_poll = |(project, result): &Polled| (project.clone(), result.as_ref().ok().map(|sagas| sagas.iter().map(|listed| seen_run(project, listed)).collect()));
  results.iter().map(project_poll).collect()
}

pub(crate) fn activity_toasts(before: &Notices, polls: &[ProjectPoll], shown: Option<&SagaTab>) -> Vec<Toast> {
  let mut toasts = Vec::new();
  for (_, runs) in polls {
    let Some(runs) = runs else { continue };
    for (key, read) in runs {
      let (Some(now), Some(was)) = (read, before.seen.get(key)) else { continue };
      if shown == Some(&key.tab) {
        continue;
      }
      let named = tabs::named(&key.tab.project, &key.tab.saga, ": ");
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
      if now.waiting.is_some() && now.waiting != was.waiting {
        toasts.push(toast(ToastKind::Waiting, "Step waiting for you", named));
      }
    }
  }
  toasts
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::tabs::Lifecycle;
  use crate::toasts::ToastKind;

  fn key() -> RunKey {
    RunKey {
      tab: SagaTab {
        project: PathBuf::from("/work/a"),
        saga: String::from("plan"),
      },
      run: 1,
    }
  }

  fn tab(saga: &str) -> SagaTab {
    SagaTab {
      project: PathBuf::from("/work/demo"),
      saga: String::from(saga),
    }
  }

  fn seen(lifecycle: Lifecycle, waiting: usize, chapters: usize, last_done: &str) -> Seen {
    Seen {
      lifecycle,
      passed: 0,
      waiting: (waiting > 0).then_some(waiting),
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
  fn a_saga_completing_on_another_tab_raises_its_toast_its_sound_and_its_bell_together() {
    let mut before = Notices::default();
    before.seen.insert(key(), seen(Lifecycle::Running, 0, 1, ""));
    before.cursors.insert(key(), 1);
    let polls = vec![(PathBuf::from("/work/a"), Some(vec![(key(), Some(seen(Lifecycle::Complete, 0, 1, "")))]))];
    let heard = vec![(PathBuf::from("/work/a"), Some(vec![(key(), events_read(printed(&[(2, "Saga complete")])))]))];
    let muted = HashSet::new();
    let event = Event::Poll {
      polls: &polls,
      heard: &heard,
      muted: &muted,
      shown: None,
    };

    let (after, noticed) = notice(&before, &event);

    let kinds: Vec<ToastKind> = noticed.toasts.iter().map(|toast| toast.kind).collect();
    assert_eq!((kinds, noticed.ding, after.bells.contains(&key())), (vec![ToastKind::SagaComplete], Some(Ding::Saga), true));
  }

  fn heard_step_pass(shown: Option<&SagaTab>) -> Noticed {
    let mut before = Notices::default();
    before.cursors.insert(key(), 1);
    let heard = vec![(PathBuf::from("/work/a"), Some(vec![(key(), events_read(printed(&[(2, "Step 4 passed: Write it")])))]))];
    let muted = HashSet::new();
    let event = Event::Poll {
      polls: &[],
      heard: &heard,
      muted: &muted,
      shown,
    };

    notice(&before, &event).1
  }

  fn pulsed_from(cursor: Option<u64>) -> Vec<usize> {
    let mut before = Notices::default();
    if let Some(cursor) = cursor {
      before.cursors.insert(key(), cursor);
    }
    let heard = vec![(PathBuf::from("/work/a"), Some(vec![(key(), events_read(printed(&[(2, "Step 4 passed: Write it")])))]))];
    let muted = HashSet::new();
    let event = Event::Poll {
      polls: &[],
      heard: &heard,
      muted: &muted,
      shown: Some(&key().tab),
    };

    notice(&before, &event).1.pulsed
  }

  #[test]
  fn a_run_first_heard_pulses_no_row() {
    assert_eq!(pulsed_from(None), Vec::<usize>::new());
  }

  #[test]
  fn a_pass_already_heard_pulses_no_row_again() {
    assert_eq!(pulsed_from(Some(2)), Vec::<usize>::new());
  }

  #[test]
  fn a_pass_heard_on_another_tab_pulses_no_row_once_its_tab_shows() {
    let mut before = Notices::default();
    before.cursors.insert(key(), 1);
    let heard = vec![(PathBuf::from("/work/a"), Some(vec![(key(), events_read(printed(&[(2, "Step 4 passed: Write it")])))]))];
    let muted = HashSet::new();
    let elsewhere = Event::Poll {
      polls: &[],
      heard: &heard,
      muted: &muted,
      shown: None,
    };
    let (after, _) = notice(&before, &elsewhere);
    let shown = Event::Poll {
      polls: &[],
      heard: &heard,
      muted: &muted,
      shown: Some(&key().tab),
    };

    assert_eq!(notice(&after, &shown).1.pulsed, Vec::<usize>::new());
  }

  #[test]
  fn a_step_passing_on_the_shown_tab_pulses_its_row() {
    assert_eq!(heard_step_pass(Some(&key().tab)).pulsed, vec![4]);
  }

  #[test]
  fn a_step_passing_on_another_tab_pulses_no_row() {
    assert_eq!(heard_step_pass(None).pulsed, Vec::<usize>::new());
  }

  #[test]
  fn a_step_passing_on_another_tab_dings_that_tab() {
    assert_eq!(heard_step_pass(None).dinged, vec![key().tab]);
  }

  #[test]
  fn a_step_passing_on_the_shown_tab_dings_no_tab() {
    assert_eq!(heard_step_pass(Some(&key().tab)).dinged, Vec::<SagaTab>::new());
  }

  #[test]
  fn a_failed_press_raises_its_failed_toast_and_no_sound() {
    let event = Event::Failed {
      label: "Accept",
      tool: "saga",
      project: Path::new("/work/a"),
      error: "request 7 is stale",
    };

    let (after, noticed) = notice(&Notices::default(), &event);

    let kinds: Vec<ToastKind> = noticed.toasts.iter().map(|toast| toast.kind).collect();
    assert_eq!((kinds, noticed.ding, noticed.dinged, after), (vec![ToastKind::Failed], None, Vec::new(), Notices::default()));
  }

  #[test]
  fn a_step_passing_is_a_step_passed_event() {
    assert_eq!(passed_step("Step 4 passed: Write the tests"), Some(4));
  }

  #[test]
  fn a_question_or_rejection_is_no_step_passed_event() {
    assert_eq!(passed_step("Step 4 waits for the user: sign-off"), None);
    assert_eq!(passed_step("Review rejected on step 4: 1. finding"), None);
  }
  use crate::fixtures;

  #[test]
  fn a_run_first_seen_complete_plays_nothing_and_shows_no_bell() {
    let found = noticed(&Notices::default(), &fixtures::listing_of(vec![(fixtures::plan_run(7), fixtures::seen(Lifecycle::Complete, 0, 0))]), None);
    assert!(!rings(&found, &fixtures::pressed_tab()));
  }

  #[test]
  fn a_run_completing_on_its_shown_tab_dings_without_a_bell() {
    let known = noticed(&Notices::default(), &fixtures::listing_of(vec![(fixtures::plan_run(7), fixtures::seen(Lifecycle::Running, 0, 0))]), None);

    let found = noticed(&known, &fixtures::listing_of(vec![(fixtures::plan_run(7), fixtures::seen(Lifecycle::Complete, 0, 0))]), Some(&fixtures::pressed_tab()));
    assert!(!rings(&found, &fixtures::pressed_tab()));
  }

  fn heard_in(reads: &[EventsRead]) -> Vec<HeardPoll> {
    let mut polls: Vec<HeardPoll> = Vec::new();
    for read in reads {
      match polls.iter_mut().find(|(project, _)| *project == read.0.tab.project) {
        Some((_, Some(listed))) => listed.push(read.clone()),
        _ => polls.push((read.0.tab.project.clone(), Some(vec![read.clone()]))),
      }
    }
    polls
  }

  fn printed(lines: &[(u64, &str)]) -> Run {
    crate::fixtures::exited(0, &lines.iter().map(|(seq, event)| format!("{seq} 1766500000000 {event}\n")).collect::<String>())
  }

  #[test]
  fn a_passed_milestone_plays_the_chapter_ding() {
    assert_eq!(event_ding("Milestone 2 passed: Release"), Some(Ding::Chapter));
  }

  #[test]
  fn an_event_reads_as_its_number_its_time_and_its_text() {
    let read = |line: &str| events_read(crate::fixtures::exited(0, line));
    let event = read("2 9 Step 2 passed: Write it\n");

    assert_eq!(event.as_ref().map(Vec::len), Some(1));
    for other in ["3 9 Step 2 passed: Write it\n", "2 8 Step 2 passed: Write it\n", "2 9 Step 2 passed: Write\n"] {
      assert!(read(other).is_some());
      assert_ne!(read(other), event, "{other}");
    }
  }

  #[test]
  fn an_events_read_of_a_run_in_progress_or_waiting_gives_its_events() {
    let read = |code: i32| {
      events_read(Run::Exited {
        code,
        stdout: String::from("1 9 Step 1 passed: Write\n"),
        stderr: String::new(),
      })
    };

    assert_eq!([read(1), read(3), read(2)].map(|events| events.map(|events| events.len())), [Some(1), Some(1), None]);
  }

  #[test]
  fn an_events_read_with_a_line_lacking_its_number_or_its_time_is_malformed() {
    assert_eq!(parsed_events("Step 2 passed: Write it\n"), None);
    assert_eq!(parsed_events("2 Step 2 passed: Write it\n"), None);
  }

  #[test]
  fn each_event_kind_makes_its_sound() {
    let kinds = [
      "Saga complete",
      "Step 3 waits for the user: sign-off",
      "Chapter 2 passed: Build",
      "Step 3 passed: Write",
      "Review rejected on step 3: 1. one",
      "Findings answered on step 3",
      "Saga restarted: plan",
    ];
    let dings: Vec<Option<Ding>> = kinds.iter().map(|event| event_ding(event)).collect();
    assert_eq!(dings, vec![Some(Ding::Saga), Some(Ding::Waiting), Some(Ding::Chapter), Some(Ding::Step), Some(Ding::Step), Some(Ding::Step), None]);
  }

  #[test]
  fn a_run_first_heard_starts_at_its_last_event_and_plays_nothing() {
    let (found, ding) = listened(
      &Notices::default(),
      &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(1, "Step 1 passed: Write"), (2, "Saga complete")])))]),
      &HashSet::new(),
    );

    assert_eq!((found.cursors.get(&fixtures::plan_run(7)).copied(), ding), (Some(2), None));
  }

  #[test]
  fn a_known_run_plays_the_strongest_of_its_new_events_and_moves_its_cursor() {
    let (known, _) = listened(&Notices::default(), &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(1, "Step 1 passed: Write")])))]), &HashSet::new());

    let (found, ding) = listened(
      &known,
      &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(2, "Step 2 passed: Test"), (3, "Step 3 waits for the user: sign-off")])))]),
      &HashSet::new(),
    );

    assert_eq!((found.cursors.get(&fixtures::plan_run(7)).copied(), ding), (Some(3), Some(Ding::Waiting)));
  }

  #[test]
  fn a_failed_events_read_keeps_the_cursor_so_the_next_read_hears_what_was_missed() {
    let (known, _) = listened(&Notices::default(), &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(1, "Step 1 passed: Write")])))]), &HashSet::new());
    let (kept, silent) = listened(&known, &heard_in(&[(fixtures::plan_run(7), None)]), &HashSet::new());

    let (_, ding) = listened(&kept, &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(2, "Saga complete")])))]), &HashSet::new());

    assert_eq!((kept.cursors, silent, ding), (known.cursors, None, Some(Ding::Saga)));
  }

  #[test]
  fn a_failed_listing_keeps_its_runs_cursors() {
    let (known, _) = listened(&Notices::default(), &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(1, "Step 1 passed: Write")])))]), &HashSet::new());

    let (kept, _) = listened(&known, &[(fixtures::pressed_tab().project, None)], &HashSet::new());

    assert_eq!(kept.cursors, known.cursors);
  }

  #[test]
  fn a_run_gone_from_a_listing_read_whole_is_forgotten() {
    let (known, _) = listened(&Notices::default(), &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(1, "Step 1 passed: Write")])))]), &HashSet::new());

    let (found, _) = listened(&known, &[(fixtures::pressed_tab().project, Some(Vec::new()))], &HashSet::new());

    assert!(found.cursors.is_empty());
  }

  #[test]
  fn a_failed_first_read_leaves_the_run_unseen() {
    let (found, _) = listened(&Notices::default(), &heard_in(&[(fixtures::plan_run(7), None)]), &HashSet::new());

    assert!(!found.cursors.contains_key(&fixtures::plan_run(7)));
  }

  #[test]
  fn a_restarted_run_is_a_first_sighting_and_its_old_cursor_goes() {
    let (known, _) = listened(&Notices::default(), &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(1, "Step 1 passed: Write")])))]), &HashSet::new());

    let (found, ding) = listened(&known, &heard_in(&[(fixtures::plan_run(8), events_read(printed(&[(1, "Saga restarted: plan"), (2, "Saga complete")])))]), &HashSet::new());

    assert_eq!((found.cursors.get(&fixtures::plan_run(8)).copied(), found.cursors.contains_key(&fixtures::plan_run(7)), ding), (Some(2), false, None));
  }

  #[test]
  fn two_runs_sounding_in_one_poll_play_the_strongest_once() {
    let other = RunKey { tab: fixtures::tab("/a", "other"), run: 3 };
    let first = [
      (fixtures::plan_run(7), events_read(printed(&[(1, "Step 1 passed: Write")]))),
      (other.clone(), events_read(printed(&[(1, "Step 1 passed: Write")]))),
    ];
    let (known, _) = listened(&Notices::default(), &heard_in(&first), &HashSet::new());

    let second = [(fixtures::plan_run(7), events_read(printed(&[(2, "Chapter 1 passed: Build")]))), (other, events_read(printed(&[(2, "Step 2 passed: Test")])))];
    let (_, ding) = listened(&known, &heard_in(&second), &HashSet::new());

    assert_eq!(ding, Some(Ding::Chapter));
  }

  #[test]
  fn a_project_with_sound_off_plays_nothing_while_its_tab_still_dings() {
    let (known, _) = listened(&Notices::default(), &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(1, "Step 1 passed: Write")])))]), &HashSet::new());
    let muted = HashSet::from([fixtures::plan_run(7).tab.project]);

    let (found, ding) = listened(&known, &heard_in(&[(fixtures::plan_run(7), events_read(printed(&[(2, "Step 2 passed: Test")])))]), &muted);

    assert_eq!((ding, found.dinged, found.cursors.get(&fixtures::plan_run(7)).copied()), (None, vec![fixtures::plan_run(7).tab], Some(2)));
  }

  #[test]
  fn a_features_read_saying_sound_off_mutes_the_project() {
    assert!(muted_after(false, &fixtures::exited(0, "builder on\nsidebar on\nsound off\n")));
  }

  #[test]
  fn a_failed_features_read_keeps_the_last_answer() {
    assert!(muted_after(true, &fixtures::exited(2, "")));
  }

  #[test]
  fn a_muted_project_never_outranks_an_audible_one() {
    let other = RunKey { tab: fixtures::tab("/b", "other"), run: 3 };
    let first = [
      (fixtures::plan_run(7), events_read(printed(&[(1, "Step 1 passed: Write")]))),
      (other.clone(), events_read(printed(&[(1, "Step 1 passed: Write")]))),
    ];
    let (known, _) = listened(&Notices::default(), &heard_in(&first), &HashSet::new());
    let muted = HashSet::from([fixtures::plan_run(7).tab.project]);

    let second = [(fixtures::plan_run(7), events_read(printed(&[(2, "Saga complete")]))), (other, events_read(printed(&[(2, "Step 2 passed: Test")])))];
    let (_, ding) = listened(&known, &heard_in(&second), &muted);

    assert_eq!(ding, Some(Ding::Step));
  }

  #[test]
  fn a_failed_list_keeps_what_its_project_s_runs_remembered() {
    let known = noticed(&Notices::default(), &fixtures::listing_of(vec![(fixtures::plan_run(7), fixtures::seen(Lifecycle::User, 0, 2))]), None);

    let found = noticed(&known, &[(PathBuf::from("/a"), None)], None);

    assert_eq!(found, known);
  }

  #[test]
  fn a_failed_read_keeps_what_its_run_remembered() {
    let known = noticed(&Notices::default(), &fixtures::listing_of(vec![(fixtures::plan_run(7), fixtures::seen(Lifecycle::User, 0, 2))]), None);

    let found = noticed(&known, &fixtures::listing_of(vec![(fixtures::plan_run(7), None)]), None);

    assert_eq!(found, known);
  }

  #[test]
  fn showing_one_tab_leaves_another_tab_s_bell() {
    let other = RunKey { tab: fixtures::tab("/a", "other"), run: 3 };
    let both = fixtures::listing_of(vec![(fixtures::plan_run(7), fixtures::seen(Lifecycle::Running, 0, 0)), (other.clone(), fixtures::seen(Lifecycle::Running, 0, 0))]);
    let known = noticed(&Notices::default(), &both, None);
    let ringing = noticed(
      &known,
      &fixtures::listing_of(vec![(fixtures::plan_run(7), fixtures::seen(Lifecycle::Complete, 0, 0)), (other, fixtures::seen(Lifecycle::Complete, 0, 0))]),
      None,
    );

    let found = acknowledged(&ringing, &fixtures::pressed_tab());

    assert!(rings(&found, &fixtures::tab("/a", "other")));
  }

  #[test]
  fn a_step_newly_waiting_for_the_user_raises_a_waiting_toast() {
    let was = before("demo", 1, seen(Lifecycle::Running, 0, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::User, 1, 0, "")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::Waiting]);
    assert_eq!(toasts[0].title, "Step waiting for you");
    assert_eq!(toasts[0].body, "demo");
  }

  #[test]
  fn several_chapters_done_between_polls_raise_one_toast_naming_the_last() {
    let was = before("demo", 1, seen(Lifecycle::Running, 0, 1, "1 plan"));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::Running, 0, 3, "3 build")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::ChapterDone]);
    assert_eq!(toasts[0].title, "Chapter done");
    assert_eq!(toasts[0].body, "demo: chapter 3 build");
  }

  #[test]
  fn a_chapter_done_toast_names_the_project_and_a_saga_named_otherwise() {
    let was = before("plan", 1, seen(Lifecycle::Running, 0, 1, "1 plan"));

    let toasts = activity_toasts(&was, &poll("plan", 1, seen(Lifecycle::Running, 0, 3, "3 build")), None);

    assert_eq!(toasts[0].body, "demo: plan: chapter 3 build");
  }

  #[test]
  fn a_saga_completing_raises_saga_complete_alone() {
    let was = before("demo", 1, seen(Lifecycle::Running, 0, 2, "2 build"));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::Complete, 0, 3, "3 commit")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::SagaComplete]);
    assert_eq!(toasts[0].body, "demo");
  }

  #[test]
  fn the_first_poll_of_a_run_raises_nothing() {
    let toasts = activity_toasts(&Notices::default(), &poll("demo", 1, seen(Lifecycle::User, 1, 2, "2 build")), None);

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn a_new_run_under_the_same_name_raises_nothing_on_its_first_poll() {
    let was = before("demo", 1, seen(Lifecycle::Running, 0, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 2, seen(Lifecycle::User, 1, 0, "")), None);

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn the_shown_tab_raises_no_activity_toast() {
    let was = before("demo", 1, seen(Lifecycle::Running, 0, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::User, 1, 0, "")), Some(&tab("demo")));

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn a_failed_poll_raises_nothing() {
    let was = before("demo", 1, seen(Lifecycle::Running, 0, 0, ""));
    let failed = vec![(PathBuf::from("/work/demo"), None)];

    let toasts = activity_toasts(&was, &failed, None);

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn a_step_passing_raises_no_toast() {
    let mut now = seen(Lifecycle::Running, 0, 0, "");
    now.passed = 1;
    let was = before("demo", 1, seen(Lifecycle::Running, 0, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 1, now), None);

    assert!(toasts.is_empty(), "{:?}", toasts);
  }

  #[test]
  fn a_second_step_waiting_in_place_of_the_first_raises_its_own_toast() {
    let was = before("demo", 1, seen(Lifecycle::User, 1, 0, ""));

    let toasts = activity_toasts(&was, &poll("demo", 1, seen(Lifecycle::User, 2, 0, "")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::Waiting]);
  }

  #[test]
  fn a_change_after_a_failed_poll_is_judged_against_the_last_successful_poll() {
    let was = before("demo", 1, seen(Lifecycle::Running, 0, 0, ""));
    let kept = noticed(&was, &[(PathBuf::from("/work/demo"), None)], None);

    let toasts = activity_toasts(&kept, &poll("demo", 1, seen(Lifecycle::User, 1, 0, "")), None);

    assert_eq!(kinds(&toasts), vec![ToastKind::Waiting]);
  }
}

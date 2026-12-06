use crate::*;

// Only the latest round counts, since an earlier round's findings are kept as they were left.
pub(crate) fn open_findings(status: &Status) -> Vec<(usize, usize)> {
  let latest = |line: &ChapterLine| {
    let start = line.steps.iter().rposition(|step| step.label == StepLabel::Round).unwrap_or(0);
    line.steps[start..].iter().filter(|step| step.label == StepLabel::Open).count()
  };
  status.chapters.iter().filter(|line| line.label == Label::Active).map(|line| (line.number, latest(line))).collect()
}

// Whether a step active in both polls had open findings and now has none.
pub(crate) fn findings_cleared(before: &[(usize, usize)], now: &[(usize, usize)]) -> bool {
  now.iter().any(|(number, open)| *open == 0 && before.iter().any(|(was, earlier)| was == number && *earlier > 0))
}

// Whether a step active in both polls is on a later review round now.
pub(crate) fn rounds_rose(before: &[(usize, usize)], now: &[(usize, usize)]) -> bool {
  now.iter().any(|(number, round)| before.iter().any(|(was, earlier)| was == number && round > earlier))
}

// What a poll last read whole of one saga run.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Seen {
  pub(crate) lifecycle: Lifecycle,
  pub(crate) passed: usize,
  pub(crate) held: usize,
  // Chapters whose steps have all passed, and each active step's number with its review round.
  pub(crate) chapters: usize,
  pub(crate) rounds: Vec<(usize, usize)>,
  // Each active step's number with the findings still open in its latest round.
  pub(crate) open: Vec<(usize, usize)>,
  // The last chapter whose steps have all passed, as its number and label, or empty before any has.
  pub(crate) last_done: String,
}

// One saga run, so a restart under the same name is a different run with its own memory and bell.
#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub(crate) struct RunKey {
  pub(crate) tab: SagaTab,
  pub(crate) run: u64,
}

#[derive(Debug, PartialEq, Default, Clone)]
pub(crate) struct Notices {
  pub(crate) seen: HashMap<RunKey, Seen>,
  pub(crate) bells: HashSet<RunKey>,
}

// Listed weakest first, since a poll plays only its strongest cue, so two sounds never overlap.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub(crate) enum Ding {
  Step,
  Chapter,
  Held,
  Saga,
}

// One project's poll: `None` when its `saga list` failed, else each listed run and what was read of it, `None` for a
// read that failed or exited 2.
pub(crate) type ProjectPoll = (PathBuf, Option<Vec<(RunKey, Option<Seen>)>>);

pub(crate) fn noticed(notices: &Notices, polls: &[ProjectPoll], shown: Option<&SagaTab>) -> (Notices, Vec<Ding>) {
  let mut found = notices.clone();
  let mut dings = Vec::new();
  for (project, runs) in polls {
    let Some(runs) = runs else { continue };
    let listed: HashSet<&RunKey> = runs.iter().map(|(key, _)| key).collect();
    found.seen.retain(|key, _| key.tab.project != *project || listed.contains(key));
    found.bells.retain(|key| key.tab.project != *project || listed.contains(key));
    for (key, read) in runs {
      let Some(now) = read else { continue };
      if let Some(before) = found.seen.get(key) {
        if before.lifecycle != Lifecycle::Complete && now.lifecycle == Lifecycle::Complete {
          dings.push(Ding::Saga);
          if shown != Some(&key.tab) {
            found.bells.insert(key.clone());
          }
        } else if now.lifecycle == Lifecycle::Complete {
        } else if now.chapters > before.chapters {
          dings.push(Ding::Chapter);
        } else if now.passed > before.passed || rounds_rose(&before.rounds, &now.rounds) || findings_cleared(&before.open, &now.open) {
          dings.push(Ding::Step);
        }
        if now.held > before.held {
          dings.push(Ding::Held);
        }
      }
      found.seen.insert(key.clone(), now.clone());
    }
  }
  (found, dings.into_iter().max().into_iter().collect())
}

pub(crate) fn acknowledged(notices: &Notices, shown: &SagaTab) -> Notices {
  let mut found = notices.clone();
  found.bells.retain(|key| key.tab != *shown);
  found
}

pub(crate) fn rings(notices: &Notices, tab: &SagaTab) -> bool {
  notices.bells.iter().any(|key| key.tab == *tab)
}

pub(crate) fn held_count(status: &Status) -> usize {
  status.chapters.iter().filter(|chapter| chapter.label == Label::Held).count()
}

pub(crate) fn ding_command() -> Vec<String> {
  vec![String::from("paplay")]
}

pub(crate) fn sound(ding: Ding) -> &'static [u8] {
  match ding {
    Ding::Step => include_bytes!("../../assets/sounds/step.wav"),
    Ding::Chapter => include_bytes!("../../assets/sounds/chapter.wav"),
    Ding::Saga => include_bytes!("../../assets/sounds/saga.wav"),
    Ding::Held => include_bytes!("../../assets/sounds/held.wav"),
  }
}

// One project's poll: each listed saga with its view, or the view shown when `saga list` failed.
pub(crate) type Polled = (PathBuf, Result<Vec<(Listed, View, SignOffs)>, View>);

// What each project's poll read whole, for the bell and the sounds.
pub(crate) fn notice_polls(results: &[Polled]) -> Vec<ProjectPoll> {
  let seen_run = |project: &PathBuf, (saga, view, _): &(Listed, View, SignOffs)| {
    let tab = SagaTab {
      project: project.clone(),
      saga: saga.name.clone(),
    };
    let read = match view {
      // The lifecycle comes from the status read with the chapters, since `saga list` ran earlier and an append can
      // reopen a complete saga between the two.
      View::Saga { status, complete, held, .. } => Some(Seen {
        lifecycle: match (complete, held) {
          (true, _) => Lifecycle::Complete,
          (false, true) => Lifecycle::Held,
          (false, false) => Lifecycle::InProgress,
        },
        passed: passed_count(status),
        held: held_count(status),
        chapters: chapters_done(status),
        rounds: active_rounds(status),
        open: open_findings(status),
        last_done: last_done(status),
      }),
      _ => None,
    };
    (RunKey { tab, run: saga.run }, read)
  };
  let project_poll = |(project, result): &Polled| (project.clone(), result.as_ref().ok().map(|sagas| sagas.iter().map(|listed| seen_run(project, listed)).collect()));
  results.iter().map(project_poll).collect()
}

// Runs `player` with the ding's sound on its standard input, returning how it exited.
pub(crate) fn played_through(player: &[String], ding: Ding) -> std::io::Result<std::process::ExitStatus> {
  let mut child = Command::new(&player[0]).args(&player[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
  // A player that exits without reading fails the write, which is ignored, so the child is reaped either way.
  if let Some(mut input) = child.stdin.take() {
    let _ = input.write_all(sound(ding));
  }
  child.wait()
}

// A sound plays off the window's thread, and a missing player plays nothing.
pub(crate) fn play(ding: Ding) {
  std::thread::spawn(move || {
    let _ = played_through(&ding_command(), ding);
  });
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures::*;

  #[test]
  fn a_run_first_seen_complete_plays_nothing_and_shows_no_bell() {
    let (found, dings) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::Complete, 0, 0))]), None);

    assert_eq!(dings, Vec::new());
    assert!(!rings(&found, &pressed_tab()));
  }

  #[test]
  fn a_run_completing_on_its_shown_tab_dings_without_a_bell() {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::InProgress, 0, 0))]), None);

    let (found, dings) = noticed(&known, &listing_of(vec![(plan_run(7), seen(Lifecycle::Complete, 0, 0))]), Some(&pressed_tab()));

    assert_eq!(dings, vec![Ding::Saga]);
    assert!(!rings(&found, &pressed_tab()));
  }

  #[test]
  fn a_chapter_passing_as_a_step_is_held_in_one_poll_plays_the_held_sound_alone() {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::InProgress, 2, 0))]), None);
    let held = Seen {
      chapters: 1,
      ..seen(Lifecycle::Held, 3, 1).unwrap_or_else(|| unreachable!())
    };

    let (_, dings) = noticed(&known, &listing_of(vec![(plan_run(7), Some(held))]), None);

    assert_eq!(dings, vec![Ding::Held]);
  }

  #[test]
  fn one_saga_completing_as_another_passes_a_step_in_one_poll_plays_the_saga_sound_alone() {
    let other = RunKey { tab: tab("/a", "other"), run: 3 };
    let before = listing_of(vec![(plan_run(7), seen(Lifecycle::InProgress, 1, 0)), (other.clone(), seen(Lifecycle::InProgress, 1, 0))]);
    let (known, _) = noticed(&Notices::default(), &before, None);

    let (_, dings) = noticed(&known, &listing_of(vec![(plan_run(7), seen(Lifecycle::Complete, 2, 0)), (other, seen(Lifecycle::InProgress, 2, 0))]), None);

    assert_eq!(dings, vec![Ding::Saga]);
  }

  #[test]
  fn two_sagas_in_two_projects_completing_in_one_poll_play_the_saga_sound_once() {
    let other = RunKey { tab: tab("/b", "other"), run: 3 };
    let poll = |plan: Option<Seen>, theirs: Option<Seen>| vec![(PathBuf::from("/a"), Some(vec![(plan_run(7), plan)])), (PathBuf::from("/b"), Some(vec![(other.clone(), theirs)]))];
    let (known, _) = noticed(&Notices::default(), &poll(seen(Lifecycle::InProgress, 1, 0), seen(Lifecycle::InProgress, 1, 0)), None);

    let (_, dings) = noticed(&known, &poll(seen(Lifecycle::Complete, 2, 0), seen(Lifecycle::Complete, 2, 0)), None);

    assert_eq!(dings, vec![Ding::Saga]);
  }

  #[test]
  fn a_chapter_passing_plays_the_bundled_chapter_sound() {
    assert_eq!(sound(Ding::Chapter), bundled("chapter.wav").as_slice());
  }

  #[test]
  fn a_chapter_passing_pipes_the_whole_chapter_sound_to_the_player() {
    assert_eq!(heard(Ding::Chapter), bundled("chapter.wav"));
  }

  #[test]
  fn a_restarted_run_already_complete_is_a_first_sighting() {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::InProgress, 0, 0))]), None);

    let (_, dings) = noticed(&known, &listing_of(vec![(plan_run(8), seen(Lifecycle::Complete, 0, 0))]), None);

    assert_eq!(dings, Vec::new());
  }

  #[test]
  fn a_failed_list_keeps_what_its_project_s_runs_remembered() {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::Held, 0, 2))]), None);

    let (found, _) = noticed(&known, &[(PathBuf::from("/a"), None)], None);

    assert_eq!(found, known);
  }

  #[test]
  fn a_failed_read_keeps_what_its_run_remembered() {
    let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), seen(Lifecycle::Held, 0, 2))]), None);

    let (found, dings) = noticed(&known, &listing_of(vec![(plan_run(7), None)]), None);

    assert_eq!((found, dings), (known, Vec::new()));
  }

  #[test]
  fn showing_one_tab_leaves_another_tab_s_bell() {
    let other = RunKey { tab: tab("/a", "other"), run: 3 };
    let both = listing_of(vec![(plan_run(7), seen(Lifecycle::InProgress, 0, 0)), (other.clone(), seen(Lifecycle::InProgress, 0, 0))]);
    let (known, _) = noticed(&Notices::default(), &both, None);
    let (ringing, _) = noticed(&known, &listing_of(vec![(plan_run(7), seen(Lifecycle::Complete, 0, 0)), (other, seen(Lifecycle::Complete, 0, 0))]), None);

    let found = acknowledged(&ringing, &pressed_tab());

    assert!(rings(&found, &tab("/a", "other")));
  }

  #[test]
  fn a_step_passing_inside_a_chapter_between_two_polls_dings_step() {
    let (known, _) = noticed(&Notices::default(), &poll_of("Saga\n  passed  1. Write it\n  active  2. Show it\n  locked  3. Ship it\n"), None);

    let (_, dings) = noticed(&known, &poll_of("Saga\n  passed  1. Write it\n  passed  2. Show it\n  active  3. Ship it\n"), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn resolving_a_rounds_last_open_finding_dings_step() {
    let (known, _) = noticed(&Notices::default(), &poll_of(ROUND_ONE_FIXED), None);

    let (_, dings) = noticed(&known, &poll_of(ROUND_FIXED), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn resolving_a_finding_while_others_stay_open_plays_nothing() {
    let (known, _) = noticed(&Notices::default(), &poll_of(ROUND_OPEN), None);

    let (_, dings) = noticed(&known, &poll_of(ROUND_ONE_FIXED), None);

    assert_eq!(dings, Vec::new());
  }

  #[test]
  fn an_earlier_rounds_open_finding_does_not_hold_back_the_ding() {
    let before = "Saga\n  active  1. Review it  round 2\n    round 1\n    open    1. a.rs:1: kept\n    round 2\n    open    1. a.rs:2: live\n";
    let after = "Saga\n  active  1. Review it  round 2\n    round 1\n    open    1. a.rs:1: kept\n    round 2\n    fixed   1. a.rs:2: live\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn one_of_two_active_steps_clearing_its_findings_dings_while_the_other_has_some() {
    let before = "Saga\n  active  1. Review one\n    round 1\n    open    1. a.rs:1: first\n  active  2. Review two\n    round 1\n    open    1. b.rs:1: second\n";
    let after = "Saga\n  active  1. Review one\n    round 1\n    fixed   1. a.rs:1: first\n  active  2. Review two\n    round 1\n    open    1. b.rs:1: second\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn the_last_step_of_a_chapter_passing_dings_chapter_alone() {
    let before = "Saga\nchapter 1: first\n  passed  1. Write it\n  active  2. Show it\nchapter 2: second\n  locked  3. Ship it\n";
    let after = "Saga\nchapter 1: first\n  passed  1. Write it\n  passed  2. Show it\nchapter 2: second\n  active  3. Ship it\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Chapter]);
  }

  #[test]
  fn the_unlabeled_steps_before_a_label_finishing_ding_chapter() {
    let before = "Saga\n  active  1. Write it\nchapter 1: later\n  locked  2. Ship it\n";
    let after = "Saga\n  passed  1. Write it\nchapter 1: later\n  active  2. Ship it\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Chapter]);
  }

  #[test]
  fn the_last_step_finishing_its_chapter_and_the_saga_dings_saga_alone() {
    let before = "Saga\nchapter 1: first\n  passed  1. Write it\nchapter 2: second\n  active  2. Ship it\n";
    let after = "Saga\nchapter 1: first\n  passed  1. Write it\nchapter 2: second\n  passed  2. Ship it\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_reading(after, true), None);

    assert_eq!(dings, vec![Ding::Saga]);
  }

  #[test]
  fn a_round_ending_on_the_second_of_two_active_steps_dings_step() {
    let before = "Saga\n  active  1. Review this (round 2)\n  active  2. Review that (round 2)\n";
    let after = "Saga\n  active  1. Review this (round 2)\n  active  2. Review that (round 3)\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn a_held_step_superseded_finishes_no_chapter() {
    let before = "Saga\nchapter 1: first\n  passed  1. Write it\n  held    2. Show it\nchapter 2: second\n  active  3. Fix it\n  locked  4. Ship it\n";
    let after = "Saga\nchapter 1: first\n  passed  1. Write it\n  superseded 2. Show it (by 3)\nchapter 2: second\n  passed  3. Fix it\n  locked  4. Ship it\n";
    let (known, _) = noticed(&Notices::default(), &poll_of(before), None);

    let (_, dings) = noticed(&known, &poll_of(after), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn a_review_round_ending_on_the_active_step_dings_step() {
    let (known, _) = noticed(&Notices::default(), &poll_of("Saga\n  passed  1. Write it\n  active  2. Review it (round 2)\n"), None);

    let (_, dings) = noticed(&known, &poll_of("Saga\n  passed  1. Write it\n  active  2. Review it (round 3)\n"), None);

    assert_eq!(dings, vec![Ding::Step]);
  }

  #[test]
  fn a_round_count_reset_by_another_step_becoming_active_plays_nothing_for_the_round() {
    let (known, _) = noticed(&Notices::default(), &poll_of("Saga\n  active  1. Review it (round 2)\n  locked  2. Review that\n"), None);

    let (_, dings) = noticed(&known, &poll_of("Saga\n  held    1. Review it (2 rounds)\n  active  2. Review that (round 3)\n"), None);

    assert_eq!(dings, vec![Ding::Held]);
  }

  #[test]
  fn a_step_passing_plays_the_bundled_step_sound() {
    assert_eq!(sound(Ding::Step), bundled("step.wav").as_slice());
  }

  #[test]
  fn held_chapters_are_counted_from_status() {
    assert_eq!(held_count(&parse_status(HOLDING_STATUS)), 2);
  }

  #[test]
  fn a_completion_plays_the_bundled_complete_sound() {
    assert_eq!(sound(Ding::Saga), bundled("saga.wav").as_slice());
  }

  #[test]
  fn a_held_chapter_plays_the_bundled_held_sound() {
    assert_eq!(sound(Ding::Held), bundled("held.wav").as_slice());
  }

  #[test]
  fn a_player_that_exits_without_reading_is_still_waited_on() {
    let played = played_through(&args(&["sh", "-c", "exit 3"]), Ding::Saga);

    assert_eq!(played.ok().and_then(|status| status.code()), Some(3));
  }

  #[test]
  fn a_completion_pipes_the_whole_complete_sound_to_the_player() {
    assert_eq!(heard(Ding::Saga), bundled("saga.wav"));
  }

  #[test]
  fn a_held_chapter_pipes_the_whole_held_sound_to_the_player() {
    assert_eq!(heard(Ding::Held), bundled("held.wav"));
  }

  #[test]
  fn a_sound_plays_through_paplay_reading_standard_input() {
    assert_eq!(ding_command(), args(&["paplay"]));
  }
}

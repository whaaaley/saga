use crate::*;

pub(crate) fn tab(project: &str, saga: &str) -> super::SagaTab {
  super::SagaTab {
    project: std::path::PathBuf::from(project),
    saga: String::from(saga),
  }
}

pub(crate) fn tab_set(tabs: Vec<super::SagaTab>, closed: Vec<super::SagaTab>, shown: usize) -> super::SagaTabs {
  super::SagaTabs { tabs, closed, shown }
}

pub(crate) fn standing(inode: u64) -> Option<super::Standing> {
  Some(super::Standing { inode, regular: true })
}

pub(crate) fn listed_saga(name: &str, complete: bool) -> super::Listed {
  super::Listed {
    name: String::from(name),
    lifecycle: if complete { super::Lifecycle::Complete } else { super::Lifecycle::InProgress },
    run: 1,
  }
}

pub(crate) fn listing(project: &str, sagas: &[(&str, bool)]) -> (std::path::PathBuf, Vec<super::Listed>) {
  let mut found = Vec::new();
  for (name, complete) in sagas {
    found.push(listed_saga(name, *complete));
  }
  (std::path::PathBuf::from(project), found)
}

// A marks listing naming no chapter, so a view under test shows no marks.
pub(crate) fn unmarked() -> Run {
  Run::Exited {
    code: 1,
    stdout: String::new(),
    stderr: String::new(),
  }
}

pub(crate) const STATUS: &str = "GPUI window\n  passed  1. Fold the plan\n  active  2. Review the plan\n  locked  10. Commit the work\n";

pub(crate) const GROUPED: &str = "Epic\n  passed  1. Fold the plan\nchapter 1: tests\n  active  2. Write the tests\n  locked  3. Review the tests\n";

pub(crate) const HELD_CURRENT: &str = "Shown: held\nheld: 2. Show the user (by user)\nnext: tell the user these chapters wait on them, then stop\n";

pub(crate) const ROUNDS_STATUS: &str =
  "Saga\n  passed  1. Write it (2 rounds)\n  active  2. Review it (round 3)\n    done    Reproduce it\n    active  Fix it\n    locked  Ship the fix\n  locked  3. Ship it\n  held    4. Show it (3 rounds)\n";

pub(crate) fn exited(code: i32, stdout: &str) -> Run {
  Run::Exited {
    code,
    stdout: stdout.into(),
    stderr: String::new(),
  }
}

pub(crate) const CURRENT: &str = "Saga: step 1 of 1\ngoal: Only\ncheck: file a.txt\nnext: work\n";

pub(crate) fn polled(status: &str, current: &str) -> View {
  let code = if status.ends_with("complete\n") { 0 } else { 1 };
  view(exited(code, status), exited(0, current), unmarked())
}

pub(crate) const AT_2: &str = "Saga\n  passed  1. Write it\n  active  2. Review it\n  locked  3. Ship it\n";
pub(crate) const AT_3: &str = "Saga\n  passed  1. Write it\n  passed  2. Review it\n  active  3. Ship it\n";
pub(crate) const ON_2: &str = "Saga: step 2 of 3\ngoal: Review it\ncheck: an approving unlock from its opener\nnext: ask\n";
pub(crate) const ON_3: &str = "Saga: step 3 of 3\ngoal: Ship it\ncheck: file a.txt\nnext: work\n";

pub(crate) const LAYOUT_TOML: &str = r#"
[[order]]
project = "/a b"
saga = "plan"

[[order]]
project = "/q\"uote"
saga = "build"

[[closed]]
project = "/a b"
saga = "old"
run = 42
"#;

pub(crate) fn socket_folder(name: &str) -> PathBuf {
  let folder = std::env::temp_dir().join(format!("saga-window-unit-{}-{}", std::process::id(), name));
  let _ = std::fs::remove_dir_all(&folder);
  std::fs::create_dir_all(&folder).unwrap();
  folder
}

pub(crate) fn tabs(names: &[&str], shown: usize) -> SagaTabs {
  let mut found = Vec::new();
  for name in names {
    found.push(SagaTab {
      project: PathBuf::from("."),
      saga: String::from(*name),
    });
  }
  SagaTabs { tabs: found, closed: Vec::new(), shown }
}

// The names left and the shown index, so closing compares apart from the closed list.
pub(crate) fn left(tabs: SagaTabs) -> (Vec<String>, usize) {
  let mut names = Vec::new();
  for tab in tabs.tabs {
    names.push(tab.saga);
  }
  (names, tabs.shown)
}

pub(crate) fn names(list: &[&str], shown: usize) -> (Vec<String>, usize) {
  let mut found = Vec::new();
  for name in list {
    found.push(String::from(*name));
  }
  (found, shown)
}

pub(crate) const HOLDING_STATUS: &str = "Saga\n  passed  1. Write it\n  held    2. Show it\n  active  3. Ship it\n  held    4. Demo it\n";

pub(crate) const NOTHING_CHANGED: &str = "nothing to accept\n";

pub(crate) fn args(words: &[&str]) -> Vec<String> {
  words.iter().map(|word| String::from(*word)).collect()
}

pub(crate) fn holding(marks: &str) -> View {
  view(exited(1, HOLDING_STATUS), exited(0, ON_3), exited(1, marks))
}

pub(crate) fn key(number: usize) -> Option<String> {
  Some(format!("key{}", number))
}

pub(crate) fn no_key(_: usize) -> Option<String> {
  None
}

pub(crate) const HELD_ONLY_STATUS: &str = "Saga\n  passed  1. Write it\n  held    2. Show it\n  passed  3. Ship it\n";

pub(crate) fn held_only(marks: &str) -> View {
  view(exited(3, HELD_ONLY_STATUS), exited(0, HELD_CURRENT), exited(3, marks))
}

pub(crate) const CHANGED_PREVIEW: &str = "changed 2. Show it\nchanged 4. Demo it\n\nhint: accept is the user's command\n";

pub(crate) fn accepting_changes() -> SignOff {
  SignOff {
    waiting: Waiting::Changed(vec![String::from("Show it"), String::from("Demo it")]),
    accept: args(&["decide", "k", "accept"]),
    reject: Some(args(&["decide", "k", "reject"])),
  }
}

pub(crate) fn pressed_tab() -> SagaTab {
  tab("/a", "plan")
}

pub(crate) fn plan_run(run: u64) -> RunKey {
  RunKey { tab: pressed_tab(), run }
}

pub(crate) fn seen(lifecycle: Lifecycle, passed: usize, held: usize) -> Option<Seen> {
  Some(Seen {
    lifecycle,
    passed,
    held,
    chapters: 0,
    rounds: Vec::new(),
    open: Vec::new(),
    last_done: String::new(),
  })
}

pub(crate) fn listing_of(runs: Vec<(RunKey, Option<Seen>)>) -> Vec<ProjectPoll> {
  vec![(PathBuf::from("/a"), Some(runs))]
}

// The notices after a first poll reading `first` and a second reading `second`, with no tab shown.
pub(crate) fn two_polls(first: Option<Seen>, second: Option<Seen>) -> (Notices, Vec<Ding>) {
  let (known, _) = noticed(&Notices::default(), &listing_of(vec![(plan_run(7), first)]), None);
  noticed(&known, &listing_of(vec![(plan_run(7), second)]), None)
}

// One poll of the plan saga reading `status` as in progress.
pub(crate) fn poll_of(status: &str) -> Vec<ProjectPoll> {
  poll_reading(status, false)
}

// A poll whose status reads `status`, the saga complete when `complete` holds.
pub(crate) fn poll_reading(status: &str, complete: bool) -> Vec<ProjectPoll> {
  let listed = Listed {
    name: String::from("plan"),
    lifecycle: Lifecycle::InProgress,
    run: 7,
  };
  let view = View::Saga {
    status: parse_status(status),
    current: None,
    complete,
    held: false,
  };
  notice_polls(&[(PathBuf::from("/a"), Ok(vec![(listed, view, SignOffs::default())]))])
}

// Step 59's real status reads while its round 3 findings were resolved one at a time.
pub(crate) const ROUND_OPEN: &str = r#"Tweaks
  active  59. Reproduce and fix: the user heard no step ding when a review round ended, then heard one once the next step began; find from the window's real polls which read saw which state, prove the cause in a failing test, then fix it (round 4)
    round 1
    fixed   1. .saga/refactor-saga-run.toml:109: The requested investigation and fix are not present to review. The working tree is clean, the latest commit changes only round-text sizing, and the sound tests already existed before this step. Provide the real poll sequence showing the delayed transition, a regression that fails on the diagnosed behavior, and the corresponding fix before requesting approval.
    round 2
    fixed   1. .saga/refactor-saga-run.toml:109: The previous finding remains unresolved: no poll evidence, new regression or sound fix is present. The working tree is still clean and HEAD remains the round-text sizing commit. Complete the investigation and provide the failing-first test and fix before requesting another review.
    round 3
    open    1. src/window.rs:4049: The regression uses invented status strings rather than the requested real poll evidence. It tests resolving findings, which is distinct from a review ending; its active step also lacks the round-2 suffix expected after the first rejection. Capture which actual reads preceded and followed the missed sound, then reproduce that sequence before concluding this new trigger fixes the reported delay.
    open    2. src/window.rs:502: `open_findings` counts every open finding under every active step, including immutable kept rounds. An old kept open finding can prevent the count reaching zero forever; with two active reviews, resolving one review’s last finding also produces no sound while the other has findings. Track live findings per step and round, and test both boundaries instead of using a saga-wide zero transition.
"#;
pub(crate) const ROUND_ONE_FIXED: &str = r#"Tweaks
  active  59. Reproduce and fix: the user heard no step ding when a review round ended, then heard one once the next step began; find from the window's real polls which read saw which state, prove the cause in a failing test, then fix it (round 4)
    round 1
    fixed   1. .saga/refactor-saga-run.toml:109: The requested investigation and fix are not present to review. The working tree is clean, the latest commit changes only round-text sizing, and the sound tests already existed before this step. Provide the real poll sequence showing the delayed transition, a regression that fails on the diagnosed behavior, and the corresponding fix before requesting approval.
    round 2
    fixed   1. .saga/refactor-saga-run.toml:109: The previous finding remains unresolved: no poll evidence, new regression or sound fix is present. The working tree is still clean and HEAD remains the round-text sizing commit. Complete the investigation and provide the failing-first test and fix before requesting another review.
    round 3
    open    1. src/window.rs:4049: The regression uses invented status strings rather than the requested real poll evidence. It tests resolving findings, which is distinct from a review ending; its active step also lacks the round-2 suffix expected after the first rejection. Capture which actual reads preceded and followed the missed sound, then reproduce that sequence before concluding this new trigger fixes the reported delay.
    fixed   2. src/window.rs:502: `open_findings` counts every open finding under every active step, including immutable kept rounds. An old kept open finding can prevent the count reaching zero forever; with two active reviews, resolving one review’s last finding also produces no sound while the other has findings. Track live findings per step and round, and test both boundaries instead of using a saga-wide zero transition.
"#;
pub(crate) const ROUND_FIXED: &str = r#"Tweaks
  active  59. Reproduce and fix: the user heard no step ding when a review round ended, then heard one once the next step began; find from the window's real polls which read saw which state, prove the cause in a failing test, then fix it (round 4)
    round 1
    fixed   1. .saga/refactor-saga-run.toml:109: The requested investigation and fix are not present to review. The working tree is clean, the latest commit changes only round-text sizing, and the sound tests already existed before this step. Provide the real poll sequence showing the delayed transition, a regression that fails on the diagnosed behavior, and the corresponding fix before requesting approval.
    round 2
    fixed   1. .saga/refactor-saga-run.toml:109: The previous finding remains unresolved: no poll evidence, new regression or sound fix is present. The working tree is still clean and HEAD remains the round-text sizing commit. Complete the investigation and provide the failing-first test and fix before requesting another review.
    round 3
    fixed   1. src/window.rs:4049: The regression uses invented status strings rather than the requested real poll evidence. It tests resolving findings, which is distinct from a review ending; its active step also lacks the round-2 suffix expected after the first rejection. Capture which actual reads preceded and followed the missed sound, then reproduce that sequence before concluding this new trigger fixes the reported delay.
    fixed   2. src/window.rs:502: `open_findings` counts every open finding under every active step, including immutable kept rounds. An old kept open finding can prevent the count reaching zero forever; with two active reviews, resolving one review’s last finding also produces no sound while the other has findings. Track live findings per step and round, and test both boundaries instead of using a saga-wide zero transition.
"#;

pub(crate) fn bundled(name: &str) -> Vec<u8> {
  let Ok(bytes) = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/sounds").join(name)) else {
    panic!("assets/sounds/{name} is missing")
  };
  assert!(!bytes.is_empty(), "assets/sounds/{name} is empty");
  bytes
}

// What `played_through` handed a player that saves its standard input, removing the saved file after.
pub(crate) fn chapter(label: Label, steps: usize) -> ChapterLine {
  let step = Step {
    label: StepLabel::Open,
    goal: "a finding".into(),
  };
  ChapterLine {
    label,
    number: 1,
    goal: "a goal".into(),
    group: None,
    rounds: 1,
    steps: vec![step; steps],
    mark: None,
  }
}

pub(crate) fn held_view(chapters: Vec<ChapterLine>) -> View {
  let status = Status { name: "release".into(), chapters };
  View::Saga {
    status,
    current: None,
    complete: false,
    held: true,
  }
}

pub(crate) fn heard(ding: Ding) -> Vec<u8> {
  let heard = env::temp_dir().join(format!("saga-heard-{}-{:?}.wav", std::process::id(), ding));
  let player = args(&["sh", "-c", &format!("cat > '{}'", heard.display())]);
  let played = played_through(&player, ding);
  let got = fs::read(&heard).unwrap_or_default();
  let _ = fs::remove_file(&heard);
  assert!(played.is_ok());
  got
}

pub(crate) fn exited_busy(at: u64) -> Busy {
  let mut busy = Busy::new();
  busy.insert(pressed_tab(), Pressing { run: 7, exited_at: Some(at) });
  busy
}

pub(crate) fn failed_run() -> Run {
  Run::Exited {
    code: 1,
    stdout: String::new(),
    stderr: String::from("not yet: tests fail\n"),
  }
}

pub(crate) fn review_sign_off() -> SignOff {
  SignOff {
    waiting: Waiting::Held { number: 2, goal: String::from("Show it") },
    accept: args(&["decide", "key2", "accept"]),
    reject: Some(args(&["decide", "key2", "reject"])),
  }
}

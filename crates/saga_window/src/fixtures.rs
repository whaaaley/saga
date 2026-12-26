use crate::notices;
use crate::notices::{Notices, ProjectPoll, RunKey, Seen};
use crate::parse::{ChapterLine, Label, Ran, Run, Status, Step, StepLabel, View};
use crate::sign_off::{Busy, Pressing, SignOff, Standing};
use crate::sound::Ding;
use crate::tabs::{Lifecycle, Listed, SagaTab, SagaTabs};
use crate::{parse, sound};
use std::path::{Path, PathBuf};
use std::{env, fs};

pub(crate) fn ran(round: usize, agent: &str, tokens: (u64, u64), model: Option<&str>) -> Ran {
  Ran {
    round,
    agent: String::from(agent),
    tokens,
    model: model.map(String::from),
  }
}

pub(crate) fn tab(project: &str, saga: &str) -> SagaTab {
  SagaTab {
    project: std::path::PathBuf::from(project),
    saga: String::from(saga),
  }
}

pub(crate) fn tab_set(tabs: Vec<SagaTab>, closed: Vec<SagaTab>, shown: usize) -> SagaTabs {
  SagaTabs { tabs, closed, shown }
}

pub(crate) fn standing(inode: u64) -> Option<Standing> {
  Some(Standing { inode, regular: true })
}

pub(crate) fn listed_saga(name: &str, complete: bool) -> Listed {
  Listed {
    name: String::from(name),
    lifecycle: if complete { Lifecycle::Complete } else { Lifecycle::Running },
    run: 1,
  }
}

pub(crate) fn listing(project: &str, sagas: &[(&str, bool)]) -> (std::path::PathBuf, Vec<Listed>) {
  let mut found = Vec::new();
  for (name, complete) in sagas {
    found.push(listed_saga(name, *complete));
  }
  (std::path::PathBuf::from(project), found)
}

pub(crate) fn unmarked() -> Run {
  Run::Exited {
    code: 1,
    stdout: String::new(),
    stderr: String::new(),
  }
}

pub(crate) const STATUS: &str = "GPUI window\n  passed  1. Fold the plan\n  active  2. Review the plan\n  locked  10. Commit the work\n";

pub(crate) const GROUPED: &str = "Epic\n  passed  1. Fold the plan\nchapter 1: tests\n  active  2. Write the tests\n  locked  3. Review the tests\n";

pub(crate) fn asks(stop: &str, detail: &[&str]) -> String {
  let detail: String = detail.iter().map(|line| format!("  {}\n", line)).collect();
  format!(
    "Saga: stopped at step 2 of 3, for the user\nstop: {}\nid: 91b7\n{}prompt: Show it\ncheck: the user signs off\n\nhint: the user answers this in the window\nnext: show the user the work, then stop\n",
    stop, detail
  )
}

pub(crate) fn asking(stop: &str) -> View {
  let kind = stop.split(':').next().unwrap_or_default();
  let steps = format!("Saga\n  passed  1. Write it\n  active  2. Show it\n    stop     {}\n    asks     {} 91b7\n  locked  3. Ship it\n", stop, kind);
  parse::view(exited(3, &steps), exited(3, &asks(stop, &[])), exited(3, "Saga 1 command_succeed\nSaga 2 user_review\nSaga 3 command_succeed\n"))
}

pub(crate) const ROUNDS_STATUS: &str =
  "Saga\n  passed  1. Write it (2 rounds)\n  active  2. Review it (round 3)\n    done     Reproduce it\n    active   Fix it\n    locked   Ship the fix\n  locked  3. Ship it\n  locked  4. Show it (3 rounds)\n";

pub(crate) fn exited(code: i32, stdout: &str) -> Run {
  Run::Exited {
    code,
    stdout: stdout.into(),
    stderr: String::new(),
  }
}

pub(crate) const CURRENT: &str = "Saga: running step 1 of 1\nprompt: Only\ncheck: file a.txt\nnext: work\n";

pub(crate) fn polled(status: &str, current: &str) -> View {
  let code = if status.ends_with("complete\n") { 0 } else { 1 };
  parse::view(exited(code, status), exited(0, current), unmarked())
}

pub(crate) const AT_2: &str = "Saga\n  passed  1. Write it\n  active  2. Review it\n  locked  3. Ship it\n";
pub(crate) const AT_3: &str = "Saga\n  passed  1. Write it\n  passed  2. Review it\n  active  3. Ship it\n";
pub(crate) const ON_2: &str = "Saga: running step 2 of 3\nprompt: Review it\ncheck: an approving unlock from its opener\nnext: ask\n";
pub(crate) const ON_3: &str = "Saga: running step 3 of 3\nprompt: Ship it\ncheck: file a.txt\nnext: work\n";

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

pub(crate) fn program(folder: &Path, script: &str) -> PathBuf {
  let path = folder.join("saga");
  let written = std::process::Command::new("sh").args(["-c", "printf %s \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", script]).arg(&path).status().unwrap();
  assert!(written.success());
  path
}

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

pub(crate) fn args(words: &[&str]) -> Vec<String> {
  words.iter().map(|word| String::from(*word)).collect()
}

pub(crate) fn pressed_tab() -> SagaTab {
  tab("/a", "plan")
}

pub(crate) fn plan_run(run: u64) -> RunKey {
  RunKey { tab: pressed_tab(), run }
}

pub(crate) fn seen(lifecycle: Lifecycle, passed: usize, waiting: usize) -> Option<Seen> {
  Some(Seen {
    lifecycle,
    passed,
    waiting: (waiting > 0).then_some(waiting),
    chapters: 0,
    last_done: String::new(),
  })
}

pub(crate) fn listing_of(runs: Vec<(RunKey, Option<Seen>)>) -> Vec<ProjectPoll> {
  vec![(PathBuf::from("/a"), Some(runs))]
}

pub(crate) fn two_polls(first: Option<Seen>, second: Option<Seen>) -> Notices {
  let known = notices::noticed(&Notices::default(), &listing_of(vec![(plan_run(7), first)]), None);
  notices::noticed(&known, &listing_of(vec![(plan_run(7), second)]), None)
}

pub(crate) fn bundled(name: &str) -> Vec<u8> {
  let Ok(bytes) = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/sounds").join(name)) else {
    panic!("assets/sounds/{name} is missing")
  };
  assert!(!bytes.is_empty(), "assets/sounds/{name} is empty");
  bytes
}

pub(crate) fn chapter(label: Label, steps: usize) -> ChapterLine {
  let step = Step {
    label: StepLabel::Open,
    title: "a finding".into(),
  };
  ChapterLine {
    label,
    number: 1,
    title: "a title".into(),
    group: None,
    needs: Vec::new(),
    began: None,
    rounds: 1,
    steps: vec![step; steps],
    mark: None,
    running: false,
    runs: Vec::new(),
    milestone: None,
  }
}

pub(crate) fn asked_view(chapters: Vec<ChapterLine>) -> View {
  let status = std::sync::Arc::new(Status {
    name: "release".into(),
    chapters,
    milestones: Vec::new(),
    kinds: Vec::new(),
  });
  View::Saga {
    status,
    current: None,
    state: Lifecycle::User,
  }
}

pub(crate) fn heard(ding: Ding) -> Vec<u8> {
  let heard = env::temp_dir().join(format!("saga-heard-{}-{:?}.wav", std::process::id(), ding));
  let player = args(&["sh", "-c", &format!("cat > '{}'", heard.display())]);
  let played = sound::played_through(&player, ding);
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
    number: 2,
    title: String::from("Show it"),
    id: String::from("91b7"),
  }
}

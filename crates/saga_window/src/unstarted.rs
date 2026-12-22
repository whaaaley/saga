use crate::parse::{ChapterLine, Run, Status, Step, StepLabel, View};
use crate::tabs::{SagaTab, SagaTabs};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PREFIX: &str = "preview: ";

pub(crate) fn tab_saga(name: &str) -> String {
  format!("{}{}", PREFIX, name)
}

pub(crate) fn previewed(saga: &str) -> Option<&str> {
  saga.strip_prefix(PREFIX)
}

pub(crate) fn saga_name(argument: &Path) -> String {
  let text = argument.to_string_lossy();
  if !text.contains('/') && !text.ends_with(".toml") {
    return text.into_owned();
  }
  argument.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

pub(crate) fn from_top(waiting: bool, previewing: bool) -> bool {
  waiting || previewing
}

fn counted(count: usize, one: &str, many: &str) -> String {
  format!("{} {}", count, if count == 1 { one } else { many })
}

pub(crate) fn header(steps: usize, weak: usize) -> String {
  format!("PREVIEW / {} / {} / NOTHING STARTED", counted(steps, "STEP", "STEPS"), counted(weak, "WEAK CHECK", "WEAK CHECKS"))
}

fn warning(line: &str) -> Option<(usize, String)> {
  let rest = line.strip_prefix("warning: step ")?;
  let (place, reason) = rest.split_once(": ")?;
  let step = match place.split_once(" fix ") {
    Some((step, fix)) => fix.parse::<usize>().ok().and(step.parse::<usize>().ok())?,
    None => place.parse::<usize>().ok()?,
  };
  Some((step, String::from(reason)))
}

pub(crate) fn warnings(show: &str) -> Vec<(usize, String)> {
  show.lines().filter_map(warning).collect()
}

pub(crate) fn warned(chapters: &[ChapterLine], warnings: &[(usize, String)]) -> Vec<ChapterLine> {
  let detail = |reason: &String| Step {
    label: StepLabel::Warned,
    goal: reason.clone(),
  };
  let mark = |line: &ChapterLine| {
    let mut line = line.clone();
    line.steps.extend(warnings.iter().filter(|(step, _)| *step == line.number).map(|(_, reason)| detail(reason)));
    line
  };
  chapters.iter().map(mark).collect()
}

pub(crate) fn raw_text(show: &Run) -> String {
  match show {
    Run::Exited { code: 0, stdout, .. } => stdout.clone(),
    Run::Exited { stderr, .. } => stderr.clone(),
    Run::Failed(reason) => reason.clone(),
    Run::NotFound => String::from("saga not found"),
  }
}

pub(crate) fn refusal(show: &Run) -> Option<View> {
  match show {
    Run::Exited { code: 0, .. } => None,
    Run::NotFound => Some(View::NotFound),
    other => Some(View::Refused(without_guidance(&raw_text(other)))),
  }
}

fn without_guidance(printed: &str) -> String {
  let kept: Vec<&str> = printed.lines().take_while(|line| !line.starts_with("hint: ")).collect();
  let end = kept.iter().rposition(|line| !line.trim().is_empty()).map_or(0, |last| last + 1);
  kept[..end].iter().map(|line| format!("{}\n", line)).collect()
}

pub(crate) fn opened(tabs: &SagaTabs, tab: SagaTab) -> SagaTabs {
  let mut opened = tabs.clone();
  let shown = match opened.tabs.iter().position(|open| *open == tab) {
    Some(index) => index,
    None => {
      opened.tabs.push(tab);
      opened.tabs.len() - 1
    }
  };
  SagaTabs { shown, ..opened }
}

pub(crate) fn status_line(relative: &str) -> String {
  format!("preview: nothing is started; edit {} and this tab rereads", relative)
}

pub(crate) fn watched(project: &Path, argument: &str, global: Option<&Path>, resolved: bool) -> Vec<PathBuf> {
  let mut paths = Vec::new();
  if resolved {
    return paths;
  }
  paths.extend(["sagas", ".saga/sagas", "chapters", ".saga/chapters"].iter().map(|folder| project.join(folder)));
  if let Some(global) = global {
    paths.extend(["sagas", "chapters"].iter().map(|folder| global.join(folder)));
  }
  let named = argument.contains('/') || argument.ends_with(".toml");
  if let Some(folder) = Path::new(argument).parent().filter(|_| named) {
    paths.push(project.join(folder));
  }
  paths
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Read {
  pub(crate) view: View,
  pub(crate) raw: String,
  pub(crate) header: String,
  pub(crate) note: String,
  pub(crate) files: Vec<PathBuf>,
  pub(crate) folders: Vec<PathBuf>,
}

fn printed(run: Run) -> (bool, String) {
  match run {
    Run::Exited { code, stdout, .. } => (code == 0, stdout),
    _ => (false, String::new()),
  }
}

pub(crate) fn global_folder(config_home: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
  let config = config_home.filter(|folder| !folder.is_empty()).map(PathBuf::from);
  let config = config.or_else(|| home.map(|home| PathBuf::from(home).join(".config")));
  config.map(|folder| folder.join("saga"))
}

pub(crate) struct Printed {
  pub(crate) show: Run,
  pub(crate) inputs: Run,
  pub(crate) marks: Run,
}

pub(crate) fn commands(argument: &str) -> [Vec<String>; 3] {
  let words = |flag: Option<&str>| [Some("status"), Some("--preview"), flag, Some(argument)].into_iter().flatten().map(String::from).collect();
  [words(None), words(Some("--inputs")), words(Some("--marks"))]
}

pub(crate) fn read(project: &Path, argument: &str, global: Option<&Path>, printed_runs: Printed) -> Read {
  let Printed { show, inputs, marks } = printed_runs;
  let (resolved, inputs) = printed(inputs);
  let inputs: Vec<PathBuf> = inputs.lines().filter(|line| !line.is_empty()).map(PathBuf::from).collect();
  let file = inputs.first();
  let relative = file.map_or_else(|| String::from(argument), |file| file.strip_prefix(project).unwrap_or(file).to_string_lossy().into_owned());
  let folders = watched(project, argument, global, resolved);
  let mut files = inputs.clone();
  if !resolved {
    let configs = [Some(project.join(".saga/config.toml")), global.map(|global| global.join("config.toml"))];
    files.extend(configs.into_iter().flatten().filter(|config| !inputs.contains(config)));
  }
  let note = status_line(&relative);
  let raw = raw_text(&show);
  if let Some(view) = refusal(&show) {
    return Read {
      view,
      raw,
      header: String::new(),
      note,
      files,
      folders,
    };
  }
  let (_, marks) = printed(marks);
  let (_, shown) = printed(show);
  let parsed = crate::parse::parse_status(&shown);
  let marked = crate::parse::parse_marks(&marks);
  let found = warnings(&shown);
  let chapters: Vec<ChapterLine> = warned(&parsed.chapters, &found)
    .into_iter()
    .map(|line| ChapterLine {
      mark: marked.iter().find(|(number, _)| *number == line.number).map(|(_, mark)| *mark),
      ..line
    })
    .collect();
  let header = header(chapters.len(), found.len());
  let view = View::Saga {
    status: Arc::new(Status { chapters, ..parsed }),
    current: None,
    complete: false,
    held: false,
  };
  Read { view, raw, header, note, files, folders }
}

#[cfg(test)]
mod tests {
  use super::*;

  const SHOWN: &str = "CSV export\nchapter 1: Probe\n  locked  1. Write the probe\n  locked  2. Review\n  locked  3. Fix\nwarning: step 1: an empty file at .saga/probe.md passes; check what it must hold, such as grep -q '<text>' .saga/probe.md\nwarning: step 3 fix 2: touching out.txt passes; check what was written, such as grep -q '<text>' out.txt beside the -nt test\n\nhint: saga start <name> begins it, and the user's Begin starts its first step\nskill: read saga's SKILL.md before acting on this output\n";

  #[test]
  fn a_preview_tab_is_named_preview_and_the_saga_and_no_started_saga_reads_as_one() {
    assert_eq!(tab_saga("export"), "preview: export");
    assert_eq!(previewed("preview: export"), Some("export"));
    assert_eq!(previewed("export"), None);
    assert_eq!(previewed("preview:export"), None);
  }

  #[test]
  fn the_preview_takes_its_name_from_the_file_stem_it_resolves_to() {
    assert_eq!(saga_name(Path::new("/w/demo/.saga/sagas/export.toml")), "export");
    assert_eq!(saga_name(Path::new("/w/demo/other/plan.toml")), "plan");
  }

  #[test]
  fn a_bare_name_with_a_dot_keeps_its_whole_name_as_saga_show_resolves_it() {
    assert_eq!(
      [saga_name(Path::new("export.v2")), saga_name(Path::new("other/export.v2.toml")), saga_name(Path::new("./plan.saga"))],
      ["export.v2", "export.v2", "plan"]
    );
  }

  #[test]
  fn a_preview_watches_each_printed_input_as_a_file_whatever_its_extension() {
    let printed = Printed {
      show: exited(0, SHOWN, ""),
      inputs: exited(
        0,
        "/w/demo/plan.saga
/home/u/.config/saga/config.toml
",
        "",
      ),
      marks: exited(0, "", ""),
    };
    let read = read(Path::new("/w/demo"), "./plan.saga", None, printed);

    assert_eq!((read.files, read.folders), (vec![PathBuf::from("/w/demo/plan.saga"), PathBuf::from("/home/u/.config/saga/config.toml")], vec![]));
  }

  #[test]
  fn a_preview_whose_inputs_exit_2_still_watches_every_path_they_printed() {
    let printed = Printed {
      show: exited(2, "", REFUSED),
      inputs: exited(
        2,
        "/w/demo/.saga/backlog.toml
/w/demo/chapters/ui-feature.toml
",
        REFUSED,
      ),
      marks: exited(2, "", REFUSED),
    };
    let read = read(Path::new("/w/demo"), ".saga/backlog.toml", None, printed);

    assert!(read.files.contains(&PathBuf::from("/w/demo/.saga/backlog.toml")), "{:?}", read.files);
    assert!(read.files.contains(&PathBuf::from("/w/demo/chapters/ui-feature.toml")), "{:?}", read.files);
    assert!(read.folders.contains(&PathBuf::from("/w/demo/chapters")), "{:?}", read.folders);
  }

  #[test]
  fn a_preview_whose_inputs_stop_at_a_config_error_still_watches_both_config_files() {
    let printed = Printed {
      show: exited(2, "", REFUSED),
      inputs: exited(2, "/w/demo/sagas/export.toml\n", REFUSED),
      marks: exited(2, "", REFUSED),
    };
    let read = read(Path::new("/w/demo"), "export", Some(Path::new("/home/u/.config/saga")), printed);

    assert!(read.files.contains(&PathBuf::from("/home/u/.config/saga/config.toml")), "{:?}", read.files);
    assert!(read.files.contains(&PathBuf::from("/w/demo/.saga/config.toml")), "{:?}", read.files);
  }

  #[test]
  fn a_preview_s_list_starts_at_its_top_as_a_waiting_saga_s_does() {
    assert_eq!([from_top(false, true), from_top(true, false), from_top(false, false)], [true, true, false]);
  }

  #[test]
  fn a_refused_preview_s_status_bar_names_the_saga_file_its_inputs_printed_first() {
    let printed = Printed {
      show: exited(2, "", REFUSED),
      inputs: exited(2, "/w/demo/sagas/demo.toml\n", REFUSED),
      marks: exited(2, "", REFUSED),
    };

    assert_eq!(read(Path::new("/w/demo"), "demo", None, printed).note, "preview: nothing is started; edit sagas/demo.toml and this tab rereads");
  }

  #[test]
  fn a_refusal_draws_without_the_hint_and_skill_lines_raw_mode_keeps() {
    let printed = "saga: sagas/export.toml includes chapters/probe.toml, which does not exist\n\nhint: run saga status\nskill: read saga's SKILL.md\n";
    let show = exited(2, "", printed);

    assert_eq!(
      (refusal(&show), raw_text(&show)),
      (Some(View::Refused(String::from("saga: sagas/export.toml includes chapters/probe.toml, which does not exist\n"))), String::from(printed))
    );
  }

  #[test]
  fn the_header_counts_steps_and_weak_checks_in_the_singular_for_one() {
    assert_eq!(header(7, 1), "PREVIEW / 7 STEPS / 1 WEAK CHECK / NOTHING STARTED");
    assert_eq!(header(1, 0), "PREVIEW / 1 STEP / 0 WEAK CHECKS / NOTHING STARTED");
    assert_eq!(header(12, 3), "PREVIEW / 12 STEPS / 3 WEAK CHECKS / NOTHING STARTED");
  }

  #[test]
  fn each_warning_goes_under_its_step_and_a_fix_warning_under_the_step_it_fixes() {
    let found = warnings(SHOWN);

    assert_eq!(
      found,
      vec![
        (1, String::from("an empty file at .saga/probe.md passes; check what it must hold, such as grep -q '<text>' .saga/probe.md")),
        (3, String::from("touching out.txt passes; check what was written, such as grep -q '<text>' out.txt beside the -nt test")),
      ]
    );
  }

  #[test]
  fn a_line_that_is_no_step_warning_is_left_out() {
    assert_eq!(warnings("warning: something else\nwarning: step x: no number\nwarning: step 2 fix: no fix number\n"), Vec::new());
  }

  #[test]
  fn each_warning_sits_under_its_step_as_a_warned_detail_in_the_order_given() {
    let status = crate::parse::parse_status(SHOWN);
    let marked = warned(&status.chapters, &warnings(SHOWN));
    let details = |number: usize| marked.iter().find(|line| line.number == number).unwrap().steps.clone();
    let warned_step = |goal: &str| crate::parse::Step {
      label: crate::parse::StepLabel::Warned,
      goal: String::from(goal),
    };

    assert_eq!(details(1), vec![warned_step("an empty file at .saga/probe.md passes; check what it must hold, such as grep -q '<text>' .saga/probe.md")]);
    assert_eq!(details(2), Vec::new());
    assert_eq!(details(3), vec![warned_step("touching out.txt passes; check what was written, such as grep -q '<text>' out.txt beside the -nt test")]);
  }

  fn exited(code: i32, stdout: &str, stderr: &str) -> Run {
    Run::Exited {
      code,
      stdout: String::from(stdout),
      stderr: String::from(stderr),
    }
  }

  const REFUSED: &str = "saga: no saga nope: looked in /w/demo/sagas, /home/u/.config/saga/sagas\n\nhint: run saga status to see every started saga and its steps\n";
  const REFUSAL: &str = "saga: no saga nope: looked in /w/demo/sagas, /home/u/.config/saga/sagas\n";

  #[test]
  fn raw_mode_shows_what_saga_show_printed_for_a_readable_saga_and_for_a_refusal() {
    assert_eq!(raw_text(&exited(0, SHOWN, "")), SHOWN);
    assert_eq!(raw_text(&exited(2, "", REFUSED)), REFUSED);
    assert_eq!(raw_text(&Run::Failed(String::from("cannot run saga"))), "cannot run saga");
    assert_eq!(raw_text(&Run::NotFound), "saga not found");
  }

  #[test]
  fn a_refused_saga_draws_its_refusal_alone_and_a_readable_one_its_steps() {
    assert_eq!(refusal(&exited(2, "", REFUSED)), Some(View::Refused(String::from(REFUSAL))));
    assert_eq!(refusal(&exited(0, SHOWN, "")), None);
    assert_eq!(refusal(&Run::NotFound), Some(View::NotFound));
  }

  #[test]
  fn a_preview_asked_for_twice_opens_one_tab_and_shows_it() {
    let tab = |saga: &str| SagaTab {
      project: PathBuf::from("/w/demo"),
      saga: String::from(saga),
    };
    let tabs = SagaTabs {
      tabs: vec![tab("work"), tab("plan")],
      closed: Vec::new(),
      shown: 0,
    };
    let once = opened(&tabs, tab(&tab_saga("export")));
    let twice = opened(&SagaTabs { shown: 1, ..once.clone() }, tab(&tab_saga("export")));

    assert_eq!((once.tabs.len(), once.shown), (3, 2));
    assert_eq!(once.tabs[2], tab("preview: export"));
    assert_eq!((twice.tabs, twice.shown), (once.tabs, 2));
  }

  #[test]
  fn the_global_folder_is_saga_under_the_config_home_or_home_s_config() {
    let os = std::ffi::OsStr::new;

    assert_eq!(global_folder(Some(os("/c")), Some(os("/h"))), Some(PathBuf::from("/c/saga")));
    assert_eq!(global_folder(Some(os("")), Some(os("/h"))), Some(PathBuf::from("/h/.config/saga")));
    assert_eq!(global_folder(None, None), None);
  }

  #[test]
  fn a_readable_preview_draws_its_steps_marked_and_warned_under_its_header() {
    let printed = Printed {
      show: exited(0, SHOWN, ""),
      inputs: exited(0, "/w/demo/.saga/sagas/export.toml\n/home/u/.config/saga/config.toml\n", ""),
      marks: exited(0, "export 1 file_exists\nexport 2 agent_review\n", ""),
    };
    let read = read(Path::new("/w/demo"), "export", Some(Path::new("/home/u/.config/saga")), printed);
    let View::Saga { status, current, complete, held } = &read.view else { panic!("{:?}", read.view) };

    assert_eq!(
      (read.header.as_str(), read.note.as_str()),
      ("PREVIEW / 3 STEPS / 2 WEAK CHECKS / NOTHING STARTED", "preview: nothing is started; edit .saga/sagas/export.toml and this tab rereads")
    );
    assert_eq!((current.is_none(), *complete, *held), (true, false, false));
    assert_eq!(status.chapters.iter().map(|line| line.mark).collect::<Vec<_>>(), vec![Some(crate::parse::Mark::File), Some(crate::parse::Mark::Review), None]);
    assert_eq!(status.chapters[0].steps.len(), 1);
    assert_eq!((read.files, read.folders), (vec![PathBuf::from("/w/demo/.saga/sagas/export.toml"), PathBuf::from("/home/u/.config/saga/config.toml")], vec![]));
    assert_eq!(read.raw, SHOWN);
  }

  #[test]
  fn a_refused_preview_draws_the_refusal_and_watches_where_the_saga_could_appear() {
    let printed = Printed {
      show: exited(2, "", REFUSED),
      inputs: exited(2, "", REFUSED),
      marks: exited(2, "", REFUSED),
    };
    let read = read(Path::new("/w/demo"), "nope", None, printed);

    assert_eq!(read.view, View::Refused(String::from(REFUSAL)));
    assert_eq!(read.note, "preview: nothing is started; edit nope and this tab rereads");
    assert!(read.folders.contains(&PathBuf::from("/w/demo/sagas")));
    assert_eq!(read.header, "");
  }

  #[test]
  fn the_status_bar_names_the_file_to_edit() {
    assert_eq!(status_line("sagas/export.toml"), "preview: nothing is started; edit sagas/export.toml and this tab rereads");
  }

  #[test]
  fn a_resolved_preview_watches_no_folder_beside_the_files_its_inputs_list() {
    assert_eq!(watched(Path::new("/w/demo"), "export", Some(Path::new("/home/u/.config/saga")), true), Vec::<PathBuf>::new());
  }

  #[test]
  fn an_unresolved_preview_also_watches_every_folder_a_name_resolves_in() {
    let found = watched(Path::new("/w/demo"), "export", Some(Path::new("/home/u/.config/saga")), false);

    assert_eq!(
      found,
      vec![
        PathBuf::from("/w/demo/sagas"),
        PathBuf::from("/w/demo/.saga/sagas"),
        PathBuf::from("/w/demo/chapters"),
        PathBuf::from("/w/demo/.saga/chapters"),
        PathBuf::from("/home/u/.config/saga/sagas"),
        PathBuf::from("/home/u/.config/saga/chapters"),
      ]
    );
  }

  #[test]
  fn an_unresolved_preview_of_a_path_watches_that_path_s_folder_too() {
    let found = watched(Path::new("/w/demo"), "other/plan.toml", None, false);

    assert_eq!(found.last(), Some(&PathBuf::from("/w/demo/other")));
    assert!(found.contains(&PathBuf::from("/w/demo/sagas")));
    assert!(!found.iter().any(|path| path.ends_with("config/saga/sagas")));
  }

  #[test]
  fn the_preview_reads_the_listing_the_inputs_and_the_marks_from_status() {
    let words = |flag: &[&str]| [&["status", "--preview"][..], flag, &["plan"]].concat().into_iter().map(String::from).collect::<Vec<String>>();
    assert_eq!(commands("plan"), [words(&[]), words(&["--inputs"]), words(&["--marks"])]);
  }
}

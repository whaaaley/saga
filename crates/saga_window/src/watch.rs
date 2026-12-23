use crate::{projects, socket};
use saga_format::heard::Wanted;
#[cfg(unix)]
use saga_format::watcher::Watcher;
use std::path::{Path, PathBuf};
use std::{env, fs};

pub(crate) fn project_watches(home: &Path, project: &Path, inputs: &[PathBuf]) -> Vec<Wanted> {
  let relative = project.strip_prefix("/").unwrap_or(project);
  let folder = |path: PathBuf| Wanted { folder: path, name: None };
  let unlock = home.join("saga/unlock").join(relative);
  let mut tools: Vec<String> = fs::read_dir(&unlock)
    .map(|entries| {
      entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|tool| socket::plain_tool(tool) && tool != "saga")
        .collect()
    })
    .unwrap_or_default();
  tools.sort();
  let mut found = vec![
    folder(project.join(".saga")),
    folder(project.join(".saga/state")),
    folder(project.join(".saga/history")),
    folder(project.join(".saga/agents")),
    folder(unlock.clone()),
    folder(unlock.join("saga")),
  ];
  for tool in tools {
    found.push(folder(unlock.join(tool)));
  }
  for input in inputs {
    let (Some(parent), Some(name)) = (input.parent(), input.file_name()) else { continue };
    found.push(Wanted {
      folder: parent.to_path_buf(),
      name: Some(name.to_string_lossy().into_owned()),
    });
  }
  found
}

pub(crate) fn inputs_after(old: &[PathBuf], listed: &[PathBuf], code: i32) -> Vec<PathBuf> {
  if code == 0 {
    return listed.to_vec();
  }
  let mut joined = old.to_vec();
  joined.extend(listed.iter().filter(|path| !old.contains(path)).cloned());
  joined
}

pub(crate) const WATCH_IDLE: std::time::Duration = std::time::Duration::from_millis(250);

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Batch {
  pub(crate) projects: Vec<PathBuf>,
  pub(crate) agent_logs: Vec<(PathBuf, String)>,
}

pub(crate) type Sets = std::sync::mpsc::Receiver<(PathBuf, Vec<Wanted>)>;
pub(crate) type Batches = std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<Batch>>>;

#[cfg(unix)]
pub(crate) fn start_watcher(sets: Sets) -> Batches {
  let (sender, batches) = std::sync::mpsc::channel();
  std::thread::spawn(move || {
    let Ok(mut watcher) = Watcher::new() else { return };
    loop {
      watcher.set(sets.try_iter());
      let projects = watcher.wait(WATCH_IDLE);
      let batch = Batch {
        projects,
        agent_logs: std::mem::take(&mut watcher.agent_logs),
      };
      if sender.send(batch).is_err() {
        break;
      }
    }
  });
  std::sync::Arc::new(std::sync::Mutex::new(batches))
}

pub(crate) fn next_batches(batches: &std::sync::mpsc::Receiver<Batch>) -> Option<Batch> {
  let mut merged = batches.recv().ok()?;
  for batch in batches.try_iter() {
    for project in batch.projects {
      if !merged.projects.contains(&project) {
        merged.projects.push(project);
      }
    }
    for log in batch.agent_logs {
      if !merged.agent_logs.contains(&log) {
        merged.agent_logs.push(log);
      }
    }
  }
  Some(merged)
}

pub(crate) fn window_folders() -> Vec<PathBuf> {
  let registry = projects::registry_under(env::var_os("XDG_STATE_HOME").as_deref(), env::var_os("HOME").as_deref());
  let executable = env::current_exe().ok().filter(|_| cfg!(unix));
  [registry, executable].into_iter().flatten().filter_map(|path| path.parent().map(Path::to_path_buf)).collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_batch_queued_during_a_poll_is_read_as_one() {
    let (sender, batches) = std::sync::mpsc::channel();
    let logs = |projects: Vec<PathBuf>, agent_logs: Vec<(PathBuf, String)>| Batch { projects, agent_logs };
    let plan = (PathBuf::from("/a"), String::from("plan"));
    for batch in [logs(vec![PathBuf::from("/a")], vec![plan.clone()]), Batch::default(), logs(vec![PathBuf::from("/b"), PathBuf::from("/a")], vec![plan.clone()])] {
      sender.send(batch).unwrap();
    }
    assert_eq!(next_batches(&batches), Some(logs(vec![PathBuf::from("/a"), PathBuf::from("/b")], vec![plan])));
    assert!(batches.try_recv().is_err());
  }

  fn wanted(folder: impl AsRef<Path>, name: Option<&str>) -> Wanted {
    Wanted {
      folder: folder.as_ref().to_path_buf(),
      name: name.map(String::from),
    }
  }

  #[test]
  fn a_project_watches_its_folders_requests_and_inputs() {
    let found = project_watches(Path::new("/home/state"), Path::new("/work/demo"), &[PathBuf::from("/work/demo/sagas/plan.toml")]);

    let expected = vec![
      wanted("/work/demo/.saga", None),
      wanted("/work/demo/.saga/state", None),
      wanted("/work/demo/.saga/history", None),
      wanted("/work/demo/.saga/agents", None),
      wanted("/home/state/saga/unlock/work/demo", None),
      wanted("/home/state/saga/unlock/work/demo/saga", None),
      wanted("/work/demo/sagas", Some("plan.toml")),
    ];
    assert_eq!(found, expected);
  }

  #[test]
  fn a_project_watches_every_other_tools_request_folder_it_finds() {
    let scratch = Scratch::new("tools");
    let unlock = scratch.0.join("saga/unlock/work/demo");
    for tool in ["another", "other", "saga", "Not A Tool"] {
      fs::create_dir_all(unlock.join(tool)).unwrap();
    }

    let found = project_watches(&scratch.0, Path::new("/work/demo"), &[]);

    let tools: Vec<&Wanted> = found.iter().filter(|want| want.folder.starts_with(&unlock) && want.folder != unlock).collect();
    let expected = [unlock.join("saga"), unlock.join("another"), unlock.join("other")].map(|folder| Wanted { folder, name: None });
    assert_eq!(tools, expected.iter().collect::<Vec<_>>());
  }

  struct Scratch(PathBuf);

  impl Scratch {
    fn new(name: &str) -> Scratch {
      let root = std::env::temp_dir().join(format!("saga-watch-{}-{}", name, std::process::id()));
      let _ = fs::remove_dir_all(&root);
      fs::create_dir_all(&root).unwrap();
      Scratch(root)
    }
  }

  impl Drop for Scratch {
    fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
    }
  }

  const PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

  fn heard_project(watcher: &mut Watcher, project: &Path) -> bool {
    (0..5).any(|_| watcher.wait(PATIENCE).iter().any(|found| found == project))
  }

  #[test]
  fn a_project_with_no_saga_left_reports_a_saga_started_there() {
    let scratch = Scratch::new("dormant");
    let project = scratch.0.join("p");
    fs::create_dir_all(project.join(".saga")).unwrap();
    let mut watcher = Watcher::new().unwrap();
    watcher.set([(project.clone(), project_watches(&scratch.0.join("home"), &project, &[]))]);

    fs::create_dir_all(project.join(".saga/state")).unwrap();
    fs::write(project.join(".saga/state/plan.toml"), "x").unwrap();

    assert!(heard_project(&mut watcher, &project));
  }

  #[test]
  fn a_whole_inputs_list_replaces_the_old_one() {
    let old = [PathBuf::from("/a"), PathBuf::from("/b")];

    assert_eq!(inputs_after(&old, &[PathBuf::from("/a"), PathBuf::from("/c")], 0), vec![PathBuf::from("/a"), PathBuf::from("/c")]);
  }

  #[test]
  fn a_failed_inputs_list_joins_the_old_one() {
    let old = [PathBuf::from("/a"), PathBuf::from("/b")];

    assert_eq!(inputs_after(&old, &[PathBuf::from("/a"), PathBuf::from("/c")], 2), vec![PathBuf::from("/a"), PathBuf::from("/b"), PathBuf::from("/c")]);
  }

  #[test]
  fn a_project_set_after_the_start_is_read_once() {
    let scratch = Scratch::new("start");
    let project = scratch.0.join("p");
    fs::create_dir_all(&project).unwrap();
    let (sets, given) = std::sync::mpsc::channel();
    let batches = start_watcher(given);

    sets.send((project.clone(), vec![wanted(&project, None)])).unwrap();

    let batches = batches.lock().unwrap();
    let read = (0..20).filter_map(|_| batches.recv_timeout(PATIENCE).ok()).find(|batch| !batch.projects.is_empty());
    assert_eq!(read.unwrap().projects, vec![project]);
  }

  #[test]
  fn the_window_watches_the_folder_its_own_program_is_in() {
    let program = env::current_exe().unwrap();

    assert!(window_folders().contains(&program.parent().unwrap().to_path_buf()));
  }
}

use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub struct Wanted {
  pub folder: PathBuf,
  pub name: Option<String>,
}

#[derive(Debug, PartialEq, Clone)]
pub enum Heard {
  Changed { folder: PathBuf, name: String },
  Lost(PathBuf),
  Overflow,
}

pub fn changed_projects(wanted: &[(PathBuf, Wanted)], heard: &[Heard]) -> Vec<PathBuf> {
  let mut found: Vec<PathBuf> = Vec::new();
  for (project, want) in wanted {
    let hit = heard.iter().any(|report| match report {
      Heard::Overflow => true,
      Heard::Lost(folder) => *folder == want.folder,
      Heard::Changed { folder, name } => *folder == want.folder && agent_log(folder, name).is_none() && (name.is_empty() || want.name.as_ref().is_none_or(|wanted| wanted == name)),
    });
    if hit && !found.contains(project) {
      found.push(project.clone());
    }
  }
  found
}

pub fn changed_agent_logs(wanted: &[(PathBuf, Wanted)], heard: &[Heard]) -> Vec<(PathBuf, String)> {
  let mut found: Vec<(PathBuf, String)> = Vec::new();
  for (project, want) in wanted {
    for report in heard {
      let Heard::Changed { folder, name } = report else { continue };
      let Some(saga) = agent_log(folder, name) else { continue };
      let entry = (project.clone(), String::from(saga));
      if *folder == want.folder && !found.contains(&entry) {
        found.push(entry);
      }
    }
  }
  found
}

fn agent_log<'a>(folder: &Path, name: &'a str) -> Option<&'a str> {
  if !folder.ends_with(".saga/agents") {
    return None;
  }
  name.strip_suffix(".log").or_else(|| name.strip_suffix(".part").and_then(|part| part.rsplit_once('.').map(|(saga, _)| saga)))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn wanted(folder: impl AsRef<Path>, name: Option<&str>) -> Wanted {
    Wanted {
      folder: folder.as_ref().to_path_buf(),
      name: name.map(String::from),
    }
  }

  fn changed(folder: &str, name: &str) -> Heard {
    Heard::Changed {
      folder: PathBuf::from(folder),
      name: String::from(name),
    }
  }

  #[test]
  fn a_change_to_a_named_file_changes_its_project_and_another_name_changes_none() {
    let watched = [(PathBuf::from("/p"), wanted("/p/sagas", Some("plan.toml")))];
    let heard = |name: &str| changed_projects(&watched, &[changed("/p/sagas", name)]);

    assert_eq!((heard("plan.toml"), heard("other.toml")), (vec![PathBuf::from("/p")], Vec::new()));
  }

  #[test]
  fn a_change_in_a_shared_folder_changes_every_project_subscribed_to_it() {
    let watched = [(PathBuf::from("/p"), wanted("/shared", None)), (PathBuf::from("/q"), wanted("/shared", None)), (PathBuf::from("/r"), wanted("/other", None))];

    let found = changed_projects(&watched, &[changed("/shared", "x")]);

    assert_eq!(found, vec![PathBuf::from("/p"), PathBuf::from("/q")]);
  }

  #[test]
  fn a_lost_watch_changes_its_projects() {
    let watched = [(PathBuf::from("/p"), wanted("/p/.saga/state", None))];

    assert_eq!(changed_projects(&watched, &[Heard::Lost(PathBuf::from("/p/.saga/state"))]), vec![PathBuf::from("/p")]);
  }

  #[test]
  fn an_agent_log_change_reads_no_project_whole() {
    let watched = [(PathBuf::from("/p"), wanted("/p/.saga/agents", None)), (PathBuf::from("/p"), wanted("/p/.saga/state", None))];

    let found = changed_projects(&watched, &[changed("/p/.saga/agents", "plan.log")]);

    assert_eq!(found, Vec::<PathBuf>::new());
  }

  #[test]
  fn an_agent_log_change_reads_only_that_sagas_run_output() {
    let watched = [(PathBuf::from("/p"), wanted("/p/.saga/agents", None)), (PathBuf::from("/p"), wanted("/p/.saga/state", None))];

    let found = changed_agent_logs(&watched, &[changed("/p/.saga/agents", "plan.log")]);

    assert_eq!(found, vec![(PathBuf::from("/p"), String::from("plan"))]);
  }

  #[test]
  fn an_overflow_changes_every_project_once() {
    let watched = [
      (PathBuf::from("/p"), wanted("/p/.saga", None)),
      (PathBuf::from("/p"), wanted("/p/.saga/state", None)),
      (PathBuf::from("/q"), wanted("/q/.saga", None)),
    ];

    assert_eq!(changed_projects(&watched, &[Heard::Overflow]), vec![PathBuf::from("/p"), PathBuf::from("/q")]);
  }
}

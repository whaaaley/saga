use crate::projects;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, PartialEq, Clone)]
pub struct Asked {
  pub all: bool,
  pub add: bool,
  pub projects: Vec<PathBuf>,
  pub preview: Option<(PathBuf, String)>,
}

const PREVIEW_MARK: u8 = 1;
const ALL_MARK: u8 = 2;
const ADD_MARK: u8 = 3;

pub fn preview_bytes(project: &Path, saga: &str) -> Vec<u8> {
  let mut bytes = vec![PREVIEW_MARK];
  bytes.extend_from_slice(saga.as_bytes());
  bytes.push(0);
  bytes.extend_from_slice(project.as_os_str().as_encoded_bytes());
  bytes.push(0);
  bytes
}

pub fn all_bytes() -> Vec<u8> {
  vec![ALL_MARK]
}

pub fn add_bytes(projects: &[PathBuf]) -> Vec<u8> {
  let mut bytes = vec![ADD_MARK];
  bytes.extend(launch_bytes(projects, None));
  bytes
}

pub fn launch_bytes(projects: &[PathBuf], previewing: Option<(&Path, &str)>) -> Vec<u8> {
  if let Some((project, saga)) = previewing {
    return preview_bytes(project, saga);
  }
  let mut bytes = Vec::new();
  for project in projects {
    bytes.extend_from_slice(project.as_os_str().as_encoded_bytes());
    bytes.push(0);
  }
  bytes
}

pub fn asked(bytes: &[u8]) -> Asked {
  if bytes == [ALL_MARK] {
    return Asked { all: true, ..Asked::default() };
  }
  if let Some(rest) = bytes.strip_prefix(&[ADD_MARK]) {
    let projects = projects::listed_projects(rest);
    return Asked { add: true, projects, ..Asked::default() };
  }
  let Some(rest) = bytes.strip_prefix(&[PREVIEW_MARK]) else {
    return Asked {
      projects: projects::listed_projects(bytes),
      ..Asked::default()
    };
  };
  let mut parts = rest.splitn(2, |byte| *byte == 0);
  let saga = String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
  let projects = projects::listed_projects(parts.next().unwrap_or_default());
  let preview = projects.first().cloned().filter(|_| !saga.is_empty()).map(|project| (project, saga));
  Asked { projects, preview, ..Asked::default() }
}

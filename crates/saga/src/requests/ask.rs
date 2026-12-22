use crate::gates::process;
use crate::progression::types::{STATES, State};
use crate::requests::pin;
use crate::state::store;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub(crate) struct Ask {
  pub(crate) run: String,
  pub(crate) about: String,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) digest: String,
  pub(crate) at: u64,
}

#[derive(Clone, Copy)]
pub(crate) enum Asked {
  End,
  Restore,
}

fn path(name: &str, asked: Asked) -> String {
  let word = match asked {
    Asked::End => "end",
    Asked::Restore => "restore",
  };
  format!("{}/{}.{}", STATES, name, word)
}

fn read(name: &str, asked: Asked) -> Option<Ask> {
  toml::from_str(&fs::read_to_string(path(name, asked)).ok()?).ok()
}

pub(crate) fn write(name: &str, asked: Asked, [run, about, digest]: [&str; 3]) -> anyhow::Result<()> {
  let ask = Ask {
    run: String::from(run),
    about: String::from(about),
    digest: String::from(digest),
    at: process::now_millis(),
  };
  fs::create_dir_all(STATES).map_err(anyhow::Error::from)?;
  store::write_file(&path(name, asked), &toml::to_string(&ask).map_err(anyhow::Error::from)?)
}

pub(crate) fn forget(name: &str, asked: Asked) -> anyhow::Result<()> {
  store::remove_present(Path::new(&path(name, asked)))
}

pub(crate) fn broken_digest(name: &str) -> anyhow::Result<String> {
  let bytes = store::state_bytes(name)?;
  Ok(pin::hash_fields(&[String::from("broken"), String::from(name), format!("{:?}", bytes)]))
}

pub(crate) fn ending(name: &str, state: &State) -> Option<Ask> {
  read(name, Asked::End).filter(|ask| ask.run == state.run.to_string())
}

pub(crate) fn ending_broken(name: &str) -> Option<Ask> {
  read(name, Asked::End).filter(|ask| ask.run == "unknown" && broken_digest(name).is_ok_and(|digest| digest == ask.digest))
}

pub(crate) fn restoring() -> Vec<(String, Ask)> {
  let entries = fs::read_dir(STATES).into_iter().flatten().flatten().map(|entry| entry.path());
  let named = entries
    .filter(|path| path.extension().is_some_and(|extension| extension == "restore"))
    .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()));
  let mut found: Vec<(String, Ask)> = named
    .filter(|name| !Path::new(&store::state_path(name)).exists())
    .filter_map(|name| Some((name.clone(), read(&name, Asked::Restore)?)))
    .collect();
  found.sort_by(|a, b| a.0.cmp(&b.0));
  found
}

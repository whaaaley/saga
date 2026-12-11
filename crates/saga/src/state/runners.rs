use crate::gates::process;
use crate::output::warn;
use crate::state::store;
use crate::state::types::{Identity, STATES};
use crate::trust::sign;
use crate::trust::sign::Sealed;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

// The runners of one saga's checks and reviews, sealed in a file of their own, so a recovery finds every one of them
// without trusting a state that fails its seal.
#[derive(Serialize, Deserialize, Default)]
struct Runners {
  #[serde(default)]
  runner: Vec<Identity>,
}

pub(crate) fn runners_path(name: &str) -> String {
  format!("{}/{}.runners", STATES, name)
}

fn read_runners(name: &str) -> Runners {
  let Ok(bytes) = fs::read(runners_path(name)) else { return Runners::default() };
  // An entry that fails its seal is never signalled, so a forged file stops no process.
  sign::unseal(Sealed::Runners, name, &bytes).ok().and_then(|body| toml::from_str(&body).ok()).unwrap_or_default()
}

fn write_runners(name: &str, runners: &Runners) -> anyhow::Result<()> {
  if runners.runner.is_empty() {
    return store::remove_present(Path::new(&runners_path(name)));
  }
  let text = toml::to_string(runners).map_err(anyhow::Error::from)?;
  store::write_file(&runners_path(name), &sign::sealed(Sealed::Runners, name, &text)?)
}

// Records a blocked runner before the state that owns it is written and before it is released.
pub(crate) fn record_runner(name: &str, runner: &Identity) -> anyhow::Result<()> {
  let mut runners = read_runners(name);
  runners.runner.retain(process::alive);
  runners.runner.push(runner.clone());
  write_runners(name, &runners)
}

// Takes the state lock's guard, so a removal never overwrites a runner another command records meanwhile.
pub(crate) fn forget_runner(_guard: &fs::File, name: &str, pid: u32) {
  let mut runners = read_runners(name);
  runners.runner.retain(|runner| runner.pid != pid && process::alive(runner));
  if let Err(problem) = write_runners(name, &runners) {
    warn::warn(format!("{:#}", problem));
  }
}

pub(crate) fn has_live_runners(name: &str) -> bool {
  read_runners(name).runner.iter().any(process::alive)
}

// Stops every recorded runner still alive as the process it was, then removes the record.
pub(crate) fn stop_runners(name: &str) {
  for runner in read_runners(name).runner.iter().filter(|runner| process::alive(runner)) {
    process::stop_group(runner.pid);
  }
  let _ = fs::remove_file(runners_path(name));
}

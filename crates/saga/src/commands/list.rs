use crate::Outcome;
use crate::format::version;
use crate::progression::machine;
use crate::progression::types::Lifecycle;
use crate::state::store;

pub(crate) fn list() -> Outcome {
  let project = std::env::current_dir().map_err(anyhow::Error::from)?;
  for name in store::started()?.into_iter().filter(|name| version::declares_current_version(&project, name)) {
    let Ok(state) = store::load(&name).map(|(_, state)| state).or_else(|_| store::read_state(&name)) else { continue };
    let label = match machine::lifecycle(&state) {
      Lifecycle::Waiting => "waiting",
      Lifecycle::InProgress => "in progress",
      Lifecycle::Held => "held",
      Lifecycle::Complete => "complete",
    };
    println!("{} {} run {}", name, label, state.run);
  }
  Ok(0)
}

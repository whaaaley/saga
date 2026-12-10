use crate::Outcome;
use crate::format::version;
use crate::progression::progress;
use crate::state::store;
use crate::state::types::Lifecycle;

pub(crate) fn list() -> Outcome {
  let project = std::env::current_dir().map_err(|error| error.to_string())?;
  for name in store::started()?.into_iter().filter(|name| version::declares_current_version(&project, name)) {
    // A saga whose work changed outside saga lists by its stored state, and one whose state cannot be read is left out,
    // so no one saga stops the listing of the rest.
    let Ok(state) = store::load(&name).map(|(_, state)| state).or_else(|_| store::read_state(&name)) else { continue };
    let label = match progress::lifecycle(&state) {
      Lifecycle::Waiting => "waiting",
      Lifecycle::InProgress => "in progress",
      Lifecycle::Held => "held",
      Lifecycle::Complete => "complete",
    };
    println!("{} {} run {}", name, label, state.run);
  }
  Ok(0)
}

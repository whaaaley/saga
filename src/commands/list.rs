use crate::{Lifecycle, Outcome, declares_current_version, lifecycle, load, read_state, started};

pub(crate) fn list() -> Outcome {
  let project = std::env::current_dir().map_err(|error| error.to_string())?;
  for name in started()?.into_iter().filter(|name| declares_current_version(&project, name)) {
    // A saga whose work changed outside saga lists by its stored state, and one whose state cannot be read is left out,
    // so no one saga stops the listing of the rest.
    let Ok(state) = load(&name).map(|(_, state)| state).or_else(|_| read_state(&name)) else { continue };
    let label = match lifecycle(&state) {
      Lifecycle::Waiting => "waiting",
      Lifecycle::InProgress => "in progress",
      Lifecycle::Held => "held",
      Lifecycle::Complete => "complete",
    };
    println!("{} {} run {}", name, label, state.run);
  }
  Ok(0)
}

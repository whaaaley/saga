use crate::*;

pub(crate) fn list() -> Outcome {
  let project = std::env::current_dir().map_err(|error| error.to_string())?;
  for name in started()?.into_iter().filter(|name| declares_current_version(&project, name)) {
    // A saga whose work changed outside saga lists by its stored state, and one whose state cannot be read is left out,
    // so no one saga stops the listing of the rest.
    let state = match load(&name) {
      Ok((_, state)) => state,
      Err(_) => match read_state(&name) {
        Ok(state) => state,
        Err(_) => continue,
      },
    };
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

use crate::*;

pub(crate) fn list() -> Outcome {
  for name in started()? {
    let (_, state) = load(&name)?;
    let label = match lifecycle(&state) {
      Lifecycle::InProgress => "in progress",
      Lifecycle::Held => "held",
      Lifecycle::Complete => "complete",
    };
    println!("{} {} run {}", name, label, state.run);
  }
  Ok(0)
}

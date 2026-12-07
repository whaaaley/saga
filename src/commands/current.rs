use crate::{Lifecycle, NO_SAGA, Outcome, check_started, lifecycle, load, print_saga, refresh_waiting, started};

pub(crate) fn current(chosen: Option<String>) -> Outcome {
  if let Some(name) = chosen {
    check_started(&name)?;
    refresh_waiting(std::slice::from_ref(&name));
    let (saga, state) = load(&name)?;
    print_saga(&saga, &state, &name)?;
    return Ok(0);
  }

  let names = started()?;
  if names.is_empty() {
    return Err(String::from(NO_SAGA));
  }
  refresh_waiting(&names);
  print_waiting()?;
  Ok(0)
}

// Prints every in-progress saga's chapter, then every held saga's held chapters, or `complete` when neither is left.
pub(crate) fn print_waiting() -> Result<(), String> {
  let mut shown = Vec::new();
  for wanted in [Lifecycle::InProgress, Lifecycle::Held, Lifecycle::Waiting] {
    for name in started()? {
      let (saga, state) = load(&name)?;
      if lifecycle(&state) == wanted {
        shown.push((saga, state, name));
      }
    }
  }
  if shown.is_empty() {
    println!("complete");
  }
  for (index, (saga, state, name)) in shown.iter().enumerate() {
    if index > 0 {
      println!();
    }
    print_saga(saga, state, name)?;
  }
  Ok(())
}

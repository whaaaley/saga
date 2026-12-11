use crate::Outcome;
use crate::output::print;
use crate::output::texts::NO_SAGA;
use crate::progression::progress;
use crate::state::store;
use crate::state::types::Lifecycle;

pub(crate) fn current(chosen: Option<String>) -> Outcome {
  if let Some(name) = chosen {
    store::check_started(&name)?;
    store::refresh_waiting(std::slice::from_ref(&name));
    let (saga, state) = store::load(&name)?;
    print::print_saga(&saga, &state, &name)?;
    return Ok(0);
  }

  let names = store::started()?;
  if names.is_empty() {
    return Err(anyhow::Error::msg(NO_SAGA));
  }
  store::refresh_waiting(&names);
  print_waiting()?;
  Ok(0)
}

// Prints every in-progress saga's chapter, then every held saga's held chapters, or `complete` when neither is left.
pub(crate) fn print_waiting() -> anyhow::Result<()> {
  let mut shown = Vec::new();
  for wanted in [Lifecycle::InProgress, Lifecycle::Held, Lifecycle::Waiting] {
    for name in store::started()? {
      let (saga, state) = store::load(&name)?;
      if progress::lifecycle(&state) == wanted {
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
    print::print_saga(saga, state, name)?;
  }
  Ok(())
}

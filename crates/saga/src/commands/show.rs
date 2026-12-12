use crate::Outcome;
use crate::commands::status;
use crate::format::{include, lint};
use crate::output::print;
use crate::state::types::State;

// Prints the steps a start of `name` would lay down, every one locked, then the warnings lint gives, writing nothing.
pub(crate) fn show(name: &str) -> Outcome {
  let path = include::resolve_saga(name)?;
  let saga = include::read_saga(&path)?;
  println!("{}", saga.name);
  status::print_listing(&saga, &State { waiting: true, ..State::default() });
  let mut lines = lint::warnings(&saga, &[]);
  lines.extend(print::hint_lines("saga start <name> begins it, and the user's Begin starts its first step"));
  print::print_lines(lines);
  Ok(0)
}

// Prints each step's gate as `saga status --marks` does, named by the saga's file stem.
pub(crate) fn marks(name: &str) -> Outcome {
  let path = include::resolve_saga(name)?;
  let saga = include::read_saga(&path)?;
  status::print_marks(&saga, &include::stem(&path));
  Ok(0)
}

// Prints each file the saga reads, as `saga status --inputs` does.
pub(crate) fn inputs(name: &str) -> Outcome {
  status::print_inputs(&include::resolve_saga(name)?)
}

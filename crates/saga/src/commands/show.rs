use crate::Outcome;
use crate::commands::status;
use crate::format::{include, lint};
use crate::output::print;
use crate::state::types::State;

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

pub(crate) fn marks(name: &str) -> Outcome {
  let path = include::resolve_saga(name)?;
  let saga = include::read_saga(&path)?;
  status::print_marks(&saga, &include::stem(&path));
  Ok(0)
}

pub(crate) fn inputs(name: &str) -> Outcome {
  status::print_inputs(&include::resolve_saga(name)?)
}

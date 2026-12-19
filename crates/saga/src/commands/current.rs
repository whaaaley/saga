use crate::Outcome;
use crate::output::print;
use crate::output::texts::NO_SAGA;
use crate::progression::machine;
use crate::progression::types::Lifecycle;
use crate::state::{owners, store};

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

pub(crate) fn current_for(session: &str) -> Outcome {
  let names = store::started()?;
  if names.is_empty() {
    return Err(anyhow::Error::msg(NO_SAGA));
  }
  store::refresh_waiting(&names);
  let (mine, others): (Vec<String>, Vec<String>) = names.into_iter().partition(|name| owners::drives(name, session));
  if !mine.is_empty() || others.is_empty() {
    print_shown(&mine)?;
  }
  let mut owned: Vec<(String, String)> = others.into_iter().filter_map(|name| owners::owner(&name).map(|owner| (name, owner))).collect();
  owned.sort();
  for (name, owner) in &owned {
    println!("owned by {}: {}", owner, name);
  }
  match owned.as_slice() {
    [] => {}
    [(name, _)] => println!("next: saga claim --session {} {} to take it", session, name),
    _ => println!("next: saga claim --session {} <name> to take it", session),
  }
  Ok(0)
}

pub(crate) fn claim(session: &str, name: &str) -> Outcome {
  let _lock = store::lock()?;
  store::check_started(name)?;
  owners::set(name, session)?;
  println!("claimed {} for {}", name, session);
  Ok(0)
}

pub(crate) fn print_waiting() -> anyhow::Result<()> {
  print_shown(&store::started()?)
}

fn print_shown(names: &[String]) -> anyhow::Result<()> {
  let mut shown = Vec::new();
  for wanted in [Lifecycle::InProgress, Lifecycle::Held, Lifecycle::Waiting] {
    for name in names.iter().cloned() {
      let (saga, state) = store::load(&name)?;
      if machine::lifecycle(&state) == wanted {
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

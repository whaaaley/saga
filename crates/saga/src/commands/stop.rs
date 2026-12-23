use crate::Outcome;
use crate::commands::edit;
use crate::gates::outcome;
use crate::output::message::{Block, Guide};
use crate::output::print::{self, Shown};
use crate::output::texts::NO_SAGA;
use crate::progression::machine::{self, Decision, Stop};
use crate::requests::question;
use crate::state::{history, store};

fn named(chosen: Option<String>) -> anyhow::Result<String> {
  if let Some(name) = chosen {
    store::check_started(&name)?;
    return Ok(name);
  }
  match store::started()?.as_slice() {
    [] => Err(anyhow::Error::msg(NO_SAGA)),
    [only] => Ok(only.clone()),
    several => Err(anyhow::anyhow!("several sagas are started: name one with --saga\n{}", several.join("\n"))),
  }
}

pub(crate) fn stop(chosen: Option<String>) -> Outcome {
  let name = named(chosen)?;
  let _lock = store::lock()?;
  edit::keep(&name)?;
  let (saga, state) = store::load(&name)?;
  match question::decision(&name, &saga, &state) {
    Decision::Stop(Stop::Complete) => return Err(anyhow::anyhow!("{} is complete", name)),
    Decision::Stop(Stop::Asks(_)) => return Err(anyhow::anyhow!("{} already waits for the user", name)),
    _ => {}
  }
  let was = state.paused;
  let state = machine::paused(state, true);
  history::record(&machine::pause_event(&saga, &state).filter(|_| !was).into_iter().collect::<Vec<_>>());
  store::write_state(&name, &state)?;
  let shown = Shown { name: &name, saga: &saga, state: &state };
  let block = shown.block(&shown.seen())?;
  let first = match state.running() {
    Some(attempt) => format!("{}: pauses once the {} of step {} finishes", saga.name, outcome::gate_word(attempt.gate), state.at(&saga) + 1),
    None => block.first,
  };
  let guide: Option<Guide> = block.guide;
  print::print_block(Block { first, guide, ..Block::default() });
  Ok(0)
}

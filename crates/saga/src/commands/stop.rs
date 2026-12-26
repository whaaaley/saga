use crate::Outcome;
use crate::commands::edit;
use crate::gates::outcome;
use crate::output::message::{self, Block, Guide, Message};
use crate::output::print::{self, Shown};
use crate::output::texts::NO_SAGA;
use crate::progression::machine::{self, Decision, Stop};
use crate::progression::types::State;
use crate::requests::question;
use crate::state::{history, owners, store};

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

pub(crate) fn stop(chosen: Option<String>, by_user: bool) -> Outcome {
  let name = named(chosen)?;
  let _lock = store::lock()?;
  edit::keep(&name)?;
  let (saga, state) = store::load(&name)?;
  match question::decision(&saga, &state) {
    Decision::Stop(Stop::Complete) => return Err(anyhow::anyhow!("{} is complete", name)),
    Decision::Stop(Stop::Asks) => return Err(anyhow::anyhow!("{} already waits for the user", name)),
    _ => {}
  }
  let was = if by_user { state.held.is_some() } else { state.paused };
  let state = match by_user {
    true => State {
      held: state.held.or_else(|| Some(lib::process::now_millis())),
      ..state
    },
    false => machine::paused(state, true),
  };
  history::record(&machine::pause_event(&saga, &state).filter(|_| !was).into_iter().collect::<Vec<_>>());
  store::write_state(&name, &state)?;
  let shown = Shown { name: &name, saga: &saga, state: &state };
  let block = shown.block(&shown.seen())?;
  let first = match state.running() {
    Some(attempt) => {
      let stops = if by_user { "stops" } else { "pauses" };
      format!("{}: {} once the {} of step {} finishes", saga.name, stops, outcome::gate_word(attempt.gate), state.at(&saga) + 1)
    }
    None => block.first,
  };
  let guide: Option<Guide> = block.guide;
  print::print_block(Block { first, guide, ..Block::default() });
  Ok(0)
}

const NOBODY_LISTENS: &str = "no agent is waiting to go on: tell yours to run saga go";

pub(crate) fn resume(chosen: Option<String>) -> Outcome {
  let name = named(chosen)?;
  let _lock = store::lock()?;
  edit::keep(&name)?;
  let (saga, state) = store::load(&name)?;
  if state.held.is_none() && !state.paused {
    return Err(anyhow::anyhow!("{} is not stopped", name));
  }
  let step = state.at(&saga) + 1;
  let running = state.running().is_some();
  history::record(&(!running).then(|| format!("Resumed at step {}", step)).into_iter().collect::<Vec<_>>());
  store::write_state(&name, &machine::resumed(state))?;
  message::print(&Message::Line(format!("{}: goes on from step {} of {}", saga.name, step, saga.chapter.len())));
  if !running && !owners::listens(&name) {
    message::print(&Message::Line(String::from(NOBODY_LISTENS)));
  }
  Ok(0)
}

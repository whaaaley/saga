use crate::format::include;
use crate::output::message::{self, Message, Said};
use crate::progression::machine;
use crate::requests::pin;
use crate::state::{history, store};

pub(crate) fn keep(name: &str) -> anyhow::Result<()> {
  let stored = store::read_state(name)?;
  let edited = include::read_saga(&stored.saga)?;
  if stored.running().is_some() || !pin::saga_changed(&edited, &stored) {
    return Ok(());
  }
  let path = stored.saga.clone();
  let taken = machine::take(&edited, stored)?;
  if let Some(text) = taken.file {
    store::write_file(&path, &text)?;
  }
  let said = Said::TookEdit(taken.changes);
  history::record(&[said.event()]);
  store::write_state(name, &taken.state)?;
  message::print(&Message::Said(said));
  Ok(())
}

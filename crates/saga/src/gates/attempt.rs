use crate::format::saga::Saga;
use crate::gates::keys;
use crate::gates::outcome;
use crate::gates::outcome::Answer;
use crate::progression::machine;
use crate::progression::types::{Attempt, Receipt, State};
use crate::state::{history, store};
use std::fs;

pub(crate) fn open(name: &str, saga: &Saga, state: State, attempt: Attempt) -> anyhow::Result<(State, bool, Vec<String>)> {
  let issued = machine::started(state, attempt);
  let (opened, held_steps, published) = keys::hold_user_gates(name, saga, issued);
  history::record(&keys::held_events(&held_steps));
  let written = store::write_state(name, &opened)?;
  Ok((written, published, keys::held_lines(&held_steps)))
}

pub(crate) fn present(guard: &fs::File, id: &str, answer: Answer) -> anyhow::Result<Receipt> {
  keys::unlock_key(guard, id, answer)?.applied()
}

pub(crate) fn acknowledged(name: &str, receipt: Receipt) -> anyhow::Result<Receipt> {
  outcome::acknowledge(name, &receipt)?;
  Ok(receipt)
}

pub(crate) fn settle(guard: &fs::File, name: &str, id: &str, answer: Answer) -> anyhow::Result<Receipt> {
  acknowledged(name, present(guard, id, answer)?)
}

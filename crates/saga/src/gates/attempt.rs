use crate::gates::outcome::Answer;
use crate::gates::{keys, outcome};
use crate::progression::types::Receipt;
use std::fs;

pub(crate) fn present(guard: &fs::File, id: &str, answer: Answer) -> anyhow::Result<Receipt> {
  keys::unlock_key(guard, id, answer)?.receipt().ok_or(keys::NO_GATE).map_err(anyhow::Error::msg)
}

pub(crate) fn acknowledged(name: &str, receipt: Receipt) -> anyhow::Result<Receipt> {
  outcome::acknowledge(name, &receipt)?;
  Ok(receipt)
}

pub(crate) fn settle(guard: &fs::File, name: &str, id: &str, answer: Answer) -> anyhow::Result<Receipt> {
  acknowledged(name, present(guard, id, answer)?)
}

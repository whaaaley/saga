use crate::gates::outcome::{self, Answer, Unlocked};
use crate::gates::review;
use crate::progression::machine;
use crate::progression::types::{Attempt, Receipt, State};
use crate::state::store;
use anyhow::Context;
use std::fs;

pub(crate) const NO_GATE: &str = "no gate waits on that key";

pub(crate) fn unlock_key(_guard: &fs::File, id: &str, answer: Answer) -> anyhow::Result<Unlocked> {
  let hash = hash_key(id);
  for name in store::started()? {
    let Ok(stored) = store::read_state(&name) else { continue };
    let running = stored.running().clone();
    if let Some(attempt) = running.as_ref().filter(|attempt| attempt.ballots.iter().any(|ballot| ballot.hash == hash)) {
      return record_ballot(&name, stored, &attempt.hash.clone(), &hash, &answer);
    }
    if let Some(attempt) = running.filter(|attempt| attempt.hash == hash) {
      return Ok(Unlocked::Applied(outcome::settle_attempt(&name, stored, attempt, answer)?));
    }
  }
  settled(&hash)?.map(Unlocked::Applied).ok_or(NO_GATE).map_err(anyhow::Error::msg)
}

fn settled(hash: &str) -> anyhow::Result<Option<Receipt>> {
  let receipts = store::started()?.into_iter().filter_map(|name| store::read_state(&name).ok()).flat_map(|stored| stored.receipts);
  Ok(receipts.into_iter().find(|receipt| receipt.hash == hash))
}

fn record_ballot(name: &str, stored: State, attempt: &str, hash: &str, answer: &Answer) -> anyhow::Result<Unlocked> {
  let encoded = review::encode_answer(answer);
  let vote = |found: &mut Attempt| {
    for ballot in found.ballots.iter_mut().filter(|ballot| ballot.hash == hash) {
      ballot.answer.get_or_insert(encoded.clone());
    }
  };
  let voted = machine::with_attempt(stored, attempt, vote).ok_or(NO_GATE).map_err(anyhow::Error::msg)?;
  store::write_state(name, &voted)?;
  Ok(Unlocked::Recorded)
}

pub(crate) fn fresh_id() -> anyhow::Result<String> {
  use std::io::Read;
  let mut bytes = [0u8; 16];
  fs::File::open("/dev/urandom").and_then(|mut random| random.read_exact(&mut bytes)).context("cannot read /dev/urandom")?;
  Ok(bytes.iter().map(|byte| format!("{:02x}", byte)).collect())
}

pub(crate) fn hash_key(id: &str) -> String {
  use sha2::Digest;
  sha2::Sha256::digest(id.as_bytes()).iter().map(|byte| format!("{:02x}", byte)).collect()
}

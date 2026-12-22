use crate::Outcome;
use crate::Pressed;
use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::outcome::{Answer, Unlocked};
use crate::gates::{check, outcome, review};
use crate::output::print;
use crate::progression::machine;
use crate::progression::types::{Attempt, Gate, Held, STATES, State};
use crate::state::agents::Log;
use crate::state::{runners, store};
use crate::trust::request::{Asking, NO_REQUEST_FOLDER};
use crate::trust::stale::{self, Failure, Stale};
use crate::trust::{pin, request};
use anyhow::Context;
use std::fs;

pub(crate) const NO_KEY_FOLDER: &str = NO_REQUEST_FOLDER;

pub(crate) fn hold_user_gates(name: &str, saga: &Saga, state: State) -> (State, Vec<(usize, String)>, bool) {
  let before = state.held.len();
  let (state, held_steps) = machine::set_aside_user_steps(saga, state);
  let (state, published) = publish_new_holds(name, saga, state, before);
  (state, held_steps, published)
}

pub(crate) fn publish_new_holds(name: &str, saga: &Saga, state: State, before: usize) -> (State, bool) {
  let mut state = state;
  let mut published = true;
  for held in machine::holds_mut(&mut state).skip(before) {
    published &= publish_key(name, saga, held);
  }
  (state, published)
}

pub(crate) fn held_events(held_steps: &[(usize, String)]) -> Vec<String> {
  held_steps.iter().map(|(number, goal)| format!("Step {} held: {}", number, goal)).collect()
}

pub(crate) fn held_lines(held_steps: &[(usize, String)]) -> Vec<String> {
  held_steps.iter().map(|(number, _)| format!("held step {}: by user", number)).collect()
}

pub(crate) fn with_held_lines(outcome: String, held_steps: &[(usize, String)]) -> String {
  let mut lines = vec![outcome];
  lines.extend(held_steps.iter().map(|(number, _)| format!("held step {}: by user", number)));
  lines.join("\n")
}

pub(crate) fn unlock_key(guard: &fs::File, id: &str, answer: Answer) -> Result<Unlocked, Failure> {
  unlock_hashed(guard, &hash_key(id), answer)
}

pub(crate) fn unlock_hashed(_guard: &fs::File, hash: &str, answer: Answer) -> Result<Unlocked, Failure> {
  let hash = String::from(hash);
  for name in store::started()? {
    let Ok(stored) = store::read_state(&name) else { continue };
    let balloted = machine::all_attempts(&stored).into_iter().find(|attempt| attempt.ballots.iter().any(|ballot| ballot.hash == hash));
    if let Some(attempt) = balloted {
      return record_ballot(&name, stored, &attempt.hash, &hash, &answer);
    }
    if let Some(attempt) = machine::all_attempts(&stored).into_iter().find(|attempt| attempt.hash == hash) {
      let receipt = outcome::settle_attempt(&name, stored, attempt, answer)?;
      return Ok(Unlocked::Applied { name, receipt });
    }
    if stored.held.iter().any(|held| !held.key.is_empty() && held.key == hash) {
      return outcome::open_hold(&name, stored, hash, answer);
    }
    if let Some(receipt) = stored.receipts.iter().find(|receipt| receipt.hashes.contains(&hash)) {
      return Ok(Unlocked::Replayed { name, receipt: receipt.clone() });
    }
  }
  Err(stale::stale(Stale::Replaced, String::from("no gate waits on that key")))
}

fn record_ballot(name: &str, stored: State, attempt: &str, hash: &str, answer: &Answer) -> Result<Unlocked, Failure> {
  let encoded = review::encode_answer(answer);
  let mut answered = false;
  let vote = |found: &mut Attempt| {
    for ballot in found.ballots.iter_mut().filter(|ballot| ballot.hash == hash) {
      answered = ballot.answer.is_some();
      ballot.answer.get_or_insert(encoded.clone());
    }
  };
  let Some(voted) = machine::with_attempt(stored, attempt, vote) else {
    return Err(stale::stale(Stale::Replaced, String::from("no gate waits on that key")));
  };
  if answered {
    return Err(stale::stale(Stale::Replaced, String::from("that reviewer already answered")));
  }
  store::write_state(name, &voted)?;
  Ok(Unlocked::Recorded)
}

pub(crate) fn unlock(id: &str, answer: Answer) -> Outcome {
  let hash = hash_key(id);
  for name in store::started()? {
    if store::read_state(&name).is_ok_and(|stored| stored.held.iter().any(|held| !held.key.is_empty() && held.key == hash)) {
      return Err(anyhow::Error::msg("a held step takes the window's Accept"));
    }
  }
  unlock_held(&hash, answer).map_err(String::from).map_err(anyhow::Error::msg)
}

pub(crate) fn unlock_held(hash: &str, answer: Answer) -> Pressed {
  let guard = store::lock()?;
  let (name, receipt) = match unlock_hashed(&guard, hash, answer)? {
    Unlocked::Applied { name, receipt } | Unlocked::Replayed { name, receipt } => (name, receipt),
    Unlocked::Recorded => {
      println!("recorded the verdict");
      return Ok(0);
    }
    Unlocked::Retry { name, id, launched, check } => {
      drop(guard);
      let pid = launched.pid();
      let answer = check::run_runner(launched, &check, &Log::none(), false);
      let guard = store::lock()?;
      if let Some(pid) = pid {
        runners::forget_runner(&guard, &name, pid);
      }
      let Unlocked::Applied { receipt, .. } = unlock_key(&guard, &id, answer)? else {
        return Err(anyhow::Error::msg("the retry's key opened no gate").into());
      };
      outcome::acknowledge(&name, &receipt)?;
      (name, receipt)
    }
  };
  println!("{}", receipt.outcome);
  if let Ok((saga, state)) = store::load(&name) {
    print::print_after(&saga, &state, &name)?;
  }
  if receipt.keyless {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER).into());
  }
  Ok(receipt.code)
}

pub(crate) fn held_slot(held: &Held) -> String {
  format!("held:{}:{}", held.id, held.inner)
}

pub(crate) fn publish_key(name: &str, saga: &Saga, held: &mut Held) -> bool {
  let asking = Asking {
    kind: "sign-off",
    title: held_title(name, saga, held),
    detail: held.reason.clone(),
    binding: "",
  };
  match request::file_request(name, &held_slot(held), asking) {
    Ok(key) => {
      held.key = hash_key(&key);
      true
    }
    Err(_) => {
      held.key = String::new();
      false
    }
  }
}

fn held_title(name: &str, saga: &Saga, held: &Held) -> String {
  let index = machine::held_index(saga, held);
  format!("{}: step {}. {}", name, index + 1, saga.chapter.get(index).map(|chapter| chapter.goal.clone()).unwrap_or_default())
}

fn titled(name: &str, saga: &Saga, held: &Held) -> bool {
  let title = held_title(name, saga, held);
  request::filed_requests().iter().any(|(_, file)| file.saga == name && file.slot == held_slot(held) && file.title == title)
}

pub(crate) fn key_matches(name: &str, held: &Held) -> bool {
  !held.key.is_empty() && request::slot_request(name, &held_slot(held)).is_some_and(|(id, _)| hash_key(&id) == held.key)
}

pub(crate) fn retire_keys(name: &str) {
  retire_held_slots(name, &[]);
}

fn retire_held_slots(name: &str, kept: &[String]) {
  for (id, file) in request::filed_requests() {
    if file.saga == name && file.slot.starts_with("held:") && !kept.contains(&file.slot) {
      let _ = request::remove_request(&id);
    }
  }
}

pub(crate) fn repair_keys(name: &str, stored: State) -> anyhow::Result<()> {
  let retrying: Vec<(String, usize)> = stored.detached.iter().filter(|attempt| attempt.gate == Gate::Retry).map(|attempt| (attempt.entry.clone(), attempt.inner)).collect();
  if request::key_folder().is_none() {
    let unpublished = stored.held.iter().any(|held| held.key.is_empty() && !retrying.contains(&(held.id.clone(), held.inner)));
    return if unpublished { Err(anyhow::Error::msg(NO_KEY_FOLDER)) } else { Ok(()) };
  }
  let Ok(saga) = include::read_saga(&stored.saga) else { return Ok(()) };
  let mut held = stored.held.clone();
  let mut changed = false;
  let mut failed = false;
  for record in held.iter_mut() {
    if retrying.contains(&(record.id.clone(), record.inner)) || (key_matches(name, record) && titled(name, &saga, record)) {
      continue;
    }
    changed = true;
    failed |= !publish_key(name, &saga, record);
  }
  retire_held_slots(name, &held.iter().map(held_slot).collect::<Vec<_>>());
  if changed {
    store::write_state(name, &machine::with_held(stored, held))?;
  }
  if failed { Err(anyhow::Error::msg(NO_KEY_FOLDER)) } else { Ok(()) }
}

pub(crate) fn fresh_id() -> anyhow::Result<String> {
  random_hex::<16>()
}

pub(crate) fn random_hex<const N: usize>() -> anyhow::Result<String> {
  use std::io::Read;
  let mut bytes = [0u8; N];
  let failed = |error: std::io::Error| format!("cannot read /dev/urandom: {}", error);
  fs::File::open("/dev/urandom").and_then(|mut random| random.read_exact(&mut bytes)).map_err(failed).map_err(anyhow::Error::msg)?;
  Ok(bytes.iter().map(|byte| format!("{:02x}", byte)).collect())
}

pub(crate) fn hash_key(id: &str) -> String {
  use sha2::Digest;
  sha2::Sha256::digest(id.as_bytes()).iter().map(|byte| format!("{:02x}", byte)).collect()
}

pub(crate) enum Proposal {
  Clean,
  Changed { binding: String },
  Broken { binding: String },
}

pub(crate) fn broken_binding(name: &str) -> anyhow::Result<String> {
  use sha2::Digest;
  let bytes = store::state_bytes(name)?;
  let mut hasher = sha2::Sha256::new();
  hasher.update(pin::hash_fields(&[String::from("recover"), String::from(name)]).as_bytes());
  hasher.update(&bytes);
  Ok(hasher.finalize().iter().map(|byte| format!("{:02x}", byte)).collect())
}

pub(crate) fn proposal(name: &str) -> anyhow::Result<Proposal> {
  let Ok(stored) = store::read_state(name) else {
    return Ok(Proposal::Broken { binding: broken_binding(name)? });
  };
  let saga = include::read_saga(&stored.saga)?;
  Ok(match pin::saga_changed(&saga, &stored) {
    true => Proposal::Changed { binding: pin::saga_hash(&saga, &stored) },
    false => Proposal::Clean,
  })
}

pub(crate) fn refresh_accept_request(name: &str) -> anyhow::Result<()> {
  let (binding, detail) = match proposal(name)? {
    Proposal::Clean => {
      retire_accept_request(name);
      return Ok(());
    }
    Proposal::Changed { binding } => (binding, "the saga file or a chapter it includes changed what runs"),
    Proposal::Broken { binding } => (binding, "the saga's state cannot be read"),
  };
  let asking = Asking {
    kind: "accept",
    title: format!("{}: changed saga", name),
    detail: String::from(detail),
    binding: &binding,
  };
  request::file_once(name, "accept", asking)
}

pub(crate) fn retire_accept_request(name: &str) {
  request::retire_slot(name, "accept");
}

fn drop_record_path(name: &str) -> String {
  format!("{}/{}.drop", STATES, name)
}

pub(crate) fn publish_drop_key(name: &str, binding: &str, reason: &str, run: &str, chapters: Option<(&str, &[String])>) -> anyhow::Result<()> {
  let (bound, kind, title) = match chapters {
    Some((named, ids)) => (format!("{}\n{}\n{}\n{}", binding, reason, run, ids.join(" ")), "drop-chapter", format!("{}: drop {}", name, named)),
    None => (format!("{}\n{}\n{}", binding, reason, run), "drop", format!("{}: drop", name)),
  };
  let asking = Asking {
    kind,
    title,
    detail: String::from(reason),
    binding,
  };
  publish_binding_key(name, "drop", asking, &drop_record_path(name), &bound)
}

fn pending_drop_line(name: &str, line: usize) -> Option<String> {
  let body = fs::read_to_string(drop_record_path(name)).ok()?;
  body.lines().nth(line).map(String::from)
}

fn restore_record_path(name: &str) -> String {
  format!("{}/{}.restore", STATES, name)
}

pub(crate) fn publish_restore_key(name: &str, binding: &str, run: &str, folder: &str) -> anyhow::Result<()> {
  let asking = Asking {
    kind: "restore",
    title: format!("restore {} run {}", name, run),
    detail: String::from("bring back the kept run with its passed steps"),
    binding,
  };
  publish_binding_key(name, "restore", asking, &restore_record_path(name), &format!("{}\n{}\n{}", binding, run, folder))
}

pub(crate) fn pending_restore(name: &str) -> Option<(String, String)> {
  let body = fs::read_to_string(restore_record_path(name)).ok()?;
  let mut lines = body.lines().skip(2);
  Some((lines.next()?.to_string(), lines.next()?.to_string()))
}

pub(crate) fn take_restore_key(name: &str, given: &str, binding: &str) -> Result<(), Failure> {
  let opens_nothing = Failure::from(format!("that restore key is not {}'s current restore request: ask again", name));
  let Ok(record) = fs::read_to_string(restore_record_path(name)) else { return Err(opens_nothing) };
  let mut lines = record.lines();
  let (Some(hash), Some(bound)) = (lines.next(), lines.next()) else { return Err(opens_nothing) };
  if given != hash {
    return Err(opens_nothing);
  }
  if bound != binding {
    return Err(stale::stale(Stale::Replaced, format!("that restore key is stale: {} changed since the restore was asked", name)));
  }
  Ok(())
}

pub(crate) fn retire_restore_key(name: &str) {
  let _ = fs::remove_file(restore_record_path(name));
  request::retire_slot(name, "restore");
}

pub(crate) fn restamp_drop_chapter(name: &str, stamped: &[(String, String)]) -> anyhow::Result<()> {
  let Some(ids) = pending_drop_chapters(name) else { return Ok(()) };
  let stamp = |id: &String| stamped.iter().find(|(position, _)| position == id).map_or_else(|| id.clone(), |(_, stamp)| stamp.clone());
  let restamped: Vec<String> = ids.iter().map(stamp).collect();
  if restamped == ids {
    return Ok(());
  }
  let path = drop_record_path(name);
  let body = fs::read_to_string(&path).with_context(|| format!("cannot read {}", path))?;
  let mut lines: Vec<String> = body.lines().map(String::from).collect();
  lines[4] = restamped.join(" ");
  store::write_file(&path, &format!("{}\n", lines.join("\n")))
}

pub(crate) fn pending_drop_chapters(name: &str) -> Option<Vec<String>> {
  pending_drop_line(name, 4).map(|line| line.split(' ').map(String::from).collect())
}

pub(crate) fn pending_drop_reason(name: &str) -> Option<String> {
  pending_drop_line(name, 2)
}

pub(crate) fn pending_drop_run(name: &str) -> Option<String> {
  pending_drop_line(name, 3)
}

pub(crate) fn take_drop_key(name: &str, given: &str, binding: Option<&str>) -> Result<(), Failure> {
  let opens_nothing = stale::stale(Stale::Replaced, format!("that drop key is not {}'s current drop request: ask again", name));
  let Ok(record) = fs::read_to_string(drop_record_path(name)) else { return Err(opens_nothing) };
  let mut lines = record.lines();
  let (Some(hash), Some(bound)) = (lines.next(), lines.next()) else { return Err(opens_nothing) };
  if given != hash {
    return Err(opens_nothing);
  }
  if binding.is_some_and(|binding| binding != bound) {
    return Err(stale::stale(Stale::Replaced, format!("that drop key is stale: {} was restarted since the drop was asked", name)));
  }
  Ok(())
}

pub(crate) fn drop_key_matches(name: &str, given: &str) -> bool {
  fs::read_to_string(drop_record_path(name)).is_ok_and(|record| record.lines().next() == Some(given))
}

pub(crate) fn retire_drop_key(name: &str) {
  let _ = fs::remove_file(drop_record_path(name));
  request::retire_slot(name, "drop");
}

fn publish_binding_key(name: &str, slot: &str, asking: Asking, record_path: &str, binding: &str) -> anyhow::Result<()> {
  let id = request::file_request(name, slot, asking)?;
  store::write_file(record_path, &format!("{}\n{}\n", hash_key(&id), binding))
}

pub(crate) fn begin_binding(name: &str, saga: &Saga, state: &State) -> String {
  pin::hash_fields(&[String::from("begin"), String::from(name), state.run.to_string(), state.saga.clone(), pin::saga_hash(saga, state)])
}

pub(crate) fn refresh_begin_request(name: &str, saga: &Saga, state: &State) -> anyhow::Result<()> {
  let asking = Asking {
    kind: "begin",
    title: format!("{}: begin", name),
    detail: format!("begins {}", state.saga),
    binding: &begin_binding(name, saga, state),
  };
  request::file_once(name, "begin", asking)
}

pub(crate) fn refuse_stale_begin(name: &str, given: &str, binding: &str) -> Result<(), Failure> {
  if given == binding {
    return Ok(());
  }
  Err(stale::stale(Stale::Replaced, format!("{} changed since Begin was shown: press Begin again", name)))
}

pub(crate) fn retire_begin_request(name: &str) {
  request::retire_slot(name, "begin");
}

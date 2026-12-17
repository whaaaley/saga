use crate::Outcome;
use crate::Pressed;
use crate::commands::accept;
use crate::format::include;
use crate::format::saga::Saga;
use crate::gates::outcome::{Answer, Unlocked};
use crate::gates::{check, outcome, review};
use crate::output::print;
use crate::progression::{holding, progress};
use crate::state::agents::Log;
use crate::state::types::{Attempt, Gate, Held, STATES, State};
use crate::state::{runners, store};
use crate::trust::request::{Asking, NO_REQUEST_FOLDER};
use crate::trust::sign::Sealed;
use crate::trust::stale::{self, Failure, Stale};
use crate::trust::{pin, request, sign};
use anyhow::Context;
use std::fs;

pub(crate) const NO_KEY_FOLDER: &str = NO_REQUEST_FOLDER;

// Holds the active step as progression decides, filing its sign-off request before the state that names it is written;
// the flag says whether the key reached the user's folder.
pub(crate) fn hold(name: &str, saga: &Saga, state: State, reason: String) -> (State, bool) {
  let before = state.held.len();
  publish_new_holds(name, saga, holding::set_aside(saga, state, reason), before)
}

// Holds every user step progression reaches, filing each one's sign-off request.
pub(crate) fn hold_user_gates(name: &str, saga: &Saga, state: State) -> (State, Vec<(usize, String)>, bool) {
  let before = state.held.len();
  let (state, held_steps) = holding::set_aside_user_steps(saga, state);
  let (state, published) = publish_new_holds(name, saga, state, before);
  (state, held_steps, published)
}

// Files a request for each hold progression appended after the first `before`, which it leaves with no key.
pub(crate) fn publish_new_holds(name: &str, saga: &Saga, state: State, before: usize) -> (State, bool) {
  let mut state = state;
  let mut published = true;
  for held in state.held.iter_mut().skip(before) {
    published &= publish_key(name, saga, held);
  }
  (state, published)
}

pub(crate) fn held_events(held_steps: &[(usize, String)]) -> Vec<String> {
  held_steps.iter().map(|(number, goal)| format!("Step {} held: {}", number, goal)).collect()
}

// Prints a `held step <n>: by user` line for each user gate a command held.
pub(crate) fn report_holds(held_steps: &[(usize, String)]) {
  for (number, _) in held_steps {
    println!("held step {}: by user", number);
  }
}

// The outcome with a `held step <n>: by user` line for each user gate it held, so the command that reached them says so.
pub(crate) fn with_held_lines(outcome: String, held_steps: &[(usize, String)]) -> String {
  let mut lines = vec![outcome];
  lines.extend(held_steps.iter().map(|(number, _)| format!("held step {}: by user", number)));
  lines.join("\n")
}

// The one unlock function every gate goes through, under the lock its caller holds: it finds the pending attempt or
// held chapter whose key hashes to the id's, applies its gate's outcome and leaves a receipt in one state write, or
// replays the receipt an earlier unlock with that key left.
pub(crate) fn unlock_key(guard: &fs::File, id: &str, answer: Answer) -> Result<Unlocked, Failure> {
  unlock_hashed(guard, &hash_key(id), answer)
}

// Presents a key by its hash, as a decision the ledger records holds it, never the key itself.
pub(crate) fn unlock_hashed(_guard: &fs::File, hash: &str, answer: Answer) -> Result<Unlocked, Failure> {
  let hash = String::from(hash);
  for name in store::started()? {
    let Ok(stored) = store::read_state(&name) else { continue };
    let balloted = progress::all_attempts(&stored).into_iter().find(|attempt| attempt.ballots.iter().any(|ballot| ballot.hash == hash));
    if let Some(attempt) = balloted {
      return record_ballot(&name, stored, &attempt.hash, &hash, &answer);
    }
    if let Some(attempt) = progress::all_attempts(&stored).into_iter().find(|attempt| attempt.hash == hash) {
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

// Records one listed reviewer's answer on its ballot, refusing a second answer, so a reviewer never changes its vote.
fn record_ballot(name: &str, stored: State, attempt: &str, hash: &str, answer: &Answer) -> Result<Unlocked, Failure> {
  let encoded = review::encode_answer(answer);
  let mut answered = false;
  let vote = |found: &mut Attempt| {
    for ballot in found.ballots.iter_mut().filter(|ballot| ballot.hash == hash) {
      answered = ballot.answer.is_some();
      ballot.answer.get_or_insert(encoded.clone());
    }
  };
  let Some(voted) = progress::with_attempt(stored, attempt, vote) else {
    return Err(stale::stale(Stale::Replaced, String::from("no gate waits on that key")));
  };
  if answered {
    return Err(stale::stale(Stale::Replaced, String::from("that reviewer already answered")));
  }
  store::write_state(name, &voted)?;
  Ok(Unlocked::Recorded)
}

// `saga unlock` as the reviewer runs it: a held step's key is the user's, answered only through the window's request.
pub(crate) fn unlock(id: &str, answer: Answer) -> Outcome {
  let hash = hash_key(id);
  for name in store::started()? {
    if store::read_state(&name).is_ok_and(|stored| stored.held.iter().any(|held| !held.key.is_empty() && held.key == hash)) {
      return Err(anyhow::Error::msg("a held step takes the window's Accept"));
    }
  }
  unlock_held(&hash, answer).map_err(String::from).map_err(anyhow::Error::msg)
}

// Presents a key's hash under the lock and prints what it led to, for a reviewer's key or the window's press on a hold.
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

// The slot a held chapter's sign-off request files under, named for its entry and its place in it.
pub(crate) fn held_slot(held: &Held) -> String {
  format!("held:{}:{}", held.id, held.inner)
}

// Files a fresh sign-off request for a held chapter and only then stores its key's hash in the record, so the state
// never names a key no file carries.
pub(crate) fn publish_key(name: &str, saga: &Saga, held: &mut Held) -> bool {
  let asking = Asking {
    kind: "sign-off",
    title: held_title(name, saga, held),
    detail: held.reason.clone(),
    binding: &held.work.clone(),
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

// The window finds a held step's request by the number its title names, so the title follows the step's current number.
fn held_title(name: &str, saga: &Saga, held: &Held) -> String {
  let index = progress::held_index(saga, held);
  format!("{}: step {}. {}", name, index + 1, saga.chapter.get(index).map(|chapter| chapter.goal.clone()).unwrap_or_default())
}

fn titled(name: &str, saga: &Saga, held: &Held) -> bool {
  let title = held_title(name, saga, held);
  request::filed_requests().iter().any(|(_, file)| file.saga == name && file.slot == held_slot(held) && file.title == title)
}

pub(crate) fn key_matches(name: &str, held: &Held) -> bool {
  !held.key.is_empty() && request::slot_key(name, &held_slot(held)).is_some_and(|(_, key)| hash_key(&key) == held.key)
}

// Removes every key file of a saga, as when its run ends.
pub(crate) fn retire_keys(name: &str) {
  retire_held_slots(name, &[]);
}

// Removes each held chapter's key file of a saga whose slot `kept` does not name.
fn retire_held_slots(name: &str, kept: &[String]) {
  for (id, file) in request::filed_requests() {
    if file.saga == name && file.slot.starts_with("held:") && !kept.contains(&file.slot) {
      let _ = request::remove_request(&id);
    }
  }
}

// Reissues each held chapter's key whose file is missing, unreadable or mismatched, and removes key files no held
// chapter names, so the user can always open a hold and no passed one keeps a key.
pub(crate) fn repair_keys(name: &str, stored: State) -> anyhow::Result<()> {
  let retrying: Vec<(String, usize)> = stored.detached.iter().filter(|attempt| attempt.gate == Gate::Retry).map(|attempt| (attempt.entry.clone(), attempt.inner)).collect();
  if request::key_folder().is_none() {
    let unpublished = stored.held.iter().any(|held| held.key.is_empty() && !retrying.contains(&(held.id.clone(), held.inner)));
    return if unpublished { Err(anyhow::Error::msg(NO_KEY_FOLDER)) } else { Ok(()) };
  }
  // Without a readable saga no key file can be named, and the command reading it refuses on its own.
  let Ok(saga) = include::read_saga(&stored.saga) else { return Ok(()) };
  let mut held = stored.held.clone();
  let mut changed = false;
  let mut failed = false;
  for record in held.iter_mut() {
    if retrying.contains(&(record.id.clone(), record.inner)) || (key_matches(name, record) && titled(name, &saga, record)) {
      continue;
    }
    if record.work.is_empty()
      && let Some(entry) = saga.entries.iter().position(|found| found.id == record.id)
    {
      record.work = pin::fingerprint(&saga, entry, record.inner + 1);
    }
    changed = true;
    failed |= !publish_key(name, &saga, record);
  }
  retire_held_slots(name, &held.iter().map(held_slot).collect::<Vec<_>>());
  request::remove_orphan_keys();
  if changed {
    store::write_state(name, &State { held, ..stored })?;
  }
  if failed { Err(anyhow::Error::msg(NO_KEY_FOLDER)) } else { Ok(()) }
}

// A fresh one-time id: 128 random bits from the kernel, as hex.
pub(crate) fn fresh_id() -> anyhow::Result<String> {
  random_hex::<16>()
}

// `N` random bytes from /dev/urandom as hex digits.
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

// What an Accept would approve for one saga: nothing, a change to its work or tools config bound to its run and the
// fingerprints it would record, or a state that fails its seal, bound to that state's exact bytes.
pub(crate) enum Proposal {
  Clean,
  Changed { binding: String },
  Broken { binding: String },
}

fn accept_record_path(name: &str) -> String {
  format!("{}/{}.accept", STATES, name)
}

// The binding of a broken state: its exact bytes, so a key shown for one broken file opens no other.
pub(crate) fn broken_binding(name: &str) -> anyhow::Result<String> {
  use sha2::Digest;
  let bytes = store::state_bytes(name)?;
  let mut hasher = sha2::Sha256::new();
  hasher.update(pin::hash_fields(&[String::from("recover"), String::from(name)]).as_bytes());
  hasher.update(&bytes);
  Ok(hasher.finalize().iter().map(|byte| format!("{:02x}", byte)).collect())
}

// Writes a fresh accept key for `binding` to the user's unlock folder, and its hash and binding, sealed, beside the
// state, replacing any earlier key, so only the change the window shows can be accepted.
// The record keeps the tools config's fingerprint after the binding, so a stale press can say what moved on, and
// what moved on since the request it replaces, so a press of that one says why it no longer opens.
pub(crate) fn publish_accept_key(name: &str, binding: &str) -> anyhow::Result<()> {
  // One edit of the tools config files one request, the first moved saga's by name, whose Accept records it in all.
  let peers = accept::config_target(name).map(|now| accept::config_peers(name, &now)).unwrap_or_default();
  if peers.iter().any(|peer| peer.as_str() < name) {
    retire_accept_key(name);
    return Ok(());
  }
  // A request already standing for this change keeps its key, so a window's open dialog stays on it.
  if accept_record(name).is_some_and(|(stored, _)| stored == binding) {
    return Ok(());
  }
  let asking = Asking {
    kind: "accept",
    title: format!("{}: accept changes", name),
    detail: String::from("work already done changed outside saga"),
    binding,
  };
  let config = review::config_fingerprint();
  let moved = accept_record(name).map(|(_, old_config)| if old_config == config { "the saga files" } else { "tools.config.json" });
  let bound = format!("{}\n{}\n{}", binding, config, moved.unwrap_or_default());
  publish_binding_key(name, "accept", asking, &accept_record_path(name), Sealed::Accept, &bound)
}

fn drop_record_path(name: &str) -> String {
  format!("{}/{}.drop", STATES, name)
}

// Writes a fresh drop key for `binding`, of the whole saga or of one chapter, replacing any earlier request, so only
// the drop the window shows runs; a chapter is recorded by its first entry's id, so a reorder never retargets it.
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
  publish_binding_key(name, "drop", asking, &drop_record_path(name), Sealed::Drop, &bound)
}

// Line `line` of the sealed record of the drop request waiting on the user.
fn pending_drop_line(name: &str, line: usize) -> Option<String> {
  let body = sign::unseal(Sealed::Drop, name, &fs::read(drop_record_path(name)).ok()?).ok()?;
  body.lines().nth(line).map(String::from)
}

fn restore_record_path(name: &str) -> String {
  format!("{}/{}.restore", STATES, name)
}

// Writes a fresh restore key for `binding`, replacing any earlier restore request of the saga.
pub(crate) fn publish_restore_key(name: &str, binding: &str, run: &str, folder: &str) -> anyhow::Result<()> {
  let asking = Asking {
    kind: "restore",
    title: format!("restore {} run {}", name, run),
    detail: String::from("bring back the kept run with its passed steps"),
    binding,
  };
  publish_binding_key(name, "restore", asking, &restore_record_path(name), Sealed::Drop, &format!("{}\n{}\n{}", binding, run, folder))
}

// The run and kept folder a waiting restore request names.
pub(crate) fn pending_restore(name: &str) -> Option<(String, String)> {
  let body = sign::unseal(Sealed::Drop, name, &fs::read(restore_record_path(name)).ok()?).ok()?;
  let mut lines = body.lines().skip(2);
  Some((lines.next()?.to_string(), lines.next()?.to_string()))
}

// Checks the restore key whose hash is `given` against the request and `binding`, so a replaced or moved-on request
// restores nothing.
pub(crate) fn take_restore_key(name: &str, given: &str, binding: &str) -> Result<(), Failure> {
  let opens_nothing = Failure::from(format!("that restore key is not {}'s current restore request: ask again", name));
  let Ok(bytes) = fs::read(restore_record_path(name)) else { return Err(opens_nothing) };
  let Ok(record) = sign::unseal(Sealed::Drop, name, &bytes) else { return Err(opens_nothing) };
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

// Moves a waiting chapter drop to the id a reshape stamped on its chapter's entry, so the request still names it.
pub(crate) fn restamp_drop_chapter(name: &str, stamped: &[(String, String)]) -> anyhow::Result<()> {
  let Some(ids) = pending_drop_chapters(name) else { return Ok(()) };
  let stamp = |id: &String| stamped.iter().find(|(position, _)| position == id).map_or_else(|| id.clone(), |(_, stamp)| stamp.clone());
  let restamped: Vec<String> = ids.iter().map(stamp).collect();
  if restamped == ids {
    return Ok(());
  }
  let path = drop_record_path(name);
  let body = sign::unseal(Sealed::Drop, name, &fs::read(&path).with_context(|| format!("cannot read {}", path))?)?;
  let mut lines: Vec<String> = body.lines().map(String::from).collect();
  lines[4] = restamped.join(" ");
  store::write_file(&path, &sign::sealed(Sealed::Drop, name, &format!("{}\n", lines.join("\n")))?)
}

// The first entry id of each chapter a waiting drop request names, none for a drop of the whole saga.
pub(crate) fn pending_drop_chapters(name: &str) -> Option<Vec<String>> {
  pending_drop_line(name, 4).map(|line| line.split(' ').map(String::from).collect())
}

pub(crate) fn pending_drop_reason(name: &str) -> Option<String> {
  pending_drop_line(name, 2)
}

pub(crate) fn pending_drop_run(name: &str) -> Option<String> {
  pending_drop_line(name, 3)
}

// Checks the drop key `key` against the current request, and against `binding` when the drop is about to run, so a
// key from a replaced request, another saga or project, or work that moved on drops nothing.
pub(crate) fn take_drop_key(name: &str, given: &str, binding: Option<&str>) -> Result<(), Failure> {
  let opens_nothing = stale::stale(Stale::Replaced, format!("that drop key is not {}'s current drop request: ask again", name));
  let Ok(bytes) = fs::read(drop_record_path(name)) else { return Err(opens_nothing) };
  let Ok(record) = sign::unseal(Sealed::Drop, name, &bytes) else { return Err(opens_nothing) };
  let mut lines = record.lines();
  let (Some(hash), Some(bound)) = (lines.next(), lines.next()) else { return Err(opens_nothing) };
  if given != hash {
    return Err(opens_nothing);
  }
  if binding.is_some_and(|binding| binding != bound) {
    return Err(stale::stale(Stale::Replaced, format!("that drop key is stale: {}, its reason, work or tools config changed since the drop was asked", name)));
  }
  Ok(())
}

// Whether `given` is the hash of the drop request standing now, whatever it was bound to.
pub(crate) fn drop_key_matches(name: &str, given: &str) -> bool {
  let Ok(bytes) = fs::read(drop_record_path(name)) else { return false };
  sign::unseal(Sealed::Drop, name, &bytes).is_ok_and(|record| record.lines().next() == Some(given))
}

pub(crate) fn retire_drop_key(name: &str) {
  let _ = fs::remove_file(drop_record_path(name));
  request::retire_slot(name, "drop");
}

// Files a fresh request for one of a saga's binding slots and its key's hash and binding, signed, beside the state,
// replacing any earlier request, so only what the window shows can be decided.
fn publish_binding_key(name: &str, slot: &str, asking: Asking, record_path: &str, kind: Sealed, binding: &str) -> anyhow::Result<()> {
  let key = request::file_request(name, slot, asking)?;
  let record = format!("{}\n{}\n", hash_key(&key), binding);
  store::write_file(record_path, &sign::sealed(kind, name, &record)?)
}

// Checks the accept key whose hash is `given` against `binding`: refused when it opens nothing here, and refused as stale
// when the change moved on since it was shown, writing a fresh key for the change as it now stands; the caller retires
// the key once the change is recorded, so a press cut off between the two still finds it.
pub(crate) fn take_accept_key(name: &str, given: &str, binding: &str) -> Result<(), Failure> {
  let opens_nothing = stale::stale(Stale::Replaced, String::from("that accept key opens nothing here: accept in the window"));
  let Ok(bytes) = fs::read(accept_record_path(name)) else { return Err(opens_nothing) };
  let Ok(record) = sign::unseal(Sealed::Accept, name, &bytes) else { return Err(opens_nothing) };
  let mut lines = record.lines();
  let (Some(hash), Some(bound)) = (lines.next(), lines.next()) else { return Err(opens_nothing) };
  let config = lines.next();
  let replaced = lines.next().filter(|moved| !moved.is_empty());
  if given != hash {
    return match replaced {
      Some(moved) => Err(stale::stale(Stale::Shown, format!("accept request is stale: {} changed again", moved))),
      None => Err(opens_nothing),
    };
  }
  if bound != binding {
    let moved = if config == Some(review::config_fingerprint().as_str()) { "the saga files" } else { "tools.config.json" };
    publish_accept_key(name, binding)?;
    return Err(stale::stale(Stale::Shown, format!("accept request is stale: {} changed again", moved)));
  }
  Ok(())
}

// The binding the standing accept request was filed for, none when no readable record stands.
// The standing accept request's binding and the tools config fingerprint it was filed under.
fn accept_record(name: &str) -> Option<(String, String)> {
  let record = sign::unseal(Sealed::Accept, name, &fs::read(accept_record_path(name)).ok()?).ok()?;
  let mut lines = record.lines().skip(1);
  Some((String::from(lines.next()?), lines.next().unwrap_or_default().to_string()))
}

// Files the accept request for a change made outside saga as soon as any command meets it, replacing one filed for
// an earlier form of the change and removing one whose change was put back.
pub(crate) fn refresh_accept_request(name: &str) -> anyhow::Result<()> {
  match accept::proposal(name)?.0 {
    // A request can outlive its record, as when another saga build removed the record, so a clean saga retires both.
    Proposal::Clean => {
      retire_accept_key(name);
      Ok(())
    }
    Proposal::Changed { binding } | Proposal::Broken { binding } => publish_accept_key(name, &binding),
  }
}

pub(crate) fn retire_accept_key(name: &str) {
  let _ = fs::remove_file(accept_record_path(name));
  request::retire_slot(name, "accept");
}

fn begin_record_path(name: &str) -> String {
  format!("{}/{}.begin", STATES, name)
}

// What Begin approves for a waiting run: the project, run and saga path, the whole saga as its file stands and the tools
// config, so a key shown for one version of the plan begins no other.
pub(crate) fn begin_binding(name: &str, saga: &Saga, state: &State, config: &str) -> String {
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  let mut fields = vec![String::from("begin"), project, String::from(name), state.run.to_string(), state.saga.clone(), String::from(config)];
  fields.extend(saga.entries.iter().enumerate().map(|(entry, found)| format!("{} {}", found.id, pin::fingerprint(saga, entry, found.count))));
  pin::hash_fields(&fields)
}

// The published begin key's hash and binding, then the hashes of the keys it replaced, or none when no key stands.
fn begin_bound(name: &str) -> Option<(String, String, Vec<String>)> {
  let record = sign::unseal(Sealed::Begin, name, &fs::read(begin_record_path(name)).ok()?).ok()?;
  let mut lines = record.lines();
  let (hash, bound) = (lines.next()?.to_string(), lines.next()?.to_string());
  Some((hash, bound, lines.map(String::from).collect()))
}

// Publishes a begin key for the run as it now stands, unless the standing key already names it, remembering the
// replaced key so a press of it is told the plan changed rather than that the key is foreign.
pub(crate) fn refresh_begin_key(name: &str, saga: &Saga, state: &State) -> anyhow::Result<()> {
  let binding = begin_binding(name, saga, state, &review::config_fingerprint());
  let found = begin_bound(name);
  let published = |hash: &str| request::slot_key(name, "begin").is_some_and(|(_, key)| hash_key(&key) == hash);
  let current = found.as_ref().is_some_and(|(hash, bound, _)| *bound == binding && published(hash));
  if current {
    return Ok(());
  }
  let stale = found.map(|(hash, _, mut stale)| {
    stale.push(hash);
    stale
  });
  let bound = [binding.clone()].into_iter().chain(stale.unwrap_or_default()).collect::<Vec<_>>().join("\n");
  let asking = Asking {
    kind: "begin",
    title: format!("{}: begin", name),
    detail: format!("begins {}", state.saga),
    binding: &binding,
  };
  publish_binding_key(name, "begin", asking, &begin_record_path(name), Sealed::Begin, &bound)
}

// Spends the begin key `key` for the run as it now stands, refusing a key that opens nothing and one shown before the
// saga or tools config changed, which gets a fresh key for the plan as it now stands.
// Checks the begin key whose hash is `given` against `binding`; the caller retires it once the run is begun.
pub(crate) fn take_begin_key(name: &str, given: &str, binding: &str) -> Result<(), Failure> {
  let opens_nothing = stale::stale(Stale::Replaced, format!("that begin key is not {}'s", name));
  let changed = stale::stale(Stale::Replaced, format!("{} changed since Begin was shown: press Begin again", name));
  let Some((hash, bound, stale)) = begin_bound(name) else { return Err(opens_nothing) };
  let given = String::from(given);
  if stale.contains(&given) {
    return Err(changed);
  }
  if given != hash {
    return Err(opens_nothing);
  }
  if bound != binding {
    return Err(changed);
  }
  Ok(())
}

pub(crate) fn retire_begin_key(name: &str) {
  let _ = fs::remove_file(begin_record_path(name));
  request::retire_slot(name, "begin");
}

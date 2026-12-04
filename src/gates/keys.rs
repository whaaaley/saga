use crate::*;

pub(crate) const NO_KEY_FOLDER: &str = "no folder for unlock keys: set XDG_STATE_HOME";

// Sets the active chapter aside for the user under a fresh user key, published before the state that names it, so
// advance moves past it rather than looping on it; the flag says whether the key reached the user's folder.
pub(crate) fn hold(name: &str, saga: &Saga, state: State, reason: String) -> (State, bool) {
  let id = state.entry.clone().unwrap_or_default();
  let inner = state.inner.unwrap_or_default();
  let work = saga.entries.iter().position(|entry| entry.id == id).map(|entry| fingerprint(saga, entry, inner + 1)).unwrap_or_default();
  let mut held = Held { id, inner, reason, key: String::new(), work };
  let published = publish_key(name, saga, &mut held);
  let all = state.held.iter().cloned().chain(std::iter::once(held)).collect();
  (State { held: all, ..state }, published)
}

// The one unlock function every gate goes through, under the lock its caller holds: it finds the pending attempt or
// held chapter whose key hashes to the id's, applies its gate's outcome and leaves a receipt in one state write, or
// replays the receipt an earlier unlock with that key left.
pub(crate) fn unlock_key(_guard: &fs::File, id: &str, answer: Answer) -> Result<Unlocked, String> {
  let hash = hash_key(id);
  for name in started()? {
    let Ok(stored) = read_state(&name) else { continue };
    if let Some(attempt) = all_attempts(&stored).into_iter().find(|attempt| attempt.hash == hash) {
      let receipt = settle_attempt(&name, stored, attempt, answer)?;
      return Ok(Unlocked::Applied { name, receipt });
    }
    if stored.held.iter().any(|held| !held.key.is_empty() && held.key == hash) {
      return open_hold(&name, stored, hash, answer);
    }
    if let Some(receipt) = stored.receipts.iter().find(|receipt| receipt.hashes.contains(&hash)) {
      return Ok(Unlocked::Replayed { name, receipt: receipt.clone() });
    }
  }
  Err(String::from("no gate waits on that key"))
}

pub(crate) fn unlock(id: &str, answer: Answer) -> Outcome {
  let guard = lock()?;
  let (name, receipt) = match unlock_key(&guard, id, answer)? {
    Unlocked::Applied { name, receipt } | Unlocked::Replayed { name, receipt } => (name, receipt),
    Unlocked::Retry { name, id, launched, check } => {
      drop(guard);
      let answer = run_runner(launched, &check);
      let guard = lock()?;
      let Unlocked::Applied { receipt, .. } = unlock_key(&guard, &id, answer)? else {
        return Err(String::from("the retry's key opened no gate"));
      };
      acknowledge(&name, &receipt)?;
      (name, receipt)
    }
  };
  println!("{}", receipt.outcome);
  if let Ok((saga, state)) = load(&name) {
    print_after(&saga, &state, &name)?;
  }
  if receipt.keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(receipt.code)
}

// The user's unlock folder, or none when neither XDG_STATE_HOME nor HOME is set.
pub(crate) fn key_folder() -> Option<PathBuf> {
  registry_path().map(|registry| registry.with_file_name("unlock"))
}

// The folder holding this project's keys for one saga, under the user's unlock folder.
pub(crate) fn saga_key_folder(name: &str) -> Option<PathBuf> {
  let project = fs::canonicalize(".").ok()?;
  let relative = project.strip_prefix("/").unwrap_or(&project).to_path_buf();
  Some(key_folder()?.join(relative).join(name))
}

// A held chapter's key file, named for its entry and its number in the saga, the number the window shows it by.
pub(crate) fn key_file(name: &str, saga: &Saga, held: &Held) -> Option<PathBuf> {
  Some(saga_key_folder(name)?.join(format!("{}-{}", held.id, held_index(saga, held) + 1)))
}

// Writes a fresh user key for a held chapter to a private file, synced and renamed over the old one, and only then
// stores its hash in the record, so the state never names a key no file carries.
pub(crate) fn publish_key(name: &str, saga: &Saga, held: &mut Held) -> bool {
  use std::io::Write;
  use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
  let write = || -> Option<String> {
    let path = key_file(name, saga, held)?;
    let folder = path.parent()?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(folder).ok()?;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).ok()?;
    let id = fresh_id().ok()?;
    let temporary = folder.join(format!(".{}.{}.tmp", held.id, std::process::id()));
    // A file left at the temporary path keeps its own mode, so it goes first and the key lands in a new private file.
    let _ = fs::remove_file(&temporary);
    let mut file = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&temporary).ok()?;
    file.write_all(id.as_bytes()).ok()?;
    file.sync_all().ok()?;
    fs::rename(&temporary, &path).ok()?;
    Some(hash_key(&id))
  };
  match write() {
    Some(hash) => {
      held.key = hash;
      true
    }
    None => {
      held.key = String::new();
      false
    }
  }
}

pub(crate) fn key_matches(name: &str, saga: &Saga, held: &Held) -> bool {
  let Some(path) = key_file(name, saga, held) else { return false };
  !held.key.is_empty() && fs::read_to_string(path).is_ok_and(|id| hash_key(id.trim()) == held.key)
}

// Removes every key file of a saga, as when its run ends.
pub(crate) fn retire_keys(name: &str) {
  if let Some(folder) = saga_key_folder(name) {
    let _ = fs::remove_dir_all(folder);
  }
}

// Reissues each held chapter's key whose file is missing, unreadable or mismatched, and removes key files no held
// chapter names, so the user can always open a hold and no passed one keeps a key.
pub(crate) fn repair_keys(name: &str, stored: State) -> Result<(), String> {
  let retrying: Vec<(String, usize)> = stored.detached.iter().filter(|attempt| attempt.gate == Gate::Retry).map(|attempt| (attempt.entry.clone(), attempt.inner)).collect();
  if key_folder().is_none() {
    let unpublished = stored.held.iter().any(|held| held.key.is_empty() && !retrying.contains(&(held.id.clone(), held.inner)));
    return if unpublished { Err(String::from(NO_KEY_FOLDER)) } else { Ok(()) };
  }
  // Without a readable saga no key file can be named, and the command reading it refuses on its own.
  let Ok(saga) = read_saga(&stored.saga) else { return Ok(()) };
  let mut held = stored.held.clone();
  let mut changed = false;
  let mut failed = false;
  for record in held.iter_mut() {
    if retrying.contains(&(record.id.clone(), record.inner)) || key_matches(name, &saga, record) {
      continue;
    }
    if record.work.is_empty()
      && let Some(entry) = saga.entries.iter().position(|found| found.id == record.id)
    {
      record.work = fingerprint(&saga, entry, record.inner + 1);
    }
    changed = true;
    failed |= !publish_key(name, &saga, record);
  }
  let wanted: Vec<PathBuf> = held.iter().filter_map(|record| key_file(name, &saga, record)).collect();
  if let Some(folder) = saga_key_folder(name)
    && let Ok(entries) = fs::read_dir(folder)
  {
    for entry in entries.flatten() {
      if !wanted.contains(&entry.path()) {
        let _ = fs::remove_file(entry.path());
      }
    }
  }
  if changed {
    write_state(name, &State { held, ..stored })?;
  }
  if failed { Err(String::from(NO_KEY_FOLDER)) } else { Ok(()) }
}

// A fresh one-time id: 128 random bits from the kernel, as hex.
pub(crate) fn fresh_id() -> Result<String, String> {
  use std::io::Read;
  let mut bytes = [0u8; 16];
  let mut random = fs::File::open("/dev/urandom").map_err(|error| format!("cannot read /dev/urandom: {}", error))?;
  random.read_exact(&mut bytes).map_err(|error| format!("cannot read /dev/urandom: {}", error))?;
  Ok(bytes.iter().map(|byte| format!("{:02x}", byte)).collect())
}

pub(crate) fn hash_key(id: &str) -> String {
  use sha2::Digest;
  sha2::Sha256::digest(id.as_bytes()).iter().map(|byte| format!("{:02x}", byte)).collect()
}

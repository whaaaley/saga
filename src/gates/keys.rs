use crate::*;

pub(crate) const NO_KEY_FOLDER: &str = "no folder for unlock keys: set XDG_STATE_HOME";

// Sets the active chapter aside for the user under a fresh user key, published before the state that names it, so
// advance moves past it rather than looping on it; the flag says whether the key reached the user's folder.
pub(crate) fn hold(name: &str, saga: &Saga, state: State, reason: String) -> (State, bool) {
  let id = state.entry.clone().unwrap_or_default();
  let inner = state.inner.unwrap_or_default();
  let work = saga.entries.iter().position(|entry| entry.id == id).map(|entry| fingerprint(saga, entry, inner + 1)).unwrap_or_default();
  let mut held = Held {
    id,
    inner,
    reason,
    key: String::new(),
    work,
    failed: 0,
  };
  let published = publish_key(name, saga, &mut held);
  let all = state.held.iter().cloned().chain(std::iter::once(held)).collect();
  (State { held: all, ..state }, published)
}

// Holds every user gate the state has made active, in the same write, so its Accept and Reject show the moment it is
// reached and the agent only shows the user the work; it returns each held step's number and goal, and whether every
// key was published.
pub(crate) fn hold_user_gates(name: &str, saga: &Saga, state: State) -> (State, Vec<(usize, String)>, bool) {
  let mut state = state;
  let mut held_steps = Vec::new();
  let mut published = true;
  while !state.complete && state.fixing.is_none() && state.entry.is_some() && saga.chapter.get(state.at).is_some_and(|chapter| chapter.by_user) {
    held_steps.push((state.at + 1, saga.chapter[state.at].goal.clone()));
    let (held, keyed) = hold(name, saga, record_rounds(keep_findings(state)), String::from("by user"));
    published &= keyed;
    let entry = saga.entries.iter().position(|found| Some(&found.id) == held.entry.as_ref()).unwrap_or_default();
    let inner = held.inner.unwrap_or_default();
    state = if inner + 1 < saga.entries[entry].count {
      let cleared = State {
        failures: 0,
        rejected: 0,
        fixing: None,
        findings: Vec::new(),
        ..held
      };
      pause(saga, cleared, fresh_active(saga, entry, inner + 1))
    } else {
      step(saga, held)
    };
  }
  // A step opened beside a running review is held the same way, its entry's next step or the next met entry opening
  // in its place.
  let by_user = |other: &Active| other.fixing.is_none() && index_of(saga, &other.entry, other.inner).is_some_and(|index| saga.chapter[index].by_user);
  let waiting = |state: &State| state.others.iter().position(by_user);
  while let Some(place) = waiting(&state) {
    let other = state.others.remove(place);
    let index = index_of(saga, &other.entry, other.inner).unwrap_or_default();
    held_steps.push((index + 1, saga.chapter[index].goal.clone()));
    let mut held = Held {
      id: other.entry.clone(),
      inner: other.inner,
      reason: String::from("by user"),
      key: String::new(),
      work: other.worked.clone(),
      failed: 0,
    };
    published &= publish_key(name, saga, &mut held);
    state.held.push(held);
    let entry = saga.entries.iter().position(|found| found.id == other.entry).unwrap_or_default();
    if other.inner + 1 < saga.entries[entry].count {
      state.paused.push(fresh_active(saga, entry, other.inner + 1));
      state = open_beside(saga, state);
    } else {
      // A held entry counts as worked past, as `step` records it, so the next opening never picks it again.
      state.passed.push(passed_entry(saga, entry));
      state = open_beside(saga, state);
    }
  }
  (state, held_steps, published)
}

pub(crate) fn held_events(held_steps: &[(usize, String)]) -> Vec<String> {
  held_steps.iter().map(|(number, goal)| format!("Step {} held: {}", number, goal)).collect()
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
      let pid = match &launched {
        Launched::Command { child } => Some(child.id()),
        Launched::File => None,
      };
      let answer = run_runner(launched, &check);
      let guard = lock()?;
      if let Some(pid) = pid {
        forget_runner(&guard, &name, pid);
      }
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
      if !wanted.contains(&entry.path()) && Some(entry.path()) != accept_key_file(name) && Some(entry.path()) != drop_key_file(name) && Some(entry.path()) != begin_key_file(name) {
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

// What an Accept would approve for one saga: nothing, a change to its work or tools config bound to its run and the
// fingerprints it would record, or a state that fails its seal, bound to that state's exact bytes.
pub(crate) enum Proposal {
  Clean,
  Changed { binding: String },
  Broken { binding: String },
}

pub(crate) const ACCEPT_TAKES_KEY: &str = "accepting a change takes the window's Accept";

fn accept_record_path(name: &str) -> String {
  format!("{}/{}.accept", STATES, name)
}

fn accept_key_file(name: &str) -> Option<PathBuf> {
  Some(saga_key_folder(name)?.join("accept"))
}

// The binding of a broken state: its exact bytes, so a key shown for one broken file opens no other.
pub(crate) fn broken_binding(name: &str) -> Result<String, String> {
  use sha2::Digest;
  let bytes = state_bytes(name)?;
  let mut hasher = sha2::Sha256::new();
  hasher.update(hash_fields(&[String::from("recover"), String::from(name)]).as_bytes());
  hasher.update(&bytes);
  Ok(hasher.finalize().iter().map(|byte| format!("{:02x}", byte)).collect())
}

// Writes a fresh accept key for `binding` to the user's unlock folder, and its hash and binding, sealed, beside the
// state, replacing any earlier key, so only the change the window shows can be accepted.
pub(crate) fn publish_accept_key(name: &str, binding: &str) -> Result<(), String> {
  publish_binding_key(name, accept_key_file(name), &accept_record_path(name), Sealed::Accept, binding)
}

fn drop_record_path(name: &str) -> String {
  format!("{}/{}.drop", STATES, name)
}

pub(crate) fn drop_key_file(name: &str) -> Option<PathBuf> {
  Some(saga_key_folder(name)?.join("drop"))
}

// Writes a fresh drop key for `binding`, replacing any earlier request, so only the drop the window shows runs.
pub(crate) fn publish_drop_key(name: &str, binding: &str, reason: &str, run: &str) -> Result<(), String> {
  let bound = format!("{}\n{}\n{}", binding, reason, run);
  publish_binding_key(name, drop_key_file(name), &drop_record_path(name), Sealed::Drop, &bound)
}

pub(crate) fn publish_chapter_drop_key(name: &str, binding: &str, reason: &str, run: &str, chapter: usize) -> Result<(), String> {
  let bound = format!("{}\n{}\n{}\n{}", binding, reason, run, chapter);
  publish_binding_key(name, drop_key_file(name), &drop_record_path(name), Sealed::Drop, &bound)
}

// The chapter a waiting drop request names, none for a drop of the whole saga.
pub(crate) fn pending_drop_chapter(name: &str) -> Option<String> {
  let body = unseal(Sealed::Drop, name, &fs::read(drop_record_path(name)).ok()?).ok()?;
  body.lines().nth(4).map(String::from)
}

// The reason of the drop request waiting on the user, read from its sealed record.
pub(crate) fn pending_drop_reason(name: &str) -> Option<String> {
  let body = unseal(Sealed::Drop, name, &fs::read(drop_record_path(name)).ok()?).ok()?;
  body.lines().nth(2).map(String::from)
}

// The run the waiting drop request was asked for.
pub(crate) fn pending_drop_run(name: &str) -> Option<String> {
  let body = unseal(Sealed::Drop, name, &fs::read(drop_record_path(name)).ok()?).ok()?;
  body.lines().nth(3).map(String::from)
}

// Checks the drop key `key` against the current request, and against `binding` when the drop is about to run, so a
// key from a replaced request, another saga or project, or work that moved on drops nothing.
pub(crate) fn take_drop_key(name: &str, key: &str, binding: Option<&str>) -> Result<(), String> {
  let opens_nothing = format!("that drop key is not {}'s current drop request: ask again", name);
  let Ok(bytes) = fs::read(drop_record_path(name)) else { return Err(opens_nothing) };
  let Ok(record) = unseal(Sealed::Drop, name, &bytes) else { return Err(opens_nothing) };
  let mut lines = record.lines();
  let (Some(hash), Some(bound)) = (lines.next(), lines.next()) else { return Err(opens_nothing) };
  if hash_key(key.trim()) != hash {
    return Err(opens_nothing);
  }
  if binding.is_some_and(|binding| binding != bound) {
    return Err(format!("that drop key is stale: {}, its reason, work or tools config changed since the drop was asked", name));
  }
  Ok(())
}

pub(crate) fn retire_drop_key(name: &str) {
  let _ = fs::remove_file(drop_record_path(name));
  if let Some(path) = drop_key_file(name) {
    let _ = fs::remove_file(path);
  }
}

fn publish_binding_key(name: &str, file: Option<PathBuf>, record_path: &str, kind: Sealed, binding: &str) -> Result<(), String> {
  use std::io::Write;
  use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
  let path = file.ok_or(NO_KEY_FOLDER)?;
  let folder = path.parent().ok_or(NO_KEY_FOLDER)?;
  fs::DirBuilder::new().recursive(true).mode(0o700).create(folder).map_err(|_| String::from(NO_KEY_FOLDER))?;
  let id = fresh_id()?;
  let temporary = folder.join(format!(".key.{}.tmp", std::process::id()));
  let _ = fs::remove_file(&temporary);
  let mut file = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&temporary).map_err(|_| String::from(NO_KEY_FOLDER))?;
  file.write_all(id.as_bytes()).map_err(|error| error.to_string())?;
  file.sync_all().map_err(|error| error.to_string())?;
  let record = format!("{}\n{}\n", hash_key(&id), binding);
  write_file(record_path, &sealed(kind, name, &record)?)?;
  fs::rename(&temporary, &path).map_err(|error| format!("cannot write {}: {}", path.display(), error))
}

// Spends the accept key `key` for `binding`: refused when it opens nothing here, and refused as stale when the change
// moved on since it was shown, writing a fresh key for the change as it now stands.
pub(crate) fn take_accept_key(name: &str, key: &str, binding: &str) -> Result<(), String> {
  let opens_nothing = String::from("that accept key opens nothing here: accept in the window");
  let Ok(bytes) = fs::read(accept_record_path(name)) else { return Err(opens_nothing) };
  let Ok(record) = unseal(Sealed::Accept, name, &bytes) else { return Err(opens_nothing) };
  let mut lines = record.lines();
  let (Some(hash), Some(bound)) = (lines.next(), lines.next()) else { return Err(opens_nothing) };
  if hash_key(key.trim()) != hash {
    return Err(opens_nothing);
  }
  if bound != binding {
    publish_accept_key(name, binding)?;
    return Err(String::from("that accept key is stale: the change moved on since the window showed it; accept the new change"));
  }
  retire_accept_key(name);
  Ok(())
}

pub(crate) fn retire_accept_key(name: &str) {
  let _ = fs::remove_file(accept_record_path(name));
  if let Some(path) = accept_key_file(name) {
    let _ = fs::remove_file(path);
  }
}

fn begin_record_path(name: &str) -> String {
  format!("{}/{}.begin", STATES, name)
}

fn begin_key_file(name: &str) -> Option<PathBuf> {
  Some(saga_key_folder(name)?.join("begin"))
}

// What Begin approves for a waiting run: the project, run and saga path, the whole saga as its file stands and the tools
// config, so a key shown for one version of the plan begins no other.
pub(crate) fn begin_binding(name: &str, saga: &Saga, state: &State, config: &str) -> String {
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  let mut fields = vec![String::from("begin"), project, String::from(name), state.run.to_string(), state.saga.clone(), String::from(config)];
  fields.extend(saga.entries.iter().enumerate().map(|(entry, found)| format!("{} {}", found.id, fingerprint(saga, entry, found.count))));
  hash_fields(&fields)
}

// The published begin key's hash and binding, then the hashes of the keys it replaced, or none when no key stands.
fn begin_bound(name: &str) -> Option<(String, String, Vec<String>)> {
  let record = unseal(Sealed::Begin, name, &fs::read(begin_record_path(name)).ok()?).ok()?;
  let mut lines = record.lines();
  let (hash, bound) = (lines.next()?.to_string(), lines.next()?.to_string());
  Some((hash, bound, lines.map(String::from).collect()))
}

// Publishes a begin key for the run as it now stands, unless the standing key already names it, remembering the
// replaced key so a press of it is told the plan changed rather than that the key is foreign.
pub(crate) fn refresh_begin_key(name: &str, saga: &Saga, state: &State) -> Result<(), String> {
  let binding = begin_binding(name, saga, state, &config_fingerprint());
  let found = begin_bound(name);
  let published = |hash: &str| begin_key_file(name).and_then(|path| fs::read_to_string(path).ok()).is_some_and(|key| hash_key(key.trim()) == hash);
  let current = found.as_ref().is_some_and(|(hash, bound, _)| *bound == binding && published(hash));
  if current {
    return Ok(());
  }
  let stale = found.map(|(hash, _, mut stale)| {
    stale.push(hash);
    stale
  });
  let bound = [binding].into_iter().chain(stale.unwrap_or_default()).collect::<Vec<_>>().join("\n");
  publish_binding_key(name, begin_key_file(name), &begin_record_path(name), Sealed::Begin, &bound)
}

// Spends the begin key `key` for the run as it now stands, refusing a key that opens nothing and one shown before the
// saga or tools config changed, which gets a fresh key for the plan as it now stands.
pub(crate) fn take_begin_key(name: &str, key: &str, binding: &str) -> Result<(), String> {
  let opens_nothing = format!("that begin key is not {}'s", name);
  let changed = format!("{} changed since Begin was shown: press Begin again", name);
  let Some((hash, bound, stale)) = begin_bound(name) else { return Err(opens_nothing) };
  let given = hash_key(key.trim());
  if stale.contains(&given) {
    return Err(changed);
  }
  if given != hash {
    return Err(opens_nothing);
  }
  if bound != binding {
    return Err(changed);
  }
  retire_begin_key(name);
  Ok(())
}

pub(crate) fn retire_begin_key(name: &str) {
  let _ = fs::remove_file(begin_record_path(name));
  if let Some(path) = begin_key_file(name) {
    let _ = fs::remove_file(path);
  }
}

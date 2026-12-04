use crate::*;

pub(crate) fn accept(chosen: Option<String>, yes: bool, run: Option<&str>) -> Outcome {
  let _lock = lock()?;
  let name = match chosen {
    Some(name) => {
      check_started(&name)?;
      name
    }
    None => match started()?.as_slice() {
      [only] => only.clone(),
      [] => return Err(String::from(NO_SAGA)),
      several => return Err(format!("several sagas are started: {}; name one with --saga", several.join(", "))),
    },
  };
  check_run(&name, run)?;
  let stored = read_state(&name)?;
  if yes {
    refuse_any(&stored)?;
  }
  let saga = read_saga(&stored.saga)?;
  if settle(&saga, stored.clone()).is_ok() {
    println!("nothing to accept");
    print_lines(hint_lines(ACCEPT_HINT, &[]));
    return Ok(0);
  }

  let mut changed = Vec::new();
  let mut passed = Vec::new();
  for record in &stored.passed {
    let Some(entry) = saga.entries.iter().position(|found| found.id == record.id) else {
      return Err(format!("{} no longer holds the passed entry {}; restore it", stored.saga, record.id));
    };
    let now = passed_entry(&saga, entry);
    if now.fingerprint != record.fingerprint {
      changed.push(entry);
    }
    passed.push(now);
  }
  let mut list = actives(&stored);
  for active in list.iter_mut() {
    let Some(entry) = saga.entries.iter().position(|found| found.id == active.entry) else {
      return Err(format!("{} no longer holds the active entry {}; restore it", stored.saga, active.entry));
    };
    if active.inner >= saga.entries[entry].count {
      return Err(format!("{} now ends the active entry {} before its active step", stored.saga, active.entry));
    }
    let now = fingerprint(&saga, entry, active.inner + 1);
    if active.worked != now {
      changed.push(entry);
    }
    active.worked = now;
  }
  let accepted = with_actives(State { passed, ..stored.clone() }, list);
  settle(&saga, accepted.clone())?;

  let word = if yes { "accepted" } else { "changed" };
  let mut keyless = false;
  if yes {
    // A held chapter whose own work changed gets a fresh key, so a press from an old window cannot pass the new work.
    let mut rekeyed = accepted;
    for held in rekeyed.held.iter_mut() {
      let Some(entry) = saga.entries.iter().position(|found| found.id == held.id) else { continue };
      let work = fingerprint(&saga, entry, held.inner + 1);
      if work != held.work {
        held.work = work;
        keyless |= !publish_key(&name, &saga, held);
      }
    }
    write_state(&name, &rekeyed)?;
  }
  for entry in changed {
    let first = saga.entries[entry].first;
    println!("{} {}. {}", word, first + 1, saga.chapter[first].goal);
  }
  print_lines(hint_lines(ACCEPT_HINT, &[]));
  if keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(if yes { 0 } else { 1 })
}

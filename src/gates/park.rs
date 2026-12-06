use crate::*;

fn park_record_path(name: &str) -> String {
  format!("{}/{}.park", STATES, name)
}

// What a park request is bound to: the run, the active step, its pin and the reason, so a press opens nothing once any
// of them moved on.
fn park_binding(saga: &Saga, state: &State, reason: &str) -> Option<String> {
  let id = state.entry.clone()?;
  let inner = state.inner?;
  let entry = saga.entries.iter().position(|found| found.id == id)?;
  let fields = [state.run.to_string(), id, inner.to_string(), fingerprint(saga, entry, inner + 1), String::from(reason)];
  Some(hash_fields(&fields))
}

fn active_step(name: &str, state: &State) -> Result<usize, String> {
  match (state.complete, &state.entry) {
    (false, Some(_)) => Ok(state.at + 1),
    _ => Err(format!("{} has no active step", name)),
  }
}

// Asks the user to park the active step while it waits on a long run, filing the saga's park request.
pub(crate) fn request_park(chosen: Option<String>, reason: &str) -> Outcome {
  let _lock = lock()?;
  let Some(name) = pick(chosen)? else { return Err(String::from("no saga is running; name one with --saga")) };
  if reason.chars().any(char::is_control) {
    return Err(String::from("a park reason is one line: it holds no newline or other control character"));
  }
  let (saga, state) = load(&name)?;
  let number = active_step(&name, &state)?;
  // Only a command or file check reruns on its own once the run finishes; a review or sign-off has nothing to wait on.
  if matches!(saga.chapter[state.at].check, Check::Verdict {}) {
    return Err(format!("step {} of {} is a review or sign-off, so it has no long run to park", number, name));
  }
  refuse_any(&state)?;
  let binding = park_binding(&saga, &state, reason).ok_or_else(|| format!("{} has no active step", name))?;
  let asking = Asking {
    kind: "park",
    title: format!("{}: park step {}", name, number),
    detail: String::from(reason),
    binding: &binding,
  };
  publish_record_key(&name, "park", asking, &park_record_path(&name), &format!("{}\n{}\n{}", binding, reason, number))?;
  println!("park of step {} of {} waits for the user", number, name);
  print_lines(hint_lines("keep working the active step until the user parks it with the window's Park or keeps it with Keep", &[]));
  Ok(3)
}

pub(crate) fn retire_park_key(name: &str) {
  let _ = fs::remove_file(park_record_path(name));
  retire_slot(name, "park");
}

// The user's press on a park request: Park holds the active step and sets the rest of its entry aside behind it, Keep
// leaves it active.
pub(crate) fn decide_park(name: &str, hash: &str, park: bool) -> Outcome {
  let _lock = lock()?;
  let opens_nothing = format!("that park key is not {}'s current park request: ask again", name);
  let Ok(bytes) = fs::read(park_record_path(name)) else { return Err(opens_nothing) };
  let Ok(record) = unseal(Sealed::Drop, name, &bytes) else { return Err(opens_nothing) };
  let mut lines = record.lines();
  let (Some(given), Some(bound), Some(reason)) = (lines.next(), lines.next(), lines.next()) else {
    return Err(opens_nothing);
  };
  if given != hash {
    return Err(opens_nothing);
  }
  let (saga, state) = load(name).map_err(|_| String::from("stale"))?;
  let number = active_step(name, &state).map_err(|_| String::from("stale"))?;
  if park_binding(&saga, &state, reason).as_deref() != Some(bound) {
    return Err(String::from("stale"));
  }
  if !park {
    retire_park_key(name);
    println!("kept step {} of {} active", number, name);
    return Ok(0);
  }
  refuse_any(&state)?;
  let entry = saga.entries.iter().position(|found| Some(&found.id) == state.entry.as_ref()).unwrap_or_default();
  let inner = state.inner.unwrap_or_default();
  let (mut held, published) = hold(name, &saga, record_rounds(keep_findings(state)), format!("parked: {}", reason));
  if let Some(newest) = held.held.last_mut() {
    newest.parked = true;
  }
  // The rest of a parked entry waits behind it, since the steps after a long run need its result.
  let parked = if inner + 1 < saga.entries[entry].count {
    // Work needing the entry only by file order goes on past it, as past any held entry.
    let mut set_aside = cleared(held);
    set_aside.parked.push(saga.entries[entry].id.clone());
    pause(&saga, set_aside, fresh_active(&saga, entry, inner + 1))
  } else {
    step(&saga, held)
  };
  let (parked, held_steps, reached) = hold_user_gates(name, &saga, parked);
  write_state(name, &parked)?;
  retire_park_key(name);
  println!("parked step {} of {}", number, name);
  report_holds(&held_steps);
  if !published || !reached {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(0)
}

// The key of the parked step `--step` names, so advance retries its own check as the user's Retry would: the hold
// stays until the check passes, and a pass takes up the rest of its entry. A step the user signs off is never retried.
pub(crate) fn parked_key(chosen: Option<String>, selector: Option<&str>) -> Result<Option<String>, String> {
  let Some(wanted) = selector.and_then(|number| number.parse::<usize>().ok()) else { return Ok(None) };
  let Some(name) = pick(chosen)? else { return Ok(None) };
  let (saga, state) = load(&name)?;
  let parked = |held: &&Held| {
    let index = index_of(&saga, &held.id, held.inner);
    let checked = index.is_some_and(|index| !matches!(saga.chapter[index].check, Check::Verdict {}));
    held.parked && checked && index.is_some_and(|index| index + 1 == wanted)
  };
  Ok(state.held.iter().find(parked).map(|held| held.key.clone()))
}

// The step and reason of a waiting park request, for the preview the window reads.
pub(crate) fn pending_park(name: &str) -> Option<(String, String)> {
  let body = unseal(Sealed::Drop, name, &fs::read(park_record_path(name)).ok()?).ok()?;
  let mut lines = body.lines().skip(2);
  let reason = lines.next()?.to_string();
  Some((lines.next()?.to_string(), reason))
}

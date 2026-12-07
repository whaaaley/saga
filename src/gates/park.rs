use crate::Outcome;
use crate::commands::shape;
use crate::format::saga::{Check, Saga};
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::{keys, outcome};
use crate::output::print;
use crate::progression::{holding, progress};
use crate::state::store;
use crate::state::types::{Held, STATES, State};
use crate::trust::request::Asking;
use crate::trust::sign::Sealed;
use crate::trust::{pin, request, sign};
use std::fs;

fn park_record_path(name: &str) -> String {
  format!("{}/{}.park", STATES, name)
}

// What a park request is bound to: the run, the active step, its pin and the reason, so a press opens nothing once any
// of them moved on.
fn park_binding(saga: &Saga, state: &State, reason: &str) -> Option<String> {
  let id = state.entry.clone()?;
  let inner = state.inner?;
  let entry = saga.entries.iter().position(|found| found.id == id)?;
  let fields = [state.run.to_string(), id, inner.to_string(), pin::fingerprint(saga, entry, inner + 1), String::from(reason)];
  Some(pin::hash_fields(&fields))
}

fn active_step(name: &str, state: &State) -> Result<usize, String> {
  match (state.complete, &state.entry) {
    (false, Some(_)) => Ok(state.at + 1),
    _ => Err(format!("{} has no active step", name)),
  }
}

// Asks the user to park the active step while it waits on a long run, filing the saga's park request.
pub(crate) fn request_park(chosen: Option<String>, reason: &str) -> Outcome {
  let _lock = store::lock()?;
  let Some(name) = shape::pick(chosen)? else { return Err(String::from("no saga is running; name one with --saga")) };
  if reason.chars().any(char::is_control) {
    return Err(String::from("a park reason is one line: it holds no newline or other control character"));
  }
  let (saga, state) = store::load(&name)?;
  let number = active_step(&name, &state)?;
  // Only a command or file check reruns on its own once the run finishes; a review or sign-off has nothing to wait on.
  if matches!(saga.chapter[state.at].check, Check::Verdict {}) {
    return Err(format!("step {} of {} is a review or sign-off, so it has no long run to park", number, name));
  }
  outcome::refuse_any(&state)?;
  let binding = park_binding(&saga, &state, reason).ok_or_else(|| format!("{} has no active step", name))?;
  let asking = Asking {
    kind: "park",
    title: format!("{}: park step {}", name, number),
    detail: String::from(reason),
    binding: &binding,
  };
  keys::publish_record_key(&name, "park", asking, &park_record_path(&name), &format!("{}\n{}\n{}", binding, reason, number))?;
  println!("park of step {} of {} waits for the user", number, name);
  print::print_lines(print::hint_lines("keep working the active step until the user parks it with the window's Park or keeps it with Keep", &[]));
  Ok(3)
}

pub(crate) fn retire_park_key(name: &str) {
  let _ = fs::remove_file(park_record_path(name));
  request::retire_slot(name, "park");
}

// The user's press on a park request: Park holds the active step and sets the rest of its entry aside behind it, Keep
// leaves it active.
pub(crate) fn decide_park(name: &str, hash: &str, park: bool) -> Outcome {
  let _lock = store::lock()?;
  let opens_nothing = format!("that park key is not {}'s current park request: ask again", name);
  let Ok(bytes) = fs::read(park_record_path(name)) else { return Err(opens_nothing) };
  let Ok(record) = sign::unseal(Sealed::Drop, name, &bytes) else { return Err(opens_nothing) };
  let mut lines = record.lines();
  let (Some(given), Some(bound), Some(reason)) = (lines.next(), lines.next(), lines.next()) else {
    return Err(opens_nothing);
  };
  if given != hash {
    return Err(opens_nothing);
  }
  let (saga, state) = store::load(name).map_err(|_| String::from("stale"))?;
  let number = active_step(name, &state).map_err(|_| String::from("stale"))?;
  if park_binding(&saga, &state, reason).as_deref() != Some(bound) {
    return Err(String::from("stale"));
  }
  if !park {
    retire_park_key(name);
    println!("kept step {} of {} active", number, name);
    return Ok(0);
  }
  outcome::refuse_any(&state)?;
  let entry = saga.entries.iter().position(|found| Some(&found.id) == state.entry.as_ref()).unwrap_or_default();
  let inner = state.inner.unwrap_or_default();
  let (mut held, published) = keys::hold(name, &saga, progress::record_rounds(progress::keep_findings(state)), format!("parked: {}", reason));
  if let Some(newest) = held.held.last_mut() {
    newest.parked = true;
  }
  let parked = holding::past_hold(&saga, held, entry, inner);
  let (parked, held_steps, reached) = keys::hold_user_gates(name, &saga, parked);
  store::write_state(name, &parked)?;
  retire_park_key(name);
  println!("parked step {} of {}", number, name);
  keys::report_holds(&held_steps);
  if !published || !reached {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(0)
}

// The key of the parked step `--step` names, so advance retries its own check as the user's Retry would: the hold
// stays until the check passes, and a pass takes up the rest of its entry. A step the user signs off is never retried.
pub(crate) fn parked_key(chosen: Option<String>, selector: Option<&str>) -> Result<Option<String>, String> {
  let Some(wanted) = selector.and_then(|number| number.parse::<usize>().ok()) else { return Ok(None) };
  let Some(name) = shape::pick(chosen)? else { return Ok(None) };
  let (saga, state) = store::load(&name)?;
  let parked = |held: &&Held| {
    let index = progress::index_of(&saga, &held.id, held.inner);
    let checked = index.is_some_and(|index| !matches!(saga.chapter[index].check, Check::Verdict {}));
    held.parked && checked && index.is_some_and(|index| index + 1 == wanted)
  };
  Ok(state.held.iter().find(parked).map(|held| held.key.clone()))
}

// The step and reason of a waiting park request, for the preview the window reads.
pub(crate) fn pending_park(name: &str) -> Option<(String, String)> {
  let body = sign::unseal(Sealed::Drop, name, &fs::read(park_record_path(name)).ok()?).ok()?;
  let mut lines = body.lines().skip(2);
  let reason = lines.next()?.to_string();
  Some((lines.next()?.to_string(), reason))
}

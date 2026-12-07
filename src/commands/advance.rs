use crate::Outcome;
use crate::commands::{current, shape};
use crate::format::saga::Check;
use crate::gates::build::Built;
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::outcome::{Answer, Target, Unlocked};
use crate::gates::{build, check, keys, outcome, park, process, review};
use crate::output::{print, warn};
use crate::progression::progress;
use crate::state::types::Gate;
use crate::state::{history, runners, store};
use crate::trust::pin;

pub(crate) fn advance(chosen: Option<String>, selector: Option<&str>) -> Outcome {
  if let Some(hash) = park::parked_key(chosen.clone(), selector)? {
    return keys::unlock_held(&hash, Answer::Approve);
  }
  advance_locked(store::lock()?, chosen, selector)
}

// Advance under a lock its caller already holds, so a caller that checked the step first acts on that same step.
pub(crate) fn advance_locked(guard: std::fs::File, chosen: Option<String>, selector: Option<&str>) -> Outcome {
  let Some(name) = shape::pick(chosen)? else {
    drop(guard);
    outcome::refuse_selector(selector)?;
    current::print_waiting()?;
    return Ok(0);
  };
  let (saga, loaded) = store::load(&name)?;
  outcome::refuse_waiting(&name, &loaded)?;
  let state = outcome::select(&saga, loaded, selector)?;
  if state.complete {
    print::print_saga(&saga, &state, &name)?;
    return Ok(0);
  }
  outcome::refuse_running(&state)?;
  review::refuse_changed_config(&state)?;

  let open = state.findings.iter().filter(|finding| !finding.closed()).count();
  if state.fixing.is_none() && open > 0 {
    println!("not yet: {} findings open", open);
    print::print_guide(&saga, &state, &name)?;
    return Ok(1);
  }

  let chapter = &saga.chapter[state.at];
  if state.fixing.is_none() && chapter.by_user {
    let (held, held_steps, published) = keys::hold_user_gates(&name, &saga, state);
    if !held_steps.is_empty() {
      history::record(&keys::held_events(&held_steps));
    }
    let written = store::write_state(&name, &held)?;
    keys::report_holds(&held_steps);
    print::print_saga(&saga, &written, &name)?;
    return if published { Ok(0) } else { Err(String::from(NO_KEY_FOLDER)) };
  }
  if state.fixing.is_none()
    && let Check::Verdict {} = chapter.check
  {
    println!("not yet: run saga review");
    print::print_guide(&saga, &state, &name)?;
    return Ok(1);
  }

  let working = match state.fixing {
    Some(index) => &chapter.steps[index],
    None => chapter,
  };
  let path = std::path::Path::new("tools.config.json");
  let builder = match working.check {
    Check::Build { .. } => Some(build::builder_of(path, &std::fs::read_to_string(path))?),
    _ => None,
  };
  let brief = build::brief(&saga, state.at, working);
  let target = Target {
    entry: state.entry.clone().unwrap_or_default(),
    inner: state.inner.unwrap_or_default(),
    fixing: state.fixing,
    work: state.worked.clone().unwrap_or_default(),
    whole: pin::entry_whole(&saga, &state.entry.clone().unwrap_or_default()),
  };
  let advanced = target.entry.clone();
  let advanced_number = state.at + 1;
  let gate = if builder.is_some() { Gate::Build } else { Gate::Check };
  let (id, launched, _) = outcome::issue(&name, state, gate, target, &working.check, None)?;
  drop(guard);
  let pid = launched.pid();
  // The builder runs inside the attempt, so every command on its entry refuses until the check after it decides.
  let built = match &builder {
    Some(builder) => build::run_builder(builder, brief, &name, &keys::hash_key(&id)),
    None => Ok(Built::Exited),
  };
  let answer = match built {
    Ok(Built::Exited) if builder.is_some() => {
      // The attempt reads as a check and names the check's runner again before that runner is released.
      let guard = store::lock()?;
      let checking = store::read_state(&name).ok().and_then(|now| progress::with_phase(now, &keys::hash_key(&id), Gate::Check, pid.and_then(process::identity)));
      let Some(checking) = checking else {
        drop(guard);
        check::discard(launched);
        return Err(format!("step {} changed while the builder ran", advanced_number));
      };
      store::write_state(&name, &checking)?;
      drop(guard);
      check::run_runner(launched, &working.check)
    }
    Ok(Built::Exited) => check::run_runner(launched, &working.check),
    Ok(Built::Moved) => {
      check::discard(launched);
      return Err(format!("step {} changed while the builder ran", advanced_number));
    }
    Ok(Built::TimedOut) => Answer::Reject(String::from("builder timed out")),
    Err(problem) => Answer::Reject(problem),
  };

  let guard = store::lock()?;
  if let Some(pid) = pid {
    runners::forget_runner(&guard, &name, pid);
  }
  let Unlocked::Applied { receipt, .. } = keys::unlock_key(&guard, &id, answer)? else {
    return Err(String::from("the check's key opened no gate"));
  };
  outcome::acknowledge(&name, &receipt)?;
  drop(guard);
  // A check whose work changed while it ran decided nothing, so the advance is refused rather than failed.
  if receipt.code == 2 {
    return Err(receipt.outcome);
  }
  for line in receipt.outcome.lines().filter(|line| !line.starts_with("passed ")) {
    println!("{}", line);
  }
  // Another entry's unaccepted edit refuses the next command rather than this outcome, which already applied.
  match store::load(&name) {
    Ok((fresh, after)) if receipt.waiter == 1 => print::print_guide(&fresh, &progress::focus(&fresh, after, &advanced), &name)?,
    Ok((fresh, after)) => print::print_saga(&fresh, &after, &name)?,
    Err(problem) => warn::warn(problem),
  }
  if receipt.keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(receipt.waiter)
}

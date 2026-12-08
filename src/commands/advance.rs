use crate::Outcome;
use crate::commands::{current, shape};
use crate::features;
use crate::format::saga::Check;
use crate::gates::build::{BUILDER_TIMED_OUT, Built};
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::outcome::{Answer, Target, Unlocked};
use crate::gates::{build, check, keys, outcome, process, review};
use crate::output::{print, warn};
use crate::progression::progress;
use crate::state::agents::Log;
use crate::state::types::Gate;
use crate::state::{history, runners, store};
use crate::trust::pin;

pub(crate) const EMPTY_CONTEXT: &str = "--context takes a nonempty text";

pub(crate) fn advance(chosen: Option<String>, selector: Option<&str>, context: Option<&str>) -> Outcome {
  if context == Some("") {
    return Err(String::from(EMPTY_CONTEXT));
  }
  advance_locked(store::lock()?, chosen, selector, context)
}

// Advance under a lock its caller already holds, so a caller that checked the step first acts on that same step.
pub(crate) fn advance_locked(guard: std::fs::File, chosen: Option<String>, selector: Option<&str>, context: Option<&str>) -> Outcome {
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
  let building = features::enabled(features::BUILDER)?;
  let chapter = &saga.chapter[state.at];
  let starts_builder = building && matches!(state.fixing.map_or(&chapter.check, |index| &chapter.steps[index].check), Check::Build { .. });
  if context.is_some() && !starts_builder {
    return Err(format!("step {} starts no agent, so --context reaches no one", state.at + 1));
  }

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
  let builder = match starts_builder {
    true => Some(build::builder_of(path, &std::fs::read_to_string(path))?),
    false => None,
  };
  let numbered = state.findings.iter().enumerate().filter(|(_, finding)| state.fixing.is_some() && !finding.closed());
  let fixed: Vec<String> = numbered.map(|(index, finding)| format!("{}. {}", index + 1, finding.text)).collect();
  let heading = (state.at + 1, working.goal.clone());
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
  let (id, token, launched, _) = outcome::issue(&name, state, gate, target, &working.check, None)?;
  drop(guard);
  let pid = launched.pid();
  // The builder runs inside the attempt, so every command on its entry refuses until the check after it decides.
  let log = builder.as_ref().map(|_| Log::begin(&name, "builder", heading.0, &heading.1, None, context));
  // The builder's log ends once the check after it decides, naming that outcome.
  let ended = |outcome: &str| {
    if let Some(log) = &log {
      log.end(outcome);
    }
  };
  let built = match (&builder, &log) {
    (Some(builder), Some(log)) => {
      let brief = build::brief(&saga, advanced_number - 1, working, &fixed, context);
      build::run_builder(builder, brief, &name, &keys::hash_key(&id), token.as_deref().unwrap_or_default(), log)
    }
    _ => Ok(Built::Exited),
  };
  let answer = match built {
    Ok(Built::Exited) if builder.is_some() => {
      // The attempt reads as a check and names the check's runner again before that runner is released.
      let guard = store::lock()?;
      let checking = store::read_state(&name).ok().and_then(|now| progress::with_phase(now, &keys::hash_key(&id), Gate::Check, pid.and_then(process::identity)));
      let Some(checking) = checking else {
        drop(guard);
        check::discard(launched);
        ended("cancelled");
        return Err(format!("step {} changed while the builder ran", advanced_number));
      };
      store::write_state(&name, &checking)?;
      drop(guard);
      check::run_runner(launched, &working.check)
    }
    Ok(Built::Exited) => check::run_runner(launched, &working.check),
    Ok(Built::Moved) => {
      check::discard(launched);
      ended("cancelled");
      return Err(format!("step {} changed while the builder ran", advanced_number));
    }
    Ok(Built::TimedOut) => Answer::Reject(String::from(BUILDER_TIMED_OUT)),
    Err(problem) => Answer::Reject(problem),
  };
  ended(match &answer {
    Answer::Approve => "check passed",
    Answer::Reject(why) if why == BUILDER_TIMED_OUT => BUILDER_TIMED_OUT,
    _ => "check failed",
  });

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

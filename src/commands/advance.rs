use crate::{
  Answer, Check, Gate, NO_KEY_FOLDER, Outcome, Target, Unlocked, acknowledge, entry_whole, focus, forget_runner, held_events, hold_user_gates, issue, load, lock, parked_key, pick, print_guide, print_saga, print_waiting, record,
  refuse_changed_config, refuse_running, refuse_selector, refuse_waiting, report_holds, run_runner, select, unlock_held, unlock_key, warn, write_state,
};

pub(crate) fn advance(chosen: Option<String>, selector: Option<&str>) -> Outcome {
  if let Some(hash) = parked_key(chosen.clone(), selector)? {
    return unlock_held(&hash, Answer::Approve);
  }
  let guard = lock()?;
  let Some(name) = pick(chosen)? else {
    drop(guard);
    refuse_selector(selector)?;
    print_waiting()?;
    return Ok(0);
  };
  let (saga, loaded) = load(&name)?;
  refuse_waiting(&name, &loaded)?;
  let state = select(&saga, loaded, selector)?;
  if state.complete {
    print_saga(&saga, &state, &name)?;
    return Ok(0);
  }
  refuse_running(&state)?;
  refuse_changed_config(&state)?;

  let open = state.findings.iter().filter(|finding| !finding.closed()).count();
  if state.fixing.is_none() && open > 0 {
    println!("not yet: {} findings open", open);
    print_guide(&saga, &state, &name)?;
    return Ok(1);
  }

  let chapter = &saga.chapter[state.at];
  if state.fixing.is_none() && chapter.by_user {
    let (held, held_steps, published) = hold_user_gates(&name, &saga, state);
    if !held_steps.is_empty() {
      record(&held_events(&held_steps));
    }
    let written = write_state(&name, &held)?;
    report_holds(&held_steps);
    print_saga(&saga, &written, &name)?;
    return if published { Ok(0) } else { Err(String::from(NO_KEY_FOLDER)) };
  }
  if state.fixing.is_none()
    && let Check::Verdict {} = chapter.check
  {
    println!("not yet: run saga review");
    print_guide(&saga, &state, &name)?;
    return Ok(1);
  }

  let working = match state.fixing {
    Some(index) => &chapter.steps[index],
    None => chapter,
  };
  let target = Target {
    entry: state.entry.clone().unwrap_or_default(),
    inner: state.inner.unwrap_or_default(),
    fixing: state.fixing,
    work: state.worked.clone().unwrap_or_default(),
    whole: entry_whole(&saga, &state.entry.clone().unwrap_or_default()),
  };
  let advanced = target.entry.clone();
  let (id, launched, _) = issue(&name, state, Gate::Check, target, &working.check, None)?;
  drop(guard);
  let pid = launched.pid();
  let answer = run_runner(launched, &working.check);

  let guard = lock()?;
  if let Some(pid) = pid {
    forget_runner(&guard, &name, pid);
  }
  let Unlocked::Applied { receipt, .. } = unlock_key(&guard, &id, answer)? else {
    return Err(String::from("the check's key opened no gate"));
  };
  acknowledge(&name, &receipt)?;
  drop(guard);
  // A check whose work changed while it ran decided nothing, so the advance is refused rather than failed.
  if receipt.code == 2 {
    return Err(receipt.outcome);
  }
  for line in receipt.outcome.lines().filter(|line| !line.starts_with("passed ")) {
    println!("{}", line);
  }
  // Another entry's unaccepted edit refuses the next command rather than this outcome, which already applied.
  match load(&name) {
    Ok((fresh, after)) if receipt.waiter == 1 => print_guide(&fresh, &focus(&fresh, after, &advanced), &name)?,
    Ok((fresh, after)) => print_saga(&fresh, &after, &name)?,
    Err(problem) => warn(problem),
  }
  if receipt.keyless {
    return Err(String::from(NO_KEY_FOLDER));
  }
  Ok(receipt.waiter)
}

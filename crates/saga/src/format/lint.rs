use crate::Outcome;
use crate::commands::status;
use crate::format::include;
use crate::format::saga::{Check, Saga};
use crate::output::print;
use crate::progression::progress;
use crate::state::store;

// Warns on each check an empty or untouched file would pass, exiting 1 when any does, leaving out the steps a run of
// the saga passed, since a passed step can no longer be edited.
pub(crate) fn lint(name: &str) -> Outcome {
  let path = include::resolve_saga(name)?;
  let saga = include::read_saga(&path)?;
  // The state is settled against the file as every command reads it, so a step appended since is not yet passed.
  // The state is read unsettled for its breaks, since settling refuses at the first, and settled for its passed steps.
  let stored = store::read_state(&include::stem(&path)).ok().filter(|stored| stored.saga == path);
  let errors = stored.as_ref().map(|stored| progress::breaks(&saga, stored)).unwrap_or_default();
  let passed = match store::load(&include::stem(&path)) {
    Ok((_, state)) if state.saga == path => status::passed_places(&saga, &state),
    _ => Vec::new(),
  };
  let mut warnings = warnings(&saga, &passed);
  // A broken file stops the saga while a weak check only invites a weak pass, so a break outranks a warning.
  let code = if !errors.is_empty() {
    2
  } else if warnings.is_empty() {
    0
  } else {
    1
  };
  warnings.extend(errors.into_iter().map(|error| format!("error: {}", error).replace('\n', " ")));
  warnings.extend(print::hint_lines("saga lint names checks an empty or untouched file would pass; strengthen each in the saga file before starting it", &[]));
  print::print_lines(warnings);
  Ok(code)
}

// One `warning:` line per weak check of a step not in `passed`, a step's fixes right after it.
pub(crate) fn warnings(saga: &Saga, passed: &[usize]) -> Vec<String> {
  let mut warnings: Vec<String> = Vec::new();
  for (index, chapter) in saga.chapter.iter().enumerate().filter(|(index, _)| !passed.contains(index)) {
    let number = index + 1;
    if let Some(warning) = weakness(&chapter.check) {
      warnings.push(format!("warning: step {}: {}", number, warning));
    }
    for (step, fix) in chapter.steps.iter().enumerate() {
      if let Some(warning) = weakness(&fix.check) {
        warnings.push(format!("warning: step {} fix {}: {}", number, step + 1, warning));
      }
    }
  }
  // A newline in a path would split a warning, which is one line.
  warnings.into_iter().map(|warning| warning.replace('\n', " ")).collect()
}

// Why a check holds for an empty or untouched file, with a stronger one, or none when it does not.
pub(crate) fn weakness(check: &Check) -> Option<String> {
  match check {
    Check::Exists { path, .. } => Some(format!("an empty file at {} passes; check what it must hold, such as grep -q '<text>' {}", path, path)),
    Check::Sections { path, .. } => Some(format!("headings alone in {} pass; review what each section says, such as an agent_review step after it", path)),
    // A negated check inverts what an empty file gives, so it is never weak.
    Check::Command { run, output, .. } | Check::Build { run, output, .. } if !run.trim_start().starts_with('!') => {
      if let Some(path) = freshness_path(run) {
        return Some(format!("touching {} passes; check what was written, such as grep -q '<text>' {} beside the -nt test", path, path));
      }
      let counts_anything = output.as_deref().is_none_or(|expected| expected == "0");
      if counts_anything && counts_lines(run) {
        return Some(String::from("a count of lines passes on files with nothing in them; count what they must hold, such as grep -c '<text>'"));
      }
      None
    }
    _ => None,
  }
}

// The path a run tests for freshness when that test is the whole run, as `test <path> -nt <other>`.
pub(crate) fn freshness_path(run: &str) -> Option<String> {
  let mut words: Vec<&str> = run.split_whitespace().collect();
  if let Some(last) = words.last_mut() {
    *last = last.strip_suffix(';').unwrap_or(last);
  }
  let words: Vec<&str> = words.iter().map(|word| unquoted(word)).collect();
  match words.as_slice() {
    ["test", path, "-nt", _] | ["[", path, "-nt", _, "]"] => Some(String::from(*path)),
    _ => None,
  }
}

pub(crate) fn unquoted(word: &str) -> &str {
  for quote in ['\'', '"'] {
    if let Some(inner) = word.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote)) {
      return inner;
    }
  }
  word
}

// Whether a run counts lines, `wc -l` ending the text or followed by anything but a letter, digit or hyphen.
pub(crate) fn counts_lines(run: &str) -> bool {
  run.match_indices("wc -l").any(|(at, found)| {
    let after = run[at + found.len()..].chars().next();
    after.is_none_or(|next| !next.is_alphanumeric() && next != '-')
  })
}

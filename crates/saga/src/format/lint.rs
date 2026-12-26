use crate::Outcome;
use crate::commands::status;
use crate::format::include;
use crate::format::saga::{Chapter, Check, Saga};
use crate::output::print;
use crate::progression::machine;
use crate::state::store;

pub(crate) fn lint(name: &str) -> Outcome {
  let path = include::resolve_saga(name)?;
  let saga = include::read_saga(&path)?;
  let stored = store::read_state(&include::stem(&path)).ok().filter(|stored| stored.saga == path);
  let mut errors = stored.as_ref().map(|stored| machine::breaks(&saga, stored)).unwrap_or_default();
  errors.extend(stored.as_ref().map(machine::shared_edit).transpose()?.flatten());
  let passed = match store::load(&include::stem(&path)) {
    Ok((_, state)) if state.saga == path => status::passed_places(&saga, &state),
    _ => Vec::new(),
  };
  let mut warnings = warnings(&saga, &passed);
  let code = if !errors.is_empty() {
    2
  } else if warnings.is_empty() {
    0
  } else {
    1
  };
  warnings.extend(errors.into_iter().map(|error| format!("error: {}", error).replace('\n', " ")));
  warnings.extend(print::hint_lines("saga lint names checks an empty or untouched file would pass; strengthen each in the saga file before starting it"));
  print::print_lines(warnings);
  Ok(code)
}

pub(crate) fn warnings(saga: &Saga, passed: &[usize]) -> Vec<String> {
  let mut warnings: Vec<String> = Vec::new();
  for (index, chapter) in saga.chapter.iter().enumerate().filter(|(index, _)| !passed.contains(index)) {
    let number = index + 1;
    warnings.extend(uncommitted(saga, index, passed));
    if let Some(warning) = weakness(&chapter.check) {
      warnings.push(format!("warning: step {}: {}", number, warning));
    }
    for (step, fix) in chapter.steps.iter().enumerate() {
      if let Some(warning) = weakness(&fix.check) {
        warnings.push(format!("warning: step {} fix {}: {}", number, step + 1, warning));
      }
    }
  }
  warnings.into_iter().map(|warning| warning.replace('\n', " ")).collect()
}

fn commits(chapter: &Chapter) -> bool {
  matches!(&chapter.check, Check::Command { run, .. } if run.contains("git status --porcelain"))
}

/// Warns on a chapter that goes on past an open question before the work the question is about is committed.
fn uncommitted(saga: &Saga, index: usize, passed: &[usize]) -> Option<String> {
  let at = saga.entries.iter().position(|entry| entry.first == index && entry.written)?;
  let needed = needed(saga, at);
  let free = saga.entries[..at].iter().filter(|entry| !needed.contains(&entry.id.as_str()));
  let asks = |step: &usize| saga.chapter[*step].by_user && !passed.contains(step);
  let commits = |step: &usize| commits(&saga.chapter[*step]);
  let mut questions = free.flat_map(|entry| entry.first..entry.first + entry.count).filter(asks);
  let (question, commit) = questions.find_map(|question| {
    let safe = question.checked_sub(1).as_ref().is_some_and(commits);
    (question + 1..index).find(commits).filter(|_| !safe).map(|commit| (question + 1, commit + 1))
  })?;
  let step = index + 1;
  Some(format!(
    "warning: step {step}: it goes on while step {question} waits for the user, before the commit at step {commit}; commit the work before step {question}"
  ))
}

/// Every entry the one at `at` needs, whether it names it or a need of its own does.
fn needed(saga: &Saga, at: usize) -> Vec<&str> {
  let mut found: Vec<&str> = saga.entries[at].needs.iter().map(String::as_str).collect();
  for entry in saga.entries[..at].iter().rev() {
    if found.contains(&entry.id.as_str()) {
      found.extend(entry.needs.iter().map(String::as_str));
    }
  }
  found
}

pub(crate) fn weakness(check: &Check) -> Option<String> {
  match check {
    Check::Exists { path, .. } => Some(format!("an empty file at {} passes; check what it must hold, such as grep -q '<text>' {}", path, path)),
    Check::Sections { path, .. } => Some(format!("headings alone in {} pass; review what each section says, such as an agent_review step after it", path)),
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

pub(crate) fn counts_lines(run: &str) -> bool {
  run.match_indices("wc -l").any(|(at, found)| {
    let after = run[at + found.len()..].chars().next();
    after.is_none_or(|next| !next.is_alphanumeric() && next != '-')
  })
}

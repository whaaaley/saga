use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::router;
use crate::progression::types::{Mark, State};

pub(crate) const SAGA_CHANGED: &str = "the saga changed: the user accepts it in the window";

pub(crate) fn saga_hash(saga: &Saga) -> String {
  let mut fields = Vec::new();
  for entry in &saga.entries {
    fields.push(format!("entry {}", entry.id));
    fields.push(format!("label {}", entry.group.as_deref().unwrap_or_default()));
    fields.push(format!("kind {}", entry.kind.as_ref().map(|(kind, _)| kind.as_str()).unwrap_or_default()));
    fields.push(format!("milestone {}", entry.milestone.as_deref().unwrap_or_default()));
    if entry.written {
      fields.push(format!("needs {}", entry.needs.len()));
      fields.extend(entry.needs.iter().cloned());
    }
    fields.push(format!("steps {}", entry.count));
    for chapter in saga.chapter.iter().skip(entry.first).take(entry.count) {
      chapter_fields(chapter, &mut fields);
    }
  }
  hash_fields(&fields)
}

pub(crate) fn saga_changed(saga: &Saga, state: &State) -> bool {
  !state.waiting && !state.hash.is_empty() && state.hash != saga_hash(saga)
}

pub(crate) fn refuse_changed(saga: &Saga, state: &State) -> anyhow::Result<()> {
  if saga_changed(saga, state) {
    return Err(anyhow::Error::msg(SAGA_CHANGED));
  }
  Ok(())
}

pub(crate) fn step_work(saga: &Saga, id: &str, inner: usize) -> Option<String> {
  let entry = saga.entries.iter().find(|entry| entry.id == id).filter(|entry| inner < entry.count)?;
  let mut fields = Vec::new();
  chapter_fields(&saga.chapter[entry.first + inner], &mut fields);
  if entry.written {
    fields.extend(entry.needs.iter().map(|need| format!("needs {}", need)));
  }
  Some(hash_fields(&fields))
}

fn steps_hash(steps: &[Chapter]) -> String {
  let mut fields = Vec::new();
  steps.iter().for_each(|step| chapter_fields(step, &mut fields));
  hash_fields(&fields)
}

fn repeats(steps: &[Chapter], at: usize) -> bool {
  let hashes: Vec<String> = steps.iter().map(|step| steps_hash(std::slice::from_ref(step))).collect();
  let (before, rest) = hashes.split_at(at.min(hashes.len()));
  rest.iter().any(|step| before.contains(step))
}

pub(crate) fn whole(steps: &[Chapter]) -> String {
  steps_hash(steps)
}

pub(crate) fn mark(steps: &[Chapter], inner: usize, fixing: Option<usize>) -> Mark {
  let fixes = steps.get(inner).map_or(&[][..], |step| &step.steps);
  let fix = fixing.unwrap_or(0).min(fixes.len());
  let before = [steps_hash(&steps[..inner.min(steps.len())]), steps_hash(&fixes[..fix])];
  let repeating = repeats(steps, inner) || repeats(fixes, fix);
  Mark {
    before: hash_fields(&before),
    repeating: repeating.then(|| whole(steps)),
  }
}

fn chapter_fields(chapter: &Chapter, fields: &mut Vec<String>) {
  fields.push(chapter.goal.clone());
  fields.extend(check_fields(&chapter.check));
  if chapter.by_user {
    fields.push(String::from("by user"));
  }
  if let Some(brief) = &chapter.brief {
    fields.push(format!("brief {}", brief));
  }
  if let Some(agent) = &chapter.agent {
    fields.push(format!("agent {}", agent));
  }
  fields.push(format!("fix steps {}", chapter.steps.len()));
  for step in &chapter.steps {
    fields.push(step.goal.clone());
    fields.extend(check_fields(&step.check));
    if let Some(agent) = &step.agent {
      fields.push(format!("agent {}", agent));
    }
  }
}

pub(crate) fn hash_fields(fields: &[String]) -> String {
  use sha2::Digest;
  let mut hasher = sha2::Sha256::new();
  for field in fields {
    hasher.update((field.len() as u64).to_le_bytes());
    hasher.update(field.as_bytes());
  }
  hasher.finalize().iter().map(|byte| format!("{:02x}", byte)).collect()
}

fn check_fields(check: &Check) -> Vec<String> {
  router::fingerprint_fields(check)
}

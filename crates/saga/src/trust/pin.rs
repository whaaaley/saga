use crate::format::saga::{Chapter, Check, Saga};
use crate::gates::{keys, router};

pub(crate) fn fingerprint(saga: &Saga, entry: usize, count: usize) -> String {
  let mut fields = Vec::new();
  for chapter in saga.chapter.iter().skip(saga.entries[entry].first).take(count) {
    chapter_fields(chapter, &mut fields, !chapter.steps.is_empty());
  }
  hash_fields(&fields)
}

pub(crate) fn step_pins(saga: &Saga, entry: usize, count: usize) -> Vec<String> {
  let first = saga.entries[entry].first;
  (0..count)
    .map(|inner| {
      let mut fields = Vec::new();
      chapter_fields(&saga.chapter[first + inner], &mut fields, true);
      hash_fields(&fields)
    })
    .collect()
}

fn chapter_fields(chapter: &Chapter, fields: &mut Vec<String>, counted: bool) {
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
  if counted {
    fields.push(format!("fix steps {}", chapter.steps.len()));
  }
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

pub(crate) fn entry_whole(saga: &Saga, id: &str) -> String {
  let Some(entry) = saga.entries.iter().position(|found| found.id == id) else { return String::new() };
  keys::hash_key(&format!("{} {}", id, fingerprint(saga, entry, saga.entries[entry].count)))
}

pub(crate) fn check_fields(check: &Check) -> Vec<String> {
  router::fingerprint_fields(check)
}

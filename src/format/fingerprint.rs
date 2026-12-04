use crate::*;

// An FNV-1a hash of every field of an entry's first `count` chapters, written out rather than std's
// hasher, whose output may change between Rust releases and would refuse every saved state.
// Each field is hashed after its length, so no text inside one field can pass for a field boundary.
pub(crate) fn fingerprint(saga: &Saga, entry: usize, count: usize) -> String {
  let mut fields = Vec::new();
  if let Some(target) = &saga.entries[entry].resolves {
    fields.push(format!("resolves {}", target));
  }
  for chapter in saga.chapter.iter().skip(saga.entries[entry].first).take(count) {
    fields.push(chapter.goal.clone());
    fields.extend(check_fields(&chapter.check));
    if chapter.by_user {
      fields.push(String::from("by user"));
    }
    // The count closes the steps, so a chapter moved into or out of a gate never hashes like its neighbor.
    if !chapter.steps.is_empty() {
      fields.push(format!("fix steps {}", chapter.steps.len()));
    }
    for step in &chapter.steps {
      fields.push(step.goal.clone());
      fields.extend(check_fields(&step.check));
    }
  }
  let mut hash: u64 = 0xcbf29ce484222325;
  for field in fields {
    for byte in (field.len() as u64).to_le_bytes().into_iter().chain(field.bytes()) {
      hash ^= u64::from(byte);
      hash = hash.wrapping_mul(0x100000001b3);
    }
  }
  format!("{:016x}", hash)
}

// One entry's id and every chapter's fingerprint together, so an edit anywhere in its work changes it, while guidance
// and every other entry do not.
pub(crate) fn entry_whole(saga: &Saga, id: &str) -> String {
  let Some(entry) = saga.entries.iter().position(|found| found.id == id) else { return String::new() };
  hash_key(&format!("{} {}", id, fingerprint(saga, entry, saga.entries[entry].count)))
}

pub(crate) fn check_fields(check: &Check) -> Vec<String> {
  match check {
    Check::Command { run, expect, output } => {
      // Output folds into the expect field, so a command check always hashes as three fields and one without `output`
      // keeps the fingerprint it had before the field existed.
      let mut expected = describe_expect(expect);
      if let Some(output) = output {
        expected = format!("{}\0output\0{}", expected, output);
      }
      vec![String::from("command"), run.clone(), expected]
    }
    Check::File { path } => vec![String::from("file"), path.clone()],
    Check::Verdict {} => vec![String::from("verdict")],
  }
}

use crate::*;

// The library `saga init` copies, each folder's files in name order, as this repository holds them.
include!(concat!(env!("OUT_DIR"), "/library.rs"));

pub(crate) fn init() -> Outcome {
  for folder in ["chapters", "sagas"] {
    fs::create_dir_all(folder).map_err(|error| format!("cannot create {}: {}", folder, error))?;
  }
  for (path, text) in LIBRARY {
    if Path::new(path).exists() {
      println!("kept {}", path);
      continue;
    }
    fs::write(path, text).map_err(|error| format!("cannot write {}: {}", path, error))?;
    println!("wrote {}", path);
  }
  print_lines(hint_lines("saga start <name> begins one of the sagas in sagas/", &[]));
  Ok(0)
}

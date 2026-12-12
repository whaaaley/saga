// Writes the library saga init copies, every file in library/chapters/, library/sagas/ then library/scores/, each in name order, so a
// file added to either folder is embedded with no list to keep.

use std::env;
use std::fmt::Write;
use std::fs;
use std::path::Path;

fn main() {
  let manifest = env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
  let root = Path::new(&manifest).join("../../library");
  let mut entries = String::new();
  let mut count = 0;
  for folder in ["chapters", "sagas", "scores"] {
    println!("cargo:rerun-if-changed={}", root.join(folder).display());
    let mut names: Vec<String> = fs::read_dir(Path::new(&root).join(folder))
      .expect("the library folder exists")
      .map(|entry| entry.expect("the library folder lists").file_name().to_string_lossy().into_owned())
      .filter(|name| name.ends_with(".toml"))
      .collect();
    names.sort();
    for name in names {
      let path = format!("{}/{}", folder, name);
      writeln!(entries, "  ({:?}, include_str!({:?})),", path, Path::new(&root).join(&path)).expect("a String takes writes");
      count += 1;
    }
  }
  let out = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
  let text = format!("const LIBRARY: [(&str, &str); {}] = [\n{}];\n", count, entries);
  fs::write(Path::new(&out).join("library.rs"), text).expect("OUT_DIR takes writes");
}

use crate::*;
use hmac::{Hmac, KeyInit, Mac};

const SEAL_PREFIX: &str = "# seal = ";

pub(crate) const NO_STATE_FOLDER: &str = "no state folder for saga's secret: set XDG_STATE_HOME";

// The project's signing secret, made once as 256 random bits in a private file in saga's state folder outside the
// project, so an agent's edits inside the project never reach it.
fn secret() -> Result<Vec<u8>, String> {
  use std::io::{Read, Write};
  use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
  let folder = project_state_folder().ok_or(NO_STATE_FOLDER)?;
  let path = folder.join("secret");
  if let Ok(text) = fs::read_to_string(&path) {
    return Ok(text.trim().as_bytes().to_vec());
  }
  fs::DirBuilder::new()
    .recursive(true)
    .mode(0o700)
    .create(&folder)
    .map_err(|error| format!("{}: cannot create {}: {}", NO_STATE_FOLDER, folder.display(), error))?;
  let mut bytes = [0u8; 32];
  let mut random = fs::File::open("/dev/urandom").map_err(|error| format!("cannot read /dev/urandom: {}", error))?;
  random.read_exact(&mut bytes).map_err(|error| format!("cannot read /dev/urandom: {}", error))?;
  let text: String = bytes.iter().map(|byte| format!("{:02x}", byte)).collect();
  let temporary = folder.join(format!(".secret.{}.tmp", std::process::id()));
  let mut file = fs::OpenOptions::new()
    .create_new(true)
    .write(true)
    .mode(0o600)
    .open(&temporary)
    .map_err(|error| format!("cannot write {}: {}", temporary.display(), error))?;
  file.write_all(text.as_bytes()).map_err(|error| error.to_string())?;
  file.sync_all().map_err(|error| error.to_string())?;
  // Two commands making the secret at once both link their own file, and the one that loses reads the winner's.
  if fs::hard_link(&temporary, &path).is_err() {
    let _ = fs::remove_file(&temporary);
    return fs::read_to_string(&path).map(|text| text.trim().as_bytes().to_vec()).map_err(|error| format!("cannot read {}: {}", path.display(), error));
  }
  let _ = fs::remove_file(&temporary);
  Ok(text.into_bytes())
}

// What a sealed file is: its kind and its saga, both under the seal, so no sealed file passes for another.
#[derive(Clone, Copy)]
pub(crate) enum Sealed {
  State,
  Runners,
  Accept,
  Drop,
  Begin,
  Decided,
}

fn seal_of(secret: &[u8], kind: Sealed, name: &str, body: &str) -> Result<Hmac<sha2::Sha256>, String> {
  let kind = match kind {
    Sealed::State => "state",
    Sealed::Runners => "runners",
    Sealed::Accept => "accept",
    Sealed::Drop => "drop",
    Sealed::Begin => "begin",
    Sealed::Decided => "decided",
  };
  let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret).map_err(|error| error.to_string())?;
  mac.update(hash_fields(&[String::from(kind), String::from(name)]).as_bytes());
  mac.update(body.as_bytes());
  Ok(mac)
}

// A state's text with its seal as the first line.
pub(crate) fn sealed(kind: Sealed, name: &str, body: &str) -> Result<String, String> {
  let tag: String = seal_of(&secret()?, kind, name, body)?.finalize().into_bytes().iter().map(|byte| format!("{:02x}", byte)).collect();
  Ok(format!("{}{}\n{}", SEAL_PREFIX, tag, body))
}

// A state's body once its seal checks, refusing a state with no seal as written by an older saga and one whose seal
// fails as changed outside saga.
pub(crate) fn unseal(kind: Sealed, name: &str, bytes: &[u8]) -> Result<String, String> {
  let older = format!("state for {} was written by an older saga: the user drops it in the window and starts it again", name);
  let changed = format!("state for {} was changed outside saga: the user drops it in the window and starts it again", name);
  let Ok(text) = std::str::from_utf8(bytes) else { return Err(changed) };
  let Some(rest) = text.strip_prefix(SEAL_PREFIX) else { return Err(older) };
  let Some((tag, body)) = rest.split_once('\n') else { return Err(changed) };
  let Some(expected) = (0..tag.len()).step_by(2).map(|at| tag.get(at..at + 2).and_then(|pair| u8::from_str_radix(pair, 16).ok())).collect::<Option<Vec<u8>>>() else {
    return Err(changed);
  };
  if seal_of(&secret()?, kind, name, body)?.verify_slice(&expected).is_err() {
    return Err(changed);
  }
  Ok(body.to_string())
}

use crate::gates::keys;
use crate::trust::{pin, request};
use anyhow::Context;
use hmac::{Hmac, KeyInit, Mac};
use std::fs;

const SEAL_PREFIX: &str = "# seal = ";

pub(crate) const NO_STATE_FOLDER: &str = "no state folder for saga's secret: set XDG_STATE_HOME";

// The project's signing secret, made once as 256 random bits in a private file in saga's state folder outside the
// project, so an agent's edits inside the project never reach it.
fn secret() -> anyhow::Result<Vec<u8>> {
  use std::io::Write;
  use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
  let folder = request::project_state_folder().ok_or(NO_STATE_FOLDER).map_err(anyhow::Error::msg)?;
  let path = folder.join("secret");
  if let Ok(text) = fs::read_to_string(&path) {
    return Ok(text.trim().as_bytes().to_vec());
  }
  fs::DirBuilder::new()
    .recursive(true)
    .mode(0o700)
    .create(&folder)
    .with_context(|| format!("{}: cannot create {}", NO_STATE_FOLDER, folder.display()))?;
  let text = keys::random_hex::<32>()?;
  let temporary = folder.join(format!(".secret.{}.tmp", std::process::id()));
  let mut file = fs::OpenOptions::new()
    .create_new(true)
    .write(true)
    .mode(0o600)
    .open(&temporary)
    .with_context(|| format!("cannot write {}", temporary.display()))?;
  file.write_all(text.as_bytes()).map_err(anyhow::Error::from)?;
  file.sync_all().map_err(anyhow::Error::from)?;
  // Two commands making the secret at once both link their own file, and the one that loses reads the winner's.
  if fs::hard_link(&temporary, &path).is_err() {
    let _ = fs::remove_file(&temporary);
    return fs::read_to_string(&path).map(|text| text.trim().as_bytes().to_vec()).with_context(|| format!("cannot read {}", path.display()));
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

fn seal_of(secret: &[u8], kind: Sealed, name: &str, body: &str) -> anyhow::Result<Hmac<sha2::Sha256>> {
  let kind = match kind {
    Sealed::State => "state",
    Sealed::Runners => "runners",
    Sealed::Accept => "accept",
    Sealed::Drop => "drop",
    Sealed::Begin => "begin",
    Sealed::Decided => "decided",
  };
  let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret).map_err(anyhow::Error::from)?;
  mac.update(pin::hash_fields(&[String::from(kind), String::from(name)]).as_bytes());
  mac.update(body.as_bytes());
  Ok(mac)
}

// A state's text with its seal as the first line.
pub(crate) fn sealed(kind: Sealed, name: &str, body: &str) -> anyhow::Result<String> {
  let tag: String = seal_of(&secret()?, kind, name, body)?.finalize().into_bytes().iter().map(|byte| format!("{:02x}", byte)).collect();
  Ok(format!("{}{}\n{}", SEAL_PREFIX, tag, body))
}

// A state's body once its seal checks, refusing one with no seal or a failing one as changed outside saga.
pub(crate) fn unseal(kind: Sealed, name: &str, bytes: &[u8]) -> anyhow::Result<String> {
  let changed = format!("state for {} was changed outside saga: the user drops it in the window and starts it again", name);
  let Ok(text) = std::str::from_utf8(bytes) else { return Err(anyhow::Error::msg(changed)) };
  let Some(rest) = text.strip_prefix(SEAL_PREFIX) else { return Err(anyhow::Error::msg(changed)) };
  let Some((tag, body)) = rest.split_once('\n') else { return Err(anyhow::Error::msg(changed)) };
  let Some(expected) = (0..tag.len()).step_by(2).map(|at| tag.get(at..at + 2).and_then(|pair| u8::from_str_radix(pair, 16).ok())).collect::<Option<Vec<u8>>>() else {
    return Err(anyhow::Error::msg(changed));
  };
  if seal_of(&secret()?, kind, name, body)?.verify_slice(&expected).is_err() {
    return Err(anyhow::Error::msg(changed));
  }
  Ok(body.to_string())
}

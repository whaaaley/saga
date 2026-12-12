use anyhow::Context;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const ARCHIVE: &str = "saga-linux-x86_64.tar.gz";
const DIGEST: &str = "saga-linux-x86_64.tar.gz.sha256";

// The tag and repository a release build carries, refusing any other build, which has no release to update from.
pub(crate) fn release(tag: Option<&str>, repository: Option<&str>) -> anyhow::Result<(String, String)> {
  match (tag, repository) {
    (Some(tag), Some(repository)) => Ok((tag.to_string(), repository.to_string())),
    _ => anyhow::bail!("saga was not installed from a release; update it the way it was installed"),
  }
}

// Whether the archive's SHA-256 is the hex digest the release published beside it.
pub(crate) fn matches_digest(archive: &[u8], published: &str) -> bool {
  let digest: String = Sha256::digest(archive).iter().map(|byte| format!("{:02x}", byte)).collect();
  published.split_whitespace().next() == Some(digest.as_str())
}

// The `saga` and `saga-window` an archive of release `tag` holds.
pub(crate) fn binaries(archive: &[u8], tag: &str) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
  let mut saga = None;
  let mut window = None;
  let mut unpacked = tar::Archive::new(flate2::read::GzDecoder::new(archive));
  for entry in unpacked.entries()? {
    let mut entry = entry?;
    let name = entry.path()?.to_string_lossy().into_owned();
    let slot = match name.as_str() {
      "saga" => &mut saga,
      "saga-window" => &mut window,
      _ => continue,
    };
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes)?;
    *slot = Some(bytes);
  }
  let saga = saga.ok_or_else(|| anyhow::anyhow!("the archive of release {} holds no saga", tag))?;
  let window = window.ok_or_else(|| anyhow::anyhow!("the archive of release {} holds no saga-window", tag))?;
  Ok((saga, window))
}

// Replaces the `saga` and `saga-window` in `folder` with the bytes given, writing both before renaming either.
pub(crate) fn install(folder: &Path, saga: &[u8], window: &[u8]) -> anyhow::Result<()> {
  let pairs = [("saga-window", window), ("saga", saga)];
  let mut written = Vec::new();
  for (name, bytes) in pairs {
    let temporary = folder.join(format!(".{}.update", name));
    let wrote = std::fs::write(&temporary, bytes).and_then(|()| std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)));
    if let Err(error) = wrote {
      let _ = std::fs::remove_file(&temporary);
      for path in &written {
        let _ = std::fs::remove_file(path);
      }
      anyhow::bail!("cannot write {}: {}", temporary.display(), error);
    }
    written.push(temporary);
  }
  for ((name, _), temporary) in pairs.iter().zip(&written) {
    let target = folder.join(name);
    if let Err(error) = std::fs::rename(temporary, &target) {
      for path in &written {
        let _ = std::fs::remove_file(path);
      }
      anyhow::bail!("cannot write {}: {}", target.display(), error);
    }
  }
  Ok(())
}

// Fetches a URL's body, failing on any answer but success.
pub(crate) type Fetch<'a> = &'a dyn Fn(&str) -> anyhow::Result<Vec<u8>>;

// The build's tag and repository, as the release workflow writes them in.
pub(crate) struct Build<'a> {
  pub(crate) tag: Option<&'a str>,
  pub(crate) repository: Option<&'a str>,
}

#[derive(serde::Deserialize)]
struct Latest {
  tag_name: String,
  assets: Vec<Asset>,
}

#[derive(serde::Deserialize)]
struct Asset {
  name: String,
  browser_download_url: String,
}

// Updates the binaries in `folder` to the latest release, returning the line to print.
pub(crate) fn update_from(build: Build, folder: &Path, fetch: Fetch) -> anyhow::Result<String> {
  let (tag, repository) = release(build.tag, build.repository)?;
  let reach = |url: &str| fetch(url).map_err(|error| anyhow::anyhow!("cannot reach the latest release: {}", error));
  let body = reach(&format!("https://api.github.com/repos/{}/releases/latest", repository))?;
  let latest: Latest = serde_json::from_slice(&body).map_err(|error| anyhow::anyhow!("cannot reach the latest release: {}", error))?;
  if latest.tag_name == tag {
    return Ok(format!("saga {} is the latest release", tag));
  }
  let url_of = |name: &str| {
    let asset = latest.assets.iter().find(|asset| asset.name == name);
    asset.map(|asset| asset.browser_download_url.clone()).ok_or_else(|| anyhow::anyhow!("release {} has no {}", latest.tag_name, name))
  };
  let (archive_url, digest_url) = (url_of(ARCHIVE)?, url_of(DIGEST)?);
  let archive = reach(&archive_url)?;
  let published = String::from_utf8_lossy(&reach(&digest_url)?).into_owned();
  if !matches_digest(&archive, &published) {
    anyhow::bail!("the downloaded archive does not match its published SHA-256");
  }
  let (saga, window) = binaries(&archive, &latest.tag_name)?;
  install(folder, &saga, &window)?;
  Ok(format!("updated saga {} to {}", tag, latest.tag_name))
}

fn fetch(url: &str) -> anyhow::Result<Vec<u8>> {
  let mut answer = ureq::get(url).header("User-Agent", "saga").call()?;
  Ok(answer.body_mut().with_config().limit(256 * 1024 * 1024).read_to_vec()?)
}

pub(crate) fn update() -> crate::Outcome {
  let build = Build {
    tag: option_env!("SAGA_RELEASE_TAG"),
    repository: option_env!("SAGA_RELEASE_REPOSITORY"),
  };
  let executable = std::env::current_exe().context("cannot find the running saga")?;
  let folder = executable.parent().context("cannot find the running saga's folder")?;
  println!("{}", update_from(build, folder, &fetch)?);
  Ok(0)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut packed = tar::Builder::new(encoder);
    for (name, bytes) in files {
      let mut header = tar::Header::new_gnu();
      header.set_size(bytes.len() as u64);
      header.set_mode(0o755);
      header.set_cksum();
      packed.append_data(&mut header, name, *bytes).unwrap();
    }
    packed.into_inner().unwrap().finish().unwrap()
  }

  fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{:02x}", byte)).collect()
  }

  fn folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("saga-update-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
  }

  #[test]
  fn a_release_build_gives_its_tag_and_repository() {
    let given = release(Some("v0.1.48"), Some("owner/saga")).unwrap();

    assert_eq!(given, (String::from("v0.1.48"), String::from("owner/saga")));
  }

  #[test]
  fn a_build_without_a_release_tag_is_refused() {
    let refused = release(None, Some("owner/saga")).unwrap_err();

    assert_eq!(refused.to_string(), "saga was not installed from a release; update it the way it was installed");
  }

  #[test]
  fn the_published_digest_matches_its_archive() {
    let bytes = archive(&[("saga", b"new")]);
    let published = format!("{}  saga-linux-x86_64.tar.gz\n", hex(&bytes));

    assert!(matches_digest(&bytes, &published));
  }

  #[test]
  fn another_digest_does_not_match() {
    let bytes = archive(&[("saga", b"new")]);
    let published = format!("{}\n", hex(b"other"));

    assert!(!matches_digest(&bytes, &published));
  }

  #[test]
  fn an_archive_gives_both_binaries() {
    let bytes = archive(&[("saga", b"cli"), ("saga-window", b"window"), ("LICENSE", b"text")]);

    let (saga, window) = binaries(&bytes, "v0.1.49").unwrap();

    assert_eq!((saga, window), (b"cli".to_vec(), b"window".to_vec()));
  }

  #[test]
  fn an_archive_lacking_the_window_is_refused_naming_it() {
    let bytes = archive(&[("saga", b"cli")]);

    let refused = binaries(&bytes, "v0.1.49").unwrap_err();

    assert_eq!(refused.to_string(), "the archive of release v0.1.49 holds no saga-window");
  }

  #[test]
  fn install_replaces_both_binaries_executable_and_leaves_no_temporary_file() {
    let folder = folder("install");
    std::fs::write(folder.join("saga"), "old").unwrap();
    std::fs::write(folder.join("saga-window"), "old").unwrap();

    install(&folder, b"cli", b"window").unwrap();

    assert_eq!(std::fs::read(folder.join("saga")).unwrap(), b"cli");
    assert_eq!(std::fs::read(folder.join("saga-window")).unwrap(), b"window");
    assert_eq!(std::fs::metadata(folder.join("saga")).unwrap().permissions().mode() & 0o111, 0o111);
    assert_eq!(std::fs::metadata(folder.join("saga-window")).unwrap().permissions().mode() & 0o111, 0o111);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    std::fs::remove_dir_all(&folder).unwrap();
  }

  #[test]
  fn an_archive_lacking_saga_is_refused_naming_it() {
    let bytes = archive(&[("saga-window", b"window")]);

    let refused = binaries(&bytes, "v0.1.49").unwrap_err();

    assert_eq!(refused.to_string(), "the archive of release v0.1.49 holds no saga");
  }

  #[test]
  fn install_failing_at_the_second_write_leaves_both_binaries_and_no_temporary_file() {
    let folder = folder("second");
    std::fs::write(folder.join("saga"), "old").unwrap();
    std::fs::write(folder.join("saga-window"), "old").unwrap();
    std::fs::create_dir(folder.join(".saga-window.update")).unwrap();

    let refused = install(&folder, b"cli", b"window");

    assert!(refused.unwrap_err().to_string().starts_with("cannot write "));
    assert_eq!(std::fs::read(folder.join("saga")).unwrap(), b"old");
    assert_eq!(std::fs::read(folder.join("saga-window")).unwrap(), b"old");
    assert!(!folder.join(".saga.update").exists());
    std::fs::remove_dir_all(&folder).unwrap();
  }

  #[test]
  fn install_into_a_folder_it_cannot_write_changes_nothing() {
    let folder = folder("readonly");
    std::fs::write(folder.join("saga"), "old").unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();

    let refused = install(&folder, b"cli", b"window");

    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(refused.unwrap_err().to_string().starts_with(&format!("cannot write {}", folder.display())));
    assert_eq!(std::fs::read(folder.join("saga")).unwrap(), b"old");
    std::fs::remove_dir_all(&folder).unwrap();
  }

  const LATEST: &str = "https://api.github.com/repos/owner/saga/releases/latest";
  const ARCHIVE: &str = "https://example.test/saga-linux-x86_64.tar.gz";
  const DIGEST: &str = "https://example.test/saga-linux-x86_64.tar.gz.sha256";

  fn latest(tag: &str, assets: &[(&str, &str)]) -> Vec<u8> {
    let assets: Vec<_> = assets.iter().map(|(name, url)| serde_json::json!({ "name": name, "browser_download_url": url })).collect();
    serde_json::json!({ "tag_name": tag, "assets": assets }).to_string().into_bytes()
  }

  fn build() -> Build<'static> {
    Build {
      tag: Some("v0.1.48"),
      repository: Some("owner/saga"),
    }
  }

  fn both() -> Vec<(&'static str, &'static str)> {
    vec![("saga-linux-x86_64.tar.gz", ARCHIVE), ("saga-linux-x86_64.tar.gz.sha256", DIGEST)]
  }

  #[test]
  fn the_latest_release_already_installed_changes_nothing() {
    let folder = folder("latest");
    let fetch = |url: &str| match url {
      LATEST => Ok(latest("v0.1.48", &both())),
      _ => Err(anyhow::Error::msg("unexpected")),
    };

    let printed = update_from(build(), &folder, &fetch).unwrap();

    assert_eq!(printed, "saga v0.1.48 is the latest release");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    std::fs::remove_dir_all(&folder).unwrap();
  }

  #[test]
  fn a_newer_release_replaces_both_binaries() {
    let folder = folder("newer");
    std::fs::write(folder.join("saga"), "old").unwrap();
    std::fs::write(folder.join("saga-window"), "old").unwrap();
    let bytes = archive(&[("saga", b"cli"), ("saga-window", b"window")]);
    let published = format!("{}  saga-linux-x86_64.tar.gz\n", hex(&bytes));
    let fetch = |url: &str| match url {
      LATEST => Ok(latest("v0.1.49", &both())),
      ARCHIVE => Ok(bytes.clone()),
      DIGEST => Ok(published.clone().into_bytes()),
      _ => Err(anyhow::Error::msg("unexpected")),
    };

    let printed = update_from(build(), &folder, &fetch).unwrap();

    assert_eq!(printed, "updated saga v0.1.48 to v0.1.49");
    assert_eq!(std::fs::read(folder.join("saga")).unwrap(), b"cli");
    assert_eq!(std::fs::read(folder.join("saga-window")).unwrap(), b"window");
    std::fs::remove_dir_all(&folder).unwrap();
  }

  #[test]
  fn an_archive_not_matching_its_digest_writes_nothing() {
    let folder = folder("digest");
    std::fs::write(folder.join("saga"), "old").unwrap();
    let bytes = archive(&[("saga", b"cli"), ("saga-window", b"window")]);
    let fetch = |url: &str| match url {
      LATEST => Ok(latest("v0.1.49", &both())),
      ARCHIVE => Ok(bytes.clone()),
      DIGEST => Ok(format!("{}\n", hex(b"other")).into_bytes()),
      _ => Err(anyhow::Error::msg("unexpected")),
    };

    let refused = update_from(build(), &folder, &fetch).unwrap_err();

    assert_eq!(refused.to_string(), "the downloaded archive does not match its published SHA-256");
    assert_eq!(std::fs::read(folder.join("saga")).unwrap(), b"old");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    std::fs::remove_dir_all(&folder).unwrap();
  }

  #[test]
  fn a_failed_request_is_refused_with_its_reason() {
    let folder = folder("unreachable");
    let fetch = |_: &str| Err(anyhow::Error::msg("connection refused"));

    let refused = update_from(build(), &folder, &fetch).unwrap_err();

    assert_eq!(refused.to_string(), "cannot reach the latest release: connection refused");
    std::fs::remove_dir_all(&folder).unwrap();
  }

  #[test]
  fn a_release_lacking_the_digest_is_refused_naming_it() {
    let folder = folder("asset");
    let fetch = |url: &str| match url {
      LATEST => Ok(latest("v0.1.49", &[("saga-linux-x86_64.tar.gz", ARCHIVE)])),
      _ => Err(anyhow::Error::msg("unexpected")),
    };

    let refused = update_from(build(), &folder, &fetch).unwrap_err();

    assert_eq!(refused.to_string(), "release v0.1.49 has no saga-linux-x86_64.tar.gz.sha256");
    std::fs::remove_dir_all(&folder).unwrap();
  }
}

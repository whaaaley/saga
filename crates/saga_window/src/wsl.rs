use crate::watch::Batch;
use saga_format::heard::{Heard, Wanted, changed_agent_logs, changed_projects};
use saga_format::watching::Ask;
use std::path::{Path, PathBuf};

const MARK: &str = "saga-window asks";
const ASKED: &str = r#"printf '%s\n' "saga-window asks" "$WSL_DISTRO_NAME" "$PATH" "$HOME" "$XDG_CONFIG_HOME" "$XDG_STATE_HOME" "$XDG_RUNTIME_DIR""#;
const NOT_FOUND: i32 = 127;
const REFUSED: i32 = 2;

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Inside {
  pub(crate) distribution: String,
  pub(crate) path: String,
  pub(crate) home: Option<PathBuf>,
  pub(crate) config_home: Option<PathBuf>,
  pub(crate) state_home: Option<PathBuf>,
  pub(crate) runtime: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) enum Trouble {
  NotInstalled,
  NoDistribution(String),
  DidNotStart(String),
  NoSaga(String),
  OldSaga(String),
  Said(String),
  Stopped,
}

pub(crate) enum Ran<'a> {
  Missing,
  Exited { code: i32, stdout: &'a str, stderr: &'a str },
}

impl Trouble {
  pub(crate) fn line(&self) -> String {
    match self {
      Trouble::NotInstalled => String::from("WSL is not installed: run wsl --install in a Windows terminal, then start saga-window again"),
      Trouble::NoDistribution(name) => format!("WSL has no distribution named {}: wsl --list shows the ones it has", name),
      Trouble::DidNotStart(said) => format!("WSL did not start: {}", said),
      Trouble::NoSaga(distribution) => format!("Saga is not installed inside {}: install it there, then start saga-window again", distribution),
      Trouble::OldSaga(distribution) => format!("Saga inside {} is too old for this window: install the same release of both", distribution),
      Trouble::Said(line) => line.clone(),
      Trouble::Stopped => String::from("WSL stopped: close the window and start saga-window again"),
    }
  }
}

fn owned(words: &[&str]) -> Vec<String> {
  words.iter().map(|word| String::from(*word)).collect()
}

pub(crate) fn chosen(args: &[String]) -> Result<(Option<String>, Vec<String>), String> {
  let mut rest = args.to_vec();
  let Some(at) = rest.iter().position(|arg| arg == "--distribution") else { return Ok((None, rest)) };
  rest.remove(at);
  if at == rest.len() {
    return Err(String::from("--distribution names no distribution"));
  }
  let name = rest.remove(at);
  Ok((Some(name), rest))
}

pub(crate) fn asking(distribution: Option<&str>) -> Vec<String> {
  let mut arguments = distribution.map(|name| owned(&["--distribution", name])).unwrap_or_default();
  arguments.extend(owned(&["--cd", "~", "--exec", "sh", "-c", r#"exec "${SHELL:-sh}" -lc "$0""#, ASKED]));
  arguments
}

pub(crate) fn answered(ran: Ran, distribution: Option<&str>) -> Result<Inside, Trouble> {
  let Ran::Exited { code, stdout, stderr } = ran else { return Err(Trouble::NotInstalled) };
  let mut lines = stdout.lines().skip_while(|line| *line != MARK).skip(1);
  let mut next = || lines.next().map(String::from);
  if let (0, Some(name), Some(path)) = (code, next(), next()) {
    let mut folder = || next().filter(|line| line.starts_with('/')).map(PathBuf::from);
    return Ok(Inside {
      distribution: name,
      path,
      home: folder(),
      config_home: folder(),
      state_home: folder(),
      runtime: folder(),
    });
  }
  let said = format!("{}\n{}", stdout, stderr);
  if said.contains("--install") {
    return Err(Trouble::NotInstalled);
  }
  if let Some(name) = distribution.filter(|_| said.contains("WSL_E_DISTRO_NOT_FOUND")) {
    return Err(Trouble::NoDistribution(String::from(name)));
  }
  let last = said.lines().map(str::trim).rfind(|line| !line.is_empty()).map_or_else(|| format!("it exited with {}", code), String::from);
  Err(Trouble::DidNotStart(last))
}

pub(crate) fn command(inside: Option<&Inside>, project: &str, program: &str, args: &[&str]) -> Option<Vec<String>> {
  let inside = inside?;
  let mut arguments = owned(&["--distribution", &inside.distribution, "--cd", project, "--exec", "env"]);
  arguments.push(format!("PATH={}", inside.path));
  let folders = [("XDG_CONFIG_HOME", &inside.config_home), ("XDG_STATE_HOME", &inside.state_home), ("XDG_RUNTIME_DIR", &inside.runtime)];
  for (name, folder) in folders {
    arguments.extend(folder.iter().map(|folder| format!("{}={}", name, linux(folder))));
  }
  arguments.push(String::from(program));
  arguments.extend(owned(args));
  Some(arguments)
}

pub(crate) fn watch_trouble(inside: &Inside, was_ready: bool, code: Option<i32>, stderr: &str) -> Trouble {
  match code {
    Some(NOT_FOUND) if !was_ready => Trouble::NoSaga(inside.distribution.clone()),
    Some(REFUSED) if !was_ready && stderr.starts_with("saga: usage:") => Trouble::OldSaga(inside.distribution.clone()),
    Some(REFUSED) if !was_ready => Trouble::Said(String::from(stderr.lines().next().unwrap_or_default())),
    _ => Trouble::Stopped,
  }
}

pub(crate) fn not_found(code: Option<i32>, stderr: &str) -> bool {
  code == Some(NOT_FOUND) && stderr.starts_with("env: ")
}

pub(crate) fn linux(path: &Path) -> String {
  path.to_string_lossy().replace('\\', "/")
}

#[derive(Default)]
pub(crate) struct Remote {
  wanted: Vec<(PathBuf, Wanted)>,
  asked: Vec<PathBuf>,
  gained: Vec<PathBuf>,
}

impl Remote {
  pub(crate) fn set(&mut self, sets: impl IntoIterator<Item = (PathBuf, Vec<Wanted>)>) -> Vec<Ask> {
    for (project, wanted) in sets {
      let gained: Vec<&Wanted> = wanted.iter().filter(|want| !self.wanted.iter().any(|(found, had)| *found == project && had == *want)).collect();
      let already_told = !gained.is_empty() && gained.iter().all(|want| self.asked.contains(&want.folder));
      if already_told && !self.gained.contains(&project) {
        self.gained.push(project.clone());
      }
      self.wanted.retain(|(found, _)| *found != project);
      self.wanted.extend(wanted.into_iter().map(|want| (project.clone(), want)));
    }
    let mut folders: Vec<PathBuf> = self.wanted.iter().map(|(_, want)| want.folder.clone()).collect();
    folders.sort();
    folders.dedup();
    let inside = |folder: &PathBuf| PathBuf::from(linux(folder));
    let mut asks: Vec<Ask> = self.asked.iter().filter(|folder| !folders.contains(folder)).map(|folder| Ask::Done(inside(folder))).collect();
    asks.extend(folders.iter().filter(|folder| !self.asked.contains(folder)).map(|folder| Ask::Watch(inside(folder))));
    self.asked = folders;
    asks
  }

  pub(crate) fn batch(&mut self, heard: &[Heard]) -> Batch {
    let mut projects = std::mem::take(&mut self.gained);
    for project in changed_projects(&self.wanted, heard) {
      if !projects.contains(&project) {
        projects.push(project);
      }
    }
    Batch {
      projects,
      agent_logs: changed_agent_logs(&self.wanted, heard),
    }
  }
}

pub(crate) fn share(distribution: &str, path: &Path) -> String {
  format!(r"\\wsl.localhost\{}{}", distribution, path.to_string_lossy().replace('/', r"\"))
}

pub(crate) fn opens(link: &str) -> bool {
  let link = link.to_ascii_lowercase();
  ["http://", "https://"].iter().any(|scheme| link.strip_prefix(scheme).is_some_and(|rest| !rest.is_empty()))
}

#[cfg(test)]
mod tests {
  use super::*;

  const ANSWER: &str = "Welcome back\nsaga-window asks\nUbuntu\n/home/me/.cargo/bin:/usr/bin\n/home/me\n\n/home/me/state\n/run/user/1000\n";

  fn inside() -> Inside {
    Inside {
      distribution: String::from("Ubuntu"),
      path: String::from("/home/me/.cargo/bin:/usr/bin"),
      home: Some(PathBuf::from("/home/me")),
      config_home: None,
      state_home: Some(PathBuf::from("/home/me/state")),
      runtime: Some(PathBuf::from("/run/user/1000")),
    }
  }

  fn exited<'a>(code: i32, stdout: &'a str, stderr: &'a str) -> Ran<'a> {
    Ran::Exited { code, stdout, stderr }
  }

  #[test]
  fn the_first_call_asks_the_login_shell_of_the_chosen_distribution() {
    let named = asking(Some("Debian"));
    let default = asking(None);

    assert_eq!(named[..2], ["--distribution", "Debian"]);
    assert_eq!(named[2..], default);
    assert_eq!(default[..5], ["--cd", "~", "--exec", "sh", "-c"]);
    assert!(default[5].contains("SHELL") && default[5].contains(" -lc "), "{:?}", default);
  }

  #[cfg(unix)]
  #[test]
  fn the_first_calls_words_print_what_is_read_back() {
    let asked = asking(None);
    let mut command = std::process::Command::new(&asked[3]);
    command
      .args(&asked[4..])
      .env_clear()
      .env("SHELL", "/bin/sh")
      .env("WSL_DISTRO_NAME", "Ubuntu")
      .env("PATH", "/usr/bin:/bin")
      .env("HOME", "/nowhere")
      .env("XDG_STATE_HOME", "/nowhere/state");

    let output = command.output().unwrap();
    let found = answered(exited(output.status.code().unwrap(), &String::from_utf8_lossy(&output.stdout), ""), None).unwrap();

    assert_eq!((found.distribution.as_str(), found.home, found.config_home), ("Ubuntu", Some(PathBuf::from("/nowhere")), None));
    assert_eq!((found.state_home, found.runtime), (Some(PathBuf::from("/nowhere/state")), None));
    assert!(found.path.contains("/bin"), "{}", found.path);
  }

  #[test]
  fn the_answer_is_read_after_whatever_the_login_shell_prints() {
    assert_eq!(answered(exited(0, ANSWER, ""), None), Ok(inside()));
  }

  #[test]
  fn each_failed_start_says_what_to_do() {
    let missing = "WSL is not installed: run wsl --install in a Windows terminal, then start saga-window again";
    let said = |ran, distribution| answered(ran, distribution).unwrap_err().line();

    assert_eq!(said(Ran::Missing, None), missing);
    assert_eq!(said(exited(1, "You can install by running 'wsl.exe --install'.\r\n", ""), None), missing);
    let unknown = "There is no distribution with the supplied name.\r\nError code: Wsl/Service/WSL_E_DISTRO_NOT_FOUND\r\n";
    assert_eq!(said(exited(-1, unknown, ""), Some("Debian")), "WSL has no distribution named Debian: wsl --list shows the ones it has");
    assert_eq!(said(exited(1, "", "The service cannot be started.\r\n\r\n"), None), "WSL did not start: The service cannot be started.");
    assert_eq!(said(exited(7, "", ""), None), "WSL did not start: it exited with 7");
    assert_eq!(said(exited(0, "no mark\n", ""), None), "WSL did not start: no mark");
  }

  #[test]
  fn a_watch_that_ends_says_why() {
    let line = |ready, code, stderr| watch_trouble(&inside(), ready, code, stderr).line();

    assert_eq!(
      line(false, Some(127), "env: 'saga': No such file or directory\n"),
      "Saga is not installed inside Ubuntu: install it there, then start saga-window again"
    );
    assert_eq!(line(false, Some(2), "saga: usage: saga --version | init\n"), "Saga inside Ubuntu is too old for this window: install the same release of both");
    assert_eq!(line(false, Some(2), "saga: /nowhere is not a folder\n\nhint: x\n"), "saga: /nowhere is not a folder");
    for (ready, code) in [(true, Some(127)), (true, Some(2)), (true, Some(0)), (true, None), (false, None), (false, Some(1))] {
      assert_eq!(line(ready, code, ""), "WSL stopped: close the window and start saga-window again");
    }
  }

  #[test]
  fn a_command_runs_in_its_project_with_the_login_shells_folders_and_no_shell() {
    let found = command(Some(&inside()), "/home/me/a b", "saga", &["reject", "--id", "1", "$(rm x); \"y\""]);

    let expected = [
      "--distribution",
      "Ubuntu",
      "--cd",
      "/home/me/a b",
      "--exec",
      "env",
      "PATH=/home/me/.cargo/bin:/usr/bin",
      "XDG_STATE_HOME=/home/me/state",
      "XDG_RUNTIME_DIR=/run/user/1000",
      "saga",
      "reject",
      "--id",
      "1",
      "$(rm x); \"y\"",
    ];
    assert_eq!(found.unwrap(), expected);
  }

  #[test]
  fn nothing_runs_while_no_distribution_was_entered() {
    assert_eq!(command(None, "/home/me", "saga", &["status"]), None);
  }

  #[test]
  fn a_path_inside_is_read_through_the_share() {
    assert_eq!(share("Ubuntu-24.04", Path::new("/home/me/a b/run.log")), r"\\wsl.localhost\Ubuntu-24.04\home\me\a b\run.log");
  }

  #[test]
  fn only_a_web_link_opens() {
    for link in ["https://example.com/1", "http://example.com", "HTTPS://example.com"] {
      assert!(opens(link), "{}", link);
    }
    for link in ["file:///c:/windows/system32/calc.exe", "calc.exe", "ms-settings:", "https://", "javascript:alert(1)", ""] {
      assert!(!opens(link), "{}", link);
    }
  }

  #[test]
  fn the_distribution_is_taken_from_the_arguments() {
    let args = |words: &[&str]| owned(words);

    assert_eq!(chosen(&args(&["/a", "--distribution", "Debian", "/b"])), Ok((Some(String::from("Debian")), args(&["/a", "/b"]))));
    assert_eq!(chosen(&args(&["--all"])), Ok((None, args(&["--all"]))));
    assert_eq!(chosen(&args(&["--distribution"])), Err(String::from("--distribution names no distribution")));
  }

  fn wants(folder: &str) -> Wanted {
    Wanted { folder: PathBuf::from(folder), name: None }
  }

  fn changed(folder: &str, name: &str) -> Heard {
    Heard::Changed {
      folder: PathBuf::from(folder),
      name: String::from(name),
    }
  }

  #[test]
  fn only_a_folder_no_project_asked_for_yet_is_asked_for() {
    let mut remote = Remote::default();
    let (a, b) = (PathBuf::from("/a"), PathBuf::from("/b"));
    let watch = |folder: &str| Ask::Watch(PathBuf::from(folder));

    assert_eq!(remote.set([(a.clone(), vec![wants("/a/.saga"), wants("/shared")])]), vec![watch("/a/.saga"), watch("/shared")]);
    assert_eq!(remote.batch(&[]), Batch::default());

    assert_eq!(remote.set([(b.clone(), vec![wants("/shared")])]), Vec::new());
    assert_eq!(remote.batch(&[changed("/shared", "x")]).projects, vec![b.clone(), a.clone()]);
    assert_eq!(remote.batch(&[]), Batch::default());

    assert_eq!(remote.set([(a, vec![wants("/shared")])]), vec![Ask::Done(PathBuf::from("/a/.saga"))]);
    assert_eq!(remote.set([(b, Vec::new())]), Vec::new());
  }

  #[test]
  fn a_change_told_by_wsl_is_read_by_its_projects() {
    let mut remote = Remote::default();
    let (a, b) = (PathBuf::from("/a"), PathBuf::from("/b"));
    remote.set([(a.clone(), vec![wants("/a/.saga/agents"), wants("/shared")]), (b.clone(), vec![wants("/shared")])]);

    let shared = remote.batch(&[changed("/shared", "x")]);
    let log = remote.batch(&[changed("/a/.saga/agents", "plan.log")]);
    let unnamed = remote.batch(&[changed("/a/.saga/agents", "")]);

    assert_eq!(shared.projects, vec![a.clone(), b]);
    assert_eq!((log.projects, log.agent_logs), (Vec::new(), vec![(a.clone(), String::from("plan"))]));
    assert_eq!(unnamed.projects, vec![a]);
  }

  #[test]
  fn a_path_joined_on_windows_goes_inside_with_plain_slashes() {
    assert_eq!(linux(Path::new(r"/home/me\.saga\state")), "/home/me/.saga/state");
  }

  #[test]
  fn only_the_word_of_env_means_a_missing_program() {
    assert!(not_found(Some(127), "env: 'git': No such file or directory\n"));
    assert!(!not_found(Some(127), "sh: 1: x: not found\n") && !not_found(Some(1), "env: x") && !not_found(None, ""));
  }
}

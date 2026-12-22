use crate::tabs::SagaTab;
use crate::{projects, version};
use saga_format::stream::{EventLog, Press};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

pub(crate) fn socket_path(runtime: Option<&std::ffi::OsStr>, all: bool, projects: &[PathBuf]) -> Option<PathBuf> {
  let name = if all { String::from("saga-window.sock") } else { format!("saga-window-{:016x}.sock", project_set_hash(projects)) };
  runtime.map(|folder| Path::new(folder).join(name))
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Asked {
  pub(crate) projects: Vec<PathBuf>,
  pub(crate) preview: Option<(PathBuf, String)>,
}

const PREVIEW_MARK: u8 = 1;

pub(crate) fn preview_bytes(project: &Path, saga: &str) -> Vec<u8> {
  let mut bytes = vec![PREVIEW_MARK];
  bytes.extend_from_slice(saga.as_bytes());
  bytes.push(0);
  bytes.extend_from_slice(project.as_os_str().as_bytes());
  bytes.push(0);
  bytes
}

pub(crate) fn asked(bytes: &[u8]) -> Asked {
  let Some(rest) = bytes.strip_prefix(&[PREVIEW_MARK]) else {
    return Asked {
      projects: projects::listed_projects(bytes),
      preview: None,
    };
  };
  let mut parts = rest.splitn(2, |byte| *byte == 0);
  let saga = String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
  let projects = projects::listed_projects(parts.next().unwrap_or_default());
  let preview = projects.first().cloned().filter(|_| !saga.is_empty()).map(|project| (project, saga));
  Asked { projects, preview }
}

pub(crate) fn preview_sockets(runtime: Option<&std::ffi::OsStr>, project: &Path) -> Vec<PathBuf> {
  let alone = [project.to_path_buf()];
  [socket_path(runtime, true, &[]), socket_path(runtime, false, &alone)].into_iter().flatten().collect()
}

pub(crate) fn project_set_hash(projects: &[PathBuf]) -> u64 {
  let mut sorted: Vec<&PathBuf> = projects.iter().collect();
  sorted.sort();
  sorted.dedup();
  let mut hash: u64 = 0xcbf29ce484222325;
  for project in sorted {
    for byte in project.as_os_str().as_bytes().iter().chain(std::iter::once(&0)) {
      hash ^= u64::from(*byte);
      hash = hash.wrapping_mul(0x100000001b3);
    }
  }
  hash
}

pub(crate) fn listen(path: &Path) -> std::io::Result<UnixListener> {
  let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path.with_extension("lock"))?;
  lock.lock()?;
  match UnixListener::bind(path) {
    Err(error) if error.kind() == ErrorKind::AddrInUse => {
      let refused = match UnixStream::connect(path) {
        Ok(_) => return Err(error),
        Err(connecting) => connecting.kind() == ErrorKind::ConnectionRefused,
      };
      let is_socket = fs::symlink_metadata(path)?.file_type().is_socket();
      if !refused || !is_socket {
        return Err(std::io::Error::new(ErrorKind::AlreadyExists, format!("{} is not a window's socket", path.display())));
      }
      fs::remove_file(path)?;
      UnixListener::bind(path)
    }
    bound => bound,
  }
}

pub(crate) const RESEND_FOR: Duration = Duration::from_secs(30);

pub(crate) fn launch_bytes(projects: &[PathBuf], previewing: Option<(&Path, &str)>) -> Vec<u8> {
  if let Some((project, saga)) = previewing {
    return preview_bytes(project, saga);
  }
  let mut bytes = Vec::new();
  for project in projects {
    bytes.extend_from_slice(project.as_os_str().as_bytes());
    bytes.push(0);
  }
  bytes
}

pub(crate) fn send_bytes(path: &Path, bytes: &[u8]) -> bool {
  let Ok(first) = UnixStream::connect(path) else { return false };
  let started = std::time::Instant::now();
  let mut connected = Ok(first);
  loop {
    if let Ok(stream) = connected
      && answered(stream, bytes)
    {
      return true;
    }
    if started.elapsed() >= RESEND_FOR {
      return false;
    }
    std::thread::sleep(Duration::from_millis(100));
    connected = UnixStream::connect(path);
  }
}

pub(crate) fn answered(mut stream: UnixStream, bytes: &[u8]) -> bool {
  let written = stream.write_all(bytes).and_then(|_| stream.shutdown(std::net::Shutdown::Write));
  let timed = stream.set_read_timeout(Some(RESEND_FOR));
  let mut answer = [0u8; 1];
  written.is_ok() && timed.is_ok() && stream.read(&mut answer).is_ok_and(|count| count == 1)
}

pub(crate) fn with_requested(watched: &[PathBuf], requested: Vec<PathBuf>) -> Vec<PathBuf> {
  let mut projects = watched.to_vec();
  for project in requested {
    if !projects.contains(&project) {
      projects.push(project);
    }
  }
  projects
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Filed {
  pub(crate) id: String,
  pub(crate) tool: String,
  pub(crate) kind: String,
  pub(crate) title: String,
  pub(crate) detail: String,
  pub(crate) saga: String,
}

pub(crate) fn state_home() -> Option<PathBuf> {
  let registry = projects::registry_under(std::env::var_os("XDG_STATE_HOME").as_deref(), std::env::var_os("HOME").as_deref())?;
  registry.parent().and_then(Path::parent).map(Path::to_path_buf)
}

pub(crate) fn plain_tool(tool: &str) -> bool {
  !tool.is_empty() && tool.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-') && !tool.starts_with('-')
}

pub(crate) fn project_requests(project: &Path) -> Vec<Filed> {
  let Some(home) = state_home() else { return Vec::new() };
  requests_under(&home, project)
}

pub(crate) fn requests_under(home: &Path, project: &Path) -> Vec<Filed> {
  let relative = project.strip_prefix("/").unwrap_or(project);
  let mut found = Vec::new();
  if let Ok(tools) = fs::read_dir(home.join("saga/unlock").join(relative)) {
    for tool in tools.flatten() {
      let folder = tool.file_name().to_string_lossy().to_string();
      if plain_tool(&folder) {
        found.extend(requests_in(&tool.path(), &folder));
      }
    }
  }
  found
}

fn requests_in(folder: &Path, tool: &str) -> Vec<Filed> {
  let Ok(files) = fs::read_dir(folder) else { return Vec::new() };
  let mut paths: Vec<PathBuf> = files.flatten().map(|file| file.path()).filter(|path| path.extension().is_some_and(|extension| extension == "toml")).collect();
  paths.sort();
  let mut found = Vec::new();
  for path in paths {
    let Some(table) = fs::read_to_string(&path).ok().and_then(|text| text.parse::<toml::Table>().ok()) else { continue };
    let field = |name: &str| table.get(name).and_then(|value| value.as_str()).unwrap_or_default().to_string();
    let id = path.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
    if field("tool") != tool || id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
      continue;
    }
    found.push(Filed {
      id,
      tool: field("tool"),
      kind: field("kind"),
      title: field("title"),
      detail: field("detail"),
      saga: field("saga"),
    });
  }
  found
}

pub(crate) fn saga_request(requests: &[Filed], name: &str, kinds: &[&str]) -> Option<String> {
  let fits = |filed: &&Filed, kind: &str| filed.tool == "saga" && filed.saga == name && filed.kind == kind;
  kinds.iter().find_map(|kind| requests.iter().find(|filed| fits(filed, kind)).map(|filed| filed.id.clone()))
}

pub(crate) fn held_request(requests: &[Filed], name: &str, number: usize) -> Option<String> {
  let named = format!("{}: step {}. ", name, number);
  requests
    .iter()
    .find(|filed| filed.tool == "saga" && filed.saga == name && filed.kind == "sign-off" && filed.title.starts_with(&named))
    .map(|filed| filed.id.clone())
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct StripRow {
  pub(crate) project: PathBuf,
  pub(crate) filed: Filed,
  pub(crate) requests: Vec<Filed>,
  pub(crate) labels: (&'static str, &'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
  project: PathBuf,
  tool: String,
  kind: String,
}

impl Line {
  pub(crate) fn of(project: &Path, filed: &Filed) -> Line {
    Line {
      project: project.to_path_buf(),
      tool: filed.tool.clone(),
      kind: filed.kind.clone(),
    }
  }

  pub(crate) fn holds(&self, row: &StripRow) -> bool {
    row.project == self.project && row.filed.tool == self.tool && row.filed.kind == self.kind
  }
}

pub(crate) fn seen_only(batch: &[Filed], shown: &[String]) -> Vec<Filed> {
  batch.iter().filter(|filed| shown.contains(&filed.id)).cloned().collect()
}

pub(crate) fn decide_command(filed: &Filed, accept: bool) -> Vec<String> {
  let answer = if accept { "accept" } else { "reject" };
  vec![String::from("decide"), filed.id.clone(), String::from(answer)]
}

pub(crate) fn run_batch<T>(batch: &[T], mut press: impl FnMut(&T) -> bool) -> usize {
  batch.iter().take_while(|item| press(item)).count()
}

pub(crate) fn batch_presses(home: &Path, project: &Path, batch: &[Filed], accept: bool) -> Option<Vec<(Filed, Vec<String>)>> {
  batch.iter().map(|filed| Some((filed.clone(), with_key_under(home, project, &filed.tool, decide_command(filed, accept))?))).collect()
}

pub(crate) fn strip_rows(requests: &[(PathBuf, Vec<Filed>)], known: &[SagaTab]) -> Vec<StripRow> {
  let has_tab = |project: &Path, saga: &str| known.iter().any(|tab| tab.project == project && tab.saga == saga);
  let mut others = Vec::new();
  let mut drops = Vec::new();
  for (project, filed) in requests {
    for request in filed {
      let row = |labels| StripRow {
        project: project.clone(),
        filed: request.clone(),
        requests: vec![request.clone()],
        labels,
      };
      if request.tool != "saga" {
        let matches = |other: &&mut StripRow| &other.project == project && other.filed.tool == request.tool && other.filed.kind == request.kind;
        let like = others.iter_mut().find(matches);
        match like {
          Some(line) => {
            line.requests.push(request.clone());
            line.labels = ("Reject all", "Accept all");
          }
          None => others.push(row(("Reject", "Accept"))),
        }
      } else if request.tool == "saga" && request.kind == "drop" && !has_tab(project, &request.saga) && started(project, &request.saga) {
        drops.push(row(("Keep", "Drop")));
      } else if request.tool == "saga" && request.kind == "restore" && !started(project, &request.saga) {
        drops.push(row(("Leave", "Restore")));
      }
    }
  }
  others.extend(drops);
  others
}

pub(crate) type AskedRequest = (PathBuf, String, String);

pub(crate) fn asked_requests(requests: &[(PathBuf, Vec<Filed>)], known: &[SagaTab]) -> std::collections::HashSet<AskedRequest> {
  let asked = |row: StripRow| row.requests.into_iter().map(move |request| (row.project.clone(), request.tool, request.id));
  strip_rows(requests, known).into_iter().flat_map(asked).collect()
}

fn started(project: &Path, saga: &str) -> bool {
  project.join(".saga/state").join(format!("{}.toml", saga)).exists()
}

pub(crate) fn request_folder(home: &Path, project: &Path, tool: &str) -> PathBuf {
  let relative = project.strip_prefix("/").unwrap_or(project);
  home.join("saga/unlock").join(relative).join(tool)
}

pub(crate) fn press_line(millis: u128, fields: [&str; 6]) -> Press {
  Press::new(millis, fields)
}

pub(crate) fn dismissal_line(millis: u128, filed: &Filed) -> Press {
  press_line(millis, [&filed.tool, &filed.id, &filed.kind, &filed.title, "dismiss", "dismissed"])
}

pub(crate) fn press_outcome(run: &crate::parse::Run) -> String {
  match run {
    crate::parse::Run::Exited { code: 0, .. } => String::from("acted"),
    crate::parse::Run::Exited { code: 2, stderr, .. } if stderr.lines().next().is_some_and(|line| line.contains(" is stale")) => String::from("stale"),
    crate::parse::Run::Exited { stderr, .. } => format!("failed: {}", stderr.lines().next().unwrap_or_default()),
    crate::parse::Run::Failed(reason) => format!("failed: {}", reason),
    crate::parse::Run::NotFound => String::from("failed: not found"),
  }
}

pub(crate) fn append_press(home: &Path, project: &Path, press: &Press) -> std::io::Result<()> {
  EventLog::in_folder(&home.join("saga").join(project.strip_prefix("/").unwrap_or(project))).append(press)
}

pub(crate) fn pressed_request(project: &Path, command: &[String]) -> Option<Filed> {
  let id = command.get(1)?;
  project_requests(project).into_iter().find(|filed| filed.id == *id)
}

pub(crate) fn record_press(project: &Path, filed: Option<&Filed>, command: &[String], run: &crate::parse::Run) {
  let Some((id, answer)) = pressed(command) else { return };
  let Some(home) = state_home() else { return };
  let (tool, kind, title) = filed.map_or(("", "", ""), |filed| (filed.tool.as_str(), filed.kind.as_str(), filed.title.as_str()));
  let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis());
  let line = press_line(millis, [tool, id, kind, title, answer, &press_outcome(run)]);
  if let Err(error) = append_press(&home, project, &line) {
    eprintln!("warning: cannot write the press stream for {}: {}", project.display(), error);
  }
}

pub(crate) fn auto_accepted(run: &crate::parse::Run) -> std::collections::HashSet<String> {
  let crate::parse::Run::Exited { code: 0, stdout, .. } = run else { return Default::default() };
  stdout.lines().filter_map(|line| line.strip_suffix(" always")).map(String::from).collect()
}

pub(crate) fn auto_presses(always: &std::collections::HashSet<String>, requests: &[Filed], tried: &std::collections::HashSet<String>) -> Vec<Filed> {
  requests.iter().filter(|filed| always.contains(&format!("{}:{}", filed.tool, filed.kind)) && !tried.contains(&filed.id)).cloned().collect()
}

pub(crate) fn pressed(command: &[String]) -> Option<(&str, &str)> {
  match command {
    [verb, id, answer, ..] if verb == "decide" => Some((id, answer)),
    _ => None,
  }
}

pub(crate) fn record_dismissal(project: &Path, filed: &Filed) {
  let Some(home) = state_home() else { return };
  let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis());
  if let Err(error) = append_press(&home, project, &dismissal_line(millis, filed)) {
    eprintln!("warning: cannot write the press stream for {}: {}", project.display(), error);
  }
}

pub(crate) fn with_key(project: &Path, tool: &str, command: Vec<String>) -> Option<Vec<String>> {
  with_key_under(&state_home()?, project, tool, command)
}

pub(crate) fn with_key_under(home: &Path, project: &Path, tool: &str, command: Vec<String>) -> Option<Vec<String>> {
  let ["decide", id, ..] = command.iter().map(String::as_str).collect::<Vec<_>>()[..] else { return Some(command) };
  if tool == "saga" {
    return Some(command);
  }
  let folder = request_folder(home, project, tool);
  let Ok(key) = fs::read_to_string(folder.join(format!("{}.key", id))) else { return Some(command) };
  let mut keyed = command.clone();
  keyed.extend([String::from("--key"), key.trim().to_string()]);
  Some(keyed)
}

pub(crate) fn watched(given: &[PathBuf], registered: Vec<PathBuf>) -> Vec<PathBuf> {
  with_requested(given, registered.into_iter().filter(|project| !given.contains(project) && project.is_dir()).collect())
}

pub(crate) fn holds_current_saga(project: &Path) -> bool {
  let Ok(entries) = fs::read_dir(project.join(".saga/state")) else { return false };
  entries.flatten().any(|entry| {
    let path = entry.path();
    let started = path.extension().is_some_and(|extension| extension == "toml");
    started && path.file_stem().and_then(|stem| stem.to_str()).is_some_and(|name| version::declares_current_version(project, name))
  })
}

pub(crate) fn receive(listener: UnixListener, requests: mpsc::Sender<(Asked, UnixStream)>) {
  for connection in listener.incoming() {
    let Ok(mut stream) = connection else { continue };
    if stream.set_read_timeout(Some(Duration::from_secs(5))).is_err() {
      continue;
    }
    let mut bytes = Vec::new();
    if stream.read_to_end(&mut bytes).is_err() {
      continue;
    }
    if requests.send((asked(&bytes), stream)).is_err() {
      return;
    }
  }
}

pub(crate) fn answer(senders: Vec<UnixStream>) {
  for mut sender in senders {
    let _ = sender.write_all(b"\n");
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;
  use crate::version::SAGA_VERSION;
  use saga_format::stream::Line as _;
  use std::collections::HashSet;

  fn refused(stderr: &str) -> crate::parse::Run {
    let (stdout, stderr) = (String::new(), String::from(stderr));
    crate::parse::Run::Exited { code: 2, stdout, stderr }
  }

  #[test]
  fn a_preview_request_names_its_project_and_saga_and_a_plain_one_only_projects() {
    let project = PathBuf::from("/w/demo");
    let bytes = preview_bytes(&project, "other/plan.toml");

    assert_eq!(
      asked(&bytes),
      Asked {
        projects: vec![project.clone()],
        preview: Some((project, String::from("other/plan.toml")))
      }
    );
    assert_eq!(
      asked(b"/a\0/b\0"),
      Asked {
        projects: vec![PathBuf::from("/a"), PathBuf::from("/b")],
        preview: None
      }
    );
  }

  #[test]
  fn a_window_receives_a_preview_request_as_its_project_and_saga() {
    let path = fixtures::socket_folder("preview-request").join("window.sock");
    let listener = listen(&path).unwrap();
    let (requests, received) = mpsc::channel();
    std::thread::spawn(move || receive(listener, requests));
    let project = PathBuf::from("/w/demo");
    let sending = path.clone();
    let sent = std::thread::spawn(move || send_bytes(&sending, &preview_bytes(&project, "export")));

    let (asked, stream) = received.recv_timeout(Duration::from_secs(10)).unwrap();
    answer(vec![stream]);

    assert!(sent.join().unwrap());
    assert_eq!(asked.preview, Some((PathBuf::from("/w/demo"), String::from("export"))));
  }

  #[test]
  fn a_launch_that_finds_a_window_bound_since_its_preview_was_sent_asks_it_for_the_preview() {
    let project = PathBuf::from("/w/demo");

    assert_eq!(
      (launch_bytes(std::slice::from_ref(&project), Some((&project, "export"))), launch_bytes(std::slice::from_ref(&project), None)),
      (preview_bytes(&project, "export"), b"/w/demo\0".to_vec())
    );
  }

  #[test]
  fn a_preview_asks_the_all_window_first_then_the_window_of_its_project_alone() {
    let runtime = std::ffi::OsStr::new("/run/user/1000");
    let project = PathBuf::from("/w/demo");
    let alone = socket_path(Some(runtime), false, std::slice::from_ref(&project)).unwrap();

    assert_eq!(preview_sockets(Some(runtime), &project), vec![PathBuf::from("/run/user/1000/saga-window.sock"), alone]);
    assert_eq!(preview_sockets(None, &project), Vec::<PathBuf>::new());
  }

  #[test]
  fn a_press_line_holds_seven_tab_separated_fields() {
    let fields = ["decide", "ab12", "accept", "a\tb\nc\rd", "accept", "acted"];

    assert_eq!(press_line(5, fields).to_line(), "5\tdecide\tab12\taccept\ta b c d\taccept\tacted\n");
  }

  #[test]
  fn a_dismissed_dialog_records_its_request_with_answer_dismiss() {
    let filed = Filed {
      id: String::from("ab12"),
      tool: String::from("other"),
      kind: String::from("accept"),
      title: String::from("t"),
      detail: String::new(),
      saga: String::new(),
    };

    assert_eq!(dismissal_line(7, &filed).to_line(), "7\tother\tab12\taccept\tt\tdismiss\tdismissed\n");
  }

  #[test]
  fn a_decide_command_presses_its_request_with_its_answer() {
    let command: Vec<String> = ["decide", "ab12", "accept", "--key", "k"].map(String::from).to_vec();

    assert_eq!(pressed(&command), Some(("ab12", "accept")));
  }

  #[test]
  fn the_drop_closing_a_complete_saga_is_no_press() {
    let command: Vec<String> = ["drop", "--reason", "complete", "--run", "4", "demo"].map(String::from).to_vec();

    assert_eq!(pressed(&command), None);
  }

  #[test]
  fn a_tool_exiting_zero_acted() {
    assert_eq!(press_outcome(&fixtures::exited(0, "")), "acted");
  }

  #[test]
  fn a_stale_refusal_is_stale() {
    assert_eq!(press_outcome(&refused("saga: request ab12 is stale: the window shows the current one\n")), "stale");
  }

  #[test]
  fn any_other_refusal_failed_with_its_first_line() {
    assert_eq!(press_outcome(&refused("saga: that key is not request ab12's\nhint: x\n")), "failed: saga: that key is not request ab12's");
  }

  #[test]
  fn presses_append_to_the_projects_stream_in_sagas_state_folder() {
    let home = fixtures::socket_folder("press-stream");

    append_press(&home, Path::new("/work/demo"), &press_line(1, ["saga", "a", "sign-off", "t", "accept", "acted"])).unwrap();
    append_press(&home, Path::new("/work/demo"), &press_line(2, ["saga", "b", "sign-off", "t", "reject", "acted"])).unwrap();

    let written = std::fs::read_to_string(home.join("saga/work/demo/presses.log")).unwrap_or_default();
    assert_eq!(written, "1\tsaga\ta\tsign-off\tt\taccept\tacted\n2\tsaga\tb\tsign-off\tt\treject\tacted\n");
  }

  #[test]
  fn other_requests_are_read_from_sagas_unlock_folder_where_other_files_them() {
    let home = fixtures::socket_folder("other-requests");
    let folder = home.join("saga/unlock/work/demo/other");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("ab12.key"), "00\n").unwrap();
    std::fs::write(folder.join("ab12.toml"), "tool = \"other\"\nkind = \"answer-changed\"\ntitle = \"a.ts changed\"\ndetail = \"was x\"\n").unwrap();

    let found = requests_under(&home, Path::new("/work/demo"));
    let _ = std::fs::remove_dir_all(&home);

    let ids: Vec<(String, String)> = found.iter().map(|filed| (filed.tool.clone(), filed.id.clone())).collect();
    assert_eq!(ids, vec![(String::from("other"), String::from("ab12"))]);
  }

  #[test]
  fn an_other_key_is_read_from_sagas_unlock_folder_as_any_tools_is() {
    let folder = request_folder(Path::new("/state"), Path::new("/work/demo"), "other");

    assert_eq!(folder, PathBuf::from("/state/saga/unlock/work/demo/other"));
  }

  #[test]
  fn another_tools_key_is_read_from_sagas_unlock_folder() {
    let folder = request_folder(Path::new("/state"), Path::new("/work/demo"), "saga");

    assert_eq!(folder, PathBuf::from("/state/saga/unlock/work/demo/saga"));
  }

  #[test]
  fn a_request_in_others_folder_naming_another_tool_is_left_out() {
    let home = fixtures::socket_folder("other-other-tool");
    let folder = home.join("saga/unlock/work/demo/other");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("ab12.key"), "00\n").unwrap();
    std::fs::write(folder.join("ab12.toml"), "tool = \"saga\"\nkind = \"drop\"\n").unwrap();

    let found = requests_under(&home, Path::new("/work/demo"));
    let _ = std::fs::remove_dir_all(&home);

    assert!(found.is_empty(), "{:?}", found);
  }

  fn filed(tool: &str, kind: &str, saga: &str) -> Filed {
    Filed {
      id: format!("{}{}", tool, saga),
      tool: String::from(tool),
      kind: String::from(kind),
      title: format!("{}: {}", saga, kind),
      detail: String::new(),
      saga: String::from(saga),
    }
  }

  fn tab(project: &str, saga: &str) -> SagaTab {
    SagaTab {
      project: PathBuf::from(project),
      saga: String::from(saga),
    }
  }

  #[test]
  fn the_strip_lists_another_tools_request_from_every_project_whichever_tab_is_shown() {
    let requests = vec![(PathBuf::from("/a"), vec![filed("other", "answer-changed", "")]), (PathBuf::from("/b"), vec![filed("other", "answer-changed", "")])];

    let rows = strip_rows(&requests, &[tab("/a", "plan"), tab("/b", "build")]);

    let projects: Vec<PathBuf> = rows.iter().map(|row| row.project.clone()).collect();
    assert_eq!(projects, vec![PathBuf::from("/a"), PathBuf::from("/b")]);
    assert_eq!(rows[1].labels, ("Reject", "Accept"));
  }

  #[test]
  fn the_strip_lists_a_tabless_sagas_drop_from_any_watched_project_with_keep_and_drop() {
    let project = fixtures::socket_folder("tabless-drop");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/old.toml"), "").unwrap();
    let requests = vec![(project.clone(), vec![filed("saga", "drop", "old")])];

    let rows = strip_rows(&requests, &[tab("/a", "old")]);
    let _ = std::fs::remove_dir_all(&project);

    let expected = StripRow {
      project,
      filed: filed("saga", "drop", "old"),
      requests: vec![filed("saga", "drop", "old")],
      labels: ("Keep", "Drop"),
    };
    assert_eq!(rows, vec![expected]);
  }

  #[test]
  fn the_strip_lists_a_restore_of_a_saga_not_started_with_leave_and_restore() {
    let project = fixtures::socket_folder("restore");
    let requests = vec![(project.clone(), vec![filed("saga", "restore", "old")])];

    let rows = strip_rows(&requests, &[tab("/a", "old")]);
    let _ = std::fs::remove_dir_all(&project);

    let labels: Vec<(&str, &str)> = rows.iter().map(|row| row.labels).collect();
    assert_eq!(labels, vec![("Leave", "Restore")]);
  }

  #[test]
  fn a_click_on_a_restore_row_presses_it_while_a_folded_tool_line_opens_the_dialog() {
    let project = fixtures::socket_folder("restore-click");
    let requests = vec![(
      project.clone(),
      vec![filed("saga", "restore", "old"), filed("saga", "restore", "older"), filed("probe", "changed", ""), filed("probe", "changed", "")],
    )];

    let rows = strip_rows(&requests, &[]);
    let _ = std::fs::remove_dir_all(&project);

    let opens: Vec<(&str, bool)> = rows.iter().map(|row| (row.labels.1, crate::sign_off::strip_click_opens_dialog(&row.requests))).collect();
    assert_eq!(opens, vec![("Accept all", true), ("Restore", false), ("Restore", false)]);
  }

  #[test]
  fn the_strip_leaves_out_the_restore_of_a_started_saga() {
    let project = fixtures::socket_folder("restore-started");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/old.toml"), "").unwrap();
    let requests = vec![(project.clone(), vec![filed("saga", "restore", "old")])];

    let rows = strip_rows(&requests, &[]);
    let _ = std::fs::remove_dir_all(&project);

    assert!(rows.is_empty(), "{:?}", rows);
  }

  #[test]
  fn the_strip_leaves_out_the_drop_of_a_saga_whose_state_is_gone() {
    let project = fixtures::socket_folder("gone-drop");
    let requests = vec![(project.clone(), vec![filed("saga", "drop", "old")])];

    let rows = strip_rows(&requests, &[]);
    let _ = std::fs::remove_dir_all(&project);

    assert!(rows.is_empty(), "{:?}", rows);
  }

  #[test]
  fn the_strip_leaves_out_the_drop_of_a_saga_with_a_tab_open_or_closed() {
    let requests = vec![(PathBuf::from("/a"), vec![filed("saga", "drop", "open"), filed("saga", "drop", "shut")])];

    let rows = strip_rows(&requests, &[tab("/a", "open"), tab("/a", "shut")]);

    assert!(rows.is_empty(), "{:?}", rows);
  }

  fn numbered(tool: &str, kind: &str, id: &str) -> Filed {
    Filed {
      id: String::from(id),
      ..filed(tool, kind, "")
    }
  }

  #[test]
  fn a_saga_sign_off_of_a_shown_tab_is_asked_on_its_row_alone_while_another_tool_s_request_is_asked_as_a_request() {
    let of = |tool: &str, kind: &str, id: &str| Filed {
      id: String::from(id),
      ..filed(tool, kind, "plan")
    };
    let requests = vec![(
      PathBuf::from("/a"),
      vec![of("saga", "sign-off", "s1"), of("saga", "begin", "b1"), of("saga", "accept", "a1"), of("saga", "drop", "d1"), of("other", "changed", "o1")],
    )];

    let asked = asked_requests(&requests, &[tab("/a", "plan")]);

    assert_eq!(asked, HashSet::from([(PathBuf::from("/a"), String::from("other"), String::from("o1"))]));
  }

  #[test]
  fn a_request_is_asked_as_a_request_exactly_when_the_strip_shows_it() {
    let requests = vec![(
      PathBuf::from("/a"),
      vec![numbered("saga", "sign-off", "s1"), numbered("saga", "restore", "r1"), numbered("other", "changed", "o1"), numbered("other", "changed", "o2")],
    )];

    let asked = asked_requests(&requests, &[]);
    let shown: HashSet<AskedRequest> = strip_rows(&requests, &[])
      .iter()
      .flat_map(|row| row.requests.iter().map(|request| (row.project.clone(), request.tool.clone(), request.id.clone())))
      .collect();

    assert_eq!((shown.contains(&(PathBuf::from("/a"), String::from("saga"), String::from("r1"))), asked), (true, shown));
  }

  #[test]
  fn a_saga_sign_off_sharing_its_id_with_another_tool_s_request_is_still_asked_on_its_row_alone() {
    let requests = vec![(PathBuf::from("/a"), vec![numbered("saga", "sign-off", "x1")]), (PathBuf::from("/b"), vec![numbered("other", "changed", "x1")])];

    let asked = asked_requests(&requests, &[tab("/a", "")]);

    assert_eq!(asked, HashSet::from([(PathBuf::from("/b"), String::from("other"), String::from("x1"))]));
  }

  #[test]
  fn two_requests_of_one_tool_and_kind_fold_into_one_line_with_accept_all() {
    let requests = vec![(PathBuf::from("/a"), vec![numbered("other", "changed", "a1"), numbered("other", "changed", "a2")])];

    let rows = strip_rows(&requests, &[]);

    assert_eq!(rows.len(), 1, "{:?}", rows);
    assert_eq!(rows[0].labels, ("Reject all", "Accept all"));
    let ids: Vec<&str> = rows[0].requests.iter().map(|filed| filed.id.as_str()).collect();
    assert_eq!(ids, vec!["a1", "a2"]);
  }

  #[test]
  fn a_tool_and_kind_with_one_request_keeps_its_own_line() {
    let requests = vec![(PathBuf::from("/a"), vec![numbered("other", "changed", "a1"), numbered("other", "unpinned", "a2")])];

    let rows = strip_rows(&requests, &[]);

    let labels: Vec<(&str, &str)> = rows.iter().map(|row| row.labels).collect();
    assert_eq!(labels, vec![("Reject", "Accept"), ("Reject", "Accept")]);
  }

  #[test]
  fn auto_accepted_reads_the_always_keys_of_a_clean_exit() {
    let read = fixtures::exited(0, "other:changed always\nsaga:begin always\n");

    let keys = auto_accepted(&read);

    assert_eq!(keys, ["other:changed", "saga:begin"].map(String::from).into_iter().collect());
  }

  #[test]
  fn auto_accepted_is_empty_when_the_read_fails() {
    let read = fixtures::exited(2, "saga:begin always\n");

    let keys = auto_accepted(&read);

    assert!(keys.is_empty());
  }

  #[test]
  fn auto_presses_picks_marked_kinds_not_yet_tried() {
    let always = ["other:changed".to_string()].into_iter().collect();
    let requests = vec![numbered("other", "changed", "a1"), numbered("other", "changed", "a2"), numbered("other", "other", "a3"), numbered("saga", "changed", "a4")];
    let tried = ["a1".to_string()].into_iter().collect();

    let pressed = auto_presses(&always, &requests, &tried);

    assert_eq!(pressed, vec![numbered("other", "changed", "a2")]);
  }

  #[test]
  fn like_requests_of_two_projects_fold_apart() {
    let a = vec![numbered("other", "changed", "a1"), numbered("other", "changed", "a2")];
    let b = vec![numbered("other", "changed", "b1"), numbered("other", "changed", "b2")];
    let requests = vec![(PathBuf::from("/a"), a), (PathBuf::from("/b"), b)];

    let rows = strip_rows(&requests, &[]);

    let groups: Vec<(PathBuf, Vec<&str>)> = rows.iter().map(|row| (row.project.clone(), row.requests.iter().map(|filed| filed.id.as_str()).collect())).collect();
    assert_eq!(groups, vec![(PathBuf::from("/a"), vec!["a1", "a2"]), (PathBuf::from("/b"), vec!["b1", "b2"])]);
  }

  #[test]
  fn a_batch_presses_each_request_in_order_and_stops_at_the_first_failure() {
    let batch = ["a1", "a2", "a3"];
    let mut pressed = Vec::new();

    let done = run_batch(&batch, |id| {
      pressed.push(*id);
      *id != "a2"
    });

    assert_eq!(pressed, vec!["a1", "a2"]);
    assert_eq!(done, 1);
  }

  #[test]
  fn a_running_batch_keeps_its_line_once_its_first_request_is_answered() {
    let before = vec![(PathBuf::from("/a"), vec![numbered("other", "changed", "a1"), numbered("other", "changed", "a2"), numbered("other", "changed", "a3")])];
    let line = Line::of(Path::new("/a"), &numbered("other", "changed", "a1"));
    let after = vec![(PathBuf::from("/a"), vec![numbered("other", "changed", "a2"), numbered("other", "changed", "a3")])];

    let rows = strip_rows(&after, &[]);

    assert!(strip_rows(&before, &[]).iter().any(|row| line.holds(row)));
    assert!(line.holds(&rows[0]), "{:?}", rows);
  }

  #[test]
  fn a_batch_presses_only_the_requests_its_dialog_showed() {
    let shown = vec![String::from("a1"), String::from("a2")];
    let now = vec![numbered("other", "changed", "a2"), numbered("other", "changed", "a3"), numbered("other", "changed", "a1")];

    let pressed: Vec<String> = seen_only(&now, &shown).iter().map(|filed| filed.id.clone()).collect();

    assert_eq!(pressed, vec!["a2", "a1"]);
  }

  #[test]
  fn a_saga_press_carries_no_key_even_beside_a_key_file() {
    let home = fixtures::socket_folder("saga-no-key");
    let folder = home.join("saga/unlock/work/demo/saga");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("ab12.key"), "00\n").unwrap();
    let command = ["decide", "ab12", "accept"].map(String::from).to_vec();

    let press = with_key_under(&home, Path::new("/work/demo"), "saga", command.clone());
    let _ = std::fs::remove_dir_all(&home);

    assert_eq!(press, Some(command));
  }

  #[test]
  fn each_press_of_a_batch_carries_its_own_requests_key() {
    let home = fixtures::socket_folder("batch-keys");
    let folder = home.join("saga/unlock/work/demo/other");
    std::fs::create_dir_all(&folder).unwrap();
    for (id, key) in [("a1", "11"), ("a2", "22")] {
      std::fs::write(folder.join(format!("{}.key", id)), format!("{}\n", key)).unwrap();
    }
    let batch = vec![numbered("other", "changed", "a1"), numbered("other", "changed", "a2")];

    let presses = batch_presses(&home, Path::new("/work/demo"), &batch, true);
    let _ = std::fs::remove_dir_all(&home);

    let presses = presses.expect("every key is readable");
    let commands: Vec<Vec<String>> = presses.iter().map(|(_, command)| command.clone()).collect();
    let keyed = |id: &str, key: &str| ["decide", id, "accept", "--key", key].map(String::from).to_vec();
    assert_eq!(commands, vec![keyed("a1", "11"), keyed("a2", "22")]);
  }

  #[test]
  fn the_strip_lists_another_tools_request_from_a_watched_project_with_no_saga() {
    let requests = vec![(PathBuf::from("/b"), vec![filed("other", "sign-off", "")])];

    let rows = strip_rows(&requests, &[tab("/a", "plan")]);

    assert_eq!(rows.len(), 1, "{:?}", rows);
  }

  #[test]
  fn the_strip_leaves_out_a_tabless_sagas_other_requests() {
    let kinds = ["sign-off", "accept", "begin", "drop-chapter"];
    let requests = vec![(PathBuf::from("/a"), kinds.iter().map(|kind| filed("saga", kind, "old")).collect())];

    let rows = strip_rows(&requests, &[]);

    assert!(rows.is_empty(), "{:?}", rows);
  }

  #[test]
  fn only_a_saga_file_declaring_the_current_version_is_shown() {
    let project = fixtures::socket_folder("versions");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/run.toml"), "# seal = x\nsaga = \"run.toml\"\n").unwrap();
    let declared = |text: &str| {
      std::fs::write(project.join("run.toml"), text).unwrap();
      version::declares_current_version(&project, "run")
    };

    let current = declared(&format!("version = {}\nname = \"Run\"\n", SAGA_VERSION));
    let missing = declared("name = \"Run\"\n");
    let outdated = declared(&format!("version = {}\nname = \"Run\"\n", SAGA_VERSION - 1));
    let _ = std::fs::remove_dir_all(&project);

    assert!(current);
    assert!(!missing);
    assert!(!outdated);
  }

  #[test]
  fn a_project_holding_only_sagas_of_another_version_is_left_out() {
    let project = fixtures::socket_folder("old-project");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/run.toml"), "saga = \"run.toml\"\n").unwrap();
    std::fs::write(project.join("run.toml"), "name = \"Run\"\n").unwrap();

    let held = holds_current_saga(&project);
    let _ = std::fs::remove_dir_all(&project);

    assert!(!held);
  }

  #[test]
  fn with_no_runtime_folder_no_window_is_shared() {
    assert_eq!(socket_path(None, true, &[]), None);
    let (a, b) = (PathBuf::from("/w/a"), PathBuf::from("/w/b"));
    let runtime = std::ffi::OsStr::new("/run/user/1000");
    let ab = socket_path(Some(runtime), false, &[a.clone(), b.clone()]);
    assert_eq!(ab, socket_path(Some(runtime), false, &[b.clone(), a.clone()]));
    assert_ne!(ab, socket_path(Some(runtime), false, std::slice::from_ref(&a)));
    assert_ne!(ab, socket_path(Some(runtime), true, &[a, b]));
  }

  #[test]
  fn a_stale_socket_is_replaced_by_a_listening_one() {
    let folder = fixtures::socket_folder("stale");
    let path = folder.join("saga-window.sock");
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::os::unix::net::UnixStream::connect(&path).is_ok() && std::time::Instant::now() < deadline {
      std::thread::sleep(Duration::from_millis(10));
    }

    let listened = listen(&path);
    let connected = std::os::unix::net::UnixStream::connect(&path);
    let _ = std::fs::remove_dir_all(&folder);

    assert!(listened.is_ok(), "{:?}", listened.err());
    assert!(connected.is_ok(), "{:?}", connected.err());
  }

  #[test]
  fn a_socket_another_window_answers_on_is_left_to_it() {
    let folder = fixtures::socket_folder("live");
    let path = folder.join("saga-window.sock");
    let live = std::os::unix::net::UnixListener::bind(&path).unwrap();
    live.set_nonblocking(true).unwrap();

    let listened = listen(&path);
    let connected = std::os::unix::net::UnixStream::connect(&path);
    let reached = live.accept().is_ok();
    let _ = std::fs::remove_dir_all(&folder);

    assert_eq!(listened.map(|_| ()).map_err(|error| error.kind()), Err(std::io::ErrorKind::AddrInUse));
    assert!(connected.is_ok());
    assert!(reached, "the running window no longer receives on its socket");
  }

  #[test]
  fn starters_racing_for_a_stale_socket_leave_exactly_one_listening() {
    let folder = fixtures::socket_folder("race");
    let path = folder.join("saga-window.sock");

    let winners: Vec<usize> = (0..20)
      .map(|_| {
        let _ = std::fs::remove_file(&path);
        drop(UnixListener::bind(&path).unwrap());
        let gate = std::sync::Arc::new(std::sync::Barrier::new(12));
        let starters: Vec<_> = (0..12)
          .map(|_| {
            let path = path.clone();
            let gate = gate.clone();
            std::thread::spawn(move || {
              gate.wait();
              listen(&path)
            })
          })
          .collect();
        let listened: Vec<_> = starters.into_iter().map(|starter| starter.join().unwrap()).collect();
        listened.iter().filter(|listener| listener.is_ok()).count()
      })
      .collect();
    let _ = std::fs::remove_dir_all(&folder);

    assert!(winners.iter().all(|count| *count == 1), "{:?}", winners);
  }

  #[test]
  fn a_file_at_the_socket_path_that_is_no_socket_is_left_as_it_is() {
    let folder = fixtures::socket_folder("regular");
    let path = folder.join("saga-window.sock");
    std::fs::write(&path, "user data").unwrap();

    let listened = listen(&path);
    let kept = std::fs::read_to_string(&path);
    let _ = std::fs::remove_dir_all(&folder);

    assert!(listened.is_err());
    assert_eq!(kept.unwrap(), "user data");
  }

  #[test]
  fn a_registered_project_holding_a_started_saga_is_watched_once_after_the_given_ones() {
    let folder = fixtures::socket_folder("registered");
    let started = |name: &str| {
      let project = folder.join(name);
      std::fs::create_dir_all(project.join(".saga/state")).unwrap();
      std::fs::write(project.join(".saga/state/one.toml"), "").unwrap();
      project
    };
    let (given, both, registered) = (started("given"), started("both"), started("registered"));

    let found = watched(&[given.clone(), both.clone()], vec![registered.clone(), both.clone(), registered.clone()]);
    let _ = std::fs::remove_dir_all(&folder);

    assert_eq!(found, vec![given, both, registered]);
  }

  #[test]
  fn a_request_names_each_project_ended_by_nul() {
    assert_eq!(projects::listed_projects(b"/a\0/b\nc\0"), vec![PathBuf::from("/a"), PathBuf::from("/b\nc")]);
  }

  #[test]
  fn a_requested_project_not_yet_watched_is_added_after_the_watched_ones() {
    let watched = vec![PathBuf::from("/a"), PathBuf::from("/b")];

    assert_eq!(with_requested(&watched, vec![PathBuf::from("/c")]), vec![PathBuf::from("/a"), PathBuf::from("/b"), PathBuf::from("/c")]);
  }

  #[test]
  fn a_requested_project_already_watched_is_skipped_and_a_repeat_added_once() {
    let watched = vec![PathBuf::from("/a")];
    let request = vec![PathBuf::from("/a"), PathBuf::from("/c"), PathBuf::from("/c")];

    assert_eq!(with_requested(&watched, request), vec![PathBuf::from("/a"), PathBuf::from("/c")]);
  }
}

#[cfg(test)]
mod request_tests {
  use super::*;

  #[test]
  fn a_bare_lowercase_name_is_a_plain_tool() {
    assert!(plain_tool("other"));
  }

  #[test]
  fn a_path_or_an_option_is_no_plain_tool() {
    assert!(!plain_tool("/tmp/evil"));
    assert!(!plain_tool("./evil"));
    assert!(!plain_tool("-x"));
    assert!(!plain_tool(""));
  }
}

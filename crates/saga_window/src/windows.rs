use crate::sound;
use crate::watch::{Batch, Batches, Sets, WATCH_IDLE};
use crate::wsl::{self, Inside, Ran, Remote, Trouble};
use saga_format::heard::Heard;
use saga_format::launch::Asked;
use saga_format::watching::{Ask, Event, ask_line, event_of};
use std::ffi::{OsStr, c_void};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Output, Stdio, exit};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::{env, ptr};

pub(crate) type Reply = Arc<Mutex<ChildStdin>>;
pub(crate) type Link = Option<(Reply, Receiver<Heard>)>;

pub(crate) const PLAYER: &str = "";
pub(crate) const PLAYER_NAME: &str = "Windows";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
const SND_NODEFAULT: u32 = 0x0002;
const SND_MEMORY: u32 = 0x0004;
const SW_SHOWNORMAL: i32 = 1;

#[link(name = "kernel32")]
unsafe extern "system" {
  fn AttachConsole(process: u32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
  fn ShellExecuteW(window: *mut c_void, verb: *const u16, file: *const u16, parameters: *const u16, folder: *const u16, show: i32) -> *mut c_void;
}

#[link(name = "winmm")]
unsafe extern "system" {
  fn PlaySoundW(sound: *const c_void, module: *mut c_void, flags: u32) -> i32;
}

static INSIDE: OnceLock<Inside> = OnceLock::new();
static TROUBLE: OnceLock<String> = OnceLock::new();

struct Watch {
  child: Child,
  asks: Reply,
  heard: Receiver<Heard>,
}

pub(crate) struct Shared {
  pub(crate) socket: Option<PathBuf>,
  pub(crate) received: Receiver<(Asked, Reply)>,
  pub(crate) link: Link,
}

fn told(trouble: &Trouble) {
  let line = trouble.line();
  eprintln!("{}", line);
  let _ = TROUBLE.set(line);
}

pub(crate) fn trouble() -> Option<String> {
  TROUBLE.get().cloned()
}

fn wsl_command() -> Command {
  let system = PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
  let mut command = Command::new(system.join(r"System32\wsl.exe"));
  let passed = env::var("WSLENV").ok().filter(|names| !names.is_empty()).map_or_else(|| String::from("SAGA_WINDOW"), |names| format!("{}:SAGA_WINDOW", names));
  command.current_dir(system).env("WSL_UTF8", "1").env("WSLENV", passed).env("SAGA_WINDOW", "1").creation_flags(CREATE_NO_WINDOW);
  command
}

fn asked(distribution: Option<&str>) -> Result<Inside, Trouble> {
  let output = wsl_command().args(wsl::asking(distribution)).stdin(Stdio::null()).output();
  match output {
    Err(error) if error.kind() == ErrorKind::NotFound => wsl::answered(Ran::Missing, distribution),
    Err(error) => Err(Trouble::DidNotStart(error.to_string())),
    Ok(output) => {
      let (stdout, stderr) = (String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
      let ran = Ran::Exited {
        code: output.status.code().unwrap_or(-1),
        stdout: &stdout,
        stderr: &stderr,
      };
      wsl::answered(ran, distribution)
    }
  }
}

fn moved_in(inside: &Inside) -> Result<(), Trouble> {
  let shares = [wsl::share(&inside.distribution, Path::new("/")), format!(r"\\wsl$\{}\", inside.distribution)];
  let mut refused = String::new();
  for share in shares {
    match env::set_current_dir(&share) {
      Ok(()) => return Ok(()),
      Err(error) => refused = format!("cannot open {}: {}", share, error),
    }
  }
  Err(Trouble::DidNotStart(refused))
}

pub(crate) fn attach_console() {
  unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

pub(crate) fn before_window() {}

pub(crate) fn entered(args: Vec<String>) -> Vec<String> {
  let (distribution, rest) = wsl::chosen(&args).unwrap_or_else(|refused| {
    eprintln!("{}", refused);
    exit(2);
  });
  if rest.iter().any(|arg| arg == "--preview") {
    eprintln!("run saga window --preview <saga> inside WSL while this window is open");
    exit(2);
  }
  let entering = asked(distribution.as_deref()).and_then(|inside| moved_in(&inside).map(|_| inside));
  match entering {
    Ok(inside) => {
      let folders = [("HOME", &inside.home), ("XDG_CONFIG_HOME", &inside.config_home), ("XDG_STATE_HOME", &inside.state_home), ("XDG_RUNTIME_DIR", &inside.runtime)];
      for (name, folder) in folders {
        match folder {
          Some(folder) => unsafe { env::set_var(name, folder) },
          None => unsafe { env::remove_var(name) },
        }
      }
      let _ = INSIDE.set(inside);
    }
    Err(trouble) => told(&trouble),
  }
  if rest.is_empty() { vec![String::from("--all")] } else { rest }
}

pub(crate) fn here() -> Vec<PathBuf> {
  Vec::new()
}

pub(crate) fn shown(path: &Path) -> String {
  wsl::linux(path)
}

pub(crate) fn resolved(project: &Path) -> PathBuf {
  PathBuf::from(wsl::linux(project))
}

pub(crate) fn is_project(_: &Path) -> bool {
  true
}

pub(crate) fn sagas() -> Vec<PathBuf> {
  vec![PathBuf::from("saga")]
}

pub(crate) fn command(program: &Path, project: &Path) -> Option<Command> {
  let words = wsl::command(INSIDE.get(), &wsl::linux(project), &wsl::linux(program), &[])?;
  let mut command = wsl_command();
  command.args(words);
  Some(command)
}

pub(crate) fn missing(output: &Output) -> bool {
  wsl::not_found(output.status.code(), &String::from_utf8_lossy(&output.stderr))
}

pub(crate) fn opens(link: &str) -> bool {
  wsl::opens(link)
}

fn wide(text: &OsStr) -> Vec<u16> {
  text.encode_wide().chain(std::iter::once(0)).collect()
}

pub(crate) fn open(target: &OsStr) {
  let (verb, target) = (wide(OsStr::new("open")), wide(target));
  unsafe { ShellExecuteW(ptr::null_mut(), verb.as_ptr(), target.as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL) };
}

pub(crate) fn opened_itself(path: &Path) -> io::Result<File> {
  OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)
}

pub(crate) fn created_private(path: &Path) -> io::Result<File> {
  OpenOptions::new().write(true).create_new(true).open(path)
}

pub(crate) fn replaced_by(_: Command) -> io::Error {
  io::Error::from(ErrorKind::Unsupported)
}

pub(crate) fn build_of(_: &Metadata) -> Option<u64> {
  None
}

pub(crate) fn play(player: &[String], sound: &[u8]) -> io::Result<ExitStatus> {
  if player[0] != PLAYER {
    let mut inside = command(Path::new(&player[0]), Path::new("/")).ok_or(ErrorKind::NotFound)?;
    inside.args(&player[1..]);
    return sound::piped(inside, sound);
  }
  let played = unsafe { PlaySoundW(sound.as_ptr().cast(), ptr::null_mut(), SND_MEMORY | SND_NODEFAULT) };
  if played == 0 { Err(io::Error::other("Windows cannot play the sound")) } else { Ok(ExitStatus::from_raw(0)) }
}

pub(crate) fn answer(replies: Vec<Reply>) {
  for asks in replies {
    let _ = ask(&asks, &[Ask::Taken]);
  }
}

fn ask(asks: &Reply, wanted: &[Ask]) -> io::Result<()> {
  let lines: String = wanted.iter().filter_map(ask_line).flat_map(|line| [line, String::from("\n")]).collect();
  let mut asks = asks.lock().map_err(|_| ErrorKind::BrokenPipe)?;
  asks.write_all(lines.as_bytes()).and_then(|_| asks.flush())
}

fn asked_by(event: Event) -> Option<Asked> {
  match event {
    Event::All => Some(Asked { all: true, ..Asked::default() }),
    Event::Sent(project) => Some(Asked { projects: vec![project], ..Asked::default() }),
    Event::Preview { project, saga } => Some(Asked {
      projects: vec![project.clone()],
      preview: Some((project, saga)),
      ..Asked::default()
    }),
    _ => None,
  }
}

fn started(inside: &'static Inside, words: &[&str], requests: Sender<(Asked, Reply)>) -> Result<Watch, Trouble> {
  let mut command = wsl_command();
  command
    .args(wsl::command(Some(inside), "/", words[0], &words[1..]).unwrap_or_default())
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
  let mut child = command.spawn().map_err(|error| Trouble::DidNotStart(error.to_string()))?;
  let (Some(asks), Some(events), Some(mut errors)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
    return Err(Trouble::Stopped);
  };
  let said = std::thread::spawn(move || {
    let mut said = Vec::new();
    let _ = errors.read_to_end(&mut said);
    String::from_utf8_lossy(&said).into_owned()
  });
  let mut lines = BufReader::new(events).lines().map_while(Result::ok);
  match lines.next().as_deref().and_then(event_of) {
    Some(Event::Ready) => {}
    Some(Event::Joined) => exit(0),
    _ => {
      drop(asks);
      let code = child.wait().ok().and_then(|status| status.code());
      return Err(wsl::watch_trouble(inside, false, code, &said.join().unwrap_or_default()));
    }
  }
  let (tell, heard) = channel();
  let asks = Arc::new(Mutex::new(asks));
  let reply = asks.clone();
  std::thread::spawn(move || {
    for event in lines.filter_map(|line| event_of(&line)) {
      match event {
        Event::Changed { folder, name } => drop(tell.send(Heard::Changed { folder, name })),
        Event::Lost => drop(tell.send(Heard::Overflow)),
        other => {
          if let Some(asked) = asked_by(other) {
            let _ = requests.send((asked, reply.clone()));
          }
        }
      }
    }
    let said = said.join().unwrap_or_default();
    if !said.trim().is_empty() {
      eprintln!("{}", said.trim());
    }
    told(&Trouble::Stopped);
  });
  Ok(Watch { child, asks, heard })
}

pub(crate) fn added(_: &[PathBuf]) -> bool {
  false
}

pub(crate) fn dated(_: &Option<PathBuf>) {}

pub(crate) fn shared(_: Option<PathBuf>, all: bool, projects: &[PathBuf], _: Option<(&Path, &str)>, alone: bool) -> Shared {
  let (requests, received) = channel();
  let Some(inside) = INSIDE.get() else { return Shared { received, link: None, socket: None } };
  let named: Vec<String> = if all { vec![String::from("--all")] } else { projects.iter().map(|project| wsl::linux(project)).collect() };
  let mut words = if alone { vec!["env", "-u", "XDG_RUNTIME_DIR"] } else { Vec::new() };
  words.extend(["saga", "watch"]);
  words.extend(named.iter().map(String::as_str));
  match started(inside, &words, requests) {
    Ok(Watch { child, asks, heard }) => {
      drop(child);
      Shared {
        received,
        link: Some((asks, heard)),
        socket: None,
      }
    }
    Err(trouble) => {
      told(&trouble);
      Shared { received, link: None, socket: None }
    }
  }
}

pub(crate) fn start_watcher(link: Link, sets: Sets) -> Batches {
  let (sender, batches) = channel();
  std::thread::spawn(move || {
    if let Some((asks, heard)) = link {
      watched(&asks, &heard, &sets, &sender);
    }
    let _ = sender.send(Batch::default());
    loop {
      std::thread::park();
    }
  });
  Arc::new(Mutex::new(batches))
}

fn watched(asks: &Reply, heard: &Receiver<Heard>, sets: &Sets, sender: &Sender<Batch>) {
  let mut remote = Remote::default();
  loop {
    let wanted = remote.set(sets.try_iter());
    if !wanted.is_empty() && ask(asks, &wanted).is_err() {
      return;
    }
    let mut told: Vec<Heard> = match heard.recv_timeout(WATCH_IDLE) {
      Ok(first) => vec![first],
      Err(RecvTimeoutError::Timeout) => Vec::new(),
      Err(RecvTimeoutError::Disconnected) => return,
    };
    told.extend(heard.try_iter());
    if sender.send(remote.batch(&told)).is_err() {
      return;
    }
  }
}

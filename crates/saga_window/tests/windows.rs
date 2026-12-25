//! Opens saga-window.exe on Windows with saga inside WSL and checks what only that pair can show.
//!
//! SAGA_IN_WSL=<the Linux saga> SAGA_SCREENSHOTS=<folder> cargo test -p saga_window --test windows -- --ignored --nocapture
//!
//! Run it on Windows with one WSL distribution installed. It changes that distribution, so it is ignored unless asked for: run it only on a machine made for the check.
//! Inside WSL a wrapper named saga writes down each command the window runs, which is how the check sees that a project was read.
#![cfg(windows)]

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_saga-window");
const PATIENCE: Duration = Duration::from_secs(90);

const PREPARE: &str = r#"
set -eu
mkdir -p /run/user/0
chmod 700 /run/user/0
chmod +x /opt/saga/saga
mkdir -p "$HOME/bin of mine"
cat > "$HOME/bin of mine/saga" <<'END'
#!/bin/sh
printf '%s|%s|%s\n' "$PWD" "${SAGA_WINDOW:-}" "$*" >> /tmp/saga-calls
exec /opt/saga/saga "$@"
END
chmod +x "$HOME/bin of mine/saga"
cat >> "$HOME/.profile" <<'END'
echo "Welcome back"
export XDG_RUNTIME_DIR=/run/user/0
PATH="$HOME/bin of mine:$PATH"
END
: > /tmp/saga-calls
for name in one two; do
  mkdir -p "$HOME/my work/$name/sagas"
  cd "$HOME/my work/$name"
  cat > "sagas/$name.toml" <<END
version = 1
name = "Saga $name"

[[step]]
prompt = "Write the first file"
check = { gate = "command_succeed", run = "test -e first" }

[[step]]
prompt = "Write the second file"
check = { gate = "command_succeed", run = "test -e second" }
END
  /opt/saga/saga start "sagas/$name.toml"
done
"#;

const SHOT: &str = "
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$area = [System.Windows.Forms.SystemInformation]::VirtualScreen
$image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
[System.Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
$image.Save('{file}')
";

/// Runs a program inside WSL with these bytes as its input, and its errors among what it prints.
fn wsl(program: &[&str], input: &[u8]) -> Output {
  let mut ran = Command::new("wsl.exe")
    .arg("--exec")
    .args(program)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .expect("wsl.exe starts");
  ran.stdin.take().expect("its input is piped").write_all(input).expect("WSL reads its input");
  ran.wait_with_output().expect("wsl.exe ends")
}

/// Runs a script in a shell inside WSL, sent as its input so no quoting on the way can change it.
fn inside_with(shell: &[&str], script: &str) -> (bool, String) {
  let ran = wsl(shell, format!("{{\n{script}\n}} 2>&1 </dev/null\n").as_bytes());
  let said = String::from_utf8_lossy(&ran.stdout).into_owned() + &String::from_utf8_lossy(&ran.stderr);
  (ran.status.success(), said.trim().to_owned())
}

fn inside(script: &str) -> (bool, String) {
  inside_with(&["sh"], script)
}

fn calls() -> Vec<String> {
  inside("cat /tmp/saga-calls").1.lines().map(str::to_owned).collect()
}

fn until(what: &str, found: impl Fn() -> bool) {
  let ends = Instant::now() + PATIENCE;
  while !found() {
    assert!(Instant::now() < ends, "{what}\nthe window ran:\n{}", calls().join("\n"));
    std::thread::sleep(Duration::from_secs(1));
  }
  println!("ok: {what}");
}

/// How often the window read the project's sagas.
fn reads(home: &str, project: &str) -> usize {
  let start = format!("{home}/my work/{project}|1|status");
  calls().iter().filter(|call| call.starts_with(&start)).count()
}

/// Waits until the window has run nothing for three seconds.
fn quiet() {
  let mut seen = calls().len();
  loop {
    std::thread::sleep(Duration::from_secs(3));
    let now = calls().len();
    if now == seen {
      return;
    }
    seen = now;
  }
}

struct Window<'a> {
  ran: Child,
  shots: &'a Path,
  name: &'a str,
  said: PathBuf,
}

impl<'a> Window<'a> {
  fn open(shots: &'a Path, name: &'a str, arguments: &[&str]) -> Self {
    let said = shots.join(format!("{name}.stderr.txt"));
    let file = File::create(&said).expect("the folder for the screenshots takes files");
    let ran = Command::new(EXE).args(arguments).stdout(file.try_clone().expect("the file opens twice")).stderr(file).spawn().expect("the window starts");
    Self { ran, shots, name, said }
  }

  fn shot(&self, moment: &str) {
    std::thread::sleep(Duration::from_secs(2));
    let file = self.shots.join(format!("{}-{moment}.png", self.name));
    let script = SHOT.replace("{file}", &file.to_string_lossy());
    let took = Command::new("powershell").args(["-NoProfile", "-Command", &script]).status().expect("PowerShell starts");
    assert!(took.success(), "the screenshot {} was not taken", file.display());
  }

  fn words(&self) -> String {
    String::from_utf8_lossy(&fs::read(&self.said).expect("what the window said is kept")).into_owned()
  }

  fn is_open(&mut self) -> bool {
    self.ran.try_wait().expect("the window can be asked").is_none()
  }

  fn close(mut self) {
    let still_open = self.is_open();
    self.stop();
    assert_eq!(self.words(), "", "the window {} said something", self.name);
    assert!(still_open, "the window {} ended by itself", self.name);
  }

  fn stop(&mut self) {
    let _ = self.ran.kill();
    let _ = self.ran.wait();
  }
}

impl Drop for Window<'_> {
  fn drop(&mut self) {
    self.stop();
  }
}

/// Starts the window while another is open, which hands over and ends.
fn second_start() {
  let mut second = Command::new(EXE).spawn().expect("the window starts");
  let ends = Instant::now() + PATIENCE;
  let status = loop {
    if let Some(status) = second.try_wait().expect("the second start can be asked") {
      break status;
    }
    if Instant::now() > ends {
      let _ = second.kill();
      panic!("a second start stayed open beside the first");
    }
    std::thread::sleep(Duration::from_millis(100));
  };
  assert!(status.success(), "a second start ended with {status}");
}

#[test]
#[ignore = "it changes the WSL distribution it finds"]
fn the_window_works_with_saga_inside_wsl() {
  let saga = std::env::var("SAGA_IN_WSL").expect("SAGA_IN_WSL names the Linux saga");
  let shots = PathBuf::from(std::env::var("SAGA_SCREENSHOTS").expect("SAGA_SCREENSHOTS names a folder"));
  fs::create_dir_all(&shots).expect("the folder for the screenshots can be made");
  assert!(shots.is_absolute(), "SAGA_SCREENSHOTS is an absolute path");
  inside("mkdir -p /opt/saga");
  assert!(wsl(&["dd", "of=/opt/saga/saga", "status=none"], &fs::read(saga).expect("the Linux saga is there")).status.success());
  let (prepared, said) = inside(PREPARE);
  assert!(prepared, "preparing WSL failed: {said}");
  let home = inside(r#"printf %s "$HOME""#).1;
  let one = format!("{home}/my work/one");

  let mut window = Window::open(&shots, "one", &[&one]);
  until("a project named on the command line is read inside WSL", || reads(&home, "one") > 0);
  quiet();
  window.shot("opened");
  assert_eq!(reads(&home, "two"), 0, "a project nobody named was read");
  let before = calls();
  std::thread::sleep(Duration::from_secs(10));
  assert_eq!(calls(), before, "commands ran while nothing changed");
  println!("ok: nothing runs while nothing changes");

  let before = reads(&home, "one");
  println!("{}", inside(r#"cd "$HOME/my work/one" && touch first && /opt/saga/saga go"#).1);
  until("a change inside WSL is read again", || reads(&home, "one") > before);
  quiet();
  window.shot("changed");

  let (joined, said) = inside_with(&["bash", "-l"], r#"cd "$HOME/my work/two" && saga window"#);
  assert!(joined, "saga window inside WSL failed: {said}");
  until("saga window inside WSL joins the open window", || reads(&home, "two") > 0);
  quiet();
  window.shot("joined");

  second_start();
  assert!(window.is_open(), "a second start closed the open window");
  println!("ok: a second start leaves the open window the only one");
  window.close();
  until("closing the window leaves no saga watch inside WSL", || inside("test ! -e /run/user/0/saga-window-windows.sock").0);

  let seen = [reads(&home, "one"), reads(&home, "two")];
  let window = Window::open(&shots, "every", &[]);
  until("started alone it reads every started saga", || reads(&home, "one") > seen[0] && reads(&home, "two") > seen[1]);
  quiet();
  window.shot("opened");
  let before = reads(&home, "two");
  inside(r#"cd "$HOME/my work/two" && touch first && /opt/saga/saga go"#);
  until("started alone it reads a change again", || reads(&home, "two") > before);
  quiet();
  window.shot("changed");
  window.close();

  let before = calls();
  let window = Window::open(&shots, "missing", &["--distribution", "Nowhere", &one]);
  until("a distribution that is not there is named", || window.words().contains("WSL has no distribution named Nowhere"));
  window.shot("opened");
  drop(window);
  assert_eq!(calls(), before, "a window with no distribution ran commands");
  println!("ok: with no distribution nothing is run in another");
}

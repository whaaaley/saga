//! Compares saga with the runners closest to it, each given the same work: plain command steps, so no model is called and only the runner is measured.
//!
//! usage: cargo bench -p saga --bench compare -- get|run|table <folder>
//!   get    puts saga's release build and the pinned release of each other tool into the folder; it needs gh, uv, git and cargo
//!   run    has hyperfine time twenty steps in each, measures their memory, and writes results.json, results-time.svg and results-memory.svg
//!   table  tries what the README says of each tool and prints the runners' table, then what goose and saga each did with a failed check
//!
//! Every tool runs with its own home folder inside <folder>, no model key and its usage reports turned off.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;

const TOOLS: [&str; 4] = ["saga", "conductor", "archon", "fabro"];
const CONDUCTOR: &str = "v0.1.57";
const ARCHON: &str = "v0.20.2";
const FABRO: &str = "v0.254.0";
/// Goose is an agent, so it is tried apart from the runners, against a stand-in model that always answers "done".
const GOOSE: &str = "v1.64.0";
const GOOSE_SHA: &str = "a0a1f491f9adf74ed78ba81c0b75465aac3d7ff41dade4ff38c818336ad36b00";
const STEPS: usize = 20;
const TOKEN: &str = "fabro_dev_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

type Try = fn(&Trial, &str) -> &'static str;

/// Cargo adds `--bench` to the arguments and starts this in the crate's folder, so a relative folder is taken from the shell's, in `PWD`.
///
/// A program that puts itself in the background becomes this one's child, so its memory counts and it is stopped at the end.
fn main() {
  let args: Vec<String> = std::env::args().skip(1).filter(|arg| arg != "--bench").collect();
  let (task, folder) = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
    [task @ ("get" | "run" | "table"), folder] => (task, PathBuf::from(std::env::var_os("PWD").unwrap()).join(folder)),
    _ => fail("usage: cargo bench -p saga --bench compare -- get|run|table <folder>"),
  };
  if task == "get" {
    return get(&folder);
  }
  #[cfg(target_os = "linux")]
  unsafe {
    libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1)
  };
  if task == "run" {
    run(&folder)
  } else {
    table(&folder)
  }
  stop(&below());
}

fn fail(why: &str) -> ! {
  eprintln!("{why}");
  stop(&below());
  std::process::exit(1)
}

fn stop(pids: &[i32]) {
  for pid in pids {
    unsafe { libc::kill(*pid, libc::SIGKILL) };
  }
}

fn root() -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn get(folder: &Path) {
  fs::create_dir_all(folder).unwrap();
  let must = |script: &str, at: &Path| {
    let done = Command::new("sh").args(["-ec", script]).current_dir(at).env("FOLDER", folder).status().unwrap();
    if !done.success() {
      fail(&format!("compare: failed: {script}"));
    }
  };
  must(
    "SAGA_VERSION=$(git describe --tags | sed 's,^v,,') CARGO_TARGET_DIR=$FOLDER/target cargo build --release --locked -p saga && cp \"$FOLDER/target/release/saga\" \"$FOLDER/saga\"",
    &root(),
  );

  let download = "gh release download --clobber";
  must(
    &format!("{download} {ARCHON} -R coleam00/Archon -p archon-linux-x64 -p checksums.txt; grep ' archon-linux-x64$' checksums.txt | sha256sum -c; mv -f archon-linux-x64 archon; chmod 755 archon"),
    folder,
  );
  let name = "fabro-x86_64-unknown-linux-gnu";
  must(
    &format!("{download} {FABRO} -R fabro-sh/fabro -p '{name}.tar.gz*'; sha256sum -c {name}.tar.gz.sha256; tar -xzf {name}.tar.gz; mv -f {name}/fabro fabro"),
    folder,
  );
  let goose = "goose-x86_64-unknown-linux-gnu.tar.gz";
  must(&format!("{download} {GOOSE} -R aaif-goose/goose -p {goose}; echo '{GOOSE_SHA}  {goose}' | sha256sum -c; tar -xzf {goose} ./goose"), folder);
  must(
    &format!("uv venv --clear conductor-home; uv pip install --python conductor-home/bin/python 'git+https://github.com/microsoft/conductor@{CONDUCTOR}'; ln -sfn conductor-home/bin/conductor conductor"),
    folder,
  );
}

/// A scratch project each tool runs its own workflow file in, with a home folder no other run shares.
struct Project {
  name: String,
  path: PathBuf,
  home: PathBuf,
  env: HashMap<&'static str, String>,
  log: PathBuf,
  sockets: PathBuf,
}

impl Drop for Project {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.sockets);
  }
}

impl Project {
  /// Archon keeps folders nobody may write in, which stop a plain removal of an earlier run.
  /// A socket's path may hold 108 bytes at most, so sockets get a short folder of their own.
  fn new(folder: &Path, name: &str) -> Project {
    let (path, home) = (folder.join(name), folder.join(format!("{name}-home")));
    for old in [&path, &home].into_iter().filter(|old| old.exists()) {
      let cleared = Command::new("sh").args(["-c", "chmod -R u+w \"$1\" && rm -r \"$1\"", "sh"]).arg(old).status().unwrap();
      assert!(cleared.success(), "{} could not be removed", old.display());
    }
    for made in [path.join("sagas"), path.join(".archon/workflows"), home.join(".fabro/storage")] {
      fs::create_dir_all(made).unwrap();
    }
    let sockets = std::env::temp_dir().join(format!("compare-{}-{name}", std::process::id()));
    fs::create_dir_all(&sockets).unwrap();
    let env = HashMap::from([
      ("HOME", home.display().to_string()),
      ("USER", "compare".into()),
      ("PATH", format!("{}:/usr/bin:/bin", folder.display())),
      ("LANG", "C.UTF-8".into()),
      ("DO_NOT_TRACK", "1".into()),
      ("ARCHON_TELEMETRY_DISABLED", "1".into()),
      ("FABRO_TELEMETRY", "off".into()),
      ("FABRO_NO_UPGRADE_CHECK", "1".into()),
      ("SESSION_SECRET", SECRET.into()),
      ("FABRO_DEV_TOKEN", TOKEN.into()),
    ]);
    Project {
      name: name.into(),
      log: path.join("log"),
      path,
      home,
      env,
      sockets,
    }
  }

  /// Fabro rewinds a run only in a repository with an origin, here a bare one beside the project.
  /// It also needs a server, so its best case is one that already runs, and the server's memory counts as Fabro's.
  fn ready(&self) {
    self.must("git init -q -b main && git add -A && git -c user.name=t -c user.email=t@example.com commit -qm 'chore: start'");
    let (origin, bare) = ("https://github.com/example/compared.git", format!("{}/origin.git", self.home.display()));
    self.must(&format!(
      "git init -q --bare '{bare}' && git config url.'{bare}'.insteadOf {origin} && git remote add origin {origin} && git push -q origin main"
    ));
    self.must(&format!("archon project add --path . --name {}", self.name));
    let settings = format!(
      "_version = 1\n[server.listen]\ntype = \"unix\"\npath = \"{}/f.sock\"\n[server.auth]\nmethods = [\"dev-token\"]\n[server.sandbox.providers.local]\nenabled = true\n",
      self.sockets.display()
    );
    fs::write(self.home.join(".fabro/settings.toml"), settings).unwrap();
    let token = self.home.join(".fabro/storage/server.dev-token");
    fs::write(&token, TOKEN).unwrap();
    fs::set_permissions(&token, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    self.must("fabro server start --no-web");
  }

  fn command(&self, script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).current_dir(&self.path).env_clear().envs(&self.env).stdin(Stdio::null());
    command
  }

  /// Runs a script whose output goes to files, so a server it leaves running holds nothing this waits for.
  fn sh(&self, script: &str) -> Output {
    let (out, err) = (self.sockets.join("out"), self.sockets.join("err"));
    let status = self.command(script).stdout(fs::File::create(&out).unwrap()).stderr(fs::File::create(&err).unwrap()).status().unwrap();
    Output {
      status,
      stdout: fs::read(out).unwrap(),
      stderr: fs::read(err).unwrap(),
    }
  }

  fn must(&self, script: &str) -> String {
    let done = self.sh(script);
    if !done.status.success() {
      fail(&format!("compare: `{script}` failed\n{}", said(&done)));
    }
    String::from_utf8_lossy(&done.stdout).into_owned()
  }

  fn lines(&self) -> Vec<String> {
    fs::read_to_string(&self.log).unwrap_or_default().split_whitespace().map(String::from).collect()
  }

  fn write(&self, name: &str, text: &str) {
    fs::write(self.path.join(name), text).unwrap();
  }
}

fn said(done: &Output) -> String {
  format!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr))
}

/// Writes the same steps, one after another, as each tool's own workflow file.
fn write_chain(project: &Project, name: &str, commands: &[String]) {
  let pairs: Vec<(String, &str)> = commands.iter().enumerate().map(|(at, run)| (format!("s{}", at + 1), run.as_str())).collect();
  let id = |at: usize| pairs.get(at).map(|(id, _)| id.as_str());
  let each = |line: &dyn Fn(usize, &str, String) -> String| -> String { pairs.iter().enumerate().map(|(at, (id, run))| line(at, id, json!(run).to_string())).collect() };

  let steps = each(&|_, id, run| format!("\n[[step]]\nprompt = \"{id}\"\ncheck = {{ gate = \"command_succeed\", run = {run} }}\n"));
  project.write(&format!("sagas/{name}.toml"), &format!("version = 1\nname = \"{name}\"\n{steps}"));
  let nodes = each(&|at, step, run| format!("  - {{id: {step}, depends_on: [{}], bash: {run}}}\n", at.checked_sub(1).and_then(id).unwrap_or("")));
  project.write(&format!(".archon/workflows/{name}.yaml"), &format!("name: {name}\ndescription: d\nmutates_checkout: false\nnodes:\n{nodes}"));
  let agents = each(&|at, step, run| {
    format!(
      "  - {{name: {step}, type: script, command: sh, args: ['-c', {run}], routes: [{{to: {}, when: '{{{{ {step}.output.exit_code == 0 }}}}'}}]}}\n",
      id(at + 1).unwrap_or("$end")
    )
  });
  project.write(
    &format!("{name}.conductor.yaml"),
    &format!("workflow: {{name: {name}, description: d, version: '1.0.0', entry_point: s1, limits: {{max_iterations: 100}}}}\nagents:\n{agents}"),
  );
  let order: Vec<&str> = pairs.iter().map(|(id, _)| id.as_str()).collect();
  let pairs: Vec<(&str, &str)> = pairs.iter().map(|(id, run)| (id.as_str(), *run)).collect();
  write_fabro(project, name, &pairs, &format!("start -> {} -> exit", order.join(" -> ")), "");
}

fn write_fabro(project: &Project, name: &str, pairs: &[(&str, &str)], edges: &str, extra: &str) {
  let nodes: Vec<String> = pairs.iter().map(|(step, run)| format!("{step} [shape=parallelogram, script={}]", json!(run))).collect();
  project.write(
    &format!("{name}.fabro"),
    &format!("digraph D {{\ngraph [goal=\"g\"]\nstart [shape=Mdiamond]\nexit [shape=Msquare]\n{}\n{extra}\n{edges}\n}}\n", nodes.join("\n")),
  );
}

/// The command that runs a workflow from its start to where it stops.
fn start(project: &Project, tool: &str, name: &str) -> String {
  match tool {
    "saga" => format!("saga start --force {name} && saga go --saga {name}"),
    "conductor" => format!("conductor --silent run {name}.conductor.yaml"),
    "archon" => format!("archon workflow run --workflow {name} --project {} --no-worktree --message go", project.name),
    _ => format!("fabro run --environment local {name}.fabro"),
  }
}

/// Every process this one started, and those they started in turn.
fn below() -> Vec<i32> {
  let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
  for entry in fs::read_dir("/proc").unwrap().flatten() {
    let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse().ok()) else { continue };
    let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else { continue };
    let fields: Vec<&str> = stat.rsplit(')').next().unwrap_or("").split_whitespace().collect();
    if let [state, parent, ..] = fields[..]
      && state != "Z"
    {
      children.entry(parent.parse().unwrap()).or_default().push(pid);
    }
  }
  let (mut found, mut waiting) = (Vec::new(), vec![std::process::id() as i32]);
  while let Some(pid) = waiting.pop() {
    let more = children.remove(&pid).unwrap_or_default();
    found.extend(&more);
    waiting.extend(more);
  }
  found
}

#[derive(Serialize)]
struct Spread {
  min: f64,
  median: f64,
  max: f64,
}

#[derive(Serialize)]
struct Row {
  tool: &'static str,
  version: String,
  time: Spread,
  memory: Spread,
}

#[derive(Serialize)]
struct Results<'a> {
  arch: &'a str,
  load: String,
  platform: &'a str,
  processors: usize,
  rows: &'a [Row],
  runs: usize,
  steps: usize,
}

fn spread(mut values: Vec<f64>) -> Spread {
  values.sort_by(f64::total_cmp);
  let round = |value: f64| (value * 1000.0).round() / 1000.0;
  let (half, last) = (values.len() / 2, values.len() - 1);
  let median = if values.len() % 2 == 1 { values[half] } else { (values[half - 1] + values[half]) / 2.0 };
  Spread {
    min: round(values[0]),
    median: round(median),
    max: round(values[last]),
  }
}

/// The milliseconds hyperfine measured for each run of each tool, one tool after the other, the first run of each not counted.
/// It stops when a tool fails, or when a run leaves other steps in the log than the twenty.
fn timed(project: &Project, runs: usize) -> Vec<Vec<f64>> {
  let hyperfine = Command::new("sh").args(["-c", "command -v hyperfine"]).output().unwrap();
  let (times, steps, log) = (project.sockets.join("times.json"), project.sockets.join("steps"), project.log.display());
  fs::write(&steps, (0..STEPS).map(|number| format!("{number}\n")).collect::<String>()).unwrap();
  let mut command = Command::new(String::from_utf8(hyperfine.stdout).unwrap().trim_end());
  command.current_dir(&project.path).env_clear().envs(&project.env).stdin(Stdio::null());
  command.args(["--shell=none", "--style=basic", "--warmup=1", &format!("--runs={runs}"), "--export-json"]).arg(&times);
  command.args(["--prepare", &format!("rm -f {log}"), "--conclude", &format!("cmp {log} {}", steps.display())]);
  for tool in TOOLS {
    command.args(["--command-name", tool, &format!("sh -c '{}'", start(project, tool, "chain"))]);
  }
  if !command.status().is_ok_and(|status| status.success()) {
    fail("compare: hyperfine is missing, or a tool did not finish its steps");
  }
  let measured: serde_json::Value = serde_json::from_slice(&fs::read(&times).unwrap()).unwrap();
  let seconds = |result: &serde_json::Value| result["times"].as_array().unwrap().iter().map(|time| time.as_f64().unwrap() * 1000.0).collect();
  measured["results"].as_array().unwrap().iter().map(seconds).collect()
}

/// The peak MiB of one run, as the kernel counts it for a systemd scope that holds everything the tool starts, Fabro's server too.
fn peak(project: &Project, tool: &str) -> f64 {
  let _ = fs::remove_file(&project.log);
  let [script, bytes, errors] = ["measured.sh", "peak", "err"].map(|name| project.sockets.join(name));
  let (before, after) = if tool == "fabro" { ("fabro server start --no-web && ", " && fabro server stop") } else { ("", "") };
  let counter = "/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)/memory.peak";
  fs::write(&script, format!("{before}{} && cat {counter} > {}{after}\n", start(project, tool, "chain"), bytes.display())).unwrap();
  let mut command = Command::new("systemd-run");
  command.args(["--user", "--scope", "--quiet", "--collect", "env", "-i"]);
  command.args(project.env.iter().map(|(name, value)| format!("{name}={value}"))).arg("sh").arg(&script).current_dir(&project.path);
  let done = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(fs::File::create(&errors).unwrap()).status().unwrap();
  if !done.success() || project.lines() != (0..STEPS).map(|number| number.to_string()).collect::<Vec<_>>() {
    fail(&format!("compare: {tool} did not finish its steps\n{}", fs::read_to_string(&errors).unwrap_or_default()));
  }
  fs::read_to_string(&bytes).unwrap().trim().parse::<f64>().unwrap() / 1024.0 / 1024.0
}

/// Each step fails unless every step before it ran once, so a run that skips or repeats one is caught.
/// Fabro's server and the workers it keeps count for Fabro, and never for the tool that runs after it.
fn run(folder: &Path) {
  let load: f64 = fs::read_to_string("/proc/loadavg").unwrap().split(' ').next().unwrap().parse().unwrap();
  if load > 1.5 && std::env::var("BENCH_ANY_LOAD").as_deref() != Ok("1") {
    fail(&format!("compare: the load is {load:.2}, above 1.5, so times would mislead; wait, or set BENCH_ANY_LOAD=1"));
  }
  let runs: usize = std::env::var("BENCH_RUNS").map_or(10, |runs| runs.parse().unwrap());
  let project = Project::new(folder, "bench");
  let log = project.log.display();
  let chain: Vec<String> = (0..STEPS).map(|number| format!("touch {log}; test $(wc -l < {log}) -eq {number} && echo {number} >> {log}")).collect();
  write_chain(&project, "chain", &chain);
  project.ready();

  let times = timed(&project, runs);
  project.must("fabro server stop");
  let mut peaks = vec![Vec::new(); TOOLS.len()];
  for _ in 0..(runs / 3).max(3) {
    for at in 0..TOOLS.len() {
      peaks[at].push(peak(&project, TOOLS[at]));
    }
  }

  let saga = project.must("saga --version").split_whitespace().last().unwrap().to_string();
  let versions = [saga, CONDUCTOR.into(), ARCHON.into(), FABRO.into()];
  let measured = times.into_iter().zip(peaks).zip(versions);
  let rows: Vec<Row> = TOOLS
    .into_iter()
    .zip(measured)
    .map(|(tool, ((time, memory), version))| Row {
      tool,
      version,
      time: spread(time),
      memory: spread(memory),
    })
    .collect();
  let processors = std::thread::available_parallelism().unwrap().get();
  let results = Results {
    arch: std::env::consts::ARCH,
    load: format!("{load:.2}"),
    platform: "linux",
    processors,
    rows: &rows,
    runs,
    steps: STEPS,
  };
  fs::write(root().join("results.json"), serde_json::to_string_pretty(&results).unwrap() + "\n").unwrap();
  chart(
    "results-time.svg",
    &format!("Time to run {STEPS} command steps, median"),
    &rows,
    |row| row.time.median,
    |value| format!("{} ms", grouped(value, 0)),
  );
  chart(
    "results-memory.svg",
    &format!("Peak memory taken in {STEPS} command steps, without program files, median"),
    &rows,
    |row| row.memory.median,
    |value| format!("{} MiB", grouped(value, 1)),
  );
  for row in &rows {
    println!("{:10} {:22} {:9.1} ms {:8.1} MiB", row.tool, row.version, row.time.median, row.memory.median);
  }
}

/// A number with a comma between its thousands.
fn grouped(value: f64, places: usize) -> String {
  let text = format!("{value:.places$}");
  let (whole, rest) = text.split_at(text.find('.').unwrap_or(text.len()));
  let digits: Vec<String> = whole.as_bytes().rchunks(3).rev().map(|part| String::from_utf8_lossy(part).into_owned()).collect();
  digits.join(",") + rest
}

fn chart(file: &str, title: &str, rows: &[Row], median: fn(&Row) -> f64, shown: fn(f64) -> String) {
  let most = rows.iter().map(median).fold(0.0, f64::max);
  let style = ".label, .value, .title { font: 13px ui-sans-serif, system-ui, sans-serif; fill: #6e7781 } .title { font-size: 14px; font-weight: 600 } .value { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 12px } .theirs { fill: #8c959f; fill-opacity: 0.6 } .ours { fill: #2f81f7 }";
  let told: Vec<String> = rows.iter().map(|row| format!("{} {}", row.tool, shown(median(row)))).collect();
  let mut drawn = vec![
    format!(
      "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 720 {}\" role=\"img\" aria-label=\"{title}: {}\">",
      28 + 22 * rows.len(),
      told.join(", ")
    ),
    format!("<style>{style}</style>"),
    format!("<text x=\"0\" y=\"16\" class=\"title\">{title}</text>"),
  ];
  for (number, row) in rows.iter().enumerate() {
    let (y, width) = (44 + 22 * number, (440.0 * median(row) / most).max(2.0));
    let class = if number == 0 { "ours" } else { "theirs" };
    drawn.push(format!("<text x=\"0\" y=\"{y}\" class=\"label\">{} {}</text>", row.tool, row.version.split("-g").next().unwrap()));
    drawn.push(format!("<rect x=\"150\" y=\"{}\" width=\"{width:.1}\" height=\"14\" rx=\"3\" class=\"{class}\"/>", y - 11));
    drawn.push(format!("<text x=\"720\" y=\"{y}\" text-anchor=\"end\" class=\"value\">{}</text>", shown(median(row))));
  }
  drawn.push("</svg>\n".into());
  fs::write(root().join(file), drawn.join("\n")).unwrap();
}

/// Speaks just enough of a model's API for goose to finish a session, and counts the sessions. It gives its port.
fn stand_in(calls: Arc<AtomicUsize>) -> u16 {
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let port = listener.local_addr().unwrap().port();
  std::thread::spawn(move || {
    for stream in listener.incoming().flatten() {
      let calls = calls.clone();
      std::thread::spawn(move || answer(stream, &calls));
    }
  });
  port
}

fn answer(mut stream: std::net::TcpStream, calls: &AtomicUsize) -> std::io::Result<()> {
  let mut request = BufReader::new(stream.try_clone()?);
  let (mut first, mut length) = (String::new(), 0);
  request.read_line(&mut first)?;
  loop {
    let mut header = String::new();
    if request.read_line(&mut header)? == 0 || header.trim().is_empty() {
      break;
    }
    if let Some((name, value)) = header.split_once(':')
      && name.eq_ignore_ascii_case("content-length")
    {
      length = value.trim().parse().unwrap_or(0);
    }
  }
  if !first.starts_with("POST ") {
    return stream.write_all(b"HTTP/1.1 501 Not Implemented\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
  }
  calls.fetch_add(1, Ordering::SeqCst);
  request.read_exact(&mut vec![0; length])?;
  stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")?;
  for (delta, finish) in [(json!({"role": "assistant", "content": "done"}), None), (json!({}), Some("stop"))] {
    let chunk = json!({"id": "1", "object": "chat.completion.chunk", "created": 1, "model": "stand-in", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
    stream.write_all(format!("data: {chunk}\n\n").as_bytes())?;
  }
  stream.write_all(b"data: [DONE]\n\n")
}

/// Gives goose and saga one check that fails, then the same check once the work is fixed.
fn goose_table(folder: &Path) {
  let calls = Arc::new(AtomicUsize::new(0));
  let port = stand_in(calls.clone());
  let mut project = Project::new(folder, "goosed");
  let (fixed, tries) = (project.path.join("fixed"), project.path.join("tries"));
  let check = format!("echo tried >> {}; test -f {}", tries.display(), fixed.display());
  let recipe = json!({"version": "1.0.0", "title": "fix", "description": "d", "instructions": "Say done.", "prompt": "Go.", "retry": {"max_retries": 2, "checks": [{"type": "shell", "command": check}]}});
  project.write("fix.yaml", &recipe.to_string());
  write_chain(&project, "fix", &[check]);
  project.env.extend([
    ("OPENAI_HOST", format!("http://127.0.0.1:{port}")),
    ("OPENAI_API_KEY", "none".into()),
    ("GOOSE_PROVIDER", "openai".into()),
    ("GOOSE_MODEL", "stand-in".into()),
    ("GOOSE_DISABLE_KEYRING", "1".into()),
    ("GOOSE_TELEMETRY_ENABLED", "false".into()),
  ]);
  project.ready();
  let count = || fs::read_to_string(&tries).unwrap_or_default().lines().count();
  let sessions = || calls.load(Ordering::SeqCst);

  let goose = "goose run --no-session --no-profile --recipe fix.yaml";
  let failed = project.sh(goose);
  let (ran, checks) = (sessions(), count());
  if (failed.status.code(), ran, checks) != (Some(1), 3, 3) {
    fail(&format!("compare: goose did something new with a failed check: {}, {ran} sessions, {checks} checks\n{}", failed.status, said(&failed)));
  }
  fs::remove_file(&tries).unwrap();
  project.sh(&start(&project, "saga", "fix"));
  if count() != 1 || sessions() != ran {
    fail(&format!("compare: saga ran a failed check {} times, not once", count()));
  }
  println!("\nWith a check that fails, goose ran {ran} sessions and gave up; saga ran the check once and stopped at the step.");

  fs::write(&fixed, "").unwrap();
  let (goose, saga) = (project.sh(goose), project.sh("saga go --saga fix"));
  if !goose.status.success() || !said(&saga).contains("complete") {
    fail(&format!("compare: a check that passes did not end both\n{}{}", said(&goose), said(&saga)));
  }
  println!("Once the check passes, both end.");
}

fn table(folder: &Path) {
  let project = Project::new(folder, "tried");
  let fixed = project.path.join("fixed");
  let say = |word: &str| format!("echo {word} >> {}", project.log.display());
  let second = format!("test -f {} && {}", fixed.display(), say("b"));
  write_chain(&project, "fix", &[say("a"), second.clone(), say("c")]);
  write_fabro(
    &project,
    "routed",
    &[("s1", &say("a")), ("s2", &second), ("s3", &say("c"))],
    "start -> s1 -> s2\ns2 -> s3 [condition=\"outcome=succeeded\"]\ns2 -> exit\ns3 -> exit",
    "",
  );

  let slow = ["a", "b"].map(|word| format!("{}; sleep 1; {}", say(&format!("{word}-in")), say(&format!("{word}-out"))));
  write_chain(&project, "side", &slow);
  let each = |line: &dyn Fn(usize, String) -> String| -> String { slow.iter().enumerate().map(|(at, run)| line(at, json!(run).to_string())).collect() };
  let nodes = each(&|at, run| format!("  - {{id: s{at}, bash: {run}}}\n"));
  project.write(".archon/workflows/side.yaml", &format!("name: side\ndescription: d\nmutates_checkout: false\nnodes:\n{nodes}"));
  let agents = each(&|at, run| format!("  - {{name: s{at}, type: script, command: sh, args: ['-c', {run}]}}\n"));
  project.write(
    "side.conductor.yaml",
    &format!("workflow: {{name: side, description: d, version: '1.0.0', entry_point: g}}\nparallel:\n  - {{name: g, agents: [s0, s1], routes: [{{to: $end}}]}}\nagents:\n{agents}"),
  );
  write_fabro(
    &project,
    "side",
    &[("a", &slow[0]), ("b", &slow[1])],
    "start -> f\nf -> a\nf -> b\na -> m\nb -> m\nm -> exit",
    "f [shape=component]\nm [shape=tripleoctagon]",
  );

  let (yes, no) = (say("yes"), say("no"));
  let (quoted_yes, quoted_no) = (json!(yes), json!(no));
  project.write(
    "sagas/pick.toml",
    &format!(
      "version = 1\nname = \"pick\"\n\n[[step]]\nprompt = \"s1\"\ncheck = {{ gate = \"command_succeed\", run = \"echo x > picked\" }}\n\n[[step]]\nprompt = \"yes\"\nwhen = \"grep y picked || true\"\ncheck = {{ gate = \"command_succeed\", run = {quoted_yes} }}\n\n[[step]]\nprompt = \"no\"\nwhen = \"grep x picked || true\"\ncheck = {{ gate = \"command_succeed\", run = {quoted_no} }}\n"
    ),
  );
  project.write(
    ".archon/workflows/pick.yaml",
    &format!(
      "name: pick\ndescription: d\nmutates_checkout: false\nnodes:\n  - {{id: s1, bash: 'echo x'}}\n  - {{id: yes_, depends_on: [s1], when: \"$s1.output == 'y'\", bash: {quoted_yes}}}\n  - {{id: no_, depends_on: [s1], when: \"$s1.output == 'x'\", bash: {quoted_no}}}\n"
    ),
  );
  project.write(
    "pick.conductor.yaml",
    &format!(
      "workflow: {{name: pick, description: d, version: '1.0.0', entry_point: s1}}\nagents:\n  - {{name: s1, type: script, command: 'false', routes: [{{to: yes_, when: '{{{{ s1.output.exit_code == 0 }}}}'}}, {{to: no_}}]}}\n  - {{name: yes_, type: script, command: sh, args: ['-c', {quoted_yes}], routes: [{{to: $end}}]}}\n  - {{name: no_, type: script, command: sh, args: ['-c', {quoted_no}], routes: [{{to: $end}}]}}\n"
    ),
  );
  write_fabro(
    &project,
    "pick",
    &[("s1", "false"), ("yes", &yes), ("no", &no)],
    "start -> s1\ns1 -> yes [condition=\"outcome=succeeded\"]\ns1 -> no\nyes -> exit\nno -> exit",
    "",
  );

  project.write("sagas/ask.toml", "version = 1\nname = \"ask\"\n\n[[step]]\nprompt = \"ok?\"\ncheck = { gate = \"user_review\" }\n");
  project.write(
    ".archon/workflows/ask.yaml",
    "name: ask\ndescription: d\nmutates_checkout: false\nnodes:\n  - {id: q, wait: {attention: 'ok?', form: approval}}\n",
  );
  project.write(
    "ask.conductor.yaml",
    "workflow: {name: ask, description: d, version: '1.0.0', entry_point: q}\nagents:\n  - {name: q, type: human_gate, prompt: 'ok?', options: [{label: Yes, value: 'yes', route: $end}]}\n",
  );
  write_fabro(&project, "ask", &[], "start -> q\nq -> exit [label=\"[A] Approve\"]", "q [shape=hexagon, label=\"ok?\"]");
  project.ready();

  let trial = Trial { server: below(), fixed, project };
  println!("| | saga | Conductor | Archon | Fabro |\n| --- | --- | --- | --- | --- |");
  let trials: [(&str, Try); 5] = [
    ("Stops when a command step fails", Trial::stops),
    ("Takes up again at the step that failed", Trial::takes_up),
    ("Waits for your approval with nothing left running", Trial::waits_alone),
    ("Runs command steps side by side", Trial::side_by_side),
    ("Picks the next step by the last one's result", Trial::picks),
  ];
  for (label, tried) in trials {
    println!("| {label} | {} |", TOOLS.map(|tool| tried(&trial, tool)).join(" | "));
  }
  goose_table(folder);
}

struct Trial {
  project: Project,
  fixed: PathBuf,
  server: Vec<i32>,
}

impl Trial {
  /// Starts a workflow of its own. A project holds one saga, so the one before it is ended first.
  fn fresh(&self, tool: &str, name: &str) -> String {
    let start = start(&self.project, tool, name);
    if tool != "saga" {
      return start;
    }
    format!("saga status --list | while read -r old _; do saga end --reason next \"$old\" > /dev/null; done; {start}")
  }

  /// Knows what a tool prints when it has no such feature. Any other run that starts no step is a mistake in the trial, never a "no".
  fn run(&self, tool: &str, name: &str) -> String {
    fs::write(&self.project.log, "").unwrap();
    let done = said(&self.project.sh(&self.fresh(tool, name)));
    let refusal = match (tool, name) {
      ("conductor", "side") => Some("cannot execute in a parallel group"),
      _ => None,
    };
    let words = done.replace('│', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    if self.project.lines().is_empty() && !refusal.is_some_and(|refusal| words.contains(refusal)) {
      fail(&format!("compare: {tool} ran no step of {name}\n{done}"));
    }
    done
  }

  fn stops(&self, tool: &str) -> &'static str {
    let _ = fs::remove_file(&self.fixed);
    self.run(tool, "fix");
    if self.project.lines() == ["a"] {
      return "yes";
    }
    self.run(tool, "routed");
    if self.project.lines() == ["a"] { "only when the workflow routes around it" } else { "no" }
  }

  /// Fabro takes up a run that ended by rewinding it, as its checkpoints page says.
  fn takes_up(&self, tool: &str) -> &'static str {
    let project = &self.project;
    let _ = fs::remove_file(&self.fixed);
    let done = self.run(tool, if tool == "fabro" { "routed" } else { "fix" });
    fs::write(&self.fixed, "").unwrap();
    match tool {
      "saga" => drop(project.sh("saga go --saga fix")),
      "conductor" => drop(project.sh("conductor --silent resume fix.conductor.yaml")),
      "archon" => {
        let runs: serde_json::Value = serde_json::from_str(&project.must("archon workflow runs --json")).unwrap();
        let newest = runs.get("runs").unwrap_or(&runs)[0]["id"].as_str().unwrap().to_string();
        project.must(&format!("archon workflow resume --run {newest}"));
      }
      _ => {
        let ran = done.lines().find_map(|line| line.strip_prefix("Run:")).and_then(|line| line.split_whitespace().next()).unwrap().to_string();
        let rewound = said(&project.sh(&format!("fabro rewind {ran} s2")));
        if rewound.contains("has no git_commit_sha") {
          return "not in its local sandbox";
        }
        fail(&format!("compare: fabro rewind said something new, so try the row again by hand\n{rewound}"));
      }
    }
    for _ in 0..100 {
      if project.lines() == ["a", "b", "c"] {
        return "yes";
      }
      std::thread::sleep(Duration::from_millis(100));
    }
    "no"
  }

  fn side_by_side(&self, tool: &str) -> &'static str {
    self.run(tool, "side");
    let lines = self.project.lines();
    if lines.len() == 4 && lines[..2].iter().all(|line| line.ends_with("-in")) { "yes" } else { "no" }
  }

  fn picks(&self, tool: &str) -> &'static str {
    self.run(tool, "pick");
    if self.project.lines() == ["no"] { "yes" } else { "no" }
  }

  /// Fabro's server holds its question, so there the trial stops the server and looks at what became of the run.
  fn waits_alone(&self, tool: &str) -> &'static str {
    let project = &self.project;
    if tool == "fabro" {
      let ran = project.must("fabro run -d --environment local ask.fabro").split_whitespace().last().unwrap().to_string();
      std::thread::sleep(Duration::from_secs(3));
      if !project.must(&format!("fabro inspect {ran}")).contains("human_input_required") {
        fail("compare: fabro never asked");
      }
      project.must("fabro server stop");
      project.must("fabro server start --no-web");
      std::thread::sleep(Duration::from_secs(3));
      let status = project.must(&format!("fabro inspect --json {ran}"));
      return if status.contains("\"failed\"") && status.contains("\"terminated\"") { "no" } else { "yes" };
    }
    let output = project.sockets.join("asked");
    let file = fs::File::create(&output).unwrap();
    let mut command = project.command(&self.fresh(tool, "ask"));
    command.stdin(if tool == "saga" { Stdio::null() } else { Stdio::piped() });
    let mut asked = command.stdout(file.try_clone().unwrap()).stderr(file).spawn().unwrap();
    std::thread::sleep(Duration::from_secs(8));
    let ended = asked.try_wait().unwrap().is_some();
    let said = fs::read_to_string(&output).unwrap();
    if !said.contains("ok?") {
      fail(&format!("compare: {tool} never asked\n{said}"));
    }
    let left: Vec<i32> = below().into_iter().filter(|pid| !self.server.contains(pid)).collect();
    stop(&left);
    let _ = asked.wait();
    if ended && left.is_empty() { "yes" } else { "no" }
  }
}

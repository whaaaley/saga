use std::ffi::OsStr;
use std::process::{Command, Stdio};

const RELEASED_THEN: &str = "IFS= read -r released && [ \"$released\" = go ] || exit 125; {run}";

const QUICKEST_LOOK: std::time::Duration = std::time::Duration::from_micros(500);

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Start {
  Now,
  Released,
  ReleasedWithNoInput,
}

pub(crate) fn command(run: &str, start: Start, env: &[(&str, &OsStr)], cwd: Option<&str>) -> Command {
  use std::os::unix::process::CommandExt;
  let mut command = Command::new("sh");
  match start {
    Start::Now => command.args(["-c", run]).stdin(Stdio::null()),
    Start::Released => command.args(["-c", RELEASED_THEN.replace("{run}", "exec sh -c \"$1\"").as_str(), "sh", run]).stdin(Stdio::piped()),
    Start::ReleasedWithNoInput => command.args(["-c", RELEASED_THEN.replace("{run}", "exec sh -c \"$1\" < /dev/null").as_str(), "sh", run]).stdin(Stdio::piped()),
  };
  command.process_group(0);
  command.envs(env.iter().copied());
  if let Some(cwd) = cwd {
    command.current_dir(cwd);
  }
  command
}

#[derive(Debug)]
pub(crate) struct Waited {
  pub(crate) exit: Option<std::process::ExitStatus>,
  pub(crate) used: crate::gates::process::Used,
}

pub(crate) fn past_deadline(started: u64, now: u64, limit: std::time::Duration) -> bool {
  now.saturating_sub(started) >= limit.as_millis() as u64
}

pub(crate) struct Watch {
  started: u64,
  limit: std::time::Duration,
  grace: std::time::Duration,
}

impl Watch {
  pub(crate) fn new(started: u64, limit: std::time::Duration, grace: std::time::Duration) -> Watch {
    Watch { started, limit, grace }
  }

  pub(crate) fn newly_exited(&self, exited_at: Option<u64>, child: &std::process::Child) -> bool {
    exited_at.is_none() && crate::gates::process::exited_unreaped(child.id())
  }

  pub(crate) fn drained(&self, exited_at: Option<u64>, output_ended: bool) -> bool {
    output_ended || exited_at.is_some_and(|at| past_deadline(at, crate::gates::process::now_millis(), self.grace))
  }

  pub(crate) fn stop_if_timed_out(&self, child: &std::process::Child) -> bool {
    let timed_out = past_deadline(self.started, crate::gates::process::now_millis(), self.limit);
    if timed_out {
      crate::gates::process::stop_group(child.id());
    }
    timed_out
  }
}

fn next_look(waited: std::time::Duration, slowest: std::time::Duration) -> std::time::Duration {
  (waited / 10).clamp(QUICKEST_LOOK.min(slowest), slowest)
}

pub(crate) fn wait(child: &mut std::process::Child, limit: std::time::Duration, poll: std::time::Duration) -> std::io::Result<Waited> {
  wait_for(child, &[], limit, poll)
}

pub(crate) fn wait_for(child: &mut std::process::Child, readers: &[std::thread::JoinHandle<()>], limit: std::time::Duration, poll: std::time::Duration) -> std::io::Result<Waited> {
  use crate::gates::process;
  let started = process::now_millis();
  let since = std::time::Instant::now();
  loop {
    if process::exited_unreaped(child.id()) && readers.iter().all(std::thread::JoinHandle::is_finished) {
      process::stop_group(child.id());
      let (status, used) = process::reap(child.id())?;
      return Ok(Waited { exit: Some(status), used });
    }
    if past_deadline(started, process::now_millis(), limit) {
      process::stop_group(child.id());
      let used = process::reap(child.id()).map_or_else(|_| process::Used::default(), |(_, used)| used);
      return Ok(Waited { exit: None, used });
    }
    std::thread::sleep(next_look(since.elapsed(), poll));
  }
}

pub(crate) fn drain(readers: Vec<std::thread::JoinHandle<()>>, grace: std::time::Duration) -> bool {
  let since = std::time::Instant::now();
  let deadline = since + grace;
  let mut whole = true;
  for reader in readers {
    while !reader.is_finished() && std::time::Instant::now() < deadline {
      std::thread::sleep(next_look(since.elapsed(), std::time::Duration::from_millis(10)));
    }
    if reader.is_finished() {
      let _ = reader.join();
    } else {
      whole = false;
    }
  }
  whole
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::io::Write;
  use std::sync::{Arc, Mutex};

  #[test]
  fn a_wait_looks_often_at_first_and_eases_off_to_its_slowest() {
    let slowest = std::time::Duration::from_millis(20);
    assert_eq!(next_look(std::time::Duration::ZERO, slowest), QUICKEST_LOOK);
    assert_eq!(next_look(std::time::Duration::from_millis(50), slowest), std::time::Duration::from_millis(5));
    assert_eq!(next_look(std::time::Duration::from_secs(60), slowest), slowest);
    assert_eq!(next_look(std::time::Duration::ZERO, std::time::Duration::ZERO), std::time::Duration::ZERO);
  }

  fn output_of(mut command: Command, input: Option<&str>) -> (Option<i32>, String) {
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().unwrap();
    if let Some(input) = input {
      let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    }
    let done = child.wait_with_output().unwrap();
    (done.status.code(), String::from_utf8_lossy(&done.stdout).into_owned())
  }

  #[test]
  fn a_command_started_now_runs_at_once_with_its_environment_and_folder() {
    let folder = std::env::temp_dir();
    let command = command("echo \"$SPAWN_SEEN\"; pwd", Start::Now, &[("SPAWN_SEEN", OsStr::new("seen"))], folder.to_str());

    let (code, printed) = output_of(command, None);

    assert_eq!(code, Some(0));
    assert_eq!(printed, format!("seen\n{}\n", folder.canonicalize().unwrap().display()));
  }

  fn waited(run: &str, limit: u64) -> (Waited, std::time::Duration) {
    let mut child = command(run, Start::Now, &[], None).stdout(Stdio::null()).spawn().unwrap();
    let began = std::time::Instant::now();
    let waited = wait(&mut child, std::time::Duration::from_millis(limit), std::time::Duration::from_millis(10)).unwrap();
    (waited, began.elapsed())
  }

  #[test]
  fn a_command_that_exits_reports_its_status() {
    let (waited, _) = waited("exit 3", 5_000);

    assert_eq!(waited.exit.and_then(|status| status.code()), Some(3));
  }

  #[test]
  fn a_command_past_its_limit_is_stopped_and_reported_timed_out() {
    let (waited, took) = waited("sleep 5", 100);

    assert!(waited.exit.is_none(), "{:?}", waited);
    assert!(took < std::time::Duration::from_secs(2), "{:?}", took);
  }

  const BUSY: &str = "perl -e '$held = q(x) x 80_000_000; 1 while times < 0.3'";

  fn assert_worked(used: crate::gates::process::Used) {
    assert!((300..5_000).contains(&used.cpu), "{:?}", used);
    assert!((78_000..400_000).contains(&used.memory), "{:?}", used);
  }

  #[test]
  fn a_command_tells_the_cpu_time_and_memory_of_the_processes_it_waited_for() {
    let (passed, _) = waited(&format!("{BUSY}; true"), 20_000);
    let (failed, _) = waited(&format!("{BUSY}; exit 3"), 20_000);

    assert_worked(passed.used);
    assert_worked(failed.used);
  }

  #[test]
  fn a_process_that_is_not_a_child_cannot_be_reaped() {
    assert!(crate::gates::process::reap(std::process::id()).is_err());
  }

  #[test]
  fn a_command_past_its_limit_still_tells_what_it_used() {
    let marker = std::env::temp_dir().join(format!("spawn-worked-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let mut child = command(&format!("{BUSY}; touch '{}'; sleep 30", marker.display()), Start::Now, &[], None).spawn().unwrap();
    while !marker.exists() {
      std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let waited = wait(&mut child, std::time::Duration::from_millis(100), std::time::Duration::from_millis(10)).unwrap();

    let _ = std::fs::remove_file(&marker);
    assert!(waited.exit.is_none(), "{:?}", waited);
    assert_worked(waited.used);
  }

  #[test]
  fn a_command_ending_while_a_child_it_left_runs_stops_that_child_with_its_group() {
    let marker = std::env::temp_dir().join(format!("spawn-left-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let run = format!("(sleep 1; touch '{}') & exit 0", marker.display());

    let (waited, took) = waited(&run, 5_000);
    std::thread::sleep(std::time::Duration::from_millis(1_500));

    assert!(waited.exit.is_some_and(|status| status.success()), "{:?}", waited);
    assert!(took < std::time::Duration::from_millis(900), "{:?}", took);
    assert!(!marker.exists());
  }

  type Streamed = (std::process::Child, Arc<Mutex<Vec<u8>>>, Vec<std::thread::JoinHandle<()>>);

  fn streamed(run: &str) -> Streamed {
    streamed_into(run, &crate::state::agents::Log::none())
  }

  fn streamed_into(run: &str, log: &crate::state::agents::Log) -> Streamed {
    let mut child = command(run, Start::Now, &[], None).stdout(Stdio::piped()).spawn().unwrap();
    let gathered = Arc::new(Mutex::new(Vec::new()));
    let reader = log.follow(child.stdout.take().unwrap(), Some(Arc::clone(&gathered)));
    (child, gathered, vec![reader])
  }

  #[test]
  fn each_line_reaches_the_log_as_the_command_prints_it() {
    let path = std::env::temp_dir().join(format!("spawn-log-{}", std::process::id()));
    let log = crate::state::agents::Log::into_file(path.clone());
    let (mut child, _, readers) = streamed_into("echo one; sleep 1; echo two", &log);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let early = std::fs::read_to_string(&path).unwrap();

    wait(&mut child, std::time::Duration::from_secs(5), std::time::Duration::from_millis(10)).unwrap();
    assert!(drain(readers, std::time::Duration::from_secs(1)));
    let whole = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    assert!(early.contains("one") && !early.contains("two"), "{}", early);
    assert!(whole.contains("one") && whole.contains("two"), "{}", whole);
  }

  #[test]
  fn a_child_left_holding_the_output_never_holds_the_drain_past_its_grace() {
    let (mut child, gathered, readers) = streamed("perl -e '$|=1; setpgrp; print \"$$\\n\"; close STDIN; sleep 3; print \"late\\n\"' & writer=$!; until [ \"$(ps -o pgid= -p $writer | tr -d ' ')\" = $writer ]; do sleep 0.01; done; exit 0");

    wait(&mut child, std::time::Duration::from_secs(5), std::time::Duration::from_millis(10)).unwrap();
    let began = std::time::Instant::now();
    let reader_ended = readers.iter().all(std::thread::JoinHandle::is_finished);
    let whole = drain(readers, std::time::Duration::from_millis(200));
    let took = began.elapsed();
    let printed = String::from_utf8(gathered.lock().unwrap().clone()).unwrap();
    let writer: i32 = printed.trim().parse().unwrap();
    let still_held = unsafe { libc::kill(writer, 0) } == 0;
    let own_group = unsafe { libc::getpgid(writer) } == writer;
    unsafe {
      libc::kill(-writer, libc::SIGKILL);
    }

    assert!(own_group, "the writer shares the launcher's group");
    assert!(!reader_ended && still_held, "the writer let go of the output before the drain");
    assert!(!whole);
    assert!(took < std::time::Duration::from_secs(1), "{:?}", took);
    assert!(!printed.contains("late"), "{}", printed);
  }

  #[test]
  fn a_deadline_is_past_once_the_limit_has_elapsed() {
    assert!(past_deadline(1_000, 2_000, std::time::Duration::from_millis(1_000)));
  }

  #[test]
  fn a_deadline_is_not_past_one_millisecond_before_the_limit() {
    assert!(!past_deadline(1_000, 1_999, std::time::Duration::from_millis(1_000)));
  }

  #[test]
  fn a_clock_behind_the_start_is_not_past_the_deadline() {
    assert!(!past_deadline(2_000, 1_000, std::time::Duration::from_millis(1)));
  }

  #[test]
  fn a_wait_for_output_lets_a_helper_finish_printing_after_the_command_exits() {
    let (mut child, gathered, readers) = streamed("(sleep 0.3; echo late) & exit 0");

    let waited = wait_for(&mut child, &readers, std::time::Duration::from_secs(5), std::time::Duration::from_millis(10)).unwrap();
    drain(readers, std::time::Duration::from_secs(1));

    assert!(waited.exit.is_some_and(|status| status.success()));
    assert_eq!(*gathered.lock().unwrap(), b"late\n");
  }

  #[test]
  fn a_wait_for_output_still_stops_at_its_limit() {
    let (mut child, _, readers) = streamed("(sleep 5; echo late) & exit 0");

    let waited = wait_for(&mut child, &readers, std::time::Duration::from_millis(200), std::time::Duration::from_millis(10)).unwrap();

    assert!(waited.exit.is_none());
  }

  #[test]
  fn a_watch_reads_exit_grace_and_deadline_without_blocking() {
    let mut child = command("exit 0", Start::Now, &[], None).spawn().unwrap();
    let watch = Watch::new(crate::gates::process::now_millis(), std::time::Duration::from_secs(60), std::time::Duration::from_millis(100));
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(watch.newly_exited(None, &child));
    let exited_at = Some(crate::gates::process::now_millis());
    let _ = child.wait();

    assert!(!watch.newly_exited(exited_at, &child));
    assert!(!watch.drained(exited_at, false) && watch.drained(exited_at, true) && !watch.drained(None, false));
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(watch.drained(exited_at, false));
    assert!(!watch.stop_if_timed_out(&child));
  }

  #[test]
  fn a_watch_past_its_deadline_stops_the_command_group() {
    let mut child = command("sleep 5", Start::Now, &[], None).spawn().unwrap();
    let watch = Watch::new(0, std::time::Duration::from_millis(1), std::time::Duration::ZERO);

    assert!(watch.stop_if_timed_out(&child));
    assert!(!child.wait().unwrap().success());
  }

  #[test]
  fn an_environment_value_keeps_bytes_that_are_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    let value = OsStr::from_bytes(b"dir-\xff");
    let mut command = command("printf %s \"$SPAWN_BYTES\"", Start::Now, &[("SPAWN_BYTES", value)], None);
    command.stdout(Stdio::piped());

    let done = command.output().unwrap();

    assert_eq!(done.stdout, b"dir-\xff");
  }

  #[test]
  fn a_released_command_runs_only_after_go_and_reads_the_rest_of_its_input() {
    let (code, printed) = output_of(command("cat", Start::Released, &[], None), Some("go\nbrief\n"));

    assert_eq!(code, Some(0));
    assert_eq!(printed, "brief\n");
  }

  #[test]
  fn a_released_command_never_released_exits_125_without_running() {
    let (code, printed) = output_of(command("echo ran", Start::Released, &[], None), Some(""));

    assert_eq!(code, Some(125));
    assert_eq!(printed, "");
  }

  #[test]
  fn a_released_command_with_no_input_reads_nothing_after_go() {
    let (code, printed) = output_of(command("cat; echo done", Start::ReleasedWithNoInput, &[], None), Some("go\nleft over\n"));

    assert_eq!(code, Some(0));
    assert_eq!(printed, "done\n");
  }

  #[test]
  fn every_command_leads_its_own_process_group() {
    let (code, printed) = output_of(command("ps -o pgid= -p $$; echo $$", Start::Now, &[], None), None);

    let ids: Vec<u32> = printed.lines().map(|line| line.trim().parse().unwrap()).collect();
    assert_eq!(code, Some(0));
    assert_eq!(ids.len(), 2, "{}", printed);
    assert!(ids[0] > 0 && ids[0] == ids[1], "{}", printed);
  }
}

use crate::features;
use crate::format::saga::Saga;
use crate::gates;
use crate::gates::check::{OUTPUT_GRACE, RELEASE, REVIEW_TIMEOUT};
use crate::gates::findings;
use crate::gates::outcome::Answer;
use crate::gates::{changes, keys, placeholders};
use crate::output::message::{self, Message, OpinionBrief, ReviewBrief};
use crate::progression::machine;
use crate::progression::types::{Attempt, Gate, Judged, Raised, Receipt, Skipped, State, Vote};
use crate::requests::request;
use crate::state::agents::{self, Log};
use crate::state::{history, runners, store};
use anyhow::Context;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;

pub(crate) const DEFAULT_ROUND_CAP: usize = 10;

pub(crate) struct Reviewed {
  pub(crate) told: String,
  pub(crate) passed: Option<usize>,
  pub(crate) skipped: Option<String>,
}

pub(crate) fn review(guard: fs::File, name: &str, saga: &Saga, state: State) -> anyhow::Result<Reviewed> {
  let at = state.at(saga);
  let settled = settled()?;
  let (config_path, config_read) = crate::config::load();
  let by_user = saga.chapter[at].by_user;
  let reviewer = match reviewer_of(&config_path, &config_read) {
    Err(problem) if by_user => return leave_to_user(name, saga, state, &problem),
    reviewer => reviewer?,
  };
  let second = hook_of(&config_path, &config_read, crate::config::SECOND)?;
  let id = keys::fresh_id()?;
  let session = review_folder(name)?;
  let round = state.rejected() + 1;
  let job = Reviewing {
    name,
    run: state.run,
    attempt_hash: keys::hash_key(&id),
    reviewer: &reviewer,
    second: second.as_deref(),
    session: &session,
    number: at + 1,
    saga: &saga.name,
    title: &saga.chapter[at].title,
    prompt: &saga.chapter[at].prompt,
    counted: machine::place_of(saga, at).map(|(entry, inner)| (entry, inner, round)),
    id,
  };
  let log = run_log(&job);
  let lease = take_driver_lease(name)?;
  let brief = brief(saga, job.number, &job.id, &settled, &changes::write(name)?);
  let launched = launch(&reviewer, &session, &log, &output_path(name)?)?;
  let state = store::with_checkpoint(name, machine::review_begun(state))?;
  let attempt_number = state.attempts + 1;
  let runner = lib::process::identity(launched.0.id());
  runner.iter().try_for_each(|runner| runners::record_runner(name, runner))?;
  let attempt = Attempt {
    reviewer: reviewer.clone(),
    runner,
    counted: true,
    ..gates::outcome::attempt(saga, &state, Gate::Review, &job.id)?
  };
  let started = attempt.started;
  store::write_state(name, &machine::started(state, attempt))?;
  drop(guard);

  run_reviewer(&job, &brief, started, log, launched)?;
  let unsure = findings::unsure(&vote_of(&reviewing_state(name, job.run, &job.attempt_hash)?));
  let opinion = if unsure.is_empty() { Opinion::default() } else { second_opinion(&job, attempt_number, &unsure)? };
  let guard = store::lock()?;
  let settled = settle_vote(&guard, &job, opinion)?;
  let receipt = gates::attempt::acknowledged(name, settled)?;
  drop(guard);
  drop(lease);
  Ok(Reviewed {
    told: receipt.outcome,
    passed: receipt.passed,
    skipped: receipt.skipped,
  })
}

fn leave_to_user(name: &str, saga: &Saga, state: State, problem: &anyhow::Error) -> anyhow::Result<Reviewed> {
  let (state, events) = machine::left_to_user(saga, state, &problem.to_string());
  history::record(&events);
  store::write_state(name, &state)?;
  Ok(Reviewed {
    told: String::new(),
    passed: None,
    skipped: None,
  })
}

struct Reviewing<'a> {
  name: &'a str,
  run: u64,
  attempt_hash: String,
  id: String,
  reviewer: &'a str,
  second: Option<&'a str>,
  session: &'a Path,
  number: usize,
  saga: &'a str,
  title: &'a str,
  prompt: &'a str,
  counted: Option<(String, usize, usize)>,
}

fn run_log(job: &Reviewing) -> Log {
  Log::begin(job.name, agents::REVIEWER, job.number, job.title, Some(&job.id), job.counted.clone(), false)
}

fn run_reviewer(job: &Reviewing, brief: &str, started: u64, mut log: Log, launched: Launched) -> anyhow::Result<()> {
  let (mut child, mut gathered, mut at_end, mut readers) = launched;
  let mut exited_at: Option<u64> = None;
  let watch = lib::spawn::Watch::new(started, REVIEW_TIMEOUT, OUTPUT_GRACE);
  let mut output_ended = false;
  let mut asked_for_an_answer = false;
  let mut failed = false;
  let mut first: Option<Vote> = None;
  release(&mut child, brief);
  let vote = loop {
    let exited = watch.newly_exited(exited_at, &child);
    let late = !exited && exited_at.is_none() && watch.stop_if_timed_out(&child);
    if exited || late {
      failed = reap(&store::lock()?, job.name, &mut child).is_ok_and(|status| !status.success());
      exited_at = Some(lib::process::now_millis());
    }
    still_running(job)?;
    output_ended = output_ended || at_end.try_recv().is_ok();
    if late || (exited_at.is_some() && watch.drained(exited_at, output_ended)) {
      let read = findings::read(&printed(&gathered), &job.id).filter(|_| !late).map(|vote| findings::unquoted(vote, Path::new(".")));
      let (outcome, follow_up) = match (read, &first) {
        (Some((vote, missing)), None) if !missing.is_empty() => {
          first = Some(vote);
          ("sent back", Message::Unquoted { missing })
        }
        (Some((vote, _)), _) => break vote,
        (None, _) if !late && !asked_for_an_answer => {
          asked_for_an_answer = true;
          (NO_VERDICT, Message::FollowUp)
        }
        (None, None) if !late && failed => {
          let errors = fs::read(output_path(job.name)?.with_extension("err")).unwrap_or_default();
          break findings::broken(&printed(&gathered), &String::from_utf8_lossy(&errors));
        }
        (None, _) => break findings::given_up(first.take(), late),
      };
      lib::spawn::drain(std::mem::take(&mut readers), OUTPUT_GRACE);
      log.end(outcome);
      log = run_log(job);
      (child, gathered, at_end, readers) = launch(job.reviewer, job.session, &log, &output_path(job.name)?)?;
      renew_runner(job, &mut child)?;
      release(&mut child, &format!("{}\n\n{}", message::text(&follow_up).trim_end(), brief));
      exited_at = None;
      output_ended = false;
      continue;
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
  };
  keys::record_vote(&store::lock()?, job.name, &job.id, &vote)?;
  lib::spawn::drain(readers, OUTPUT_GRACE);
  let (outcome, skipped) = findings::told(&vote);
  note_skipped(&log, skipped);
  log.end(outcome);
  Ok(())
}

fn printed(gathered: &std::sync::Mutex<Vec<u8>>) -> String {
  gathered.lock().map(|held| String::from_utf8_lossy(&held).into_owned()).unwrap_or_default()
}

fn release(child: &mut std::process::Child, brief: &str) {
  use std::io::Write;
  let _ = child.stdin.take().map(|mut released| released.write_all(&[RELEASE, brief.as_bytes()].concat()));
}

fn note_skipped(log: &Log, skipped: &[Skipped]) {
  for skipped in skipped {
    log.note(&format!("saga: skipped: {}: {}", skipped.finding, skipped.reason));
  }
}

const LOST: &str = "the result was lost to a restart";

fn reviewing_state(name: &str, run: u64, hash: &str) -> anyhow::Result<State> {
  let now = store::read_state(name).ok().filter(|now| now.run == run && now.running().as_ref().is_some_and(|attempt| attempt.hash == hash));
  now.ok_or(LOST).map_err(anyhow::Error::msg)
}

fn still_running(job: &Reviewing) -> anyhow::Result<()> {
  reviewing_state(job.name, job.run, &job.attempt_hash).map(drop)
}

fn stop_unrecorded(child: &mut std::process::Child) {
  lib::process::stop_group(child.id());
  let _ = child.wait();
}

fn renew_runner(job: &Reviewing, child: &mut std::process::Child) -> anyhow::Result<()> {
  let _guard = store::lock()?;
  let runner = lib::process::identity(child.id());
  let renew = |attempt: &mut Attempt| attempt.runner = runner.clone();
  let renamed = reviewing_state(job.name, job.run, &job.attempt_hash).map(|now| machine::with_attempt(now, &job.attempt_hash, renew).unwrap_or_default());
  store::write_state(job.name, &renamed.inspect_err(|_| stop_unrecorded(child))?)?;
  runner.iter().try_for_each(|runner| runners::record_runner(job.name, runner))
}

fn vote_of(state: &State) -> Vote {
  state.running().as_ref().and_then(|attempt| attempt.answer.clone()).unwrap_or_else(findings::silent)
}

#[derive(Default)]
struct Opinion {
  wrong: Vec<Option<String>>,
  failed: Option<String>,
}

/// A second reviewer that gives no answer is as good as none, so the first then judges its own doubts.
fn second_opinion(job: &Reviewing, attempt: usize, unsure: &[Raised]) -> anyhow::Result<Opinion> {
  if let Some(second) = job.second {
    let kept = create_folder(&review_folder(job.name)?.join("second-reviewer"));
    let opinion = opinion_of(job, second, kept, attempt, unsure, ", so the first reviewer judges")?;
    if opinion.failed.is_none() {
      return Ok(opinion);
    }
  }
  let fresh = fresh_folder(&review_folder(job.name)?.join("second"));
  opinion_of(job, job.reviewer, fresh, attempt, unsure, "")
}

fn opinion_of(job: &Reviewing, command: &str, session: anyhow::Result<PathBuf>, attempt: usize, unsure: &[Raised], instead: &str) -> anyhow::Result<Opinion> {
  let failed = |why: &str| Opinion {
    wrong: Vec::new(),
    failed: Some(String::from(why)),
  };
  let id = keys::fresh_id()?;
  let log = Log::begin(job.name, agents::SECOND_OPINION, job.number, job.title, Some(&id), job.counted.clone(), false);
  let output = reviewing_folder(job.name)?.join(format!("second-{}.out", attempt));
  let launched = session.and_then(|session| launch(command, &session, &log, &output));
  let opinion = match launched {
    Ok(launched) => heard_opinion(job, &id, launched, unsure)?.map_err(failed),
    Err(_) => Err(failed("could not start")),
  };
  for kind in ["out", "err", "timeout"] {
    let _ = fs::remove_file(output.with_extension(kind));
  }
  let stands = unsure.len() - opinion.as_ref().map_or(0, |wrong| wrong.iter().flatten().count());
  let opinion = opinion.map_or_else(|failed| failed, |wrong| Opinion { wrong, failed: None });
  let refuted = unsure.iter().zip(&opinion.wrong).filter_map(|(raised, reason)| {
    Some(Skipped {
      finding: findings::line_of(raised),
      reason: findings::refuted(reason.as_ref()?),
    })
  });
  note_skipped(&log, &refuted.collect::<Vec<Skipped>>());
  match &opinion.failed {
    Some(why) => {
      log.note(&format!("saga: second opinion failed: {}{}", why, instead));
      log.end(NO_VERDICT);
    }
    None => log.end(&format!("{} of {} stand", stands, unsure.len())),
  }
  Ok(opinion)
}

fn heard_opinion(job: &Reviewing, id: &str, launched: Launched, unsure: &[Raised]) -> anyhow::Result<findings::Heard> {
  let (mut child, gathered, at_end, readers) = launched;
  let guard = store::lock()?;
  lib::process::identity(child.id()).iter().try_for_each(|runner| runners::record_runner(job.name, runner))?;
  drop(guard);
  release(&mut child, &opinion_brief(job, unsure, id));
  let watch = lib::spawn::Watch::new(lib::process::now_millis(), REVIEW_TIMEOUT, OUTPUT_GRACE);
  let mut exited_at = None;
  let mut output_ended = false;
  let mut lost = Ok(());
  let mut late = false;
  while lost.is_ok() && exited_at.is_none() && !late {
    std::thread::sleep(std::time::Duration::from_millis(50));
    exited_at = watch.newly_exited(exited_at, &child).then(lib::process::now_millis);
    late = exited_at.is_none() && watch.stop_if_timed_out(&child);
    lost = still_running(job);
  }
  let _ = reap(&store::lock()?, job.name, &mut child);
  lost?;
  while exited_at.is_some() && !watch.drained(exited_at, output_ended) {
    output_ended = at_end.recv_timeout(std::time::Duration::from_millis(50)).is_ok();
  }
  let output = printed(&gathered);
  lib::spawn::drain(readers, OUTPUT_GRACE);
  Ok(findings::heard(late, findings::read_opinion(&output, id, unsure.len())))
}

fn opinion_brief(job: &Reviewing, unsure: &[Raised], id: &str) -> String {
  message::text(&Message::OpinionBrief(OpinionBrief {
    step: job.number,
    saga: String::from(job.saga),
    project: project_folder(),
    prompt: String::from(job.prompt),
    claims: unsure.to_vec(),
    id: String::from(id),
  }))
}

fn settle_vote(guard: &fs::File, job: &Reviewing, opinion: Opinion) -> anyhow::Result<Receipt> {
  let now = reviewing_state(job.name, job.run, &job.attempt_hash)?;
  let (answer, judged) = findings::settle(vote_of(&now), &opinion.wrong);
  let judged = Judged { failed: opinion.failed, ..judged };
  let told = machine::with_attempt(now, &job.attempt_hash, |attempt| attempt.judged = judged).ok_or(LOST).map_err(anyhow::Error::msg)?;
  store::write_state(job.name, &told)?;
  gates::attempt::present(guard, &job.id, answer)
}

const SAGA_KEYS: [&str; 8] = [
  features::APPROVE_FOR_ME,
  crate::config::READ,
  crate::config::SECOND,
  crate::config::WRITE,
  "round_cap",
  "features",
  crate::config::ISSUES,
  "kinds",
];

pub(crate) fn tools_config_of(path: &Path, read: &std::io::Result<String>) -> anyhow::Result<Option<serde_json::Map<String, serde_json::Value>>> {
  let text = match read {
    Ok(text) => text,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
    Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => return Err(anyhow::Error::msg(error.to_string())),
    Err(error) => return Err(anyhow::anyhow!("cannot read {}: {}", path.display(), error)),
  };
  let unreadable = |reason: &str| format!("cannot read {}: {}", path.display(), reason);
  let config: serde_json::Value = serde_json::from_str(text).map_err(|error| unreadable(&error.to_string())).map_err(anyhow::Error::msg)?;
  let Some(config) = config.as_object() else { return Err(anyhow::Error::msg(unreadable("it is not a JSON object"))) };
  features::refuse_bad_window(path, config)?;
  let Some(tools) = config.get("saga") else { return Ok(None) };
  let Some(tools) = tools.as_object() else { return Err(anyhow::Error::msg(unreadable("saga is not an object"))) };
  if let Some(unknown) = tools.keys().find(|key| !SAGA_KEYS.contains(&key.as_str())) {
    return Err(anyhow::Error::msg(unreadable(&format!("saga.{} is not a saga setting", unknown))));
  }
  for (key, allowed) in [
    (crate::config::READ, &["review_dir"][..]),
    (crate::config::SECOND, &["review_dir"]),
    (crate::config::WRITE, &["build_dir"]),
    (crate::config::ISSUES, &[]),
  ] {
    let refused = match tools.get(key) {
      None => None,
      Some(serde_json::Value::String(command)) => placeholders::refused(command, key, allowed),
      Some(_) => Some(format!("saga.{} is not a command", key)),
    };
    if let Some(refused) = refused {
      return Err(anyhow::Error::msg(unreadable(&refused)));
    }
  }
  features::refuse_bad_approval(path, tools)?;
  features::refuse_unknown(path, tools)?;
  features::refuse_bad_kinds(path, tools)?;
  Ok(Some(tools.clone()))
}

pub(crate) fn reviewer_set() -> String {
  let (path, read) = crate::config::load();
  reviewer_of(&path, &read).unwrap_or_default()
}

pub(crate) fn rebase_command(command: &str, folder: &Path) -> String {
  let mut swaps = Vec::new();
  for words in shell_parts(command) {
    let Some(script) = script_word(&words) else { continue };
    let candidate = folder.join(&script.text);
    if Path::new(&script.text).is_relative() {
      swaps.push((script.span.clone(), candidate));
    }
  }
  let mut line = command.to_string();
  for (span, path) in swaps.iter().rev() {
    line.replace_range(span.clone(), &format!("'{}'", path.to_string_lossy().replace('\'', "'\\''")));
  }
  line
}

fn script_word(words: &[Word]) -> Option<&Word> {
  let mut rest = words.iter();
  let first = rest.next()?;
  let named = Path::new(&first.text).file_name().and_then(|name| name.to_str());
  match named {
    Some(name) if INTERPRETERS.contains(name) => rest.find(|word| !word.text.starts_with('-')),
    _ => first.text.contains('/').then_some(first),
  }
}

struct Word {
  text: String,
  span: std::ops::Range<usize>,
}

fn shell_parts(line: &str) -> Vec<Vec<Word>> {
  let mut parts = vec![Vec::new()];
  let mut word = String::new();
  let mut start = None;
  let mut end = 0;
  let mut quote = None;
  let mut characters = line.char_indices();
  while let Some((index, character)) = characters.next() {
    let after = index + character.len_utf8();
    match (quote, character) {
      (Some('\''), '\'') | (Some('"'), '"') => {
        quote = None;
        end = after;
      }
      (Some('"'), '\\') | (None, '\\') => {
        start.get_or_insert(index);
        end = after;
        if let Some((next, escaped)) = characters.next() {
          word.push(escaped);
          end = next + escaped.len_utf8();
        }
      }
      (Some(_), _) => {
        word.push(character);
        end = after;
      }
      (None, '\'' | '"') => {
        quote = Some(character);
        start.get_or_insert(index);
        end = after;
      }
      (None, _) if character.is_whitespace() || matches!(character, '|' | ';' | '&') => {
        if let Some(begun) = start.take()
          && let Some(part) = parts.last_mut()
        {
          let text = std::mem::take(&mut word);
          part.push(Word { text, span: begun..end });
        }
        if !character.is_whitespace() || character == '\n' {
          parts.push(Vec::new());
        }
      }
      (None, _) => {
        word.push(character);
        start.get_or_insert(index);
        end = after;
      }
    }
  }
  if let Some(begun) = start
    && let Some(part) = parts.last_mut()
  {
    part.push(Word { text: word, span: begun..end });
  }
  parts
}

static INTERPRETERS: LazyLock<HashSet<&str>> = LazyLock::new(|| ["sh", "bash", "dash", "zsh", "python", "python3", "node", "deno", "perl", "ruby"].into_iter().collect());

pub(crate) fn hook_of(path: &Path, read: &std::io::Result<String>, key: &str) -> anyhow::Result<Option<String>> {
  let tools = tools_config_of(path, read)?.unwrap_or_default();
  Ok(tools.get(key).and_then(serde_json::Value::as_str).filter(|command| !command.trim().is_empty()).map(String::from))
}

pub(crate) fn reviewer_of(path: &Path, read: &std::io::Result<String>) -> anyhow::Result<String> {
  hook_of(path, read, crate::config::READ)?.ok_or_else(|| anyhow::anyhow!("no read hook set: run saga init or add saga.hooks.read to {}", path.display()))
}

pub(crate) fn round_cap() -> anyhow::Result<usize> {
  let (path, read) = crate::config::load();
  let Some(tools) = tools_config_of(&path, &read)? else { return Ok(DEFAULT_ROUND_CAP) };
  let Some(cap) = tools.get("round_cap") else { return Ok(DEFAULT_ROUND_CAP) };
  match cap.as_u64() {
    Some(cap) if cap >= 1 => Ok(cap as usize),
    _ => Err(anyhow::anyhow!("cannot read {}: saga.round_cap is not a whole number of at least 1", path.display())),
  }
}

const DECISIONS: &str = ".saga/decisions.md";

fn settled() -> anyhow::Result<Vec<String>> {
  let mut lines = Vec::new();
  if Path::new(DECISIONS).exists() {
    let decisions = fs::read_to_string(DECISIONS).with_context(|| format!("cannot read {}", DECISIONS))?;
    lines.push(String::from("Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:"));
    lines.extend(decisions.lines().map(String::from));
  }
  Ok(lines)
}

fn project_folder() -> String {
  fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default()
}

pub(crate) fn brief(saga: &Saga, number: usize, id: &str, settled: &[String], changes: &[String]) -> String {
  let step = &saga.chapter[number - 1];
  let prompt = if step.by_user { format!("{}\n{}", step.prompt, message::FOR_THE_USER) } else { step.prompt.clone() };
  message::text(&Message::ReviewBrief(ReviewBrief {
    step: number,
    saga: saga.name.clone(),
    project: project_folder(),
    prompt,
    changes: changes.to_vec(),
    settled: settled.to_vec(),
    id: String::from(id),
  }))
}

const NO_VERDICT: &str = "no verdict";

type Launched = (std::process::Child, std::sync::Arc<std::sync::Mutex<Vec<u8>>>, std::sync::mpsc::Receiver<()>, Vec<std::thread::JoinHandle<()>>);

fn launch(reviewer: &str, session: &Path, log: &Log, output: &Path) -> anyhow::Result<Launched> {
  let expanded = placeholders::expand(reviewer, "review_dir", session);
  let mut command = lib::spawn::command(&expanded, lib::spawn::Start::Released, &[("SAGA_REVIEW_DIR", session.as_os_str())], None);
  let errors_path = output.with_extension("err");
  store::remove_present(output)?;
  store::remove_present(&errors_path)?;
  let written = fs::OpenOptions::new().create(true).write(true).truncate(true).open(output);
  let written = written.with_context(|| format!("cannot write {}", output.display()))?;
  written.lock().with_context(|| format!("cannot lock {}", output.display()))?;
  let errors = fs::OpenOptions::new().create(true).write(true).truncate(true).open(&errors_path);
  let errors = errors.with_context(|| format!("cannot write {}", errors_path.display()))?;
  let spawned = command.stdout(Stdio::from(written)).stderr(Stdio::from(errors)).spawn();
  drop(command);
  let child = spawned.with_context(|| format!("could not start the reviewer `{}`", reviewer))?;
  start_timer(output, child.id())?;
  let tail = |path: &Path| -> anyhow::Result<Tail> {
    let file = fs::File::open(path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok(Tail { file, path: output.to_path_buf() })
  };
  let gathered = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
  let (ended, at_end) = std::sync::mpsc::channel::<()>();
  let mut readers = vec![log.follow(tail(&errors_path)?, None)];
  let reader = log.follow(tail(output)?, Some(std::sync::Arc::clone(&gathered)));
  readers.push(std::thread::spawn(move || {
    let _ = reader.join();
    let _ = ended.send(());
  }));
  Ok((child, gathered, at_end, readers))
}

fn timeout_record(output: &Path) -> PathBuf {
  output.with_extension("timeout")
}

/// Starts saga itself by the path of the running program, which holds even once an update has replaced its file.
fn start_timer(output: &Path, group: u32) -> anyhow::Result<()> {
  let deadline = lib::process::now_millis() + REVIEW_TIMEOUT.as_millis() as u64;
  let _ = fs::remove_file(timeout_record(output));
  let mut command = std::process::Command::new(lib::process::this_program().context("cannot find the running saga")?);
  let start = lib::process::start_time(group).context("cannot read the reviewer's start time")?;
  command.arg("review-timer").arg(output).arg(deadline.to_string()).arg(group.to_string()).arg(start.to_string());
  use std::os::unix::process::CommandExt;
  command.process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
  let mut timer = command.spawn().context("cannot start the review timer")?;
  std::thread::spawn(move || timer.wait());
  Ok(())
}

pub(crate) fn timer(output: &str, deadline: &str, group: &str, start: &str) -> anyhow::Result<i32> {
  let output = Path::new(output);
  let (Ok(deadline), Ok(group), Ok(start)) = (deadline.parse::<u64>(), group.parse::<u32>(), start.parse::<u64>()) else {
    return Err(anyhow::Error::msg("review-timer takes an output file, a deadline, a process group and its leader's start time"));
  };
  let since = std::time::Instant::now();
  loop {
    if !lease_held(output) {
      return Ok(0);
    }
    let now = lib::process::now_millis();
    if now >= deadline {
      if lib::process::start_time(group) != Some(start) {
        return Ok(0);
      }
      let record = timeout_record(output);
      let written = output.with_extension("timeout.partial");
      fs::write(&written, deadline.to_string()).with_context(|| format!("cannot write {}", written.display()))?;
      fs::File::open(&written).and_then(|file| file.sync_all()).with_context(|| format!("cannot write {}", written.display()))?;
      fs::rename(&written, &record).with_context(|| format!("cannot write {}", record.display()))?;
      let ours = lease_held(output) && lib::process::start_time(group) == Some(start);
      return Ok(if ours { stop(group) } else { 0 });
    }
    let left = std::time::Duration::from_millis(deadline - now);
    std::thread::sleep(lib::spawn::next_look(since.elapsed(), std::time::Duration::from_secs(1)).min(left));
  }
}

fn stop(group: u32) -> i32 {
  lib::process::stop_tree(group);
  0
}

struct Tail {
  file: fs::File,
  path: PathBuf,
}

impl std::io::Read for Tail {
  fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
    loop {
      let count = self.file.read(buffer)?;
      if count > 0 {
        return Ok(count);
      }
      if !lease_held(&self.path) {
        return self.file.read(buffer);
      }
      std::thread::sleep(std::time::Duration::from_millis(25));
    }
  }
}

pub(crate) fn reviewing_folder(name: &str) -> anyhow::Result<PathBuf> {
  let folder = request::project_state_folder()
    .ok_or(String::from("no folder for the reviewer's output: set XDG_STATE_HOME or HOME"))
    .map_err(anyhow::Error::msg)?;
  create_folder(&folder.join("reviewing").join(name))
}

pub(crate) fn output_path(name: &str) -> anyhow::Result<PathBuf> {
  Ok(reviewing_folder(name)?.join("review.out"))
}

fn driver_lease(name: &str) -> anyhow::Result<PathBuf> {
  Ok(reviewing_folder(name)?.join("driver.lease"))
}

pub(crate) fn lease_held(path: &Path) -> bool {
  let Ok(file) = fs::File::open(path) else { return false };
  matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock))
}

pub(crate) fn driven(name: &str) -> bool {
  driver_lease(name).is_ok_and(|path| lease_held(&path))
}

pub(crate) fn take_driver_lease(name: &str) -> anyhow::Result<fs::File> {
  take_lease(&driver_lease(name)?, name)
}

/// A lease is seen only by a command with the same state folder, and a pid only in the same PID namespace, so either one will do.
pub(crate) fn runs(name: &str, attempt: &Attempt) -> bool {
  attempt.driver.as_ref().is_some_and(lib::process::alive) || driven(name)
}

fn take_lease(path: &Path, name: &str) -> anyhow::Result<fs::File> {
  let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path).with_context(|| format!("cannot open {}", path.display()))?;
  match file.try_lock() {
    Ok(()) => Ok(file),
    Err(_) => Err(anyhow::anyhow!("another run is already running a gate of {}", name)),
  }
}

fn vote_by_hash(output: &str, hash: &str) -> Option<Vote> {
  let id = findings::answered_id(output)?;
  (keys::hash_key(&id) == hash).then(|| findings::read(output, &id)).flatten()
}

pub(crate) const INTERRUPTED: &str = "review interrupted";

pub(crate) fn taken_over(name: &str, attempt: &Attempt) -> Option<(Answer, Judged)> {
  if runs(name, attempt) {
    return None;
  }
  let late = lib::process::now_millis() > attempt.started + (REVIEW_TIMEOUT + OUTPUT_GRACE).as_millis() as u64;
  let path = output_path(name).ok();
  let found = Found {
    held: path.as_deref().is_some_and(lease_held),
    printed: path.as_deref().and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default(),
    timed_out: path.as_deref().is_some_and(|path| timeout_record(path).exists()),
  };
  account(attempt, late, &found)
}

struct Found {
  held: bool,
  printed: String,
  timed_out: bool,
}

fn account(attempt: &Attempt, late: bool, found: &Found) -> Option<(Answer, Judged)> {
  let vote = match &attempt.answer {
    Some(vote) => Some(vote.clone()),
    None if found.timed_out || (found.held && late) => Some(findings::given_up(None, true)),
    None if found.held => return None,
    None => vote_by_hash(&found.printed, &attempt.hash),
  };
  Some(match vote {
    Some(vote) => findings::settle(vote, &[]),
    None => (Answer::Reject(String::from(INTERRUPTED)), Judged::default()),
  })
}

fn reap(guard: &fs::File, name: &str, child: &mut std::process::Child) -> std::io::Result<std::process::ExitStatus> {
  lib::process::stop_group(child.id());
  let exited = child.wait();
  runners::forget_runner(guard, name, child.id());
  exited
}

pub(crate) fn session_folder(name: &str) -> Option<PathBuf> {
  Some(request::project_state_folder()?.join("review").join(name))
}

pub(crate) fn review_folder(name: &str) -> anyhow::Result<PathBuf> {
  let folder = session_folder(name).ok_or(String::from("no folder for the reviewer session: set XDG_STATE_HOME or HOME")).map_err(anyhow::Error::msg)?;
  create_folder(&folder)
}

fn fresh_folder(folder: &Path) -> anyhow::Result<PathBuf> {
  let _ = fs::remove_dir_all(folder);
  create_folder(folder)
}

fn create_folder(folder: &Path) -> anyhow::Result<PathBuf> {
  fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
  Ok(folder.to_path_buf())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_reviewer_saga_could_not_record_is_stopped() {
    let mut child = lib::spawn::command("sleep 30", lib::spawn::Start::Now, &[], None).spawn().unwrap();
    let begun = std::time::Instant::now();

    stop_unrecorded(&mut child);

    assert!(child.try_wait().unwrap().is_some());
    assert!(begun.elapsed() < std::time::Duration::from_secs(20));
  }

  #[test]
  fn a_lease_already_held_refuses_a_second_driver() {
    let path = std::env::temp_dir().join(format!("saga-lease-{}", std::process::id()));
    let first = take_lease(&path, "work").unwrap();

    let second = take_lease(&path, "work").err().map(|error| error.to_string());

    drop(first);
    let _ = fs::remove_file(&path);
    assert_eq!(second.as_deref(), Some("another run is already running a gate of work"));
  }

  fn attempt(answer: Option<Vote>) -> Attempt {
    Attempt {
      number: 1,
      gate: Gate::Review,
      hash: keys::hash_key("b"),
      entry: String::from("c1"),
      inner: 0,
      fixing: None,
      work: String::new(),
      reviewer: String::from("sh b"),
      started: 0,
      runner: None,
      driver: None,
      answer,
      judged: Judged::default(),
      counted: true,
    }
  }

  fn told(found: Option<(Answer, Judged)>) -> Option<String> {
    found.map(|(answer, _)| match answer {
      Answer::Approve | Answer::Nothing => String::from("approve"),
      Answer::Reject(text) => format!("reject {}", text),
      Answer::Escalate(text) => format!("escalate {}", text),
    })
  }

  fn found(held: bool, timed_out: bool, printed: &str) -> Found {
    Found {
      held,
      printed: String::from(printed),
      timed_out,
    }
  }

  #[test]
  fn a_running_reviewer_keeps_the_round_in_flight_until_it_is_late() {
    let early = account(&attempt(None), false, &found(true, false, ""));
    let late = account(&attempt(None), true, &found(true, false, ""));
    let recorded = account(&attempt(None), false, &found(true, true, ""));
    let answered = account(&attempt(Some(Vote::Approve)), false, &found(true, false, ""));

    assert!(early.is_none());
    assert_eq!(told(late).as_deref(), Some("reject review timed out"));
    assert_eq!(told(recorded).as_deref(), Some("reject review timed out"));
    assert_eq!(told(answered).as_deref(), Some("approve"));
  }

  #[test]
  fn a_round_taken_over_skips_only_the_doubtful() {
    let raised = |problem: &str, level: &str| serde_json::json!({ "rule": "it works", "at": "gone.rs:1", "lines": "let a;", "problem": problem, "level": level, "harm": "high" });
    let answer = serde_json::json!({ "verdict": "reject", "id": "b", "findings": [raised("one", "likely"), raised("two", "doubtful"), raised("three", "certain")] });

    let settled = account(&attempt(None), false, &found(false, false, &answer.to_string()));

    let judged = settled.as_ref().map(|(_, judged)| judged.clone()).unwrap_or_default();
    assert_eq!(told(settled).as_deref(), Some("reject 1. gone.rs:1: one (harm: high, rule: it works)\n2. gone.rs:1: three (harm: high, rule: it works)"));
    assert_eq!(judged.skipped.len(), 1);
    assert_eq!(judged.skipped[0].finding, "gone.rs:1: two (harm: high, rule: it works)");
    assert_eq!(judged.failed, None);
  }

  #[test]
  fn a_round_whose_reviewer_is_gone_unheard_was_interrupted() {
    let settled = account(&attempt(None), false, &found(false, false, ""));

    assert_eq!(told(settled).as_deref(), Some("reject review interrupted"));
  }
}

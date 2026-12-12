use crate::commands::shape;
use crate::features;
use crate::format::saga::{Check, Saga};
use crate::gates::check::{OUTPUT_GRACE, RELEASE, RELEASED_THEN, REVIEW_TIMEOUT};
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::outcome::{Answer, Applied, Unlocked};
use crate::gates::{check, keys, outcome, placeholders};
use crate::output::{print, warn};
use crate::progression::{holding, passing, progress};
use crate::state::agents::Log;
use crate::state::types::{Attempt, Ballot, Gate, Kept, Lifecycle, Receipt, State};
use crate::state::{agents, history, runners, store};
use crate::trust::{pin, request};
use crate::{Outcome, gates};
use anyhow::Context;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

// The failing advance that brings a step's count to this holds it when the tools config sets no `saga.round_cap`, so a
// step the agent cannot pass is never looped on.
pub(crate) const DEFAULT_ROUND_CAP: usize = 10;

// A review gate's policy: approve passes the chapter, a reject counts one failed advance and opens a round with its
// findings and fix steps, holding the step at the round cap, and escalate holds it for the user at once.
pub(crate) fn review_outcome(name: &str, saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Applied> {
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  let held_event = format!("Step {} held: {}", number, chapter.goal);
  let place = saga.entries.iter().position(|found| Some(&found.id) == state.entry().as_ref()).unwrap_or_default();
  let inner = state.inner().unwrap_or_default();
  match answer {
    Answer::Approve => Ok(passing::pass_active(saga, state)),
    Answer::Reject(text) => {
      let rejected_event = format!("Review rejected on step {}: {}", number, text);
      if state.failures() + 1 >= cap {
        // A reject that holds the chapter is a round of its own, kept as the last one.
        let mut kept = progress::keep_findings(state);
        let round = Kept {
          id: kept.entry().clone().unwrap_or_default(),
          inner: kept.inner().unwrap_or_default(),
          round: kept.rejected() + 1,
          findings: progress::split_findings(&text),
        };
        kept.kept.push(round);
        let (held, published) = keys::hold(name, saga, progress::record_rounds(kept), text.clone());
        return Ok((holding::past_hold(saga, held, place, inner), format!("held step {}: {}", number, text), vec![rejected_event, held_event], 0, 0, !published));
      }
      let entering = !chapter.steps.is_empty();
      let kept = progress::keep_findings(state);
      let mut rejected = kept;
      for active in rejected.active.iter_mut() {
        active.findings = progress::split_findings(&text);
        active.failures += 1;
        active.rejected += 1;
        active.fixing = if entering { Some(0) } else { None };
      }
      Ok((rejected, format!("not yet: {}", text), vec![rejected_event], 0, 1, false))
    }
    Answer::Escalate(reason) => {
      let (held, published) = keys::hold(name, saga, progress::record_rounds(progress::keep_findings(state)), reason.clone());
      Ok((holding::past_hold(saga, held, place, inner), format!("held step {}: {}", number, reason), vec![held_event], 0, 0, !published))
    }
    Answer::SendBack => Err(anyhow::Error::msg("a review gate takes approve, reject or escalate")),
  }
}

pub(crate) fn review(chosen: Option<String>) -> Outcome {
  let guard = store::lock()?;
  let Some(name) = shape::pick(chosen)? else {
    return Err(anyhow::Error::msg("no saga is in progress"));
  };
  let (saga, loaded) = store::load(&name)?;
  outcome::refuse_waiting(&name, &loaded)?;
  let state = loaded;
  if state.complete() {
    return Err(anyhow::Error::msg("the saga has no active step"));
  }
  outcome::refuse_running(&state)?;
  let chapter = &saga.chapter[state.at(&saga)];
  let number = state.at(&saga) + 1;
  if !matches!(chapter.check, Check::Verdict {}) || chapter.by_user {
    return Err(anyhow::anyhow!("step {} is not a review gate", number));
  }
  if let Some(index) = state.fixing() {
    return Err(anyhow::anyhow!("step {} is on fix {}; run saga advance until its steps pass", number, index + 1));
  }
  let open = state.findings().iter().filter(|finding| !finding.closed()).count();
  if open > 0 {
    return Err(anyhow::anyhow!("{} findings are open; fix each and run saga resolve <k> before the next review", open));
  }
  let settled = settled(&state)?;

  // One read of the config gives the command, its check against the approved fingerprint and the attempt's fingerprint,
  // so a swap between them cannot launch a command other than the one checked.
  let config_path = Path::new("tools.config.json");
  let config_read = fs::read_to_string(config_path);
  // An unreadable config names its own problem before the comparison that would only say it changed.
  let tools = tools_config_of(config_path, &config_read)?;
  if chapter.agent.is_none() {
    reviewer_of(config_path, &config_read)?;
  }
  // The reviewer runs from copies of the script bytes the pin hashed, so a script swapped after this check never runs.
  let mut pinned = pin_config(config_path, &config_read, Some(&copy_folder()?));
  let config = pinned.fingerprint;
  if state.config != config {
    return Err(anyhow::Error::msg(CONFIG_CHANGED));
  }
  let (runs, setting) = match &chapter.agent {
    Some(agent) => (pinned.agents.remove(agent).flatten(), tools.as_ref().and_then(|tools| tools.get("agents")?.get(agent))),
    None => (pinned.review, tools.as_ref().and_then(|tools| tools.get("agent_review"))),
  };
  let Some(reviewers) = runs else {
    return Err(anyhow::Error::msg("cannot copy the reviewer's scripts into saga's state"));
  };
  let listed = setting.is_some_and(serde_json::Value::is_array);
  // Each reviewer is named by the command the config writes, since the one saga runs is a pinned copy's path.
  let written = commands_of(setting);
  let id = keys::fresh_id()?;
  // Each listed reviewer answers with its own key, kept on its ballot, while the attempt's own key stays with saga.
  let ids = match listed {
    true => reviewers.iter().map(|_| keys::fresh_id()).collect::<anyhow::Result<Vec<String>>>()?,
    false => vec![id.clone()],
  };
  let token = keys::fresh_id()?;
  // The reviewer keeps its own session for the run here, outside every pin, so a new thread needs no accept.
  let session = review_folder(&name)?;
  let sessions = match listed {
    true => (1..=reviewers.len()).map(|k| create_folder(&session.join(k.to_string()))).collect::<anyhow::Result<Vec<PathBuf>>>()?,
    false => vec![session],
  };
  let goal = saga.chapter[state.at(&saga)].goal.clone();
  let place = progress::place_of(&saga, state.at(&saga));
  let round = state.rejected() + 1;
  let counted = place.clone().map(|(entry, inner)| (entry, inner, round));
  // Every reviewer starts now, each held until its brief is released, so all of a list review at once.
  let tokens = match listed {
    true => reviewers.iter().map(|_| keys::fresh_id()).collect::<anyhow::Result<Vec<String>>>()?,
    false => vec![token],
  };
  let placed = |k: usize| listed.then_some((k, reviewer_name(&written[k])));
  let logs: Vec<Log> = (0..reviewers.len()).map(|k| run_log(&name, placed(k), number, &goal, &ids[k], counted.clone())).collect();
  let mut launches = Vec::new();
  for k in 0..reviewers.len() {
    launches.push(launch(&reviewers[k], &sessions[k], &tokens[k], &logs[k])?);
  }
  let state = store::with_checkpoint(&name, state)?;
  let attempt_number = state.attempts + 1;
  let attempt_hash = keys::hash_key(&id);
  let ballot = |k: usize| Ballot {
    hash: keys::hash_key(&ids[k]),
    answer: None,
    runner: gates::process::identity(launches[k].0.id()),
    token: Some(keys::hash_key(&tokens[k])),
  };
  let ballots = match listed {
    true => (0..reviewers.len()).map(ballot).collect(),
    false => Vec::new(),
  };
  for runner in launches.iter().filter_map(|launched| gates::process::identity(launched.0.id())) {
    runners::record_runner(&name, &runner)?;
  }
  let attempt = Attempt {
    number: attempt_number,
    gate: Gate::Review,
    hash: attempt_hash.clone(),
    entry: state.entry().clone().unwrap_or_default(),
    inner: state.inner().unwrap_or_default(),
    fixing: None,
    work: state.worked().clone().unwrap_or_default(),
    whole: pin::entry_whole(&saga, &state.entry().clone().unwrap_or_default()),
    config,
    started: gates::process::now_millis(),
    supervisor: gates::process::own_identity()?,
    runner: if listed { None } else { gates::process::identity(launches[0].0.id()) },
    token: if listed { None } else { Some(keys::hash_key(&tokens[0])) },
    consumed: None,
    ballots,
    auto: false,
  };
  let run = state.run;
  let mut issued = State { attempts: attempt_number, ..state };
  issued.active.iter_mut().for_each(|active| active.running = Some(attempt.clone()));
  let (opened, held_steps, published) = keys::hold_user_gates(&name, &saga, issued);
  if !held_steps.is_empty() {
    history::record(&keys::held_events(&held_steps));
  }
  store::write_state(&name, &opened)?;
  keys::report_holds(&held_steps);
  drop(guard);

  let job = |k: usize| Reviewing {
    name: &name,
    run,
    attempt: attempt_number,
    attempt_hash: attempt_hash.clone(),
    id: ids[k].clone(),
    reviewer: &reviewers[k],
    who: reviewer_name(&written[k]),
    session: sessions[k].clone(),
    brief: brief(&saga, number, &ids[k], &settled),
    number,
    goal: &goal,
    counted: counted.clone(),
    ballot: if listed { Some(k) } else { None },
    started: gates::process::now_millis(),
  };
  let jobs: Vec<Reviewing> = (0..reviewers.len()).map(job).collect();
  let results: Vec<anyhow::Result<Ended>> = std::thread::scope(|scope| {
    let running: Vec<_> = jobs.iter().zip(logs).zip(launches).map(|((job, log), launched)| scope.spawn(move || run_reviewer(job, log, launched))).collect();
    running.into_iter().map(|reviewer| reviewer.join().unwrap_or_else(|_| Err(anyhow::Error::msg("a reviewer's run panicked")))).collect()
  });
  let mut settled_by = None;
  for result in results {
    if let Ended::Settled(receipt) = result? {
      settled_by = Some(receipt);
    }
  }
  let guard = store::lock()?;
  let receipt = match settled_by {
    Some(receipt) => receipt,
    None => settle_ballots(&guard, &name, run, attempt_number, &attempt_hash, &id)?,
  };
  outcome::acknowledge(&name, &receipt)?;
  drop(guard);
  println!("{}", receipt.outcome);
  // Another entry's unaccepted edit refuses the next command rather than this outcome, which already applied.
  match store::load(&name) {
    Ok((fresh, after)) => {
      print::print_saga(&fresh, &after, &name)?;
      if progress::lifecycle(&after) == Lifecycle::Complete {
        print::print_after(&fresh, &after, &name)?;
      }
    }
    Err(problem) => warn::warn(format!("{:#}", problem)),
  }
  if receipt.keyless || !published {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER));
  }
  Ok(receipt.waiter)
}

// One reviewer's run as saga starts it: its key, brief, session and log, and its ballot when the config lists several.
struct Reviewing<'a> {
  name: &'a str,
  run: u64,
  attempt: usize,
  attempt_hash: String,
  id: String,
  reviewer: &'a str,
  who: &'a str,
  session: PathBuf,
  brief: String,
  number: usize,
  goal: &'a str,
  counted: Option<(String, usize, usize)>,
  ballot: Option<usize>,
  // When the review began, so REVIEW_TIMEOUT bounds the whole review rather than each reviewer.
  started: u64,
}

// A list reviewer's name in its run log: its command's last word, as `codex` for `sh scripts/review --agent codex`.
fn reviewer_name(command: &str) -> &str {
  command.split_whitespace().last().unwrap_or(command)
}

// A reviewer's run log: its own part log when it is reviewer `k` of a list, else the saga's log.
fn run_log(name: &str, k: Option<(usize, &str)>, number: usize, goal: &str, id: &str, counted: Option<(String, usize, usize)>) -> Log {
  match k {
    Some((k, who)) => Log::begin_part(name, (k + 1, who), number, goal, Some(id), counted),
    None => Log::begin(name, "reviewer", number, goal, Some(id), counted),
  }
}

// How one reviewer's run ended: the attempt settled, or its answer recorded on its ballot.
enum Ended {
  Settled(Receipt),
  Voted,
}

// Releases a launched reviewer with its brief and waits for its answer, by its own unlock or what it printed, asking
// it once more when its reply holds no verdict line, then stops it and closes its log.
fn run_reviewer(job: &Reviewing, mut log: Log, launched: Launched) -> anyhow::Result<Ended> {
  use std::io::Write;
  let (mut child, mut gathered, mut at_end, mut readers) = launched;
  let mut exited_at: Option<u64> = None;
  let mut output_ended = false;
  let mut answered = false;
  let mut followed = false;
  if let Some(mut released) = child.stdin.take() {
    let _ = released.write_all(&[RELEASE, job.brief.as_bytes()].concat());
  }
  let started = job.started;
  let ended = loop {
    let exited = exited_at.is_none() && gates::process::exited_unreaped(child.id());
    let Ok(now) = store::read_state(job.name) else { return Err(anyhow::Error::msg("the result was lost to a restart")) };
    if now.run != job.run {
      return Err(anyhow::Error::msg("the result was lost to a restart"));
    }
    if let Some(found) = now.receipts.iter().find(|receipt| receipt.number == job.attempt) {
      break Ended::Settled(found.clone());
    }
    if job.ballot.is_some_and(|k| vote_of(&now, &job.attempt_hash, k).is_some()) {
      break Ended::Voted;
    }
    // The exited reviewer stays unreaped until its group is stopped, so its id cannot pass to another process first.
    if exited {
      reap(&store::lock()?, job.name, &mut child);
      exited_at = Some(gates::process::now_millis());
    }

    // A reviewer that exited without unlocking answers through what it printed, which saga presents with the id it holds
    // once the output ends or OUTPUT_GRACE passes.
    output_ended = output_ended || at_end.try_recv().is_ok();
    let drained = output_ended || exited_at.is_some_and(|at| check::past_deadline(at, gates::process::now_millis(), OUTPUT_GRACE));
    if !answered && exited_at.is_some() && drained {
      answered = true;
      let output = gathered.lock().map(|held| String::from_utf8_lossy(&held).into_owned()).unwrap_or_default();
      let answer = printed_answer(&output, &job.id);
      // A reply with no verdict line goes back once to the same reviewer, whose resumed thread still holds the review.
      if !followed && matches!(&answer, Answer::Escalate(reason) if reason == NO_ANSWER) {
        followed = true;
        answered = false;
        agents::drain(std::mem::take(&mut readers), OUTPUT_GRACE);
        log.end("no verdict");
        log = run_log(job.name, job.ballot.map(|k| (k, job.who)), job.number, job.goal, &job.id, job.counted.clone());
        let token = keys::fresh_id()?;
        (child, gathered, at_end, readers) = launch(job.reviewer, &job.session, &token, &log)?;
        // The attempt names its new runner under the lock before the follow-up is released, so a recovery after the
        // supervisor dies stops the live run rather than the reaped one.
        let guard = store::lock()?;
        let now = store::read_state(job.name).ok().filter(|now| now.run == job.run);
        let runner = gates::process::identity(child.id());
        let renew = |attempt: &mut Attempt| {
          let hash = Some(keys::hash_key(&token));
          match job.ballot.and_then(|k| attempt.ballots.get_mut(k)) {
            Some(ballot) => {
              ballot.runner = runner;
              ballot.token = hash;
            }
            None => {
              attempt.runner = runner;
              attempt.token = hash;
            }
          }
        };
        let Some(renamed) = now.and_then(|now| progress::with_attempt(now, &job.attempt_hash, renew)) else {
          // The run or its attempt moved on meanwhile, so the follow-up never starts on work it was not briefed on.
          gates::process::stop_group(child.id());
          let _ = child.wait();
          answered = true;
          exited_at = Some(gates::process::now_millis());
          continue;
        };
        store::write_state(job.name, &renamed)?;
        if let Some(runner) = gates::process::identity(child.id()) {
          runners::record_runner(job.name, &runner)?;
        }
        drop(guard);
        let mut follow_up = vec![String::from("Your reply did not end with a JSON line saga could read, so resend your review.")];
        follow_up.push(verdict_instruction(&job.id));
        follow_up.push(format!("unlock id: {}", job.id));
        if let Some(mut released) = child.stdin.take() {
          let _ = released.write_all(&[RELEASE, format!("{}\n", follow_up.join("\n")).as_bytes()].concat());
        }
        exited_at = None;
        output_ended = false;
        continue;
      }
      if let Some(ended) = present_answer(&job.id, answer)? {
        break ended;
      }
      continue;
    }
    if check::past_deadline(started, gates::process::now_millis(), REVIEW_TIMEOUT) {
      if exited_at.is_none() {
        reap(&store::lock()?, job.name, &mut child);
        exited_at = Some(gates::process::now_millis());
      }
      if let Some(ended) = present_answer(&job.id, Answer::Reject(String::from("review timed out")))? {
        break ended;
      }
      continue;
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
  };
  // The review is over once its outcome lands, so a reviewer still running is stopped.
  if exited_at.is_none() {
    reap(&store::lock()?, job.name, &mut child);
  }
  // What the reviewer printed on either stream lands within OUTPUT_GRACE before the run reads as ended.
  agents::drain(readers, OUTPUT_GRACE);
  let outcome = match &ended {
    Ended::Settled(receipt) => receipt.answer.clone(),
    Ended::Voted => {
      let now = store::read_state(job.name).ok();
      let vote = now.and_then(|now| job.ballot.and_then(|k| vote_of(&now, &job.attempt_hash, k)));
      String::from(match vote.map(|vote| decode_answer(&vote)) {
        Some(Answer::Approve) => "approved",
        Some(Answer::Reject(_)) => "rejected",
        _ => "escalated",
      })
    }
  };
  log.end(&outcome);
  Ok(ended)
}

// Presents an answer under the lock, as the attempt's settling or as a reviewer's recorded ballot.
fn present_answer(id: &str, answer: Answer) -> anyhow::Result<Option<Ended>> {
  let guard = store::lock()?;
  Ok(match keys::unlock_key(&guard, id, answer) {
    Ok(Unlocked::Applied { receipt, .. }) => Some(Ended::Settled(receipt)),
    Ok(Unlocked::Recorded) => Some(Ended::Voted),
    _ => None,
  })
}

// The answer recorded on ballot `k` of the attempt `hash`, none until that reviewer answered.
fn vote_of(state: &State, hash: &str, k: usize) -> Option<String> {
  let attempt = progress::all_attempts(state).into_iter().find(|attempt| attempt.hash == hash)?;
  attempt.ballots.get(k)?.answer.clone()
}

// Settles the attempt with every ballot's combined answer, presented with the attempt's own key.
fn settle_ballots(guard: &fs::File, name: &str, run: u64, number: usize, hash: &str, id: &str) -> anyhow::Result<Receipt> {
  let now = store::read_state(name)?;
  if now.run != run {
    return Err(anyhow::Error::msg("the result was lost to a restart"));
  }
  if let Some(found) = now.receipts.iter().find(|receipt| receipt.number == number) {
    return Ok(found.clone());
  }
  let Some(attempt) = progress::all_attempts(&now).into_iter().find(|attempt| attempt.hash == hash) else {
    return Err(anyhow::Error::msg("the result was lost to a restart"));
  };
  let answers: Vec<Answer> = attempt.ballots.iter().map(|ballot| ballot.answer.as_deref().map_or_else(|| Answer::Escalate(String::from(NO_ANSWER)), decode_answer)).collect();
  match keys::unlock_key(guard, id, combine(&answers)) {
    Ok(Unlocked::Applied { receipt, .. }) => Ok(receipt),
    _ => Err(anyhow::Error::msg("the combined review opened no gate")),
  }
}

// Every reviewer's answer as one: any escalation holds, else any rejection rejects with every finding tagged by its
// reviewer and numbered across the list, else all approved.
pub(crate) fn combine(answers: &[Answer]) -> Answer {
  let tagged = |k: usize, text: &str| format!("[{}] {}", k + 1, text);
  let escalation = |(k, answer): (usize, &Answer)| match answer {
    Answer::Escalate(reason) => Some(tagged(k, reason)),
    _ => None,
  };
  let escalations: Vec<String> = answers.iter().enumerate().filter_map(escalation).collect();
  if !escalations.is_empty() {
    return Answer::Escalate(escalations.join("; "));
  }
  let mut findings = Vec::new();
  for (k, answer) in answers.iter().enumerate() {
    if let Answer::Reject(text) = answer {
      findings.extend(progress::split_findings(text).into_iter().map(|finding| tagged(k, &finding.text)));
    }
  }
  if findings.is_empty() {
    return Answer::Approve;
  }
  Answer::Reject(findings.iter().enumerate().map(|(index, finding)| format!("{}. {}", index + 1, finding)).collect::<Vec<String>>().join("\n"))
}

// An answer as one ballot string, its kind on the first line and its text after.
pub(crate) fn encode_answer(answer: &Answer) -> String {
  match answer {
    Answer::Approve => String::from("approve"),
    Answer::Reject(text) => format!("reject\n{}", text),
    Answer::Escalate(reason) => format!("escalate\n{}", reason),
    Answer::SendBack => String::from("send-back"),
  }
}

fn decode_answer(text: &str) -> Answer {
  let (kind, rest) = text.split_once('\n').unwrap_or((text, ""));
  match kind {
    "approve" => Answer::Approve,
    "reject" => Answer::Reject(rest.to_string()),
    _ => Answer::Escalate(rest.to_string()),
  }
}

// The one JSON line a reviewer ends its reply with, every key but `verdict` and `id` read only for its own verdict.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Verdict {
  verdict: String,
  id: String,
  #[serde(default, deserialize_with = "present")]
  findings: Option<Vec<String>>,
  #[serde(default, deserialize_with = "present")]
  reason: Option<String>,
}

// A key written with `null` is present but not its type, so it breaks the schema rather than reading as absent.
fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
  T::deserialize(deserializer).map(Some)
}

// The answer a reviewer printed: its last line that is not blank, parsed as its JSON verdict, or no answer when that
// line breaks the schema, so JSON quoted earlier in the reply never counts.
pub(crate) fn printed_answer(output: &str, id: &str) -> Answer {
  let no_answer = || Answer::Escalate(String::from(NO_ANSWER));
  let Some(last) = output.lines().rev().find(|line| !line.trim().is_empty()) else { return no_answer() };
  let Ok(parsed) = serde_json::from_str::<Verdict>(last.trim()) else { return no_answer() };
  if parsed.id != id {
    return no_answer();
  }
  match (parsed.verdict.as_str(), parsed.findings, parsed.reason) {
    ("approve", None, None) => Answer::Approve,
    ("reject", Some(findings), None) => {
      let kept: Vec<String> = findings.iter().map(|finding| finding.replace("\r\n", " ").replace('\n', " ")).filter(|finding| !finding.trim().is_empty()).collect();
      if kept.is_empty() {
        return Answer::Escalate(String::from("the reviewer rejected without findings"));
      }
      let numbered: Vec<String> = kept.iter().enumerate().map(|(index, finding)| format!("{}. {}", index + 1, finding)).collect();
      Answer::Reject(numbered.join("\n"))
    }
    ("escalate", None, Some(reason)) => Answer::Escalate(reason),
    _ => no_answer(),
  }
}

// The reviewer the user's tools config names, so the working agent never picks its own.
// The tools config's `saga` object, or none when the file or the key is missing.
pub(crate) fn tools_config(path: &Path) -> anyhow::Result<Option<serde_json::Map<String, serde_json::Value>>> {
  tools_config_of(path, &fs::read_to_string(path))
}

// The `saga` object of one read of the tools config, so what is checked and what is used come from the same bytes.
// Every key the tools config's `saga` object may hold, so any other is refused rather than ignored.
const SAGA_KEYS: [&str; 7] = ["agent_review", "agent_build", "agents", "round_cap", "features", "issues", "kinds"];

pub(crate) fn tools_config_of(path: &Path, read: &std::io::Result<String>) -> anyhow::Result<Option<serde_json::Map<String, serde_json::Value>>> {
  let text = match read {
    Ok(text) => text,
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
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
  if let Some(serde_json::Value::Array(listed)) = tools.get("agent_review") {
    let blank = |item: &serde_json::Value| item.as_str().is_none_or(|command| command.trim().is_empty());
    if listed.is_empty() || listed.iter().any(blank) {
      return Err(anyhow::Error::msg(unreadable("saga.agent_review must name at least one command")));
    }
  }
  for (key, allowed) in [("agent_review", &["review_dir"][..]), ("issues", &[][..])] {
    for command in commands_of(tools.get(key)) {
      if let Some(refused) = refused_command(&command, key, allowed) {
        return Err(anyhow::Error::msg(unreadable(&refused)));
      }
    }
  }
  if let Some(serde_json::Value::String(command)) = tools.get("agent_build")
    && let Some(refused) = placeholders::refused(command, "agent_build", &["build_dir"])
  {
    return Err(anyhow::Error::msg(unreadable(&refused)));
  }
  features::refuse_bad_agents(path, tools)?;
  for (name, setting) in tools.get("agents").and_then(serde_json::Value::as_object).into_iter().flatten() {
    for command in commands_of(Some(setting)) {
      if let Some(refused) = refused_command(&command, &format!("agents.{}", name), &["review_dir", "build_dir"]) {
        return Err(anyhow::Error::msg(unreadable(&refused)));
      }
    }
  }
  features::refuse_unknown(path, tools)?;
  features::refuse_bad_kinds(path, tools)?;
  Ok(Some(tools.clone()))
}

// The fingerprint of the tools config's `saga` object, or of the file's bytes when it cannot be read as one, so any
// edit to what decides a gate changes it.
// The agent review command the tools config names, empty when it names none or cannot be read.
pub(crate) fn reviewer_command() -> String {
  let path = Path::new("tools.config.json");
  match tools_config_of(path, &fs::read_to_string(path)) {
    Ok(Some(tools)) => match tools.get("agent_review") {
      Some(serde_json::Value::String(command)) => command.clone(),
      Some(listed @ serde_json::Value::Array(_)) => listed.to_string(),
      _ => String::new(),
    },
    _ => String::new(),
  }
}

pub(crate) fn config_fingerprint() -> String {
  let path = Path::new("tools.config.json");
  fingerprint_of_config(path, &fs::read_to_string(path))
}

pub(crate) fn fingerprint_of_config(path: &Path, read: &std::io::Result<String>) -> String {
  pin_config(path, read, None).fingerprint
}

// The pin over a config read, and the lines that run its reviewer and issues commands with every project script they
// name swapped for the copy in `copies` of the bytes hashed, none when no copy folder is given.
pub(crate) struct ConfigPin {
  pub(crate) fingerprint: String,
  pub(crate) review: Option<Vec<String>>,
  pub(crate) issues: Option<String>,
  // Each named agent's lines, none for one whose copies could not all be written.
  pub(crate) agents: std::collections::HashMap<String, Option<Vec<String>>>,
}

// Copies the hashed bytes into `copies` when given, so a script rewritten after the check runs nothing the pin missed.
pub(crate) fn pin_config(path: &Path, read: &std::io::Result<String>, copies: Option<&Path>) -> ConfigPin {
  let mut review = None;
  let mut issues = None;
  let mut agents = std::collections::HashMap::new();
  let fields = match tools_config_of(path, read) {
    // Only the reviewer decides a pass, so `round_cap` and every other key stay free to edit.
    Ok(Some(tools)) => {
      let reviewer = tools.get("agent_review").map(|reviewer| reviewer.to_string()).unwrap_or_default();
      let mut fields = vec![String::from("saga"), reviewer];
      let mut runs = Some(Vec::new());
      for command in commands_of(tools.get("agent_review")) {
        let pinned = pin_command(&command, copies);
        fields.extend(pinned.fields);
        runs = runs.zip(pinned.run).map(|(mut runs, run)| {
          runs.push(run);
          runs
        });
      }
      review = runs;
      // Any named agent may answer a review, so the map is pinned as the reviewer is; absent, it adds no field.
      if let Some(named) = tools.get("agents").and_then(serde_json::Value::as_object) {
        fields.push(String::from("agents"));
        fields.push(serde_json::Value::Object(named.clone()).to_string());
        for (name, setting) in named {
          let mut runs = Some(Vec::new());
          for command in commands_of(Some(setting)) {
            let pinned = pin_command(&command, copies);
            fields.extend(pinned.fields);
            runs = runs.zip(pinned.run).map(|(mut runs, run)| {
              runs.push(run);
              runs
            });
          }
          agents.insert(name.clone(), runs);
        }
      }
      // The window runs the backlog command outside any agent's sandbox, so it is pinned once set; absent, it adds no
      // field, so a project without one keeps the pin it had.
      if let Some(setting) = tools.get("issues") {
        fields.push(String::from("issues"));
        fields.push(setting.to_string());
        let pinned = pin_command(setting.as_str().unwrap_or_default(), copies);
        fields.extend(pinned.fields);
        issues = pinned.run;
      }
      fields
    }
    Ok(None) => vec![String::from("none")],
    Err(problem) => vec![String::from("unreadable"), format!("{:#}", problem)],
  };
  // The window presses what the map names, so it decides passes, with or without a `saga` section; absent, it adds no
  // field, so a project without one keeps the pin it had.
  let mut fields = fields;
  let config: serde_json::Value = read.as_ref().ok().and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default();
  if let Some(map) = config.get("saga-window").and_then(|window| window.get("auto_accept")) {
    fields.push(String::from("auto_accept"));
    fields.push(map.to_string());
  }
  let fingerprint = pin::hash_fields(&fields);
  ConfigPin { fingerprint, review, issues, agents }
}

// A command's pin fields, and the line running it from the copies when a copy folder is given and every copy was
// written.
struct PinnedCommand {
  fields: Vec<String>,
  run: Option<String>,
}

// The project script each part of the command runs and its bytes' digest, so editing the script a command such as
// `sh scripts/review` runs changes the pin as editing the command does; the script is a part's first word, or the word
// after an interpreter, and a path outside the project is left out, since an installed tool updates on its own.
fn pin_command(command: &str, copies: Option<&Path>) -> PinnedCommand {
  let Ok(project) = fs::canonicalize(".") else { return PinnedCommand { fields: Vec::new(), run: None } };
  let mut fields = Vec::new();
  let mut swaps = Vec::new();
  let mut copied = true;
  for words in shell_parts(command) {
    let mut rest = words.iter();
    let Some(first) = rest.next() else { continue };
    let named = Path::new(&first.text).file_name().and_then(|name| name.to_str());
    let script = match named {
      Some(name) if INTERPRETERS.contains(name) => rest.find(|word| !word.text.starts_with('-')),
      _ => Some(first),
    };
    let Some(script) = script else { continue };
    // A script gone since the config was checked is pinned as missing and leaves no line to run, so it is never run from
    // whatever lands at its path later.
    let Ok(resolved) = fs::canonicalize(&script.text).map_err(|_| ()).and_then(|resolved| match resolved.starts_with(&project) && resolved.is_file() {
      true => Ok(resolved),
      false => Err(()),
    }) else {
      fields.push(script.text.clone());
      fields.push(String::from("missing"));
      copied = false;
      continue;
    };
    // An unreadable script is pinned as such and leaves no line to run, so the caller refuses rather than runs it unpinned.
    let Ok(bytes) = fs::read(&resolved) else {
      fields.push(resolved.to_string_lossy().into_owned());
      fields.push(String::from("unreadable"));
      copied = false;
      continue;
    };
    let digest: String = Sha256::digest(&bytes).iter().map(|byte| format!("{:02x}", byte)).collect();
    fields.push(resolved.to_string_lossy().into_owned());
    fields.push(digest.clone());
    if let Some(folder) = copies {
      match write_copy(folder, &digest, &bytes) {
        Ok(copy) => swaps.push((script.span.clone(), copy)),
        Err(_) => copied = false,
      }
    }
  }
  let run = copies.filter(|_| copied).map(|_| {
    let mut line = command.to_string();
    for (span, copy) in swaps.iter().rev() {
      line.replace_range(span.clone(), &format!("'{}'", copy.to_string_lossy().replace('\'', "'\\''")));
    }
    line
  });
  PinnedCommand { fields, run }
}

// Writes the bytes to a file named by their digest in the copy folder, executable by the user alone, renamed into place
// so a reader never sees half a copy.
fn write_copy(folder: &Path, digest: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
  use std::io::Write;
  use std::os::unix::fs::OpenOptionsExt;
  fs::create_dir_all(folder)?;
  let copy = folder.join(digest);
  let partial = folder.join(format!("{}.{}", digest, std::process::id()));
  let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o700).open(&partial)?;
  file.write_all(bytes)?;
  fs::rename(&partial, &copy)?;
  Ok(copy)
}

// The folder in saga's own state for this project that holds the pinned scripts' copies, outside the project.
pub(crate) fn copy_folder() -> anyhow::Result<PathBuf> {
  request::project_state_folder().map(|folder| folder.join("scripts")).ok_or_else(|| String::from(NO_KEY_FOLDER)).map_err(anyhow::Error::msg)
}

// The commands a shell line runs, each as its words: an unquoted `|`, `;` or `&` ends a command, a single- or
// double-quoted run stays inside one word without its quotes, and a backslash outside single quotes keeps the next
// character as written, so a script path holding a space or a separator stays one word.
// A word of a shell line and the bytes it spans as written, its quotes and backslashes included.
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
        // A newline ends a command as `;` does, so a script on a later line is pinned like any other.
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

// The programs that run a script named after them, so the script, not the program, is what the pin covers.
static INTERPRETERS: LazyLock<HashSet<&str>> = LazyLock::new(|| ["sh", "bash", "dash", "zsh", "python", "python3", "node", "deno", "perl", "ruby"].into_iter().collect());

pub(crate) const CONFIG_CHANGED: &str = "tools.config.json changed since saga start: the user accepts it in the window";

pub(crate) fn refuse_changed_config(state: &State) -> anyhow::Result<()> {
  if state.config == config_fingerprint() {
    return Ok(());
  }
  Err(anyhow::Error::msg(CONFIG_CHANGED))
}

// The commands a setting names: a string's one command, or each string of a list, which `tools_config_of` already checked.
fn commands_of(setting: Option<&serde_json::Value>) -> Vec<String> {
  match setting {
    Some(serde_json::Value::String(command)) => vec![command.clone()],
    Some(serde_json::Value::Array(listed)) => listed.iter().filter_map(serde_json::Value::as_str).map(String::from).collect(),
    _ => Vec::new(),
  }
}

pub(crate) fn reviewer_of(path: &Path, read: &std::io::Result<String>) -> anyhow::Result<String> {
  let unset = format!("no agent review set: run saga init or add saga.agent_review to {}", path.display());
  let Some(tools) = tools_config_of(path, read)? else { return Err(anyhow::Error::msg(unset)) };
  let Some(reviewer) = tools.get("agent_review") else { return Err(anyhow::Error::msg(unset)) };
  if reviewer.is_array() {
    return Ok(reviewer.to_string());
  }
  let Some(reviewer) = reviewer.as_str() else {
    return Err(anyhow::anyhow!("cannot read {}: saga.agent_review is neither a string nor a list", path.display()));
  };
  if reviewer.trim().is_empty() {
    return Err(anyhow::Error::msg(unset));
  }
  Ok(reviewer.to_string())
}

// The failing advance that holds a step: the tools config's `saga.round_cap`, a whole number of at least 1, else
// DEFAULT_ROUND_CAP.
pub(crate) fn round_cap() -> anyhow::Result<usize> {
  let path = PathBuf::from("tools.config.json");
  let Some(tools) = tools_config(&path)? else { return Ok(DEFAULT_ROUND_CAP) };
  let Some(cap) = tools.get("round_cap") else { return Ok(DEFAULT_ROUND_CAP) };
  match cap.as_u64() {
    Some(cap) if cap >= 1 => Ok(cap as usize),
    _ => Err(anyhow::anyhow!("cannot read {}: saga.round_cap is not a whole number of at least 1", path.display())),
  }
}

// What the reviewer reads on standard input, the chapter under review first and the unlock id on the last line.
// The brief's line teaching the JSON line `printed_answer` reads, so the two never drift apart.
pub(crate) fn verdict_instruction(id: &str) -> String {
  format!(
    "End your reply with one JSON line and nothing after it: {{\"verdict\": \"approve\", \"id\": \"{id}\"}} when nothing is wrong, {{\"verdict\": \"reject\", \"id\": \"{id}\", \"findings\": [\"path:line: ...\"]}} with each finding one string, or {{\"verdict\": \"escalate\", \"id\": \"{id}\", \"reason\": \"...\"}} with the reason only the user can decide.",
    id = id
  )
}

const DECISIONS: &str = ".saga/decisions.md";

// The working agent wrote both the decision log and its declines, so the brief offers them as claims the reviewer checks.
fn settled(state: &State) -> anyhow::Result<Vec<String>> {
  let mut lines = Vec::new();
  if Path::new(DECISIONS).exists() {
    let decisions = fs::read_to_string(DECISIONS).with_context(|| format!("cannot read {}", DECISIONS))?;
    lines.push(String::from("Decisions the working agent copied from PLAN.md, which you check against PLAN.md before relying on them:"));
    lines.extend(decisions.lines().map(String::from));
  }
  let entry = state.entry().clone().unwrap_or_default();
  let inner = state.inner().unwrap_or_default();
  let rounds = state.kept.iter().filter(|kept| kept.id == entry && kept.inner == inner).map(|kept| &kept.findings);
  let declined: Vec<String> = rounds
    .chain(std::iter::once(state.findings()))
    .flat_map(|findings| findings.iter().enumerate())
    .filter_map(|(index, finding)| finding.declined.as_ref().map(|reason| format!("{}. {} (declined: {})", index + 1, finding.text, reason)))
    .collect();
  if !declined.is_empty() {
    lines.push(String::from("Findings the working agent declined with its reason, which you weigh, raising one again when its reason does not hold:"));
    lines.extend(declined);
  }
  Ok(lines)
}

pub(crate) fn brief(saga: &Saga, number: usize, id: &str, settled: &[String]) -> String {
  let project = fs::canonicalize(".").map(|path| path.display().to_string()).unwrap_or_default();
  let mut lines = vec![
    format!("Review step {} of the saga {} in {}: {}", number, saga.name, project, saga.chapter[number - 1].goal),
    String::from("Find what this step changed in the working tree yourself, read it and run what you need, proving each finding against the code."),
    String::from("Number each finding and open it with the path:line it concerns."),
  ];
  let step = &saga.chapter[number - 1];
  if let Some(template) = &step.brief {
    let values = [("goal", step.goal.clone()), ("project", project.clone()), ("saga", saga.name.clone()), ("step", number.to_string())];
    lines.push(fill(template, &values));
  }
  lines.extend(settled.iter().cloned());
  lines.push(verdict_instruction(id));
  lines.push(format!("unlock id: {}", id));
  format!("{}\n", lines.join("\n"))
}

// Fills each `{name}` of the template in one pass, so a value holding braces is written as it stands, never filled again.
fn fill(template: &str, values: &[(&str, String)]) -> String {
  let mut filled = String::new();
  let mut rest = template;
  while let Some(open) = rest.find('{') {
    filled.push_str(&rest[..open]);
    let after = &rest[open..];
    let named = values.iter().find(|(name, _)| after.starts_with(&format!("{{{}}}", name)));
    let Some((name, value)) = named else {
      filled.push('{');
      rest = &after[1..];
      continue;
    };
    filled.push_str(value);
    rest = &after[name.len() + 2..];
  }
  filled.push_str(rest);
  filled
}

const NO_ANSWER: &str = "the reviewer gave no answer";

// The reviewer, its gathered output, the signal that its output ended, and the readers draining its output and errors
// into the agent log.
type Launched = (std::process::Child, std::sync::Arc<std::sync::Mutex<Vec<u8>>>, std::sync::mpsc::Receiver<()>, Vec<std::thread::JoinHandle<()>>);

// Starts the reviewer in its own group, held until its input is released, its output gathering as it arrives, so a
// child that escaped the group and holds the output open never keeps the printed answer from applying.
// Each run, a follow-up included, empties the agent log and writes its output and errors there as they arrive.
fn launch(reviewer: &str, session: &Path, token: &str, log: &Log) -> anyhow::Result<Launched> {
  use std::os::unix::process::CommandExt;
  let mut command = Command::new("sh");
  let expanded = placeholders::expand(reviewer, "review_dir", session);
  command.args(["-c", RELEASED_THEN.replace("{run}", "exec sh -c \"$1\"").as_str(), "sh", expanded.as_str()]).process_group(0);
  command.env("SAGA_REVIEW_DIR", session).env("SAGA_RUN_TOKEN", token);
  let spawned = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
  let mut child = spawned.with_context(|| format!("could not start the reviewer `{}`", reviewer))?;
  let gathered = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
  let (ended, at_end) = std::sync::mpsc::channel::<()>();
  let mut readers = Vec::new();
  if let Some(errors) = child.stderr.take() {
    readers.push(log.follow(errors, None));
  }
  if let Some(output) = child.stdout.take() {
    let reader = log.follow(output, Some(std::sync::Arc::clone(&gathered)));
    readers.push(std::thread::spawn(move || {
      let _ = reader.join();
      let _ = ended.send(());
    }));
  }
  Ok((child, gathered, at_end, readers))
}

// Stops a reviewer's group and reaps it, then forgets its runner under the lock `guard` holds.
fn reap(guard: &fs::File, name: &str, child: &mut std::process::Child) {
  gates::process::stop_group(child.id());
  let _ = child.wait();
  runners::forget_runner(guard, name, child.id());
}

// The saga's reviewer session folder, in saga's own state folder outside the project, so the agent under review cannot
// point the reviewer at another thread by writing a file in its tree.
pub(crate) fn session_folder(name: &str) -> Option<PathBuf> {
  Some(request::project_state_folder()?.join("review").join(name))
}

// The saga's reviewer session folder, created when missing, as an absolute path the reviewer reads wherever it runs.
pub(crate) fn review_folder(name: &str) -> anyhow::Result<PathBuf> {
  let folder = session_folder(name).ok_or(String::from("no folder for the reviewer session: set XDG_STATE_HOME or HOME")).map_err(anyhow::Error::msg)?;
  create_folder(&folder)
}

fn create_folder(folder: &Path) -> anyhow::Result<PathBuf> {
  fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
  Ok(folder.to_path_buf())
}

// Why a pinned configured command is refused: a placeholder `allowed` does not hold, a placeholder where its script
// stands, or a construct saga cannot read for the script it runs, its placeholders read as plain words.
fn refused_command(command: &str, key: &str, allowed: &[&str]) -> Option<String> {
  if let Some(refused) = placeholders::refused(command, key, allowed) {
    return Some(refused);
  }
  let neutral = placeholders::neutral(command);
  for words in shell_parts(&neutral) {
    let Some(first) = words.first() else { continue };
    let name = Path::new(&first.text).file_name().and_then(|name| name.to_str()).unwrap_or(&first.text).to_string();
    let script = match INTERPRETERS.contains(name.as_str()) {
      true => words.iter().skip(1).find(|word| !word.text.starts_with('-')),
      false => Some(first),
    };
    let placeholder = placeholders::names(command).into_iter().find(|name| script.is_some_and(|script| script.text == placeholders::word(name)));
    if let Some(name) = placeholder {
      return Some(format!("saga.{} runs {{{}}}, which saga cannot read for the script it runs", key, name));
    }
  }
  unpinnable(&neutral).map(|construct| format!("saga.{} uses {}, which saga cannot read for the script it runs", key, construct))
}

// The first construct in a command that runs code the pin never reads, none when every part runs a project script, as its
// first word or after an interpreter, so the check fails closed: an installed tool reads files and runs code its own way,
// which no pin sees, so it goes inside a project script.
fn unpinnable(command: &str) -> Option<String> {
  let mut quote = None;
  let mut characters = command.chars().peekable();
  while let Some(character) = characters.next() {
    match (quote, character) {
      (Some('\''), '\'') | (Some('"'), '"') => quote = None,
      (Some('\''), _) => {}
      // The shell keeps a backslash inside double quotes and joins lines at an escaped newline, where saga's splitter does
      // neither.
      (Some(_), '\\') => return Some(character.to_string()),
      (None, '\\') if characters.peek() == Some(&'\n') => return Some(character.to_string()),
      (None, '\\') => {
        characters.next();
      }
      (Some(_) | None, '$' | '`') => return Some(character.to_string()),
      (Some(_), _) => {}
      (None, '\'' | '"') => quote = Some(character),
      (None, '(' | ')' | '{' | '}' | '<' | '>' | '*' | '?' | '[' | ']' | '~' | '#') => return Some(character.to_string()),
      (None, _) => {}
    }
  }
  let project = fs::canonicalize(".").ok()?;
  let in_project = |text: &str| fs::canonicalize(text).is_ok_and(|resolved| resolved.starts_with(&project) && resolved.is_file());
  for words in shell_parts(command) {
    let Some(first) = words.first() else { continue };
    let name = Path::new(&first.text).file_name().and_then(|name| name.to_str()).unwrap_or(&first.text).to_string();
    let script = match INTERPRETERS.contains(name.as_str()) {
      true => match words.get(1) {
        Some(word) if word.text.starts_with('-') => return Some(format!("{} with a flag before its script", name)),
        Some(_) => 1,
        None => return Some(format!("{} with no script file", name)),
      },
      false => 0,
    };
    if !in_project(&words[script].text) {
      return Some(format!("{}, which is not a project script", words[script].text));
    }
    if let Some(read) = words.iter().enumerate().find(|(place, word)| *place != script && in_project(&word.text)) {
      return Some(format!("{}, a project file it does not run as its script", read.1.text));
    }
  }
  None
}

#[cfg(test)]
mod tests {
  use super::*;

  fn kind(answer: Answer) -> String {
    match answer {
      Answer::Approve => String::from("approve"),
      Answer::Reject(text) => format!("reject {}", text),
      Answer::Escalate(text) => format!("escalate {}", text),
      Answer::SendBack => String::from("send-back"),
    }
  }

  #[test]
  fn an_approve_line_naming_the_unlock_id_approves() {
    assert_eq!(kind(printed_answer("looks good\n{\"verdict\": \"approve\", \"id\": \"k1\"}\n", "k1")), "approve");
  }

  #[test]
  fn a_reject_line_numbers_its_findings_in_the_order_listed() {
    let printed = "{\"verdict\": \"reject\", \"id\": \"k1\", \"findings\": [\"src/a.rs:1: one\", \"src/b.rs:2: two\"]}\n";

    assert_eq!(kind(printed_answer(printed, "k1")), "reject 1. src/a.rs:1: one\n2. src/b.rs:2: two");
  }

  #[test]
  fn a_newline_inside_a_finding_becomes_a_space() {
    let printed = "{\"verdict\": \"reject\", \"id\": \"k1\", \"findings\": [\"src/a.rs:1: one\\nand more\"]}\n";

    assert_eq!(kind(printed_answer(printed, "k1")), "reject 1. src/a.rs:1: one and more");
  }

  #[test]
  fn a_finding_keeps_its_own_spacing() {
    let printed = "{\"verdict\": \"reject\", \"id\": \"k1\", \"findings\": [\" src/a.rs:1:  a\\tb \"]}\n";

    assert_eq!(kind(printed_answer(printed, "k1")), "reject 1.  src/a.rs:1:  a\tb ");
  }

  #[test]
  fn a_blank_finding_is_dropped_before_the_rest_are_numbered() {
    let printed = "{\"verdict\": \"reject\", \"id\": \"k1\", \"findings\": [\"  \", \"src/a.rs:1: one\"]}\n";

    assert_eq!(kind(printed_answer(printed, "k1")), "reject 1. src/a.rs:1: one");
  }

  #[test]
  fn a_reject_left_with_no_finding_escalates() {
    let printed = "{\"verdict\": \"reject\", \"id\": \"k1\", \"findings\": [\" \"]}\n";

    assert_eq!(kind(printed_answer(printed, "k1")), "escalate the reviewer rejected without findings");
  }

  #[test]
  fn an_escalate_line_carries_its_reason() {
    let printed = "{\"verdict\": \"escalate\", \"id\": \"k1\", \"reason\": \"only the user can pick\"}\n";

    assert_eq!(kind(printed_answer(printed, "k1")), "escalate only the user can pick");
  }

  #[test]
  fn only_the_last_line_that_is_not_blank_is_read() {
    let printed = "{\"verdict\": \"approve\", \"id\": \"k1\"}\nmy closing thoughts\n\n";

    assert_eq!(kind(printed_answer(printed, "k1")), format!("escalate {}", NO_ANSWER));
  }

  #[test]
  fn trailing_blank_lines_after_the_answer_are_skipped() {
    assert_eq!(kind(printed_answer("{\"verdict\": \"approve\", \"id\": \"k1\"}\n\n  \n", "k1")), "approve");
  }

  #[test]
  fn a_last_line_that_is_no_answer_gives_no_answer() {
    for line in [
      "verdict k1: approve",
      "{\"verdict\": \"approve\", \"id\": \"k1\"",
      "{\"verdict\": \"approve\", \"id\": \"k2\"}",
      "{\"verdict\": \"approved\", \"id\": \"k1\"}",
      "{\"verdict\": \"reject\", \"id\": \"k1\"}",
      "{\"verdict\": \"escalate\", \"id\": \"k1\"}",
      "{\"verdict\": \"approve\", \"id\": \"k1\", \"findings\": []}",
      "{\"verdict\": \"approve\", \"id\": \"k1\", \"note\": \"x\"}",
      "{\"verdict\": \"approve\", \"id\": \"k1\", \"findings\": null}",
      "{\"verdict\": \"approve\", \"id\": \"k1\", \"verdict\": \"approve\"}",
      "[\"approve\"]",
    ] {
      assert_eq!(kind(printed_answer(&format!("{}\n", line), "k1")), format!("escalate {}", NO_ANSWER), "{}", line);
    }
  }

  #[test]
  fn the_line_the_brief_teaches_is_the_one_read() {
    let taught = verdict_instruction("k1");
    let line = "{\"verdict\": \"approve\", \"id\": \"k1\"}";

    assert!(taught.contains(line), "{}", taught);
    assert_eq!(kind(printed_answer(&format!("{}\n", line), "k1")), "approve");
  }
}

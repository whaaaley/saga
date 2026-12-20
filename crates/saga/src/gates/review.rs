use crate::features;
use crate::format::saga::Saga;
use crate::gates;
use crate::gates::check::{OUTPUT_GRACE, RELEASE, REVIEW_TIMEOUT};
use crate::gates::keys::NO_KEY_FOLDER;
use crate::gates::outcome::{Answer, Unlocked};
use crate::gates::{keys, placeholders};
use crate::output::message::{self, Message, ReviewBrief};
use crate::progression::machine;
use crate::progression::types::{Attempt, Ballot, Gate, Receipt, State};
use crate::state::agents::Log;
use crate::state::{runners, store};
use crate::trust::{pin, request};
use anyhow::Context;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;

pub(crate) const DEFAULT_ROUND_CAP: usize = 10;

pub(crate) fn review(guard: fs::File, name: &str, saga: &Saga, state: State) -> anyhow::Result<(String, Option<usize>)> {
  let name = String::from(name);
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  let settled = settled(&state)?;

  let (config_path, config_read) = crate::config::load();
  let config_path = config_path.as_path();
  let tools = tools_config_of(config_path, &config_read)?;
  if chapter.agent.is_none() {
    reviewer_of(config_path, &config_read)?;
  }
  let mut pinned = pin_config(config_path, &config_read, Some(&copy_folder()?));
  let config = pinned.fingerprint;
  if state.config != config {
    return Err(anyhow::Error::msg(CONFIG_CHANGED));
  }
  let (runs, setting) = match &chapter.agent {
    Some(agent) => (pinned.agents.remove(agent).flatten(), tools.as_ref().and_then(|tools| tools.get("agents")?.get(agent))),
    None => (pinned.review, tools.as_ref().and_then(|tools| tools.get(crate::config::REVIEW))),
  };
  let Some(reviewers) = runs else {
    return Err(anyhow::Error::msg("cannot copy the reviewer's scripts into saga's state"));
  };
  let listed = setting.is_some_and(serde_json::Value::is_array);
  let written = commands_of(setting);
  let id = keys::fresh_id()?;
  let ids = match listed {
    true => reviewers.iter().map(|_| keys::fresh_id()).collect::<anyhow::Result<Vec<String>>>()?,
    false => vec![id.clone()],
  };
  let token = keys::fresh_id()?;
  let session = review_folder(&name)?;
  let sessions = match listed {
    true => (1..=reviewers.len()).map(|k| create_folder(&session.join(k.to_string()))).collect::<anyhow::Result<Vec<PathBuf>>>()?,
    false => vec![session],
  };
  let goal = saga.chapter[state.at(saga)].goal.clone();
  let place = machine::place_of(saga, state.at(saga));
  let round = state.rejected() + 1;
  let counted = place.clone().map(|(entry, inner)| (entry, inner, round));
  let tokens = match listed {
    true => reviewers.iter().map(|_| keys::fresh_id()).collect::<anyhow::Result<Vec<String>>>()?,
    false => vec![token],
  };
  let named = |k: usize| written.get(k).map_or("", String::as_str);
  let logs: Vec<Log> = (0..reviewers.len()).map(|k| run_log(&name, listed.then_some(k), named(k), number, &goal, &ids[k], counted.clone())).collect();
  let lease = take_driver_lease(&name)?;
  let mut launches = Vec::new();
  for k in 0..reviewers.len() {
    launches.push(launch(&reviewers[k], &sessions[k], &tokens[k], &logs[k], &output_path(&name, if listed { k } else { 0 })?)?);
  }
  let state = machine::with_issued(state, (0..reviewers.len()).map(|k| reviewer_label(named(k))).collect());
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
    whole: pin::entry_whole(saga, &state.entry().clone().unwrap_or_default()),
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
  let (_, published, held) = gates::attempt::open(&name, saga, state, attempt.clone())?;
  drop(guard);

  let job = |k: usize| Reviewing {
    name: &name,
    run,
    attempt: attempt_number,
    attempt_hash: attempt_hash.clone(),
    id: ids[k].clone(),
    reviewer: &reviewers[k],
    who: named(k),
    session: sessions[k].clone(),
    brief: brief(saga, number, &ids[k], &settled),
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
  let settled = match settled_by {
    Some(receipt) => receipt,
    None => settle_ballots(&guard, &name, run, attempt_number, &attempt_hash, &id)?,
  };
  let receipt = gates::attempt::acknowledged(&name, settled)?;
  drop(guard);
  if receipt.keyless || !published {
    return Err(anyhow::Error::msg(NO_KEY_FOLDER));
  }
  drop(lease);
  Ok((told_after(&held, receipt.outcome), receipt.passed))
}

pub(crate) fn told_after(held: &[String], told: String) -> String {
  held.iter().cloned().chain(std::iter::once(told)).collect::<Vec<_>>().join("\n")
}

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
  started: u64,
}

pub(crate) fn reviewer_named(command: &str) -> (String, Option<String>) {
  let owned = shell_words(command);
  let words: Vec<&str> = owned.iter().map(String::as_str).collect();
  let after = |flag: &str| words.iter().position(|word| *word == flag).and_then(|at| words.get(at + 1)).map(|word| String::from(*word));
  let script = words.iter().find(|word| !matches!(**word, "sh" | "bash" | "python3" | "python" | "env")).copied().unwrap_or(command);
  let file = Path::new(script).file_name().map_or_else(|| String::from(script), |name| name.to_string_lossy().into_owned());
  (after("--agent").unwrap_or(file), after("--model"))
}

fn shell_words(command: &str) -> Vec<String> {
  let mut words = Vec::new();
  let mut word: Option<String> = None;
  let mut quote: Option<char> = None;
  let mut chars = command.chars();
  while let Some(c) = chars.next() {
    match (quote, c) {
      (Some(open), c) if c == open => quote = None,
      (Some('"'), '\\') => word.get_or_insert_default().extend(chars.next()),
      (Some(_), c) => word.get_or_insert_default().push(c),
      (None, '\'' | '"') => {
        quote = Some(c);
        word.get_or_insert_default();
      }
      (None, '\\') => word.get_or_insert_default().extend(chars.next()),
      (None, c) if c.is_whitespace() => words.extend(word.take()),
      (None, c) => word.get_or_insert_default().push(c),
    }
  }
  words.extend(word);
  words
}

pub(crate) fn reviewer_label(command: &str) -> String {
  match reviewer_named(command) {
    (name, Some(model)) => format!("{} ({})", name, model),
    (name, None) => name,
  }
}

fn run_log(name: &str, k: Option<usize>, command: &str, number: usize, goal: &str, id: &str, counted: Option<(String, usize, usize)>) -> Log {
  let (who, model) = reviewer_named(command);
  match k {
    Some(k) => Log::begin_part(name, (k + 1, &who, model.as_deref()), number, goal, Some(id), counted),
    None => {
      let named = format!("reviewer {}", who);
      Log::begin(name, crate::state::agents::Head { agent: &named, model: model.as_deref() }, number, goal, Some(id), counted, false)
    }
  }
}

enum Ended {
  Settled(Receipt),
  Voted,
}

fn run_reviewer(job: &Reviewing, mut log: Log, launched: Launched) -> anyhow::Result<Ended> {
  use std::io::Write;
  let (mut child, mut gathered, mut at_end, mut readers) = launched;
  let mut exited_at: Option<u64> = None;
  let watch = crate::gates::spawn::Watch::new(job.started, REVIEW_TIMEOUT, OUTPUT_GRACE);
  let mut output_ended = false;
  let mut answered = false;
  let mut followed = false;
  if let Some(mut released) = child.stdin.take() {
    let _ = released.write_all(&[RELEASE, job.brief.as_bytes()].concat());
  }
  let ended = loop {
    let exited = watch.newly_exited(exited_at, &child);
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
    if exited {
      reap(&store::lock()?, job.name, &mut child);
      exited_at = Some(gates::process::now_millis());
    }

    output_ended = output_ended || at_end.try_recv().is_ok();
    if !answered && exited_at.is_some() && watch.drained(exited_at, output_ended) {
      answered = true;
      let output = gathered.lock().map(|held| String::from_utf8_lossy(&held).into_owned()).unwrap_or_default();
      let answer = printed_answer(&output, &job.id);
      if !followed && matches!(&answer, Answer::Escalate(reason) if reason == NO_ANSWER) {
        followed = true;
        answered = false;
        crate::gates::spawn::drain(std::mem::take(&mut readers), OUTPUT_GRACE);
        log.end("no verdict");
        log = run_log(job.name, job.ballot, job.who, job.number, job.goal, &job.id, job.counted.clone());
        let token = keys::fresh_id()?;
        (child, gathered, at_end, readers) = launch(job.reviewer, &job.session, &token, &log, &output_path(job.name, job.ballot.unwrap_or(0))?)?;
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
        let Some(renamed) = now.and_then(|now| machine::with_attempt(now, &job.attempt_hash, renew)) else {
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
        let follow_up = message::text(&Message::FollowUp { id: job.id.clone() });
        if let Some(mut released) = child.stdin.take() {
          let _ = released.write_all(&[RELEASE, follow_up.as_bytes()].concat());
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
    if watch.stop_if_timed_out(&child) {
      if let Some(ended) = present_answer(&job.id, Answer::Reject(String::from("review timed out")))? {
        break ended;
      }
      continue;
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
  };
  if exited_at.is_none() {
    reap(&store::lock()?, job.name, &mut child);
  }
  crate::gates::spawn::drain(readers, OUTPUT_GRACE);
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

fn present_answer(id: &str, answer: Answer) -> anyhow::Result<Option<Ended>> {
  let guard = store::lock()?;
  Ok(match keys::unlock_key(&guard, id, answer) {
    Ok(Unlocked::Applied { receipt, .. }) => Some(Ended::Settled(receipt)),
    Ok(Unlocked::Recorded) => Some(Ended::Voted),
    _ => None,
  })
}

fn vote_of(state: &State, hash: &str, k: usize) -> Option<String> {
  let attempt = machine::all_attempts(state).into_iter().find(|attempt| attempt.hash == hash)?;
  attempt.ballots.get(k)?.answer.clone()
}

fn settle_ballots(guard: &fs::File, name: &str, run: u64, number: usize, hash: &str, id: &str) -> anyhow::Result<Receipt> {
  let now = store::read_state(name)?;
  if now.run != run {
    return Err(anyhow::Error::msg("the result was lost to a restart"));
  }
  if let Some(found) = now.receipts.iter().find(|receipt| receipt.number == number) {
    return Ok(found.clone());
  }
  let Some(attempt) = machine::all_attempts(&now).into_iter().find(|attempt| attempt.hash == hash) else {
    return Err(anyhow::Error::msg("the result was lost to a restart"));
  };
  let answers: Vec<Answer> = attempt.ballots.iter().map(|ballot| ballot.answer.as_deref().map_or_else(|| Answer::Escalate(String::from(NO_ANSWER)), decode_answer)).collect();
  gates::attempt::present(guard, id, combine(&answers))
}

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
      findings.extend(machine::split_findings(text).into_iter().map(|finding| tagged(k, &finding.text)));
    }
  }
  if findings.is_empty() {
    return Answer::Approve;
  }
  Answer::Reject(findings.iter().enumerate().map(|(index, finding)| format!("{}. {}", index + 1, finding)).collect::<Vec<String>>().join("\n"))
}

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

fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
  T::deserialize(deserializer).map(Some)
}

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

const SAGA_KEYS: [&str; 7] = [crate::config::REVIEW, crate::config::BUILD, "agents", "round_cap", "features", crate::config::ISSUES, "kinds"];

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
  if let Some(serde_json::Value::Array(listed)) = tools.get(crate::config::REVIEW) {
    let blank = |item: &serde_json::Value| item.as_str().is_none_or(|command| command.trim().is_empty());
    if listed.is_empty() || listed.iter().any(blank) {
      return Err(anyhow::Error::msg(unreadable("saga.hooks.review must name at least one command")));
    }
  }
  for (key, allowed) in [(crate::config::REVIEW, &["review_dir"][..]), (crate::config::ISSUES, &[][..])] {
    for command in commands_of(tools.get(key)) {
      if let Some(refused) = refused_command(&command, key, allowed) {
        return Err(anyhow::Error::msg(unreadable(&refused)));
      }
    }
  }
  if let Some(serde_json::Value::String(command)) = tools.get(crate::config::BUILD)
    && let Some(refused) = placeholders::refused(command, crate::config::BUILD, &["build_dir"])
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

pub(crate) fn reviewer_command() -> String {
  let (path, read) = crate::config::load();
  reviewer_command_of(&path, &read)
}

pub(crate) fn reviewer_command_of(path: &Path, read: &std::io::Result<String>) -> String {
  match tools_config_of(path, read) {
    Ok(Some(tools)) => match tools.get(crate::config::REVIEW) {
      Some(serde_json::Value::String(command)) => command.clone(),
      Some(listed @ serde_json::Value::Array(_)) => listed.to_string(),
      _ => String::new(),
    },
    _ => String::new(),
  }
}

pub(crate) fn config_fingerprint() -> String {
  let (path, read) = crate::config::load();
  fingerprint_of_config(&path, &read)
}

pub(crate) fn fingerprint_of_config(path: &Path, read: &std::io::Result<String>) -> String {
  pin_config(path, read, None).fingerprint
}

pub(crate) struct ConfigPin {
  pub(crate) fingerprint: String,
  pub(crate) review: Option<Vec<String>>,
  pub(crate) issues: Option<String>,
  pub(crate) agents: std::collections::HashMap<String, Option<Vec<String>>>,
}

pub(crate) fn pin_config(path: &Path, read: &std::io::Result<String>, copies: Option<&Path>) -> ConfigPin {
  let mut review = None;
  let mut issues = None;
  let mut agents = std::collections::HashMap::new();
  let fields = match tools_config_of(path, read) {
    Ok(Some(tools)) => {
      let reviewer = tools.get(crate::config::REVIEW).map(|reviewer| reviewer.to_string()).unwrap_or_default();
      let mut fields = vec![String::from("saga"), reviewer];
      let mut runs = Some(Vec::new());
      for command in commands_of(tools.get(crate::config::REVIEW)) {
        let pinned = pin_command(&command, copies);
        fields.extend(pinned.fields);
        runs = runs.zip(pinned.run).map(|(mut runs, run)| {
          runs.push(run);
          runs
        });
      }
      review = runs;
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
      if let Some(setting) = tools.get(crate::config::ISSUES) {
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
  let mut fields = fields;
  let config: serde_json::Value = read.as_ref().ok().and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default();
  let always = crate::features::always_of(&config);
  if !always.is_empty() {
    fields.push(String::from("auto_accept"));
    fields.push(always);
  }
  if config.pointer("/saga/features/config_approval") == Some(&serde_json::Value::Bool(true)) {
    fields.push(String::from("config_approval"));
  }
  let fingerprint = pin::hash_fields(&fields);
  ConfigPin { fingerprint, review, issues, agents }
}

struct PinnedCommand {
  fields: Vec<String>,
  run: Option<String>,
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

pub(crate) fn absolute_scripts(command: &str) -> Vec<String> {
  shell_parts(command)
    .iter()
    .filter_map(|words| script_word(words))
    .filter(|word| Path::new(&word.text).is_absolute())
    .map(|word| word.text.clone())
    .collect()
}

fn script_word(words: &[Word]) -> Option<&Word> {
  let mut rest = words.iter();
  let first = rest.next()?;
  let named = Path::new(&first.text).file_name().and_then(|name| name.to_str());
  match named {
    Some(name) if INTERPRETERS.contains(name) => rest.find(|word| !word.text.starts_with('-')),
    _ => Some(first),
  }
}

fn pin_command(command: &str, copies: Option<&Path>) -> PinnedCommand {
  let mut fields = Vec::new();
  let mut swaps = Vec::new();
  let mut copied = true;
  for words in shell_parts(command) {
    let Some(script) = script_word(&words) else { continue };
    let Some(resolved) = crate::config::script_file(&script.text) else {
      fields.push(script.text.clone());
      fields.push(String::from("missing"));
      copied = false;
      continue;
    };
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

pub(crate) fn copy_folder() -> anyhow::Result<PathBuf> {
  request::project_state_folder().map(|folder| folder.join("scripts")).ok_or_else(|| String::from(NO_KEY_FOLDER)).map_err(anyhow::Error::msg)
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

pub(crate) const CONFIG_CHANGED: &str = "the saga config changed since saga start: the user accepts it in the window";

pub(crate) fn config_changed_on(owner: &str) -> String {
  format!("the saga config changed since saga start: the user accepts it on {}'s tab in the window", owner)
}

pub(crate) fn refuse_changed_config(state: &State) -> anyhow::Result<()> {
  if state.config == config_fingerprint() {
    return Ok(());
  }
  Err(anyhow::Error::msg(CONFIG_CHANGED))
}

fn commands_of(setting: Option<&serde_json::Value>) -> Vec<String> {
  match setting {
    Some(serde_json::Value::String(command)) => vec![command.clone()],
    Some(serde_json::Value::Array(listed)) => listed.iter().filter_map(serde_json::Value::as_str).map(String::from).collect(),
    _ => Vec::new(),
  }
}

pub(crate) fn reviewer_of(path: &Path, read: &std::io::Result<String>) -> anyhow::Result<String> {
  let unset = format!("no agent review set: run saga init or add saga.hooks.review to {}", path.display());
  let Some(tools) = tools_config_of(path, read)? else { return Err(anyhow::Error::msg(unset)) };
  let Some(reviewer) = tools.get(crate::config::REVIEW) else { return Err(anyhow::Error::msg(unset)) };
  if reviewer.is_array() {
    return Ok(reviewer.to_string());
  }
  let Some(reviewer) = reviewer.as_str() else {
    return Err(anyhow::anyhow!("cannot read {}: saga.hooks.review is neither a command nor a list of commands", path.display()));
  };
  if reviewer.trim().is_empty() {
    return Err(anyhow::Error::msg(unset));
  }
  Ok(reviewer.to_string())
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
  let step = &saga.chapter[number - 1];
  message::text(&Message::ReviewBrief(ReviewBrief {
    step: number,
    saga: saga.name.clone(),
    project,
    goal: step.goal.clone(),
    template: step.brief.clone(),
    settled: settled.to_vec(),
    id: String::from(id),
  }))
}

const NO_ANSWER: &str = "the reviewer gave no answer";

type Launched = (std::process::Child, std::sync::Arc<std::sync::Mutex<Vec<u8>>>, std::sync::mpsc::Receiver<()>, Vec<std::thread::JoinHandle<()>>);

fn launch(reviewer: &str, session: &Path, token: &str, log: &Log, output: &Path) -> anyhow::Result<Launched> {
  let expanded = placeholders::expand(reviewer, "review_dir", session);
  let mut command = crate::gates::spawn::command(
    &expanded,
    crate::gates::spawn::Start::Released,
    &[("SAGA_REVIEW_DIR", session.as_os_str()), ("SAGA_RUN_TOKEN", std::ffi::OsStr::new(token))],
    None,
  );
  let written = fs::OpenOptions::new().create(true).write(true).truncate(true).open(output);
  let written = written.with_context(|| format!("cannot write {}", output.display()))?;
  written.lock().with_context(|| format!("cannot lock {}", output.display()))?;
  let errors_path = output.with_extension("err");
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

fn start_timer(output: &Path, group: u32) -> anyhow::Result<()> {
  let deadline = gates::process::now_millis() + REVIEW_TIMEOUT.as_millis() as u64;
  let _ = fs::remove_file(timeout_record(output));
  let mut command = std::process::Command::new(std::env::current_exe().context("cannot find saga's own executable")?);
  let start = gates::process::start_time(group).context("cannot read the reviewer's start time")?;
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
  loop {
    if !lease_held(output) {
      return Ok(0);
    }
    let now = gates::process::now_millis();
    if now >= deadline {
      if gates::process::start_time(group) != Some(start) {
        return Ok(0);
      }
      let record = timeout_record(output);
      let written = output.with_extension("timeout.partial");
      fs::write(&written, deadline.to_string()).with_context(|| format!("cannot write {}", written.display()))?;
      fs::File::open(&written).and_then(|file| file.sync_all()).with_context(|| format!("cannot write {}", written.display()))?;
      fs::rename(&written, &record).with_context(|| format!("cannot write {}", record.display()))?;
      let ours = lease_held(output) && gates::process::start_time(group) == Some(start);
      return Ok(if ours { stop(group) } else { 0 });
    }
    std::thread::sleep(std::time::Duration::from_millis((deadline - now).min(1000)));
  }
}

fn stop(group: u32) -> i32 {
  gates::process::stop_group(group);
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

fn reviewing_folder(name: &str) -> anyhow::Result<PathBuf> {
  let folder = request::project_state_folder()
    .ok_or(String::from("no folder for the reviewer's output: set XDG_STATE_HOME or HOME"))
    .map_err(anyhow::Error::msg)?;
  create_folder(&folder.join("reviewing").join(name))
}

pub(crate) fn output_path(name: &str, k: usize) -> anyhow::Result<PathBuf> {
  Ok(reviewing_folder(name)?.join(format!("{}.out", k)))
}

fn driver_lease(name: &str) -> anyhow::Result<PathBuf> {
  Ok(reviewing_folder(name)?.join("driver.lease"))
}

pub(crate) fn lease_held(path: &Path) -> bool {
  let Ok(file) = fs::File::open(path) else { return false };
  matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock))
}

fn take_driver_lease(name: &str) -> anyhow::Result<fs::File> {
  take_lease(&driver_lease(name)?, name)
}

fn take_lease(path: &Path, name: &str) -> anyhow::Result<fs::File> {
  let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path).with_context(|| format!("cannot open {}", path.display()))?;
  match file.try_lock() {
    Ok(()) => Ok(file),
    Err(_) => Err(anyhow::anyhow!("another run is reviewing {}", name)),
  }
}

fn answer_by_hash(output: &str, hash: &str) -> Option<Answer> {
  let last = output.lines().rev().find(|line| !line.trim().is_empty())?;
  let parsed = serde_json::from_str::<serde_json::Value>(last.trim()).ok()?;
  let id = parsed.get("id")?.as_str()?;
  (keys::hash_key(id) == hash).then(|| printed_answer(output, id))
}

pub(crate) fn taken_over(name: &str, attempt: &Attempt) -> Option<Answer> {
  if driver_lease(name).is_ok_and(|path| lease_held(&path)) {
    return None;
  }
  let late = gates::process::now_millis() > attempt.started + (REVIEW_TIMEOUT + OUTPUT_GRACE).as_millis() as u64;
  let reviewers: Vec<(String, Option<String>)> = match attempt.ballots.is_empty() {
    true => vec![(attempt.hash.clone(), None)],
    false => attempt.ballots.iter().map(|ballot| (ballot.hash.clone(), ballot.answer.clone())).collect(),
  };
  let paths: Vec<Option<PathBuf>> = (0..reviewers.len()).map(|k| output_path(name, k).ok()).collect();
  let held = |k: usize| paths[k].as_deref().is_some_and(lease_held);
  let printed = |k: usize| paths[k].as_deref().and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
  let timed_out = |k: usize| paths[k].as_deref().is_some_and(|path| timeout_record(path).exists());
  account(reviewers, late, Probes { held, printed, timed_out })
}

struct Probes<H, P, T> {
  held: H,
  printed: P,
  timed_out: T,
}

fn account<H: Fn(usize) -> bool, P: Fn(usize) -> String, T: Fn(usize) -> bool>(reviewers: Vec<(String, Option<String>)>, late: bool, probes: Probes<H, P, T>) -> Option<Answer> {
  let single = reviewers.len() == 1;
  let mut answers = Vec::new();
  let mut heard = false;
  for (k, (hash, recorded)) in reviewers.into_iter().enumerate() {
    if let Some(vote) = recorded {
      heard = true;
      answers.push(decode_answer(&vote));
      continue;
    }
    if (probes.timed_out)(k) {
      heard = true;
      answers.push(Answer::Reject(String::from("review timed out")));
      continue;
    }
    if (probes.held)(k) {
      if !late {
        return None;
      }
      heard = true;
      answers.push(Answer::Reject(String::from("review timed out")));
      continue;
    }
    match answer_by_hash(&(probes.printed)(k), &hash) {
      Some(answer) => {
        heard = true;
        answers.push(answer);
      }
      None => answers.push(Answer::Escalate(String::from(NO_ANSWER))),
    }
  }
  if !heard {
    return Some(Answer::Reject(String::from("review interrupted")));
  }
  Some(if single { answers.remove(0) } else { combine(&answers) })
}

fn reap(guard: &fs::File, name: &str, child: &mut std::process::Child) {
  gates::process::stop_group(child.id());
  let _ = child.wait();
  runners::forget_runner(guard, name, child.id());
}

pub(crate) fn session_folder(name: &str) -> Option<PathBuf> {
  Some(request::project_state_folder()?.join("review").join(name))
}

pub(crate) fn review_folder(name: &str) -> anyhow::Result<PathBuf> {
  let folder = session_folder(name).ok_or(String::from("no folder for the reviewer session: set XDG_STATE_HOME or HOME")).map_err(anyhow::Error::msg)?;
  create_folder(&folder)
}

fn create_folder(folder: &Path) -> anyhow::Result<PathBuf> {
  fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
  Ok(folder.to_path_buf())
}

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

fn unpinnable(command: &str) -> Option<String> {
  let mut quote = None;
  let mut characters = command.chars().peekable();
  while let Some(character) = characters.next() {
    match (quote, character) {
      (Some('\''), '\'') | (Some('"'), '"') => quote = None,
      (Some('\''), _) => {}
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
  let in_project = |text: &str| crate::config::script_file(text).is_some();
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

  #[test]
  fn a_quoted_script_path_names_its_reviewer_by_the_bare_file_name() {
    assert_eq!(reviewer_named("sh '/state/scripts/review.sh' --model m"), (String::from("review.sh"), Some(String::from("m"))));
    assert_eq!(reviewer_named("sh '/my state/it'\\''s/review.sh'").0, String::from("review.sh"));
    assert_eq!(reviewer_named("sh \"/a b/c\\\"d.sh\" --model x\\ y"), (String::from("c\"d.sh"), Some(String::from("x y"))));
  }

  #[test]
  fn a_lease_already_held_refuses_a_second_driver() {
    let path = std::env::temp_dir().join(format!("saga-lease-{}", std::process::id()));
    let first = take_lease(&path, "work").unwrap();

    let second = take_lease(&path, "work").err().map(|error| error.to_string());

    drop(first);
    let _ = fs::remove_file(&path);
    assert_eq!(second.as_deref(), Some("another run is reviewing work"));
  }

  #[test]
  fn a_running_reviewer_keeps_the_round_in_flight_until_it_is_late() {
    let reviewers = || vec![(String::from("a"), Some(encode_answer(&Answer::Approve))), (String::from("b"), None)];

    let probes = |held: bool, timed_out: bool| Probes {
      held: move |_| held,
      printed: |_| String::new(),
      timed_out: move |_| timed_out,
    };

    let early = account(reviewers(), false, probes(true, false));
    let late = account(reviewers(), true, probes(true, false));
    let recorded = account(reviewers(), false, probes(true, true));
    let silent = account(reviewers(), false, probes(false, false));

    assert!(early.is_none());
    assert_eq!(late.map(kind).as_deref(), Some("reject 1. [2] review timed out"));
    assert_eq!(recorded.map(kind).as_deref(), Some("reject 1. [2] review timed out"));
    assert_eq!(silent.map(kind).as_deref(), Some("escalate [2] the reviewer gave no answer"));
  }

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
    let taught = message::verdict_instruction("k1");
    let line = "{\"verdict\": \"approve\", \"id\": \"k1\"}";

    assert!(taught.contains(line), "{}", taught);
    assert_eq!(kind(printed_answer(&format!("{}\n", line), "k1")), "approve");
  }
}

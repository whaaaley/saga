use crate::features;
use crate::format::saga::Saga;
use crate::gates;
use crate::gates::check::{OUTPUT_GRACE, RELEASE, REVIEW_TIMEOUT};
use crate::gates::findings;
use crate::gates::outcome::Answer;
use crate::gates::{changes, keys, placeholders};
use crate::output::message::{self, Message, OpinionBrief, ReviewBrief};
use crate::progression::machine;
use crate::progression::types::{Attempt, Ballot, Gate, Judged, Raised, Receipt, Skipped, State, Vote};
use crate::requests::request;
use crate::state::agents::Log;
use crate::state::{runners, store};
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
  let name = String::from(name);
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  let settled = settled()?;

  let (config_path, config_read) = crate::config::load();
  let config_path = config_path.as_path();
  let tools = tools_config_of(config_path, &config_read)?;
  if chapter.agent.is_none() {
    reviewer_of(config_path, &config_read)?;
  }
  let setting = tools.as_ref().and_then(|tools| setting_of(tools, chapter.agent.as_deref()));
  let listed = setting.is_some_and(serde_json::Value::is_array);
  let reviewers = commands_of(setting);
  let id = keys::fresh_id()?;
  let ids = reviewers.iter().map(|_| keys::fresh_id()).collect::<anyhow::Result<Vec<String>>>()?;
  let session = review_folder(&name)?;
  let sessions = match listed {
    true => (1..=reviewers.len()).map(|k| create_folder(&session.join(k.to_string()))).collect::<anyhow::Result<Vec<PathBuf>>>()?,
    false => vec![session],
  };
  let goal = saga.chapter[state.at(saga)].goal.clone();
  let place = machine::place_of(saga, state.at(saga));
  let round = state.rejected() + 1;
  let counted = place.clone().map(|(entry, inner)| (entry, inner, round));
  let named = |k: usize| reviewers.get(k).map_or("", String::as_str);
  let logs: Vec<Log> = (0..reviewers.len()).map(|k| run_log(&name, listed.then_some(k), named(k), number, &goal, &ids[k], counted.clone())).collect();
  let lease = take_driver_lease(&name)?;
  let changes = changes::write(&name)?;
  let mut launches = Vec::new();
  for k in 0..reviewers.len() {
    launches.push(launch(&reviewers[k], &sessions[k], &logs[k], &output_path(&name, if listed { k } else { 0 })?)?);
  }
  let state = machine::with_issued(state, (0..reviewers.len()).map(|k| reviewer_label(named(k))).collect());
  let state = store::with_checkpoint(&name, state)?;
  let attempt_number = state.attempts + 1;
  let attempt_hash = keys::hash_key(&id);
  let ballot = |k: usize| Ballot {
    hash: keys::hash_key(&ids[k]),
    answer: None,
    runner: gates::process::identity(launches[k].0.id()),
  };
  for runner in launches.iter().filter_map(|launched| gates::process::identity(launched.0.id())) {
    runners::record_runner(&name, &runner)?;
  }
  let attempt = Attempt {
    reviewer: setting.map(ToString::to_string).unwrap_or_default(),
    ballots: (0..reviewers.len()).map(ballot).collect(),
    counted: true,
    ..gates::outcome::attempt(saga, &state, Gate::Review, &id)?
  };
  let run = state.run;
  store::write_state(&name, &machine::started(state, attempt))?;
  drop(guard);

  let job = |k: usize| Reviewing {
    name: &name,
    run,
    attempt_hash: attempt_hash.clone(),
    id: ids[k].clone(),
    reviewer: &reviewers[k],
    who: named(k),
    session: sessions[k].clone(),
    brief: brief(saga, number, &ids[k], &settled, &changes),
    number,
    goal: &goal,
    counted: counted.clone(),
    place: k,
    listed,
    started: gates::process::now_millis(),
  };
  let jobs: Vec<Reviewing> = (0..reviewers.len()).map(job).collect();
  let results: Vec<anyhow::Result<()>> = std::thread::scope(|scope| {
    let running: Vec<_> = jobs.iter().zip(logs).zip(launches).map(|((job, log), launched)| scope.spawn(move || run_reviewer(job, log, launched))).collect();
    running.into_iter().map(|reviewer| reviewer.join().unwrap_or_else(|_| Err(anyhow::Error::msg("a reviewer's run panicked")))).collect()
  });
  results.into_iter().collect::<anyhow::Result<()>>()?;
  let unsure = findings::unsure(&votes(&name, run, &attempt_hash)?);
  let head = &jobs[0];
  let opinion = if unsure.is_empty() { Opinion::default() } else { second_opinion(head, attempt_number, &saga.name, &unsure)? };
  let guard = store::lock()?;
  let settled = settle_votes(&guard, &id, head, opinion)?;
  let receipt = gates::attempt::acknowledged(&name, settled)?;
  drop(guard);
  drop(lease);
  Ok(Reviewed {
    told: receipt.outcome,
    passed: receipt.passed,
    skipped: receipt.skipped,
  })
}

struct Reviewing<'a> {
  name: &'a str,
  run: u64,
  attempt_hash: String,
  id: String,
  reviewer: &'a str,
  who: &'a str,
  session: PathBuf,
  brief: String,
  number: usize,
  goal: &'a str,
  counted: Option<(String, usize, usize)>,
  place: usize,
  listed: bool,
  started: u64,
}

pub(crate) fn reviewer_named(command: &str) -> (String, Option<String>) {
  let owned = shell_words(command);
  let words: Vec<&str> = owned.iter().map(String::as_str).collect();
  let after = |flag: &str| words.iter().position(|word| *word == flag).and_then(|at| words.get(at + 1)).map(|word| String::from(*word));
  let leading = words.iter().take_while(|word| !word.starts_with('-') && !word.contains('$'));
  let script = leading.last().copied().unwrap_or(command);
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

fn run_reviewer(job: &Reviewing, mut log: Log, launched: Launched) -> anyhow::Result<()> {
  let (mut child, mut gathered, mut at_end, mut readers) = launched;
  let mut exited_at: Option<u64> = None;
  let watch = crate::gates::spawn::Watch::new(job.started, REVIEW_TIMEOUT, OUTPUT_GRACE);
  let mut output_ended = false;
  let mut asked_for_an_answer = false;
  let mut first: Option<Vote> = None;
  release(&mut child, &job.brief);
  let vote = loop {
    let exited = watch.newly_exited(exited_at, &child);
    let late = !exited && exited_at.is_none() && watch.stop_if_timed_out(&child);
    if exited || late {
      reap(&store::lock()?, job.name, &mut child);
      exited_at = Some(gates::process::now_millis());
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
        (None, _) => break findings::given_up(first.take(), late),
      };
      crate::gates::spawn::drain(std::mem::take(&mut readers), OUTPUT_GRACE);
      log.end(outcome);
      log = run_log(job.name, job.listed.then_some(job.place), job.who, job.number, job.goal, &job.id, job.counted.clone());
      (child, gathered, at_end, readers) = launch(job.reviewer, &job.session, &log, &output_path(job.name, job.place)?)?;
      renew_runner(job, &mut child)?;
      release(&mut child, &format!("{}\n\n{}", message::text(&follow_up).trim_end(), job.brief));
      exited_at = None;
      output_ended = false;
      continue;
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
  };
  keys::record_vote(&store::lock()?, job.name, &job.id, &vote)?;
  crate::gates::spawn::drain(readers, OUTPUT_GRACE);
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
  gates::process::stop_group(child.id());
  let _ = child.wait();
}

fn renew_runner(job: &Reviewing, child: &mut std::process::Child) -> anyhow::Result<()> {
  let _guard = store::lock()?;
  let runner = gates::process::identity(child.id());
  let renew = |attempt: &mut Attempt| {
    for ballot in attempt.ballots.iter_mut().skip(job.place).take(1) {
      ballot.runner = runner.clone();
    }
  };
  let renamed = reviewing_state(job.name, job.run, &job.attempt_hash).map(|now| machine::with_attempt(now, &job.attempt_hash, renew).unwrap_or_default());
  store::write_state(job.name, &renamed.inspect_err(|_| stop_unrecorded(child))?)?;
  runner.iter().try_for_each(|runner| runners::record_runner(job.name, runner))
}

fn votes(name: &str, run: u64, hash: &str) -> anyhow::Result<Vec<Vote>> {
  Ok(reviewing_state(name, run, hash)?.running().as_ref().map(votes_of).unwrap_or_default())
}

fn votes_of(attempt: &Attempt) -> Vec<Vote> {
  attempt.ballots.iter().map(|ballot| ballot.answer.clone().unwrap_or_else(findings::silent)).collect()
}

fn listed(setting: &str) -> Vec<String> {
  let listed = serde_json::from_str::<serde_json::Value>(setting).ok().filter(serde_json::Value::is_array);
  commands_of(listed.as_ref()).iter().map(|command| reviewer_label(command)).collect()
}

#[derive(Default)]
struct Opinion {
  wrong: Vec<Option<String>>,
  failed: Option<String>,
}

fn second_opinion(job: &Reviewing, attempt: usize, saga: &str, unsure: &[Raised]) -> anyhow::Result<Opinion> {
  let failed = |why: &str| Opinion {
    wrong: Vec::new(),
    failed: Some(String::from(why)),
  };
  let id = keys::fresh_id()?;
  let (_, model) = reviewer_named(job.reviewer);
  let head = crate::state::agents::Head {
    agent: "second-opinion",
    model: model.as_deref(),
  };
  let log = Log::begin(job.name, head, job.number, job.goal, Some(&id), job.counted.clone(), false);
  let output = reviewing_folder(job.name)?.join(format!("second-{}.out", attempt));
  let launched = fresh_folder(&review_folder(job.name)?.join("second")).and_then(|session| launch(job.reviewer, &session, &log, &output));
  let opinion = match launched {
    Ok(launched) => heard_opinion(job, &id, launched, saga, unsure)?.map_err(failed),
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
      log.note(&format!("saga: second opinion failed: {}", why));
      log.end(NO_VERDICT);
    }
    None => log.end(&format!("{} of {} stand", stands, unsure.len())),
  }
  Ok(opinion)
}

fn heard_opinion(job: &Reviewing, id: &str, launched: Launched, saga: &str, unsure: &[Raised]) -> anyhow::Result<findings::Heard> {
  let (mut child, gathered, at_end, readers) = launched;
  let guard = store::lock()?;
  gates::process::identity(child.id()).iter().try_for_each(|runner| runners::record_runner(job.name, runner))?;
  drop(guard);
  release(&mut child, &opinion_brief(job, saga, unsure, id));
  let watch = crate::gates::spawn::Watch::new(gates::process::now_millis(), REVIEW_TIMEOUT, OUTPUT_GRACE);
  let mut exited_at = None;
  let mut output_ended = false;
  let mut lost = Ok(());
  let mut late = false;
  while lost.is_ok() && exited_at.is_none() && !late {
    std::thread::sleep(std::time::Duration::from_millis(50));
    exited_at = watch.newly_exited(exited_at, &child).then(gates::process::now_millis);
    late = exited_at.is_none() && watch.stop_if_timed_out(&child);
    lost = still_running(job);
  }
  reap(&store::lock()?, job.name, &mut child);
  lost?;
  while exited_at.is_some() && !watch.drained(exited_at, output_ended) {
    output_ended = at_end.recv_timeout(std::time::Duration::from_millis(50)).is_ok();
  }
  let output = printed(&gathered);
  crate::gates::spawn::drain(readers, OUTPUT_GRACE);
  Ok(findings::heard(late, findings::read_opinion(&output, id, unsure.len())))
}

fn opinion_brief(job: &Reviewing, saga: &str, unsure: &[Raised], id: &str) -> String {
  message::text(&Message::OpinionBrief(OpinionBrief {
    step: job.number,
    saga: String::from(saga),
    project: project_folder(),
    goal: String::from(job.goal),
    claims: unsure.to_vec(),
    id: String::from(id),
  }))
}

fn settle_votes(guard: &fs::File, id: &str, job: &Reviewing, opinion: Opinion) -> anyhow::Result<Receipt> {
  let now = reviewing_state(job.name, job.run, &job.attempt_hash)?;
  let (found, reviewer) = now.running().as_ref().map(|running| (votes_of(running), running.reviewer.clone())).unwrap_or_default();
  let (answer, judged) = findings::settle(found, &listed(&reviewer), &opinion.wrong);
  let judged = Judged { failed: opinion.failed, ..judged };
  let told = machine::with_attempt(now, &job.attempt_hash, |attempt| attempt.judged = judged).ok_or(LOST).map_err(anyhow::Error::msg)?;
  store::write_state(job.name, &told)?;
  gates::attempt::present(guard, id, answer)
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
      if let Some(refused) = placeholders::refused(&command, key, allowed) {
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
      if let Some(refused) = placeholders::refused(&command, &format!("agents.{}", name), &["review_dir", "build_dir"]) {
        return Err(anyhow::Error::msg(unreadable(&refused)));
      }
    }
  }
  features::refuse_unknown(path, tools)?;
  features::refuse_bad_kinds(path, tools)?;
  Ok(Some(tools.clone()))
}

fn setting_of<'a>(tools: &'a serde_json::Map<String, serde_json::Value>, agent: Option<&str>) -> Option<&'a serde_json::Value> {
  match agent {
    Some(agent) => tools.get("agents")?.get(agent),
    None => tools.get(crate::config::REVIEW),
  }
}

pub(crate) fn reviewer_setting(agent: Option<&str>) -> String {
  let (path, read) = crate::config::load();
  let tools = tools_config_of(&path, &read).ok().flatten().unwrap_or_default();
  setting_of(&tools, agent).map(ToString::to_string).unwrap_or_default()
}

pub(crate) fn agent_commands(path: &Path, read: &std::io::Result<String>, agent: &str) -> anyhow::Result<Vec<String>> {
  let tools = tools_config_of(path, read)?.unwrap_or_default();
  Ok(commands_of(setting_of(&tools, Some(agent))))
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
  message::text(&Message::ReviewBrief(ReviewBrief {
    step: number,
    saga: saga.name.clone(),
    project: project_folder(),
    goal: step.goal.clone(),
    changes: changes.to_vec(),
    template: step.brief.clone(),
    settled: settled.to_vec(),
    id: String::from(id),
  }))
}

const NO_VERDICT: &str = "no verdict";

type Launched = (std::process::Child, std::sync::Arc<std::sync::Mutex<Vec<u8>>>, std::sync::mpsc::Receiver<()>, Vec<std::thread::JoinHandle<()>>);

fn launch(reviewer: &str, session: &Path, log: &Log, output: &Path) -> anyhow::Result<Launched> {
  let expanded = placeholders::expand(reviewer, "review_dir", session);
  let mut command = crate::gates::spawn::command(&expanded, crate::gates::spawn::Start::Released, &[("SAGA_REVIEW_DIR", session.as_os_str())], None);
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

fn vote_by_hash(output: &str, hash: &str) -> Option<Vote> {
  let id = findings::answered_id(output)?;
  (keys::hash_key(&id) == hash).then(|| findings::read(output, &id)).flatten()
}

pub(crate) const INTERRUPTED: &str = "review interrupted";

pub(crate) fn taken_over(name: &str, attempt: &Attempt) -> Option<(Answer, Judged)> {
  if driver_lease(name).is_ok_and(|path| lease_held(&path)) {
    return None;
  }
  let late = gates::process::now_millis() > attempt.started + (REVIEW_TIMEOUT + OUTPUT_GRACE).as_millis() as u64;
  let paths: Vec<Option<PathBuf>> = (0..attempt.ballots.len()).map(|k| output_path(name, k).ok()).collect();
  let held = |k: usize| paths[k].as_deref().is_some_and(lease_held);
  let printed = |k: usize| paths[k].as_deref().and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
  let timed_out = |k: usize| paths[k].as_deref().is_some_and(|path| timeout_record(path).exists());
  account(attempt, late, Probes { held, printed, timed_out })
}

struct Probes<H, P, T> {
  held: H,
  printed: P,
  timed_out: T,
}

fn account<H: Fn(usize) -> bool, P: Fn(usize) -> String, T: Fn(usize) -> bool>(attempt: &Attempt, late: bool, probes: Probes<H, P, T>) -> Option<(Answer, Judged)> {
  let mut heard = Vec::new();
  for (k, ballot) in attempt.ballots.iter().enumerate() {
    heard.push(match &ballot.answer {
      Some(vote) => Some(vote.clone()),
      None if (probes.timed_out)(k) => Some(findings::given_up(None, true)),
      None if (probes.held)(k) && !late => return None,
      None if (probes.held)(k) => Some(findings::given_up(None, true)),
      None => vote_by_hash(&(probes.printed)(k), &ballot.hash),
    });
  }
  if heard.iter().all(Option::is_none) {
    return Some((Answer::Reject(String::from(INTERRUPTED)), Judged::default()));
  }
  Some(findings::settle(heard.into_iter().map(|vote| vote.unwrap_or_else(findings::silent)).collect(), &listed(&attempt.reviewer), &[]))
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
  use crate::progression::types::Identity;

  #[test]
  fn a_quoted_script_path_names_its_reviewer_by_the_bare_file_name() {
    assert_eq!(reviewer_named("sh '/state/scripts/review.sh' --model m"), (String::from("review.sh"), Some(String::from("m"))));
    assert_eq!(reviewer_named("sh '/my state/it'\\''s/review.sh'").0, String::from("review.sh"));
    assert_eq!(reviewer_named("via review-claude --model m"), (String::from("review-claude"), Some(String::from("m"))));
    assert_eq!(reviewer_named("reader -p").0, String::from("reader"));
    assert_eq!(reviewer_named("tool run \"$(cat)\"").0, String::from("run"));
    assert_eq!(reviewer_named("sh \"/a b/c\\\"d.sh\" --model x\\ y"), (String::from("c\"d.sh"), Some(String::from("x y"))));
  }

  #[test]
  fn a_reviewer_saga_could_not_record_is_stopped() {
    let mut child = crate::gates::spawn::command("sleep 30", crate::gates::spawn::Start::Now, &[], None).spawn().unwrap();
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
    assert_eq!(second.as_deref(), Some("another run is reviewing work"));
  }

  fn attempt(ballots: Vec<Ballot>) -> Attempt {
    let supervisor = Identity {
      pid: 1,
      start: 1,
      boot: String::from("boot"),
    };
    Attempt {
      number: 1,
      gate: Gate::Review,
      hash: String::from("whole"),
      entry: String::from("c1"),
      inner: 0,
      fixing: None,
      work: String::new(),
      reviewer: String::from("[\"sh a\",\"sh b\"]"),
      started: 0,
      supervisor,
      runner: None,
      ballots,
      judged: Judged::default(),
      counted: true,
    }
  }

  fn ballot(id: &str, answer: Option<Vote>) -> Ballot {
    Ballot {
      hash: keys::hash_key(id),
      answer,
      runner: None,
    }
  }

  fn told(found: Option<(Answer, Judged)>) -> Option<String> {
    found.map(|(answer, _)| match answer {
      Answer::Approve => String::from("approve"),
      Answer::Reject(text) => format!("reject {}", text),
      Answer::Escalate(text) => format!("escalate {}", text),
    })
  }

  fn probes(held: bool, timed_out: bool, printed: &str) -> Probes<impl Fn(usize) -> bool, impl Fn(usize) -> String, impl Fn(usize) -> bool> {
    Probes {
      held: move |_| held,
      printed: move |_| String::from(printed),
      timed_out: move |_| timed_out,
    }
  }

  #[test]
  fn a_running_reviewer_keeps_the_round_in_flight_until_it_is_late() {
    let attempt = attempt(vec![ballot("a", Some(Vote::Approve)), ballot("b", None)]);

    let early = account(&attempt, false, probes(true, false, ""));
    let late = account(&attempt, true, probes(true, false, ""));
    let recorded = account(&attempt, false, probes(true, true, ""));
    let silent = account(&attempt, false, probes(false, false, ""));

    assert!(early.is_none());
    assert_eq!(told(late).as_deref(), Some("reject 1. [b] review timed out"));
    assert_eq!(told(recorded).as_deref(), Some("reject 1. [b] review timed out"));
    assert_eq!(told(silent).as_deref(), Some("escalate [b] the reviewer gave no answer"));
  }

  #[test]
  fn a_round_taken_over_skips_only_the_doubtful() {
    let raised = |problem: &str, level: &str| serde_json::json!({ "rule": "it works", "at": "gone.rs:1", "lines": "let a;", "problem": problem, "level": level });
    let answer = serde_json::json!({ "verdict": "reject", "id": "b", "findings": [raised("one", "likely"), raised("two", "doubtful"), raised("three", "certain")] });
    let attempt = attempt(vec![ballot("a", Some(Vote::Approve)), ballot("b", None)]);

    let found = account(&attempt, false, probes(false, false, &answer.to_string()));

    let judged = found.as_ref().map(|(_, judged)| judged.clone()).unwrap_or_default();
    assert_eq!(told(found).as_deref(), Some("reject 1. [b] gone.rs:1: one (rule: it works)\n2. [b] gone.rs:1: three (rule: it works)"));
    assert_eq!(judged.skipped.len(), 1);
    assert_eq!(judged.skipped[0].finding, "[b] gone.rs:1: two (rule: it works)");
    assert_eq!(judged.failed, None);
  }

  #[test]
  fn a_round_whose_every_reviewer_is_gone_unheard_was_interrupted() {
    let found = account(&attempt(vec![ballot("a", None)]), false, probes(false, false, ""));

    assert_eq!(told(found).as_deref(), Some("reject review interrupted"));
  }
}

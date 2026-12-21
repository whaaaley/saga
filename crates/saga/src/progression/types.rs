use serde::{Deserialize, Serialize};

pub(crate) const STATE_FOLDER: &str = ".saga";

pub(crate) const STATES: &str = ".saga/state";

pub(crate) const LOCK_FILE: &str = ".saga/lock";

pub(crate) const CHECKPOINTS: &str = ".saga/checkpoints";

#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct State {
  pub(crate) saga: String,
  pub(crate) run: u64,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) waiting: bool,
  #[serde(default)]
  pub(crate) config: String,
  #[serde(default)]
  pub(crate) reviewer: String,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) auto_accept: String,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) config_approval: bool,
  #[serde(flatten)]
  pub(crate) active: Option<Active>,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) attempts: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) checkpoint: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) decided: Vec<String>,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) seq: usize,
  #[serde(default)]
  pub(crate) passed: Vec<Passed>,
  #[serde(default)]
  pub(crate) held: Vec<Held>,
  #[serde(default)]
  pub(crate) rounds: Vec<Rounds>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) kept: Vec<Kept>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) receipts: Vec<Receipt>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) detached: Vec<Attempt>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) dropped: Vec<Dropped>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) began: Vec<Began>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) signed: Vec<Signed>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) paused: Vec<Active>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) events: Vec<Event>,
}

static NO_FINDINGS: Vec<Finding> = Vec::new();

static NOT_RUNNING: Option<Attempt> = None;

impl State {
  pub(crate) fn complete(&self) -> bool {
    self.active.is_none() && !self.waiting
  }

  pub(crate) fn entry(&self) -> Option<String> {
    self.active.as_ref().map(|active| active.entry.clone())
  }

  pub(crate) fn inner(&self) -> Option<usize> {
    self.active.as_ref().map(|active| active.inner)
  }

  pub(crate) fn worked(&self) -> Option<String> {
    self.active.as_ref().map(|active| active.worked.clone())
  }

  pub(crate) fn failures(&self) -> usize {
    self.active.as_ref().map_or(0, |active| active.failures)
  }

  pub(crate) fn failed(&self) -> Option<&String> {
    self.active.as_ref().and_then(|active| active.failed.as_ref())
  }

  pub(crate) fn rejected(&self) -> usize {
    self.active.as_ref().map_or(0, |active| active.rejected)
  }

  pub(crate) fn fixing(&self) -> Option<usize> {
    self.active.as_ref().and_then(|active| active.fixing)
  }

  pub(crate) fn findings(&self) -> &Vec<Finding> {
    self.active.as_ref().map_or(&NO_FINDINGS, |active| &active.findings)
  }

  pub(crate) fn running(&self) -> &Option<Attempt> {
    self.active.as_ref().map_or(&NOT_RUNNING, |active| &active.running)
  }

  pub(crate) fn at(&self, saga: &crate::format::saga::Saga) -> usize {
    let entry = self.active.as_ref().map(|active| (active.entry.as_str(), active.inner));
    entry.and_then(|(id, inner)| crate::progression::machine::index_of(saga, id, inner)).unwrap_or(0)
  }
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Dropped {
  pub(crate) id: String,
  pub(crate) reason: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Active {
  pub(crate) entry: String,
  pub(crate) inner: usize,
  pub(crate) worked: String,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) failures: usize,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) rejected: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) fixing: Option<usize>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) failed: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) findings: Vec<Finding>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) issued: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) round_reviewers: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) fixes: Vec<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) running: Option<Attempt>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Passed {
  pub(crate) id: String,
  pub(crate) pins: Vec<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct Held {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) reason: String,
  #[serde(default)]
  pub(crate) key: String,
  #[serde(default)]
  pub(crate) work: String,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) failed: usize,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) resume: Option<Active>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Identity {
  pub(crate) pid: u32,
  pub(crate) start: u64,
  pub(crate) boot: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Attempt {
  pub(crate) number: usize,
  pub(crate) gate: Gate,
  pub(crate) hash: String,
  pub(crate) entry: String,
  pub(crate) inner: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) fixing: Option<usize>,
  pub(crate) work: String,
  pub(crate) whole: String,
  #[serde(default)]
  pub(crate) config: String,
  pub(crate) started: u64,
  pub(crate) supervisor: Identity,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) runner: Option<Identity>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) token: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) consumed: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) ballots: Vec<Ballot>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) auto: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Ballot {
  pub(crate) hash: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) answer: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) runner: Option<Identity>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) token: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Gate {
  Check,
  Build,
  Review,
  Retry,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Receipt {
  pub(crate) number: usize,
  pub(crate) hashes: Vec<String>,
  pub(crate) outcome: String,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) answer: String,
  pub(crate) code: i32,
  pub(crate) waiter: i32,
  #[serde(default)]
  pub(crate) keyless: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) passed: Option<usize>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Event {
  pub(crate) seq: usize,
  pub(crate) text: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Finding {
  pub(crate) text: String,
  pub(crate) resolved: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) declined: Option<String>,
}

impl Finding {
  pub(crate) fn closed(&self) -> bool {
    self.resolved || self.declined.is_some()
  }
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Kept {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) round: usize,
  pub(crate) findings: Vec<Finding>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) reviewers: Vec<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) fixes: Vec<KeptFix>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct KeptFix {
  pub(crate) goal: String,
  pub(crate) done: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Rounds {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) rounds: usize,
}

#[derive(PartialEq)]
pub(crate) enum Lifecycle {
  Waiting,
  InProgress,
  Held,
  Complete,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Began {
  pub(crate) id: String,
  pub(crate) at: u64,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Signed {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) at: u64,
}

pub(crate) fn is_zero(count: &usize) -> bool {
  *count == 0
}

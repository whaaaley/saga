use lib::process::Identity;
use serde::{Deserialize, Serialize};

pub(crate) const STATE_FOLDER: &str = ".saga";

pub(crate) const STATES: &str = ".saga/state";

pub(crate) const LOCK_FILE: &str = ".saga/lock";

pub(crate) const CHECKPOINTS: &str = ".saga/checkpoints";

#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct State {
  pub(crate) saga: String,
  pub(crate) run: u64,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) hash: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) shared: Option<String>,
  #[serde(flatten)]
  pub(crate) active: Option<Active>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) aside: Option<Aside>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) reply: Option<Reply>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) ahead: Vec<String>,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) attempts: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) checkpoint: Option<String>,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) seq: usize,
  #[serde(default)]
  pub(crate) passed: Vec<Passed>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) skipped: Vec<Skip>,
  #[serde(default)]
  pub(crate) rounds: Vec<Rounds>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) kept: Vec<Kept>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) receipts: Vec<Receipt>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) began: Vec<Began>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) signed: Vec<Signed>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) paused: bool,
  /// When the user stopped the saga, in milliseconds since 1970. Only the user lifts it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) held: Option<u64>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) unshown: bool,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) answers: usize,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) refused: Option<Refused>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) events: Vec<Event>,
}

static NOT_RUNNING: Option<Attempt> = None;

impl State {
  pub(crate) fn complete(&self) -> bool {
    self.active.is_none()
  }

  pub(crate) fn entry(&self) -> Option<String> {
    self.active.as_ref().map(|active| active.entry.clone())
  }

  pub(crate) fn inner(&self) -> Option<usize> {
    self.active.as_ref().map(|active| active.inner)
  }

  pub(crate) fn failures(&self) -> usize {
    self.active.as_ref().map_or(0, |active| active.failures)
  }

  pub(crate) fn stopped(&self) -> Option<&Stopped> {
    self.active.as_ref().and_then(|active| active.stopped.as_ref())
  }

  pub(crate) fn left(&self) -> Option<&str> {
    self.active.as_ref().and_then(|active| active.left.as_deref()).filter(|why| !why.is_empty())
  }

  pub(crate) fn rejected(&self) -> usize {
    self.active.as_ref().map_or(0, |active| active.rejected)
  }

  pub(crate) fn fixing(&self) -> Option<usize> {
    self.active.as_ref().and_then(|active| active.fixing)
  }

  pub(crate) fn findings(&self) -> &[Finding] {
    self.active.as_ref().map_or(&[], |active| &active.findings)
  }

  pub(crate) fn running(&self) -> &Option<Attempt> {
    self.active.as_ref().map_or(&NOT_RUNNING, |active| &active.running)
  }

  pub(crate) fn at(&self, saga: &crate::format::saga::Saga) -> usize {
    self.active.as_ref().and_then(|active| crate::progression::machine::index_of(saga, &active.entry, active.inner)).unwrap_or(0)
  }
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct Active {
  pub(crate) entry: String,
  pub(crate) inner: usize,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) ask: Option<usize>,
  pub(crate) mark: Mark,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) failures: usize,
  #[serde(default, skip_serializing_if = "crate::progression::types::is_zero")]
  pub(crate) rejected: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) fixing: Option<usize>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) stopped: Option<Stopped>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) findings: Vec<Finding>,
  #[serde(default, skip_serializing_if = "Judged::is_empty")]
  pub(crate) judged: Judged,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) reviewed: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) by_user: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) left: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) fixes: Vec<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) running: Option<Attempt>,
}

/// A question to the user the saga went on past. It is taken up again, with its reply, once the chapter that went on has ended.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Aside {
  pub(crate) active: Active,
  pub(crate) answers: usize,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) reply: Option<Reply>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(rename_all = "kebab-case", tag = "reply")]
pub(crate) enum Reply {
  Accepted,
  Rejected { about: String, reason: String },
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Default, Debug)]
pub(crate) struct Mark {
  pub(crate) before: String,
  #[serde(default)]
  pub(crate) fixes: usize,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) repeating: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Passed {
  pub(crate) id: String,
  pub(crate) steps: usize,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Skip {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) why: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub(crate) enum Stopped {
  Failed { why: String },
  Rejected { by_user: bool },
  SignOff,
  Escalated { reason: String },
  Capped { why: String },
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub(crate) struct Refused {
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) about: String,
  pub(crate) reason: String,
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
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) reviewer: String,
  pub(crate) started: u64,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) runner: Option<Identity>,
  /// The saga process that started this attempt and applies its answer.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) driver: Option<Identity>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) answer: Option<Vote>,
  #[serde(default, skip_serializing_if = "Judged::is_empty")]
  pub(crate) judged: Judged,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) counted: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(rename_all = "lowercase", tag = "verdict")]
pub(crate) enum Vote {
  Approve,
  Reject {
    findings: Vec<Raised>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    skipped: Vec<Skipped>,
  },
  Escalate {
    reason: String,
  },
  Failed {
    why: String,
  },
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct Raised {
  pub(crate) rule: String,
  pub(crate) at: String,
  pub(crate) lines: String,
  pub(crate) problem: String,
  pub(crate) level: Level,
  pub(crate) harm: Harm,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Level {
  Certain,
  Likely,
  Doubtful,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Harm {
  High,
  Medium,
  Low,
}

impl Level {
  pub(crate) fn name(self) -> &'static str {
    match self {
      Level::Certain => "certain",
      Level::Likely => "likely",
      Level::Doubtful => "doubtful",
    }
  }
}

impl Harm {
  pub(crate) fn name(self) -> &'static str {
    match self {
      Harm::High => "high",
      Harm::Medium => "medium",
      Harm::Low => "low",
    }
  }
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub(crate) struct Skipped {
  pub(crate) finding: String,
  pub(crate) reason: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug, Default)]
pub(crate) struct Judged {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) failed: Option<String>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) skipped: Vec<Skipped>,
}

impl Judged {
  pub(crate) fn is_empty(&self) -> bool {
    self.skipped.is_empty() && self.failed.is_none()
  }

  pub(crate) fn counted(&self) -> Option<String> {
    match self.skipped.len() {
      0 => None,
      count => Some(lib::counts::counted(count, "finding", "findings")),
    }
  }
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Gate {
  Check,
  Build,
  Review,
  When,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Receipt {
  pub(crate) number: usize,
  pub(crate) hash: String,
  pub(crate) outcome: String,
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) answer: String,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) cancelled: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) passed: Option<usize>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) skipped: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Event {
  pub(crate) seq: usize,
  pub(crate) text: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Finding {
  pub(crate) text: String,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) answered: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct Kept {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) round: usize,
  pub(crate) findings: Vec<Finding>,
  #[serde(default, skip_serializing_if = "Judged::is_empty")]
  pub(crate) judged: Judged,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) by_user: bool,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) fixes: Vec<KeptFix>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct KeptFix {
  pub(crate) title: String,
  pub(crate) done: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Rounds {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) rounds: usize,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Began {
  pub(crate) id: String,
  pub(crate) at: u64,
  pub(crate) title: String,
  pub(crate) steps: usize,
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

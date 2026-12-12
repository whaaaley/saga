use serde::{Deserialize, Serialize};

pub(crate) const STATE_FOLDER: &str = ".saga";

pub(crate) const STATES: &str = ".saga/state";

pub(crate) const LOCK_FILE: &str = ".saga/lock";

pub(crate) const CHECKPOINTS: &str = ".saga/checkpoints";

// Plain values come before `passed` and `verdict`, since TOML writes every value of a table before its subtables.
#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct State {
  pub(crate) saga: String,
  pub(crate) run: u64,
  // A run `start` wrote that the user has not begun, so no step is active and no work is fingerprinted yet.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) waiting: bool,
  // The tools config's fingerprint the user last approved, at start or at an Accept.
  #[serde(default)]
  pub(crate) config: String,
  // The agent review command that fingerprint approved, so a changed one can show what it replaces.
  #[serde(default)]
  pub(crate) reviewer: String,
  // The auto-accept map the user approved by hand with this run's Begin or a config Accept, as its always lines.
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) auto_accept: String,
  // The one entry being worked, its fields kept at the top of the state file.
  #[serde(flatten)]
  pub(crate) active: Option<Active>,
  // The last attempt number given out, so every attempt and every consumed key has its own.
  #[serde(default, skip_serializing_if = "crate::progression::progress::is_zero")]
  pub(crate) attempts: usize,
  // The current work checkpoint's file under .saga/checkpoints, which a check reads as SAGA_STATE.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) checkpoint: Option<String>,
  // The window decisions whose effect this write carries, until their ledger records finish, so a recovery finds them.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) decided: Vec<String>,
  // The number of the run's last event, so the next event takes the one after it.
  #[serde(default, skip_serializing_if = "crate::progression::progress::is_zero")]
  pub(crate) seq: usize,
  #[serde(default)]
  pub(crate) passed: Vec<Passed>,
  #[serde(default)]
  pub(crate) held: Vec<Held>,
  #[serde(default)]
  pub(crate) rounds: Vec<Rounds>,
  // Every finished round's findings as they stood, a record that resolve and advance never read.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) kept: Vec<Kept>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) receipts: Vec<Receipt>,
  // Attempts no active entry carries: held checks' retries, and any attempt of an entry appended chapters displaced,
  // kept until its opener answers so its waiter gets a cancellation.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) detached: Vec<Attempt>,
  // Entries of chapters the user dropped, each with the reason, never active, passed or met again.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) dropped: Vec<Dropped>,
  // When each entry's first step became active, kept by entry id so an add or move renumbering steps never moves it.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) began: Vec<Began>,
  // An entry's next step set aside behind a held user step of the same entry, opened once the user passes that step.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) paused: Vec<Active>,
  // Events written with this state and not yet in the history, so a command cut off before appending them loses none.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) events: Vec<Event>,
}

static NO_FINDINGS: Vec<Finding> = Vec::new();

static NOT_RUNNING: Option<Attempt> = None;

impl State {
  // A begun run with no active entry has nothing left to work, whether or not a step waits on the user.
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

  // The active chapter's rejected reviews that held nothing, so its round is one more.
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

  // The active chapter's place among the spliced chapters, from its entry and its place in it, so no edit leaves it stale.
  pub(crate) fn at(&self, saga: &crate::format::saga::Saga) -> usize {
    let entry = self.active.as_ref().map(|active| (active.entry.as_str(), active.inner));
    entry.and_then(|(id, inner)| crate::progression::progress::index_of(saga, id, inner)).unwrap_or(0)
  }
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Dropped {
  pub(crate) id: String,
  pub(crate) reason: String,
}

// An entry being worked or set aside behind a hold: its place, its work, and the progress of its current step.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Active {
  pub(crate) entry: String,
  pub(crate) inner: usize,
  pub(crate) worked: String,
  #[serde(default, skip_serializing_if = "crate::progression::progress::is_zero")]
  pub(crate) failures: usize,
  #[serde(default, skip_serializing_if = "crate::progression::progress::is_zero")]
  pub(crate) rejected: usize,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) fixing: Option<usize>,
  // The chapter's findings from its last rejected review, each open until the worker resolves it.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) findings: Vec<Finding>,
  // The one check or review being decided, which every write to the saga waits out.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) running: Option<Attempt>,
}

// A top-level entry the agent has worked past, each of its chapters passed or held.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Passed {
  pub(crate) id: String,
  // Each passed step's own pin, in the entry's order, so an edit names the one step it touched.
  pub(crate) pins: Vec<String>,
}

// A chapter set aside for the user: its entry, its place in that entry, why, the hash of the user key that opens it,
// and the work fingerprint that key is bound to.
#[derive(Serialize, Deserialize, PartialEq, Clone, Default)]
pub(crate) struct Held {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) reason: String,
  #[serde(default)]
  pub(crate) key: String,
  #[serde(default)]
  pub(crate) work: String,
  // How many failed advances held a check, or 0 for any other hold.
  #[serde(default, skip_serializing_if = "crate::progression::progress::is_zero")]
  pub(crate) failed: usize,
}

// A running process, known by its id, its start time and the boot it started in, so a reused id never matches.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Identity {
  pub(crate) pid: u32,
  pub(crate) start: u64,
  pub(crate) boot: String,
}

// A check or review being decided: what it decides, the hash of the key its opener presents, the work it was
// issued for, and the processes that prove it alive.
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
  // The fingerprint of every entry of the saga when the attempt was issued, so any edit to the work cancels it.
  pub(crate) whole: String,
  // The tools config's fingerprint the attempt was issued under, so an edit to it while the attempt runs cancels it.
  #[serde(default)]
  pub(crate) config: String,
  pub(crate) started: u64,
  pub(crate) supervisor: Identity,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) runner: Option<Identity>,
  // The hash of the run token handed to the builder or reviewer this attempt started, which saga verify-run matches.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) token: Option<String>,
  // The user key a held check's retry consumed, kept for its receipt.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) consumed: Option<String>,
  // One ballot per reviewer when the tools config lists several, so each answer is recorded and only their combined
  // outcome, presented with the attempt's own key, settles the step.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub(crate) ballots: Vec<Ballot>,
  // A check `saga advance --auto` started, which any press of the saga stops so the press never waits behind it.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub(crate) auto: bool,
}

// One listed reviewer's key hash and its answer once given, as `review::encode_answer` writes it.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Ballot {
  pub(crate) hash: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) answer: Option<String>,
  // The reviewer's own runner and run token hash, since every reviewer of a list runs at once.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) runner: Option<Identity>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(crate) token: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Gate {
  Check,
  // An agent builder gate's attempt, covering the builder's run and then its check.
  Build,
  Review,
  Retry,
}

// What one unlock applied, kept until its waiter reads it, so a repeated unlock replays it rather than applying again.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Receipt {
  pub(crate) number: usize,
  pub(crate) hashes: Vec<String>,
  pub(crate) outcome: String,
  // A review's answer as its agent log's outcome names it, `approved`, `rejected`, `escalated` or `cancelled`.
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub(crate) answer: String,
  // The exit code of the unlock that applied it, and of the waiting command.
  pub(crate) code: i32,
  pub(crate) waiter: i32,
  // Whether a hold it made has no published key, so its command exits 2 naming the missing folder.
  #[serde(default)]
  pub(crate) keyless: bool,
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
  // The reason the agent gave for not fixing it, which closes it as a resolve does.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub(crate) declined: Option<String>,
}

impl Finding {
  pub(crate) fn closed(&self) -> bool {
    self.resolved || self.declined.is_some()
  }
}

// One review round's findings, kept under the chapter its entry and place name.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Kept {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) round: usize,
  pub(crate) findings: Vec<Finding>,
}

// A chapter worked past after more than one round: its entry, its place in that entry, and its rounds.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Rounds {
  pub(crate) id: String,
  pub(crate) inner: usize,
  pub(crate) rounds: usize,
}

// Where a saga stands: an active chapter left, only held chapters left, or neither.
#[derive(PartialEq)]
pub(crate) enum Lifecycle {
  Waiting,
  InProgress,
  Held,
  Complete,
}

// The time, in epoch milliseconds, an entry's first step became active.
#[derive(Serialize, Deserialize, PartialEq, Clone)]
pub(crate) struct Began {
  pub(crate) id: String,
  pub(crate) at: u64,
}

use serde::Deserialize;

pub(crate) const INCLUDE_DEPTH: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SagaFile {
  pub(crate) version: Option<i64>,
  pub(crate) name: String,
  #[serde(flatten)]
  pub(crate) texts: Texts,
  #[serde(rename = "step")]
  pub(crate) chapter: Vec<ChapterEntry>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Texts {
  pub(crate) next: Option<String>,
  pub(crate) next_review: Option<String>,
  pub(crate) next_dirty: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChapterEntry {
  pub(crate) id: Option<String>,
  pub(crate) label: Option<String>,
  pub(crate) kind: Option<String>,
  pub(crate) milestone: Option<toml::Value>,
  pub(crate) goal: Option<String>,
  pub(crate) check: Option<WrittenCheck>,
  pub(crate) saga: Option<String>,
  pub(crate) on_dirty: Option<String>,
  pub(crate) brief: Option<String>,
  pub(crate) agent: Option<String>,
  pub(crate) needs: Option<Vec<String>>,
  #[serde(flatten)]
  pub(crate) texts: Texts,
}

#[derive(PartialEq)]
pub(crate) struct Saga {
  pub(crate) name: String,
  pub(crate) chapter: Vec<Chapter>,
  pub(crate) entries: Vec<Entry>,
}

pub(crate) struct Chapter {
  pub(crate) goal: String,
  pub(crate) check: Check,
  pub(crate) by_user: bool,
  pub(crate) steps: Vec<Chapter>,
  pub(crate) texts: Texts,
  pub(crate) brief: Option<String>,
  pub(crate) agent: Option<String>,
}

impl PartialEq for Chapter {
  fn eq(&self, other: &Chapter) -> bool {
    self.goal == other.goal && self.check == other.check && self.by_user == other.by_user && self.brief == other.brief && self.agent == other.agent && self.steps == other.steps
  }
}

#[derive(PartialEq)]
pub(crate) struct Entry {
  pub(crate) id: String,
  pub(crate) first: usize,
  pub(crate) count: usize,
  pub(crate) group: Option<String>,
  pub(crate) kind: Option<(String, String)>,
  pub(crate) milestone: Option<String>,
  pub(crate) needs: Vec<String>,
  pub(crate) written: bool,
}

#[derive(Deserialize)]
#[serde(tag = "gate", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WrittenCheck {
  CommandSucceed { run: String, output: Option<String>, cwd: Option<String> },
  FileExists { path: String, cwd: Option<String> },
  FileUpdated { path: String, cwd: Option<String> },
  FileSections { path: String, sections: Vec<String>, cwd: Option<String> },
  AgentReview {},
  AgentBuild { run: String, output: Option<String>, cwd: Option<String> },
  UserReview {},
}

#[derive(PartialEq, Clone)]
pub(crate) enum Check {
  Command { run: String, output: Option<String>, cwd: Option<String> },
  Exists { path: String, cwd: Option<String> },
  Updated { path: String, cwd: Option<String> },
  Sections { path: String, sections: Vec<String>, cwd: Option<String> },
  Build { run: String, output: Option<String>, cwd: Option<String> },
  Verdict {},
}

pub(crate) fn milestone_of(saga: &Saga, place: usize) -> Option<(usize, &str, usize)> {
  let start = saga.entries[..=place].iter().rposition(|entry| entry.milestone.is_some())?;
  let number = saga.entries[..=start].iter().filter(|entry| entry.milestone.is_some()).count();
  let next = saga.entries[start + 1..].iter().position(|entry| entry.milestone.is_some()).map_or(saga.entries.len(), |gap| start + 1 + gap);
  let label = saga.entries[start].milestone.as_deref().unwrap_or_default();
  Some((number, label, next - 1))
}

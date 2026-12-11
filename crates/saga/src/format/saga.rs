use serde::Deserialize;

// Deeper includes than this are refused rather than risking the stack.
pub(crate) const INCLUDE_DEPTH: usize = 64;

// A saga as written, where each chapter is either its own goal and check or another saga to splice in.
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

// The `next:` lines a saga writes in place of the built-in ones, each for one state of a chapter.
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
  // A label here makes the entry a milestone, which holds the entries after it; the old `true` flag reads too, so it
  // is refused by name.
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

// A saga with every included saga spliced in, which every command reads.
#[derive(PartialEq)]
pub(crate) struct Saga {
  pub(crate) name: String,
  pub(crate) chapter: Vec<Chapter>,
  pub(crate) entries: Vec<Entry>,
}

pub(crate) struct Chapter {
  pub(crate) goal: String,
  pub(crate) check: Check,
  // Only the user records this chapter's verdict, so advance holds it rather than waiting.
  pub(crate) by_user: bool,
  // The fix steps a dirty verdict sends the agent through before the review repeats.
  pub(crate) steps: Vec<Chapter>,
  pub(crate) texts: Texts,
  // What an agent review's reviewer reads after saga's fixed opening, its placeholders still to fill.
  pub(crate) brief: Option<String>,
  // The name in the tools config's `saga.agents` an agent review or build hands to, the default agent when none.
  pub(crate) agent: Option<String>,
}

// Guidance says how to work a chapter, not what passing it means, so two chapters differing only in it are the same work.
impl PartialEq for Chapter {
  fn eq(&self, other: &Chapter) -> bool {
    self.goal == other.goal && self.check == other.check && self.by_user == other.by_user && self.brief == other.brief && self.agent == other.agent && self.steps == other.steps
  }
}

// One top-level chapter entry: its id, written or `@<n>` by position, the chapters it spliced in, and
// the label of the group it starts, if it starts one.
#[derive(PartialEq)]
pub(crate) struct Entry {
  pub(crate) id: String,
  pub(crate) first: usize,
  pub(crate) count: usize,
  pub(crate) group: Option<String>,
  // The chapter's kind and the color the tools config gives it.
  pub(crate) kind: Option<(String, String)>,
  // The label of the milestone this entry starts, such as a release, which holds it and the entries up to the next one.
  pub(crate) milestone: Option<String>,
  // The entries this one needs: its written `needs`, or else the entry before it, which a hold never blocks.
  pub(crate) needs: Vec<String>,
  pub(crate) written: bool,
}

// A check as written, its gate naming who opens it.
#[derive(Deserialize)]
#[serde(tag = "gate", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WrittenCheck {
  CommandSucceed { run: String, output: Option<String>, cwd: Option<String> },
  FileExists { path: String, cwd: Option<String> },
  FileUpdated { path: String, cwd: Option<String> },
  FileSections { path: String, sections: Vec<String>, cwd: Option<String> },
  // Struct variants, so a field such as `output` on a review or sign-off is refused like any unknown field.
  AgentReview {},
  AgentBuild { run: String, output: Option<String>, cwd: Option<String> },
  UserReview {},
}

// A check as saga works it, an agent review or user review both a verdict, the user's marked by its step's `by_user`.
#[derive(PartialEq, Clone)]
pub(crate) enum Check {
  Command { run: String, output: Option<String>, cwd: Option<String> },
  Exists { path: String, cwd: Option<String> },
  Updated { path: String, cwd: Option<String> },
  Sections { path: String, sections: Vec<String>, cwd: Option<String> },
  Build { run: String, output: Option<String>, cwd: Option<String> },
  Verdict {},
}

// The number, label and last entry of the milestone holding entry `place`, counted among the saga's milestones.
pub(crate) fn milestone_of(saga: &Saga, place: usize) -> Option<(usize, &str, usize)> {
  let start = saga.entries[..=place].iter().rposition(|entry| entry.milestone.is_some())?;
  let number = saga.entries[..=start].iter().filter(|entry| entry.milestone.is_some()).count();
  let next = saga.entries[start + 1..].iter().position(|entry| entry.milestone.is_some()).map_or(saga.entries.len(), |gap| start + 1 + gap);
  let label = saga.entries[start].milestone.as_deref().unwrap_or_default();
  Some((number, label, next - 1))
}

use crate::format::saga::{Chapter, ChapterEntry, Check, Entry, INCLUDE_DEPTH, Saga, SagaFile, Texts, WrittenCheck};
use crate::format::version::SAGA_VERSION;
use anyhow::Context;
use std::fs;
use std::path::{Path, PathBuf};

// A name with no slash and no .toml ending means <folder>/<name>.toml, sagas/ to start and chapters/ to include; anything
// else is a path.
pub(crate) fn resolve(folder: &str, name: &str) -> String {
  if name.contains('/') || name.ends_with(".toml") { String::from(name) } else { format!("{}/{}.toml", folder, name) }
}

// A saga argument as a path: a bare name is the reusable `sagas/<name>.toml`, or the one-off `.saga/sagas/<name>.toml`
// when only that exists, so a name in both or neither is refused rather than guessed.
pub(crate) fn resolve_saga(argument: &str) -> anyhow::Result<String> {
  let reusable = resolve("sagas", argument);
  if reusable != format!("sagas/{}.toml", argument) {
    return Ok(reusable);
  }
  let one_off = resolve(".saga/sagas", argument);
  match (Path::new(&reusable).exists(), Path::new(&one_off).exists()) {
    (true, true) => Err(anyhow::anyhow!("{} is in both sagas/ and .saga/sagas/: rename one", argument)),
    (false, true) => Ok(one_off),
    (true, false) => Ok(reusable),
    (false, false) => Err(anyhow::anyhow!("no saga {}: neither {} nor {} exists", argument, reusable, one_off)),
  }
}

// A saga's name is its file's stem, as `plan` for `sagas/plan.toml`.
pub(crate) fn stem(path: &str) -> String {
  Path::new(path).file_stem().map_or_else(|| String::from(path), |found| found.to_string_lossy().into_owned())
}

// Every saga file this command tried to read, in the order it tried them, so `--inputs` can list what a saga depends on.
static TRIED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn tried(path: &str) {
  if let Ok(mut paths) = TRIED.lock()
    && !paths.iter().any(|found| found == path)
  {
    paths.push(String::from(path));
  }
}

// The folder a dropped run's chapter copies sit in while saga stats reads that run, so a chapter changed or deleted since
// the drop never changes its score.
static KEPT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

pub(crate) fn read_kept_saga(path: &str, includes: PathBuf) -> anyhow::Result<Saga> {
  let set = |root: Option<PathBuf>| KEPT.lock().map(|mut kept| *kept = root);
  let _ = set(Some(includes));
  let read = read_saga(path);
  let _ = set(None);
  read
}

// The saga files read since the last call, the started one first and then each include in splice order; upkeep reads
// other sagas before a command runs, so a caller takes once before its own read and keeps what the second take returns.
pub(crate) fn tried_inputs() -> Vec<String> {
  TRIED.lock().map(|mut paths| std::mem::take(&mut *paths)).unwrap_or_default()
}

pub(crate) fn read_saga(path: &str) -> anyhow::Result<Saga> {
  tried(path);
  let text = fs::read_to_string(path).with_context(|| format!("cannot read {}", path))?;
  saga_from(path, &text)
}

// Reads a saga from text, so a reorganizing command can check its edit before writing it.
pub(crate) fn saga_from(path: &str, text: &str) -> anyhow::Result<Saga> {
  let (name, spliced) = splice(path, text, Vec::new())?;
  let kinds = crate::features::kinds()?;
  let agents = crate::features::agents()?;
  let mut chapter = Vec::new();
  let mut entries = Vec::new();
  for (index, (id, group, kind, milestone, written, chapters)) in spliced.into_iter().enumerate() {
    let id = match id {
      Some(written) if written.starts_with('@') => return Err(anyhow::anyhow!("the id {} in {} starts with @, which saga keeps for positions", written, path)),
      Some(written) => written,
      None => format!("@{}", index + 1),
    };
    if entries.iter().any(|entry: &Entry| entry.id == id) {
      return Err(anyhow::anyhow!("the id {} appears twice in {}", id, path));
    }
    for need in written.iter().flatten() {
      let earlier = !need.starts_with('@') && entries.iter().any(|entry: &Entry| &entry.id == need);
      if !earlier {
        return Err(anyhow::anyhow!("entry {} in {} needs {}, which is no earlier entry's id", id, path, need));
      }
    }
    let kind = match kind {
      None => None,
      Some(_) if group.is_none() => return Err(anyhow::anyhow!("entry {} in {} has a kind but no label", id, path)),
      Some(kind) => match kinds.get(&kind) {
        Some(color) => Some((kind, color.clone())),
        None => return Err(anyhow::anyhow!("entry {} in {} has kind {}, which saga.kinds in tools.config.json does not name", id, path, kind)),
      },
    };
    let needs = match &written {
      Some(listed) => listed.clone(),
      None => entries.last().map(|before: &Entry| vec![before.id.clone()]).unwrap_or_default(),
    };
    entries.push(Entry {
      id,
      first: chapter.len(),
      count: chapters.len(),
      group,
      kind,
      milestone,
      needs,
      written: written.is_some(),
    });
    chapter.extend(chapters);
  }
  for (index, step) in chapter.iter().enumerate() {
    let fixes = step.steps.iter();
    for named in std::iter::once(step).chain(fixes) {
      let Some(agent) = &named.agent else { continue };
      match agents.get(agent) {
        None => return Err(anyhow::anyhow!("step {} of {} names agent {}, which saga.agents in tools.config.json does not name", index + 1, path, agent)),
        Some((true, _)) if matches!(named.check, Check::Build { .. }) => {
          return Err(anyhow::anyhow!("step {} of {} names agent {}, a list, which only an agent_review step takes", index + 1, path, agent));
        }
        Some(_) => {}
      }
      let (gate, other) = match named.check {
        Check::Build { .. } => ("agent_build", "review_dir"),
        _ => ("agent_review", "build_dir"),
      };
      if agents.get(agent).is_some_and(|(_, names)| names.iter().any(|name| name == other)) {
        return Err(anyhow::anyhow!("step {} of {} names agent {}, whose command uses {{{}}}, which an {} step does not give", index + 1, path, agent, other, gate));
      }
    }
  }

  Ok(Saga { name, chapter, entries })
}

// One top-level entry as spliced: its written id, the label of the group it starts, the label of the milestone it starts,
// and its chapters.
pub(crate) type Spliced = (Option<String>, Option<String>, Option<String>, Option<String>, Option<Vec<String>>, Vec<Chapter>);

// Status prints each name, label and goal on one line the window parses, so a control character could forge a row.
fn printable(what: &str, text: &str, path: &str) -> anyhow::Result<()> {
  if text.chars().any(char::is_control) {
    return Err(anyhow::anyhow!("{} in {} holds a control character, which saga refuses since status prints it on one line", what, path));
  }
  Ok(())
}

// Returns a saga file's name and its top-level entries, each included saga spliced in.
// `open` holds the files being spliced right now, so a file meeting itself again is a cycle.
pub(crate) fn splice(path: &str, text: &str, open: Vec<PathBuf>) -> anyhow::Result<(String, Vec<Spliced>)> {
  let file: SagaFile = toml::from_str(text).with_context(|| format!("{} is not a valid saga", path))?;
  if let Some(version) = file.version.filter(|version| *version != SAGA_VERSION) {
    return Err(anyhow::anyhow!("{} declares saga version {}, but this saga reads version {}: update the file first", path, version, SAGA_VERSION));
  }
  if file.chapter.is_empty() {
    return Err(anyhow::anyhow!("{} has no steps", path));
  }
  printable("the saga name", &file.name, path)?;
  for (index, entry) in file.chapter.iter().enumerate() {
    let at = format!("step entry {}", index + 1);
    if let Some(id) = &entry.id {
      let plain = id.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-');
      if !plain {
        return Err(anyhow::anyhow!("the id {:?} of {} in {} must hold only letters, digits, underscores and hyphens", id, at, path));
      }
    }
    for text in [&entry.label, &entry.goal].into_iter().flatten() {
      printable(&at, text, path)?;
    }
  }

  let canonical = fs::canonicalize(path).with_context(|| format!("cannot read {}", path))?;
  if open.contains(&canonical) {
    return Err(anyhow::anyhow!("{} includes itself", path));
  }
  if open.len() >= INCLUDE_DEPTH {
    return Err(anyhow::anyhow!("{} nests includes deeper than {}", path, INCLUDE_DEPTH));
  }
  let mut inside = open.clone();
  inside.push(canonical);

  check_texts(&file.texts, path)?;
  let mut entries = Vec::new();
  let mut milestone: Option<String> = None;
  for (index, entry) in file.chapter.into_iter().enumerate() {
    let number = index + 1;
    if let Some(value) = &entry.milestone {
      let label = milestone_label(&entry, value, number, path)?;
      if !open.is_empty() {
        return Err(anyhow::anyhow!("milestone in {} is allowed only in the started saga file", path));
      }
      if let Some(empty) = milestone.replace(label) {
        return Err(anyhow::anyhow!("milestone {} holds no chapters", empty));
      }
      continue;
    }
    // An included saga is a method whose order is its meaning, so only the started file orders entries by need.
    if !open.is_empty() && entry.needs.is_some() {
      return Err(anyhow::anyhow!("needs in {} is allowed only in the started saga file", path));
    }
    let by_user = matches!(entry.check, Some(WrittenCheck::UserReview {}));
    let check = entry.check.map(|written| match written {
      WrittenCheck::CommandSucceed { run, output, cwd } => Check::Command { run, output, cwd },
      WrittenCheck::FileExists { path, cwd } => Check::Exists { path, cwd },
      WrittenCheck::FileUpdated { path, cwd } => Check::Updated { path, cwd },
      WrittenCheck::FileSections { path, sections, cwd } => Check::Sections { path, sections, cwd },
      WrittenCheck::AgentBuild { run, output, cwd } => Check::Build { run, output, cwd },
      WrittenCheck::AgentReview {} | WrittenCheck::UserReview {} => Check::Verdict {},
    });
    if let Some(Check::Sections { sections, .. }) = &check {
      check_sections(sections, path)?;
    }
    if check.as_ref().and_then(folder_of).is_some_and(|cwd| cwd.trim().is_empty()) {
      return Err(anyhow::anyhow!("cwd in {} must name a folder", path));
    }
    check_texts(&entry.texts, path)?;
    let written = [&entry.texts.next, &entry.texts.next_review, &entry.texts.next_dirty];
    let holds_text = written.iter().any(|text| text.is_some());
    match (entry.saga, entry.goal, check) {
      (Some(included), None, None) => {
        if entry.on_dirty.is_some() || entry.brief.is_some() || entry.agent.is_some() || holds_text {
          return Err(anyhow::anyhow!("step {} of {} includes a saga, so it takes no on_dirty, brief, agent or next text", number, path));
        }
        let chapters = spliced_chapters(&included, inside.clone())?;
        entries.push((entry.id, entry.label, entry.kind, milestone.take(), entry.needs, chapters));
      }
      (None, Some(goal), Some(check)) => {
        let is_agent = matches!(check, Check::Verdict {}) && !by_user;
        let review_text = entry.texts.next_review.is_some() || entry.texts.next_dirty.is_some();
        if is_agent && entry.texts.next.is_some() {
          return Err(anyhow::anyhow!("step {} of {} holds next, which an agent step takes as next_review and next_dirty", number, path));
        }
        if !is_agent && review_text {
          return Err(anyhow::anyhow!("step {} of {} holds a next_review or next_dirty, which only an agent step takes", number, path));
        }
        if let Some(brief) = &entry.brief {
          check_brief(brief, is_agent, path)?;
        }
        let handed = is_agent || matches!(check, Check::Build { .. });
        if entry.agent.is_some() && !handed {
          return Err(anyhow::anyhow!("agent is allowed only on an agent_review or agent_build step, in {}", path));
        }
        let steps = match entry.on_dirty {
          None => Vec::new(),
          Some(_) if !is_agent => return Err(anyhow::anyhow!("step {} of {} holds on_dirty, which only an agent step takes", number, path)),
          Some(gate) => fix_steps(&gate, inside.clone())?,
        };
        let texts = Texts {
          next: entry.texts.next.or(file.texts.next.clone()),
          next_review: entry.texts.next_review.or(file.texts.next_review.clone()),
          next_dirty: entry.texts.next_dirty.or(file.texts.next_dirty.clone()),
        };
        let chapter = Chapter {
          goal,
          check,
          by_user,
          steps,
          texts,
          brief: entry.brief,
          agent: entry.agent,
        };
        entries.push((entry.id, entry.label, entry.kind, milestone.take(), entry.needs, vec![chapter]));
      }
      _ => return Err(anyhow::anyhow!("step {} of {} must hold either saga, or goal and check", number, path)),
    }
  }
  if let Some(empty) = milestone {
    return Err(anyhow::anyhow!("milestone {} holds no chapters", empty));
  }

  Ok((file.name, entries))
}

// The label of a milestone entry, refusing the old flag, an empty label and an entry holding anything else.
fn milestone_label(entry: &ChapterEntry, value: &toml::Value, number: usize, path: &str) -> anyhow::Result<String> {
  let Some(label) = value.as_str() else {
    return Err(anyhow::anyhow!(
      "step {} of {}: milestone is a label now: write milestone = \"<label>\" on its own entry before the chapters it holds",
      number,
      path
    ));
  };
  let texts = [&entry.texts.next, &entry.texts.next_review, &entry.texts.next_dirty];
  let others = [&entry.id, &entry.label, &entry.kind, &entry.goal, &entry.saga, &entry.on_dirty, &entry.brief, &entry.agent];
  let alone = others.iter().all(|other| other.is_none()) && texts.iter().all(|text| text.is_none()) && entry.check.is_none() && entry.needs.is_none();
  if !alone {
    return Err(anyhow::anyhow!("step {} of {}: a milestone entry holds only its label", number, path));
  }
  if label.is_empty() {
    return Err(anyhow::anyhow!("step {} of {}: a milestone needs a label", number, path));
  }
  printable(&format!("step entry {}", number), label, path)?;
  Ok(String::from(label))
}

// Every chapter of an included saga, spliced.
pub(crate) fn spliced_chapters(included: &str, inside: Vec<PathBuf>) -> anyhow::Result<Vec<Chapter>> {
  let included_path = resolve("chapters", included);
  tried(&included_path);
  let kept = KEPT.lock().ok().and_then(|kept| kept.clone());
  let source = kept.map_or_else(|| PathBuf::from(&included_path), |root| root.join(crate::gates::drop::kept_path(&included_path)));
  let included_text = fs::read_to_string(&source).with_context(|| format!("cannot read {}", source.display()))?;
  let (_, included_entries) = splice(&source.to_string_lossy(), &included_text, inside)?;
  Ok(included_entries.into_iter().flat_map(|(_, _, _, _, _, chapters)| chapters).collect())
}

// A gate's fix steps, each a command or file check, so no step waits on a reviewer or the user.
pub(crate) fn fix_steps(gate: &str, inside: Vec<PathBuf>) -> anyhow::Result<Vec<Chapter>> {
  let steps = spliced_chapters(gate, inside)?;
  for step in &steps {
    if matches!(step.check, Check::Verdict {}) {
      return Err(anyhow::anyhow!("the fix `{}` in {} is an agent or user check; a fix is a command or file check", step.goal, resolve("chapters", gate)));
    }
  }
  Ok(steps)
}

// A text holding a newline would break every reader of the one-line `next:`.
pub(crate) fn check_texts(texts: &Texts, path: &str) -> anyhow::Result<()> {
  let written = [&texts.next, &texts.next_review, &texts.next_dirty];
  if written.iter().any(|text| text.as_deref().is_some_and(|line| line.contains('\n'))) {
    return Err(anyhow::anyhow!("{} holds a next text with a newline, which must stay one line", path));
  }
  Ok(())
}

// The placeholders a review brief fills, each with a value saga already holds.
pub(crate) const BRIEF_PLACEHOLDERS: [&str; 4] = ["goal", "project", "saga", "step"];

// A brief goes only on an agent review, holds more than whitespace, and names only placeholders saga fills.
fn check_brief(brief: &str, is_agent: bool, path: &str) -> anyhow::Result<()> {
  if !is_agent {
    return Err(anyhow::anyhow!("brief is allowed only on an agent_review step, in {}", path));
  }
  if brief.trim().is_empty() {
    return Err(anyhow::anyhow!("brief in {} is empty", path));
  }
  for (open, _) in brief.match_indices('{') {
    let Some(length) = brief[open..].find('}') else { continue };
    let name = &brief[open + 1..open + length];
    if !BRIEF_PLACEHOLDERS.contains(&name) {
      return Err(anyhow::anyhow!("brief in {} uses {{{}}}, which is not goal, project, saga or step", path, name));
    }
  }
  Ok(())
}

// A sections gate needs at least one heading, each one nonblank line, since a heading is matched as a whole line.
fn check_sections(sections: &[String], path: &str) -> anyhow::Result<()> {
  if sections.is_empty() {
    return Err(anyhow::anyhow!("sections in {} must list at least one heading", path));
  }
  if let Some(place) = sections.iter().position(|section| section.trim().is_empty() || section.contains(['\n', '\r'])) {
    return Err(anyhow::anyhow!("section {} in {} must be one nonblank line", place + 1, path));
  }
  Ok(())
}

// The folder a command or file check runs in, when it names one.
pub(crate) fn folder_of(check: &Check) -> Option<&String> {
  match check {
    Check::Command { cwd, .. } | Check::Build { cwd, .. } | Check::Exists { cwd, .. } | Check::Updated { cwd, .. } | Check::Sections { cwd, .. } => cwd.as_ref(),
    Check::Verdict {} => None,
  }
}

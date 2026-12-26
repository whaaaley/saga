use crate::features;
use crate::format::saga::{Chapter, ChapterEntry, Check, Entry, INCLUDE_DEPTH, Saga, SagaFile, Texts, When, WrittenCheck};
use crate::format::version::SAGA_VERSION;
use anyhow::Context;
use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn resolve(folder: &str, name: &str) -> String {
  if is_path(name) { String::from(name) } else { format!("{}/{}.toml", folder, name) }
}

pub(crate) enum Unfound {
  BothSagas,
  BothChapters,
  Nowhere,
}

impl Unfound {
  pub(crate) fn reason(&self) -> &'static str {
    match self {
      Unfound::BothSagas => "in both sagas/ and .saga/sagas/",
      Unfound::BothChapters => "in both chapters/ and .saga/chapters/",
      Unfound::Nowhere => "found nowhere",
    }
  }

  fn refusal(&self, name: &str, nowhere: String) -> anyhow::Error {
    match self {
      Unfound::BothSagas | Unfound::BothChapters => anyhow::anyhow!("{} is {}: rename one", name, self.reason()),
      Unfound::Nowhere => anyhow::Error::msg(nowhere),
    }
  }
}

fn placed(tracked: String, hidden: String, both: Unfound) -> Result<String, Unfound> {
  match (Path::new(&tracked).exists(), Path::new(&hidden).exists()) {
    (true, true) => Err(both),
    (true, false) => Ok(tracked),
    (false, true) => Ok(hidden),
    (false, false) => crate::config::global_dir()
      .map(|folder| folder.join(&tracked))
      .filter(|path| path.is_file())
      .map(|path| path.display().to_string())
      .ok_or(Unfound::Nowhere),
  }
}

fn is_path(name: &str) -> bool {
  name.contains('/') || name.ends_with(".toml")
}

fn saga_place(argument: &str) -> Result<String, Unfound> {
  if is_path(argument) {
    return Ok(String::from(argument));
  }
  let one_off = resolve(".saga/sagas", argument);
  placed(resolve("sagas", argument), one_off, Unfound::BothSagas)
}

pub(crate) fn resolve_saga(argument: &str) -> anyhow::Result<String> {
  saga_place(argument).map_err(|unfound| {
    let looked: Vec<String> = crate::config::search_folders().iter().map(|folder| folder.join("sagas").display().to_string()).collect();
    unfound.refusal(argument, format!("no saga {}: looked in {}", argument, looked.join(", ")))
  })
}

pub(crate) fn chapter_place(name: &str) -> Result<String, Unfound> {
  if is_path(name) {
    return Ok(String::from(name));
  }
  match placed(resolve("chapters", name), resolve(".saga/chapters", name), Unfound::BothChapters) {
    Err(Unfound::Nowhere) => saga_place(name),
    found => found,
  }
}

fn include_folders() -> Vec<String> {
  let global = crate::config::global_dir();
  let folders = ["chapters", "sagas"].into_iter().flat_map(|folder| {
    let shared = global.as_ref().map(|found| found.join(folder).display().to_string());
    [String::from(folder), format!(".saga/{}", folder)].into_iter().chain(shared)
  });
  folders.collect()
}

pub(crate) fn resolve_chapter(name: &str) -> anyhow::Result<String> {
  chapter_place(name).map_err(|unfound| unfound.refusal(name, format!("no chapter or saga {}: looked in {}", name, include_folders().join(", "))))
}

pub(crate) fn stem(path: &str) -> String {
  Path::new(path).file_stem().map_or_else(|| String::from(path), |found| found.to_string_lossy().into_owned())
}

static TRIED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn tried(path: &str) {
  if let Ok(mut paths) = TRIED.lock()
    && !paths.iter().any(|found| found == path)
  {
    paths.push(String::from(path));
  }
}

pub(crate) fn tried_inputs() -> Vec<String> {
  TRIED.lock().map(|mut paths| std::mem::take(&mut *paths)).unwrap_or_default()
}

pub(crate) fn read_saga(path: &str) -> anyhow::Result<Saga> {
  tried(path);
  let text = fs::read_to_string(path).with_context(|| format!("cannot read {}", path))?;
  saga_from(path, &text)
}

pub(crate) fn saga_from(path: &str, text: &str) -> anyhow::Result<Saga> {
  let (name, spliced) = splice(path, text, Vec::new())?;
  let kinds = crate::features::kinds()?;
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
    let kind = kind.map(|kind| {
      let color = kinds.get(&kind).cloned().unwrap_or_else(|| String::from("muted"));
      (kind, color)
    });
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
  Ok(Saga { name, chapter, entries })
}

pub(crate) type Spliced = (Option<String>, Option<String>, Option<String>, Option<String>, Option<Vec<String>>, Vec<Chapter>);

fn printable(what: &str, text: &str, path: &str) -> anyhow::Result<()> {
  if text.chars().any(char::is_control) {
    return Err(anyhow::anyhow!("{} in {} holds a control character, which saga refuses since status prints it on one line", what, path));
  }
  Ok(())
}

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
    if let Some(label) = &entry.label {
      printable(&at, label, path)?;
    }
    if let Some(prompt) = &entry.prompt {
      check_prompt(prompt, &at, path)?;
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
    check_kind(&entry, entries.len() + 1, path)?;
    if !open.is_empty() && entry.needs.is_some() {
      return Err(anyhow::anyhow!("needs in {} is allowed only in the started saga file", path));
    }
    let (by_user, user_only) = match entry.check {
      Some(WrittenCheck::UserReview { user_only }) => (true, user_only.unwrap_or(false)),
      _ => (false, false),
    };
    let check = entry.check.map(|written| match written {
      WrittenCheck::CommandSucceed { run, output, cwd } => Check::Command { run, output, cwd },
      WrittenCheck::FileExists { path, cwd } => Check::Exists { path, cwd },
      WrittenCheck::FileUpdated { path, cwd } => Check::Updated { path, cwd },
      WrittenCheck::FileSections { path, sections, cwd } => Check::Sections { path, sections, cwd },
      WrittenCheck::AgentBuild { run, output, cwd } => Check::Build { run, output, cwd },
      WrittenCheck::AgentReview {} | WrittenCheck::UserReview { .. } => Check::Verdict {},
    });
    if let Some(Check::Sections { sections, .. }) = &check {
      check_sections(sections, path)?;
    }
    if check.as_ref().and_then(folder_of).is_some_and(|cwd| cwd.trim().is_empty()) {
      return Err(anyhow::anyhow!("cwd in {} must name a folder", path));
    }
    check_when(entry.when.as_deref(), check.as_ref(), by_user, number, path)?;
    check_texts(&entry.texts, path)?;
    let written = [&entry.texts.next, &entry.texts.next_dirty];
    let holds_text = written.iter().any(|text| text.is_some());
    match (entry.saga, entry.prompt, check) {
      (Some(included), prompt, None) => {
        if entry.on_dirty.is_some() || holds_text {
          return Err(anyhow::anyhow!("step {} of {} includes a saga, so it takes no on_dirty or next text", number, path));
        }
        let mut chapters = spliced_chapters(&included, inside.clone())?;
        if let Some(prompt) = &prompt {
          chapters.iter_mut().for_each(|chapter| open_with(chapter, prompt.trim()));
        }
        ask_first(&mut chapters, entry.when);
        entries.push((entry.id, entry.label, entry.kind, milestone.take(), entry.needs, chapters));
      }
      (None, Some(prompt), Some(check)) => {
        let is_agent = matches!(check, Check::Verdict {}) && !by_user;
        let review_text = entry.texts.next_dirty.is_some();
        if is_agent && entry.texts.next.is_some() {
          return Err(anyhow::anyhow!("step {} of {} holds next, which an agent step takes as next_dirty", number, path));
        }
        if !is_agent && review_text {
          return Err(anyhow::anyhow!("step {} of {} holds next_dirty, which only an agent step takes", number, path));
        }
        let steps = match entry.on_dirty {
          None => Vec::new(),
          Some(_) if !is_agent => return Err(anyhow::anyhow!("step {} of {} holds on_dirty, which only an agent step takes", number, path)),
          Some(gate) => fix_steps(&gate, inside.clone())?,
        };
        let texts = Texts {
          next: entry.texts.next.or(file.texts.next.clone()),
          next_dirty: entry.texts.next_dirty.or(file.texts.next_dirty.clone()),
        };
        let chapter = Chapter {
          title: titled(entry.label.as_deref().filter(|_| !open.is_empty()), &prompt),
          prompt: String::from(prompt.trim()),
          check,
          by_user,
          user_only,
          stand_in: by_user && !user_only && features::approves_for_user(),
          steps,
          texts,
          whens: Vec::new(),
        };
        let mut chapters = vec![chapter];
        ask_first(&mut chapters, entry.when);
        entries.push((entry.id, entry.label, entry.kind, milestone.take(), entry.needs, chapters));
      }
      _ => return Err(anyhow::anyhow!("step {} of {} must hold either saga, or prompt and check", number, path)),
    }
  }
  if let Some(empty) = milestone {
    return Err(anyhow::anyhow!("milestone {} holds no chapters", empty));
  }

  Ok((file.name, entries))
}

fn check_kind(entry: &ChapterEntry, place: usize, path: &str) -> anyhow::Result<()> {
  let Some(kind) = &entry.kind else { return Ok(()) };
  let named = || entry.id.as_deref().map_or_else(|| Cow::Owned(format!("@{}", place)), Cow::Borrowed);
  if entry.label.is_none() {
    return Err(anyhow::anyhow!("entry {} in {} has a kind but no label", named(), path));
  }
  if !features::names_a_kind(kind) {
    return Err(anyhow::anyhow!("entry {} in {} has kind {:?}, which is not lowercase letters and dashes", named(), path, kind));
  }
  Ok(())
}

fn milestone_label(entry: &ChapterEntry, value: &toml::Value, number: usize, path: &str) -> anyhow::Result<String> {
  let Some(label) = value.as_str() else {
    return Err(anyhow::anyhow!(
      "step {} of {}: milestone is a label now: write milestone = \"<label>\" on its own entry before the chapters it holds",
      number,
      path
    ));
  };
  let texts = [&entry.texts.next, &entry.texts.next_dirty];
  let others = [&entry.id, &entry.label, &entry.kind, &entry.prompt, &entry.saga, &entry.on_dirty, &entry.when];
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

pub(crate) fn spliced_chapters(included: &str, inside: Vec<PathBuf>) -> anyhow::Result<Vec<Chapter>> {
  Ok(read_chapters(included, inside)?.1)
}

fn read_chapters(included: &str, inside: Vec<PathBuf>) -> anyhow::Result<(PathBuf, Vec<Chapter>)> {
  let resolved = resolve_chapter(included);
  match &resolved {
    Ok(path) => tried(path),
    Err(_) => include_folders().iter().for_each(|folder| tried(&resolve(folder, included))),
  }
  let source = PathBuf::from(resolved?);
  let included_text = fs::read_to_string(&source).with_context(|| format!("cannot read {}", source.display()))?;
  let (_, included_entries) = splice(&source.to_string_lossy(), &included_text, inside)?;
  Ok((source, included_entries.into_iter().flat_map(|(_, _, _, _, _, chapters)| chapters).collect()))
}

pub(crate) fn fix_steps(gate: &str, inside: Vec<PathBuf>) -> anyhow::Result<Vec<Chapter>> {
  let (source, steps) = read_chapters(gate, inside)?;
  for step in &steps {
    if matches!(step.check, Check::Verdict {}) {
      return Err(anyhow::anyhow!("the fix `{}` in {} is an agent or user check; a fix is a command or file check", step.title, source.display()));
    }
    if !step.whens.is_empty() {
      return Err(anyhow::anyhow!("the fix `{}` in {} holds when, which a fix does not take", step.title, source.display()));
    }
  }
  Ok(steps)
}

fn check_when(when: Option<&str>, check: Option<&Check>, by_user: bool, number: usize, path: &str) -> anyhow::Result<()> {
  let Some(when) = when else { return Ok(()) };
  if matches!(check, Some(Check::Verdict {})) {
    let gate = if by_user { "a user_review" } else { "an agent_review" };
    return Err(anyhow::anyhow!("step {} of {}: when is not allowed on {} step: put it on the chapter", number, path, gate));
  }
  if when.trim().is_empty() {
    return Err(anyhow::anyhow!("step {} of {}: when must name a command", number, path));
  }
  Ok(())
}

fn ask_first(chapters: &mut [Chapter], when: Option<String>) {
  let steps = chapters.len();
  if let (Some(first), Some(run)) = (chapters.first_mut(), when) {
    first.whens.insert(0, When { run, steps });
  }
}

pub(crate) fn check_texts(texts: &Texts, path: &str) -> anyhow::Result<()> {
  let written = [&texts.next, &texts.next_dirty];
  if written.iter().any(|text| text.as_deref().is_some_and(|line| line.contains('\n'))) {
    return Err(anyhow::anyhow!("{} holds a next text with a newline, which must stay one line", path));
  }
  Ok(())
}

fn titled(label: Option<&str>, prompt: &str) -> String {
  String::from(label.unwrap_or_else(|| prompt.trim().lines().next().unwrap_or_default().trim_end()))
}

fn open_with(chapter: &mut Chapter, prompt: &str) {
  chapter.prompt = format!("{}\n{}", prompt, chapter.prompt);
  chapter.steps.iter_mut().for_each(|fix| open_with(fix, prompt));
}

fn check_prompt(prompt: &str, at: &str, path: &str) -> anyhow::Result<()> {
  if prompt.trim().is_empty() {
    return Err(anyhow::anyhow!("the prompt of {} in {} is empty", at, path));
  }
  if prompt.chars().any(|letter| letter.is_control() && letter != '\n' && letter != '\t') {
    return Err(anyhow::anyhow!("the prompt of {} in {} holds a control character other than a line break or a tab", at, path));
  }
  Ok(())
}

fn check_sections(sections: &[String], path: &str) -> anyhow::Result<()> {
  if sections.is_empty() {
    return Err(anyhow::anyhow!("sections in {} must list at least one heading", path));
  }
  if let Some(place) = sections.iter().position(|section| section.trim().is_empty() || section.contains(['\n', '\r'])) {
    return Err(anyhow::anyhow!("section {} in {} must be one nonblank line", place + 1, path));
  }
  Ok(())
}

pub(crate) fn folder_of(check: &Check) -> Option<&String> {
  match check {
    Check::Command { cwd, .. } | Check::Build { cwd, .. } | Check::Exists { cwd, .. } | Check::Updated { cwd, .. } | Check::Sections { cwd, .. } => cwd.as_ref(),
    Check::Verdict {} => None,
  }
}

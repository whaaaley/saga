use crate::components::agent_output;
use crate::components::agent_output::{AgentRun, Command, Item, Round, Tone, Verdict};
use crate::components::diff;
use crate::components::diff::{Piece, Row};
use crate::components::diff_block;
use crate::components::fade;
use crate::components::fade::Fill;
use crate::components::finding;
use crate::components::highlight;
use crate::components::log_pane::LogPane;
use crate::components::long_text::{self, TextAt};
use crate::components::scroll_fade::scroll_fade;
use crate::components::section_heading;
use crate::components::shine;
use crate::list_rows;
use crate::parse;
use crate::style::{AMBER, BAND, BLUE, EDGE, FOOT_HEIGHT, GREEN, HEADING_GAP, LINE, LINE_RATIO, MONO_FAMILY, MUTED, PANEL, RED, TEXT, TOP_BAR_HEIGHT};
use gpui::{AnyElement, FontFeatures, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px, relative, rgb};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

const ROUND_FOOT: f32 = 8.;

pub(crate) const MONO_SIZE: f32 = 12.;
const SMALL_SIZE: f32 = 11.;
const MONO_ADVANCE: f32 = 0.6;

pub struct SidebarInput<'a> {
  pub run: Option<&'a AgentRun>,
  pub failure: Option<&'a str>,
  pub width: f32,
  pub time: Option<String>,
  pub none_kept: Option<String>,
  pub latest: Option<AnyElement>,
  pub fade: f32,
  pub opened: bool,
  pub open: long_text::Open,
}

fn top_bar(run: Option<&AgentRun>, time: Option<String>) -> AnyElement {
  let label = div().flex_1().text_size(px(SMALL_SIZE)).line_height(px(SMALL_SIZE * LINE_RATIO)).text_color(rgb(MUTED)).child("RUN LOG");
  let mut bar = div().flex_none().flex().items_center().h(px(TOP_BAR_HEIGHT)).px(px(EDGE)).pt(px(1.)).border_b_1().border_color(rgb(LINE)).child(label);
  if let (Some(run), Some(time)) = (run, time) {
    let dot = div().flex_none().size(px(8.)).rounded_full().bg(rgb(if run.running { BLUE } else { GREEN }));
    bar = bar.child(div().flex().items_center().text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child(dot).child(div().pl_2().child(time)));
  }
  bar.into_any_element()
}

fn tone_color(line: &str, quiet: u32) -> u32 {
  match agent_output::tone(line) {
    Tone::Action => TEXT,
    Tone::Prose => quiet,
  }
}

fn printed_line(line: String, quiet: u32) -> AnyElement {
  colored_line(tone_color(&line, quiet), line)
}

fn colored_line(color: u32, line: String) -> AnyElement {
  if line.is_empty() {
    return div().h(px(MONO_SIZE * LINE_RATIO / 2.)).into_any_element();
  }
  div().whitespace_normal().text_color(rgb(color)).child(line).into_any_element()
}

fn is_check(round: &Round) -> bool {
  round.agent.as_deref().is_some_and(|agent| agent.split(' ').next() == Some("check"))
}

fn round_title(round: &Round) -> String {
  if is_check(round) {
    return String::from("CHECK");
  }
  format!("ROUND {}", round.number)
}

fn round_row(round: &Round, spaced: bool, past: bool) -> AnyElement {
  let began = (round.started > 0).then_some(round.started);
  let step = agent_output::heading_step(round).map(section_heading::Aside::Names);
  let row = section_heading::section_heading(&round_title(round), step, None, began, rgb(heading_color(past)), rgb(MUTED));
  let above = if spaced { HEADING_GAP } else { EDGE };
  row.pt(px(above)).px(px(EDGE)).pb(px(ROUND_FOOT)).into_any_element()
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Entry {
  Round(Round, bool, bool),
  Commands(Vec<Command>),
  Diff(Vec<Row>),
  Text { line: String, top: bool, bottom: bool, past: bool },
  Result(Round),
}

#[derive(Default)]
struct Log {
  entries: Vec<Entry>,
  after_round: bool,
}

impl Log {
  fn push(&mut self, entry: Entry) {
    self.entries.push(entry);
    self.after_round = false;
  }

  fn round(&mut self, round: &Round) {
    let head = Round {
      items: Vec::new(),
      result: Vec::new(),
      verdict: None,
      ended: None,
      tokens: None,
      model: None,
      ..round.clone()
    };
    let spaced = self.entries.iter().any(|entry| matches!(entry, Entry::Round(..)));
    self.push(Entry::Round(head, spaced, false));
    self.after_round = true;
  }

  fn text(&mut self, lines: Vec<String>, under_round: bool) {
    let top = !(under_round && self.after_round);
    let last = lines.len().saturating_sub(1);
    for (index, line) in lines.into_iter().enumerate() {
      self.push(Entry::Text {
        line,
        top: index == 0 && top,
        bottom: index == last,
        past: false,
      });
    }
  }
}

fn commands_band(commands: &[Command]) -> AnyElement {
  let rows = commands.iter().map(|command| {
    let lines = div().flex_1().min_w(px(0.)).flex().flex_col();
    let fill = || Fill { background: rgb(BAND), hovered: None };
    let shown = command.lines.iter().enumerate().map(|(at, line)| {
      let text = match at {
        0 => fade::trailing(highlight::styled(line.clone(), &command.spans), fill()),
        _ => fade::trailing(line.clone(), fill()),
      };
      let exit = command.exit.filter(|_| at == 0).map(|code| div().flex_none().pl_2().text_color(rgb(RED)).child(format!("exit {}", code)));
      div().flex().child(text.flex_1().debug_selector(move || format!("command-line-{}", at))).children(exit)
    });
    let lines = lines.children(shown);
    div().flex().items_start().py_1().child(div().flex_none().pr_2().text_color(rgb(MUTED)).child("$")).child(lines)
  });
  div().px(px(EDGE)).py_1().bg(rgb(BAND)).text_color(rgb(TEXT)).flex().flex_col().children(rows).into_any_element()
}

fn outcome_color(outcome: &str) -> u32 {
  match outcome {
    "approved" | "check passed" => GREEN,
    "rejected" | "escalated" | "check timed out" => RED,
    "no verdict" | "sent back" => AMBER,
    _ => MUTED,
  }
}

fn result(round: &Round, said: Vec<String>) -> AnyElement {
  let (at, outcome) = round.ended.clone().unwrap_or_default();
  let named = div().text_color(rgb(TEXT)).child(agent_output::result_label(round));
  let slash = div().text_color(rgb(MUTED)).child("/");
  let shown = div().text_color(rgb(outcome_color(&outcome))).child(String::from(agent_output::outcome_word(&outcome)));
  let verdict = div()
    .debug_selector(|| String::from("result-verdict"))
    .flex_none()
    .flex()
    .font_weight(FontWeight::SEMIBOLD)
    .child(named)
    .child(slash.px_2())
    .child(shown);
  let tokens = round.tokens.map(|(new, cached)| format!("{} +{} cached", parse::compact(new), parse::compact(cached)));
  let tokens = tokens.map(|tokens| fade::trailing(tokens, Fill { background: rgb(LINE), hovered: None }).debug_selector(|| String::from("result-tokens")));
  let took = div()
    .debug_selector(|| String::from("result-took"))
    .flex_none()
    .pl(px(RESULT_GAP))
    .child(agent_output::elapsed(at.saturating_sub(round.started) / 1000));
  let facts = div().flex_1().min_w(px(0.)).pl(px(RESULT_GAP)).flex().justify_end().text_color(rgb(MUTED)).children(tokens).child(took);
  let bar = div().flex().items_center().h(px(RESULT_HEIGHT)).pt(px(1.)).px(px(EDGE)).bg(rgb(LINE));
  let bar = bar.text_size(px(MONO_SIZE)).line_height(px(MONO_SIZE * LINE_RATIO));
  let bar = bar.child(verdict).child(facts);
  let said: Vec<String> = agent_output::reviewed_by(round).into_iter().chain(said).collect();
  let lines = (!said.is_empty()).then(|| {
    div().flex().flex_col().px(px(EDGE)).py_2().children(said.into_iter().map(|line| match finding::split(&line) {
      (_, Some(_)) if line.starts_with("skipped: ") => finding::finding(&line).whitespace_normal().text_color(rgb(MUTED)).into_any_element(),
      _ => printed_line(line, MUTED),
    }))
  });
  div().bg(rgb(BAND)).child(bar).children(lines).children(round.verdict.as_ref().and_then(verdict_view)).into_any_element()
}

fn verdict_view(verdict: &Verdict) -> Option<AnyElement> {
  let shown = match verdict {
    Verdict::Approve => return None,
    Verdict::Escalate(reason) => div().text_color(rgb(MUTED)).whitespace_normal().child(reason.clone()),
    Verdict::Reject(findings) => div().flex().flex_col().gap_2().children(findings.iter().enumerate().map(|(index, finding)| {
      let number = div().flex_none().pr_2().text_color(rgb(RED)).child(format!("{}.", index + 1));
      let place = div().text_color(rgb(TEXT)).child(finding.place.clone());
      let text = div().whitespace_normal().text_color(rgb(MUTED)).child(finding.text.clone());
      div()
        .flex()
        .items_start()
        .child(number)
        .child(div().flex_1().min_w(px(0.)).flex().flex_col().child(place).child(text).children(finding.marks.as_ref().map(finding::marks_line)))
    })),
  };
  Some(div().px(px(EDGE)).py_2().bg(rgb(BAND)).child(shown).into_any_element())
}

fn agent_text(text: Vec<String>, into: &mut Log, project: &Path) {
  for piece in diff::split(&text, project) {
    match piece {
      Piece::Diff(rows) => into.push(Entry::Diff(rows)),
      Piece::Prose(prose) => {
        let first = prose.iter().position(|line| !line.is_empty()).unwrap_or(prose.len());
        let last = prose.iter().rposition(|line| !line.is_empty()).map_or(first, |found| found + 1);
        into.text(prose[first..last].to_vec(), true);
      }
    }
  }
}

fn round_view(round: Round, into: &mut Log, project: &Path) {
  if !round.joined {
    into.round(&round);
  }
  let mut text: Vec<String> = Vec::new();
  for item in &round.items {
    match item {
      Item::Agent(line) => text.push(line.clone()),
      Item::Commands(commands) if is_check(&round) => {
        agent_text(std::mem::take(&mut text), into, project);
        for command in commands {
          let (run, printed) = command.lines.split_at(command.lines.len().min(1));
          let shown = Command {
            lines: run.to_vec(),
            exit: command.exit,
            spans: command.spans.clone(),
          };
          into.push(Entry::Commands(vec![shown]));
          into.text(printed.to_vec(), false);
        }
      }
      Item::Commands(commands) => {
        agent_text(std::mem::take(&mut text), into, project);
        into.push(Entry::Commands(commands.clone()));
      }
    }
  }
  agent_text(text, into, project);
  if round.ended.is_some() {
    into.push(Entry::Result(round));
  }
}

pub(crate) fn entries(lines: &[String], project: &Path) -> Vec<Entry> {
  let mut log = Log::default();
  for round in agent_output::rounds(lines) {
    round_view(round, &mut log, project);
  }
  log.entries
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Prepared {
  pub(crate) run: Arc<AgentRun>,
  pub(crate) entries: Arc<Part>,
  model: Option<String>,
}

const FREED_IN_PLACE: usize = 1_000;

#[derive(Debug, PartialEq)]
pub(crate) struct Part {
  pub(crate) entries: Vec<Entry>,
  marks: Vec<u64>,
}

fn mark(entry: &Entry) -> u64 {
  let mut hasher = DefaultHasher::new();
  match entry {
    Entry::Text { line, top, bottom, past } => (line, top, bottom, past).hash(&mut hasher),
    entry => format!("{:?}", entry).hash(&mut hasher),
  }
  hasher.finish()
}

impl Part {
  fn new(entries: Vec<Entry>) -> Part {
    Part {
      marks: entries.iter().map(mark).collect(),
      entries,
    }
  }
}

impl Drop for Part {
  fn drop(&mut self) {
    let entries = std::mem::take(&mut self.entries);
    if entries.len() > FREED_IN_PLACE {
      std::thread::spawn(move || drop(entries));
    }
  }
}

impl Prepared {
  fn new(run: AgentRun, entries: Vec<Entry>) -> Prepared {
    let model = agent_output::reviewer_model(&run.lines);
    let run = AgentRun { lines: Vec::new(), ..run };
    Prepared {
      model,
      run: Arc::new(run),
      entries: Arc::new(Part::new(entries)),
    }
  }
}

pub(crate) fn prepare(printed: &str, past: bool, project: &Path) -> Option<Prepared> {
  let run = agent_output::parse(printed)?;
  let entries = if past { run_entries(&run, project) } else { self::entries(&run.lines, project) };
  Some(Prepared::new(run, entries))
}

pub(crate) fn heading_color(past: bool) -> u32 {
  if past { MUTED } else { TEXT }
}

pub(crate) fn prose_color(line: &str, past: bool) -> u32 {
  if past { MUTED } else { tone_color(line, MUTED) }
}

fn run_entries(run: &AgentRun, project: &Path) -> Vec<Entry> {
  let mut log = Log::default();
  for mut round in agent_output::rounds(&run.lines) {
    round.step = Some(run.step);
    round_view(round, &mut log, project);
  }
  log
    .entries
    .into_iter()
    .map(|entry| match entry {
      Entry::Text { line, top, bottom, .. } => Entry::Text { line, top, bottom, past: true },
      Entry::Round(round, spaced, _) => Entry::Round(round, spaced, true),
      entry => entry,
    })
    .collect()
}

fn following(entry: &Entry) -> Option<Entry> {
  match entry {
    Entry::Round(round, false, past) => Some(Entry::Round(round.clone(), true, *past)),
    _ => None,
  }
}

#[derive(Clone, Default)]
pub(crate) struct Stack {
  parts: Vec<Arc<Part>>,
  model: Option<String>,
}

impl Stack {
  fn new(past: &[&Prepared], live: Option<&Prepared>) -> Stack {
    let runs = || past.iter().copied().chain(live);
    let parts = runs().map(|run| run.entries.clone()).filter(|part| !part.entries.is_empty());
    Stack {
      parts: parts.collect(),
      model: runs().rev().find_map(|run| run.model.clone()),
    }
  }

  fn len(&self) -> usize {
    self.parts.iter().map(|part| part.entries.len()).sum()
  }

  fn same(&self, other: &Stack) -> bool {
    self.parts.len() == other.parts.len() && self.parts.iter().zip(&other.parts).all(|(was, now)| Arc::ptr_eq(was, now))
  }

  fn placed(&self, index: usize) -> Option<(usize, &Entry)> {
    let mut at = index;
    for (place, part) in self.parts.iter().enumerate() {
      if let Some(entry) = part.entries.get(at) {
        return Some((place, entry));
      }
      at -= part.entries.len();
    }
    None
  }

  fn get(&self, index: usize) -> Option<&Entry> {
    self.placed(index).map(|(_, entry)| entry)
  }

  fn draw(&self, index: usize, draw: impl Fn(usize, &Entry) -> AnyElement) -> AnyElement {
    let Some((place, entry)) = self.placed(index) else {
      return div().into_any_element();
    };
    let followed = if place > 0 { following(entry) } else { None };
    draw(index, followed.as_ref().unwrap_or(entry))
  }

  fn changed(&self, now: &Stack) -> (Range<usize>, usize) {
    let shared = |(was, now): &(&Arc<Part>, &Arc<Part>)| Arc::ptr_eq(was, now);
    let head = self.parts.iter().zip(&now.parts).take_while(shared).count();
    let shorter = self.parts.len().min(now.parts.len()) - head;
    let tail = self.parts.iter().rev().zip(now.parts.iter().rev()).take(shorter).take_while(shared).count();
    let above: usize = self.parts[..head].iter().map(|part| part.entries.len()).sum();
    let (old, new) = (&self.parts[head..self.parts.len() - tail], &now.parts[head..now.parts.len() - tail]);
    let (range, count) = match (old, new) {
      ([old], [new]) => list_rows::changed_range(&old.marks, &new.marks),
      _ => (0..old.iter().map(|part| part.entries.len()).sum(), new.iter().map(|part| part.entries.len()).sum()),
    };
    (above + range.start..above + range.end, count)
  }

  fn starts(&self) -> Vec<usize> {
    let lengths = self.parts.iter().map(|part| part.entries.len());
    lengths.scan(0, |start, len| Some(std::mem::replace(start, *start + len))).collect()
  }

  fn place_in(&self, index: usize, now: &Stack) -> usize {
    let (was, is) = (self.starts(), now.starts());
    let Some(place) = was.iter().rposition(|start| *start <= index) else { return 0 };
    let offset = index - was[place];
    let found = now.parts.iter().position(|part| Arc::ptr_eq(part, &self.parts[place]));
    let last = (place + 1 == self.parts.len()).then(|| now.parts.len().checked_sub(1)).flatten();
    found.or(last).map_or(0, |at| is[at] + offset)
  }

  #[cfg(test)]
  fn entries(&self) -> Vec<Entry> {
    let placed = self.parts.iter().enumerate();
    placed
      .flat_map(|(place, part)| part.entries.iter().map(move |entry| following(entry).filter(|_| place > 0).unwrap_or_else(|| entry.clone())))
      .collect()
  }
}

#[cfg(test)]
pub(crate) fn past_entries(past: &[AgentRun], project: &Path) -> Vec<Entry> {
  let prepared: Vec<Prepared> = past.iter().map(|run| Prepared::new(run.clone(), run_entries(run, project))).collect();
  Stack::new(&prepared.iter().collect::<Vec<_>>(), None).entries()
}

pub(crate) fn draw_at(entry: &Entry, index: usize, scroll: &gpui::ScrollHandle) -> AnyElement {
  let drawn = match entry {
    Entry::Round(round, spaced, past) => round_row(round, *spaced, *past),
    Entry::Commands(commands) => commands_band(commands),
    Entry::Diff(rows) => diff_block::diff_block(rows, EDGE, MONO_SIZE * MONO_ADVANCE, &format!("diff-{index}"), scroll),
    Entry::Result(round) => result(round, round.result.clone()),
    Entry::Text { line, top, bottom, past } => {
      let shown = div().px(px(EDGE)).child(colored_line(prose_color(line, *past), line.clone()));
      let padded = if *top { div().pt_2() } else { div() };
      let padded = if *bottom { padded.pb_2() } else { padded };
      padded.child(shown).into_any_element()
    }
  };
  let text = div().font_family(MONO_FAMILY).font_features(FontFeatures::disable_ligatures()).text_size(px(MONO_SIZE));
  text.line_height(px(MONO_SIZE * LINE_RATIO)).text_color(rgb(TEXT)).child(drawn).into_any_element()
}

const RESULT_HEIGHT: f32 = 32.;
const RESULT_GAP: f32 = 16.;

const ENTRY_ESTIMATE: f32 = MONO_SIZE * LINE_RATIO;

pub(crate) fn kept_diff_scrolls<'a, 'b>(old: impl Fn(usize) -> Option<&'a Entry>, new: impl Fn(usize) -> Option<&'b Entry>, scrolls: &mut std::collections::HashMap<usize, gpui::ScrollHandle>) {
  scrolls.retain(|index, _| match (old(*index), new(*index)) {
    (Some(Entry::Diff(was)), Some(Entry::Diff(now))) => now.starts_with(was),
    _ => false,
  });
}

pub(crate) struct SidebarLog {
  pub(crate) pane: LogPane,
  pub(crate) entries: Rc<Stack>,
  diff_scrolls: Rc<std::cell::RefCell<std::collections::HashMap<usize, gpui::ScrollHandle>>>,
  live_run: Option<(usize, u64)>,
}

impl SidebarLog {
  pub(crate) fn new() -> SidebarLog {
    SidebarLog {
      pane: LogPane::new(ENTRY_ESTIMATE),
      entries: Rc::default(),
      diff_scrolls: Rc::default(),
      live_run: None,
    }
  }

  pub(crate) fn sync(&mut self, past: &[&Prepared], live: Option<&Prepared>) {
    self.pane.settle();
    let live_run = live.map(|run| (run.run.step, run.run.started));
    if live_run != self.live_run {
      self.diff_scrolls.borrow_mut().clear();
      self.live_run = live_run;
    }
    let earlier: Vec<&Prepared> = past.iter().copied().filter(|kept| !live.is_some_and(|live| live.run.same(&kept.run))).collect();
    let entries = Stack::new(&earlier, live);
    if entries.same(&self.entries) {
      return self.pane.unchanged();
    }
    let (range, count) = self.entries.changed(&entries);
    if range.is_empty() && count == 0 {
      self.entries = Rc::new(entries);
      return self.pane.unchanged();
    }
    let top = (self.pane.following && self.entries.len() > 0).then(|| {
      self.pane.scroll.hold(self.pane.scroll.scrolled().min(self.pane.scroll.overflow()) - 0.5);
      self.pane.state.logical_scroll_top()
    });
    kept_diff_scrolls(|index| self.entries.get(index), |index| entries.get(index), &mut self.diff_scrolls.borrow_mut());
    match top {
      Some(_) => self.pane.splice_keeping(range, count, top),
      None => self.pane.splice(range, count, |at| self.entries.place_in(at, &entries)),
    }
    self.entries = Rc::new(entries);
  }

  pub(crate) fn follow(&mut self, window: &mut gpui::Window, cx: &gpui::App) {
    self.pane.settle();
    if !self.pane.following {
      return;
    }
    self.pane.scroll.follow(self.latest(), window, cx);
  }

  pub(crate) fn at_latest(&self) -> bool {
    let followed = self.pane.following && !self.pane.scroll.turned();
    followed || self.pane.scroll.overflow() - self.pane.scroll.scrolled() < 1.
  }

  pub(crate) fn latest(&self) -> f32 {
    self.pane.scroll.overflow()
  }

  pub(crate) fn glide_to_latest(&self, window: &mut gpui::Window, cx: &gpui::App) {
    self.pane.scroll.glide(self.latest(), window, cx);
  }

  pub(crate) fn drawn_entries(&self) -> impl Fn(usize, &Entry) -> AnyElement + 'static {
    let scrolls = self.diff_scrolls.clone();
    move |index, entry| {
      let scroll = scrolls.borrow_mut().entry(index).or_default().clone();
      draw_at(entry, index, &scroll)
    }
  }
}

pub(crate) fn log_list(log: &SidebarLog, fade: f32, draw: impl Fn(usize, &Entry) -> AnyElement + 'static) -> AnyElement {
  let entries = log.entries.clone();
  let shown = gpui::list(log.pane.state.clone(), move |index, _: &mut gpui::Window, _: &mut gpui::App| entries.draw(index, &draw));
  scroll_fade(log.pane.scroll.list_area(shown.size_full()).size_full(), log.pane.scroll.scrolled(), rgb(PANEL), fade)
    .size_full()
    .into_any_element()
}

fn foot_text(text: String) -> gpui::Div {
  let name = format!("foot: {}", text);
  foot_part(text, name)
}

fn foot_part(content: impl IntoElement, name: String) -> gpui::Div {
  fade::trailing(content, Fill { background: rgb(PANEL), hovered: None }).debug_selector(move || name)
}

fn step_text(run: &AgentRun, width: f32, opened: bool, open: long_text::Open) -> AnyElement {
  let (step, width) = (run.step, width - EDGE * 2.);
  let text = long_text::long_text(run.title.clone(), width, opened).debug_selector(|| String::from("run-step")).text_color(rgb(MUTED));
  if !long_text::is_long(&run.title, width) {
    return text.into_any_element();
  }
  div().id("run-step").child(text).on_click(move |_, window, cx| open(TextAt::Run(step), window, cx)).into_any_element()
}

pub fn agent_sidebar(input: SidebarInput, log: &SidebarLog, measure: &dyn Fn(&str) -> f32) -> AnyElement {
  let sidebar = div()
    .debug_selector(|| String::from("run-log"))
    .flex_none()
    .w(px(input.width))
    .h_full()
    .min_h(px(0.))
    .overflow_hidden()
    .flex()
    .flex_col()
    .bg(rgb(PANEL))
    .border_l_1()
    .border_color(rgb(LINE));
  let sidebar = sidebar.child(top_bar(input.run, input.time));
  let failure = input.failure.map(|failure| div().px(px(EDGE)).pt(px(EDGE)).text_color(rgb(RED)).child(String::from(failure)));
  let Some(run) = input.run else {
    let said = input.none_kept.unwrap_or_else(|| String::from(agent_output::NO_AGENT_YET));
    let balanced = agent_output::balanced_width(&said, agent_output::empty_text_width(input.width), measure);
    let message = div().w(px(balanced)).whitespace_normal().text_center().child(said);
    let empty = div().flex_1().min_h(px(0.)).flex().items_center().justify_center().text_color(rgb(MUTED)).child(message);
    return sidebar.children(failure).child(empty).into_any_element();
  };
  let named = div()
    .flex()
    .child(div().text_color(rgb(TEXT)).child(agent_output::agent_title(run)))
    .child(div().pl_1().text_color(rgb(MUTED)).child(format!("on step {}", run.step)));
  let head = div().flex_none().p(px(EDGE)).border_b_1().border_color(rgb(LINE)).child(named).child(step_text(run, input.width, input.opened, input.open));
  let model = log.entries.model.as_ref();
  let footer = div()
    .flex_none()
    .flex()
    .items_center()
    .h(px(FOOT_HEIGHT))
    .px(px(EDGE))
    .line_height(px(SMALL_SIZE * LINE_RATIO))
    .border_t_1()
    .border_color(rgb(LINE))
    .text_size(px(SMALL_SIZE))
    .text_color(rgb(MUTED))
    .gap(px(EDGE))
    .child(foot_part(shine::shine(agent_output::footer(run), rgb(MUTED), run.running), String::from("foot-text")).flex_1())
    .children(model.map(|model| foot_text(format!("Reviewer {}", model)).flex_none().max_w(relative(2. / 3.))));
  let log = div().relative().flex_1().min_h(px(0.)).child(log_list(log, input.fade, log.drawn_entries())).children(input.latest);
  let shown = sidebar.child(head).children(failure).child(log).child(footer);
  shown.into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_check_not_met_yet_is_muted_and_a_rejected_review_is_red() {
    assert_eq!(outcome_color("check failed"), MUTED);
    for red in ["rejected", "escalated", "check timed out"] {
      assert_eq!(outcome_color(red), RED, "{}", red);
    }
  }

  #[test]
  fn a_past_run_draws_every_printed_line_muted_while_the_live_run_keeps_its_tones() {
    let action = "Bash scripts/check test";
    let prose = "I read the diff.";
    assert_eq!(
      [prose_color(action, false), prose_color(prose, false), prose_color(action, true), prose_color(prose, true)],
      [tone_color(action, MUTED), MUTED, MUTED, MUTED]
    );
    assert_eq!(tone_color(action, MUTED), TEXT);
  }

  #[test]
  fn a_past_run_marks_its_round_head_past_and_mutes_it_while_a_live_head_keeps_the_text_color() {
    let log = "reviewer step 4: Review\nended 1 3 rejected\nrun: started 1 reviewer round 1\nrun: ended 3 rejected\n";

    let entries = past_entries(&[agent_output::parse(log).unwrap()], Path::new(""));

    let heads: Vec<bool> = entries.iter().filter_map(|entry| if let Entry::Round(_, _, past) = entry { Some(*past) } else { None }).collect();
    assert_eq!((heads, heading_color(true), heading_color(false)), (vec![true], MUTED, TEXT));
  }

  #[test]
  fn a_past_run_marks_its_text_past_and_fades_no_entry() {
    let log = "reviewer step 4: Review\nended 1 3 rejected\nrun: started 1 reviewer round 1\nI read the diff.\nrun: ended 3 rejected\n";

    let entries = past_entries(&[agent_output::parse(log).unwrap()], Path::new(""));

    let texts: Vec<bool> = entries.iter().filter_map(|entry| if let Entry::Text { past, .. } = entry { Some(*past) } else { None }).collect();
    assert_eq!(texts, vec![true]);
  }
  use gpui::{AppContext, Bounds, Context, Pixels, Render, Window, canvas, point, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  #[test]
  fn an_earlier_step_s_round_names_its_step_on_its_own_row_with_no_line_above() {
    let past = agent_output::parse("check step 4: Check\nended 1 2 check passed\nrun: started 1 check\nrun: ended 2 check passed\n").unwrap();

    let entries = past_entries(&[past], Path::new(""));

    let Entry::Round(round, ..) = &entries[0] else { panic!("the run opens with its round's row") };
    assert_eq!(agent_output::heading_step(round), Some(String::from("step 4")));
  }

  #[test]
  fn a_second_launch_of_the_same_round_number_takes_the_gap_above_its_head() {
    let lines = [
      "run: started 1 check text round 1",
      "tool: test -n x",
      "tool exit 1",
      "run: ended 2 check failed",
      "run: started 3 check text round 1",
      "tool: test -n x",
      "run: ended 4 check passed",
    ]
    .map(String::from);

    let spaced: Vec<bool> = entries(&lines, Path::new("")).iter().filter_map(|entry| if let Entry::Round(_, spaced, _) = entry { Some(*spaced) } else { None }).collect();

    assert_eq!(spaced, vec![false, true]);
  }

  #[test]
  fn a_later_step_s_run_opens_with_the_gap_a_later_round_takes() {
    let run = |step: usize| agent_output::parse(&format!("check step {step}: Check\nended 1 2 check passed\nrun: started 1 check\nrun: ended 2 check passed\n")).unwrap();

    let entries = past_entries(&[run(4), run(5)], Path::new(""));

    let spaced: Vec<bool> = entries.iter().filter_map(|entry| if let Entry::Round(_, spaced, _) = entry { Some(*spaced) } else { None }).collect();
    assert_eq!(spaced, vec![false, true]);
  }

  #[test]
  fn the_live_run_s_first_round_under_an_earlier_run_takes_the_gap_a_later_round_does() {
    let past = agent_output::parse("check step 4: Check\nended 1 2 check passed\nrun: started 1 check\ntool: scripts/check lint\nrun: ended 2 check passed\n").unwrap();
    let lines: Vec<String> = ["run: started 3 reviewer", "Looks right."].map(String::from).to_vec();
    let mut log = SidebarLog::new();

    log.sync(&[&earlier(past)], Some(&live(&lines)));

    let spaced: Vec<bool> = log.entries.entries().iter().filter_map(|entry| if let Entry::Round(_, spaced, _) = entry { Some(*spaced) } else { None }).collect();
    assert_eq!(spaced, vec![false, true]);
  }

  #[test]
  fn a_run_that_is_both_an_earlier_step_s_and_the_last_one_is_drawn_once_as_the_last_one() {
    let check = agent_output::parse("check step 4: Check\nended 1 2 check passed\nrun: started 1 check\nrun: ended 2 check passed\n").unwrap();
    let review = "reviewer step 5: Review\nended 3 4 approved\nrun: started 3 reviewer round 1\nLooks right.\nrun: ended 4 approved\n";
    let kept = agent_output::parse(review).unwrap();
    let last = prepare(review, false, Path::new("")).unwrap();
    let drawn = |past: &[&Prepared]| {
      let mut log = SidebarLog::new();
      log.sync(past, Some(&last));
      log.entries.entries()
    };
    let (check, kept) = (earlier(check), earlier(kept));

    assert_eq!(drawn(&[&check, &kept]), drawn(&[&check]));
  }

  #[test]
  fn an_earlier_round_of_the_same_step_and_another_step_s_run_of_the_same_moment_are_both_drawn() {
    let run = |step: usize, started: u64| {
      let printed = format!("reviewer step {}: Review\nended {} 9 approved\nrun: started {} reviewer round 1\nLooks right.\n", step, started, started);
      earlier(agent_output::parse(&printed).unwrap())
    };
    let last = run(5, 3);
    let mut log = SidebarLog::new();

    log.sync(&[&run(4, 3), &run(5, 1)], Some(&last));

    assert_eq!(log.entries.entries().iter().filter(|entry| matches!(entry, Entry::Round(..))).count(), 3);
  }

  #[gpui::test]
  fn a_narrow_result_bar_keeps_its_verdict_and_duration_apart_and_cuts_its_tokens(cx: &mut gpui::TestAppContext) {
    let shown = Round {
      ended: Some((272_000, String::from("approved"))),
      tokens: Some((44_444, 816_900)),
      started: 0,
      ..round(1, Some("reviewer"))
    };
    let mut parts = |width: f32| {
      let (shown, cx) = (shown.clone(), cx.add_empty_window());
      let bar = move |_: &mut Window, _: &mut gpui::App| div().w(px(width)).font_family(MONO_FAMILY).child(result(&shown, Vec::new())).into_any_element();
      cx.draw(point(px(0.), px(0.)), size(px(width), px(100.)), bar);
      ["result-verdict", "result-tokens", "result-took"].map(|part| cx.debug_bounds(part).unwrap())
    };
    let ([verdict, tokens, took], wide) = (parts(287.), parts(448.));

    assert_eq!((verdict.size.width, took.size.width), (wide[0].size.width, wide[2].size.width));
    assert_eq!((f32::from(took.right()), f32::from(wide[2].right())), (287. - EDGE, 448. - EDGE));
    assert!(tokens.left() - verdict.right() >= px(16.) && took.left() >= tokens.right(), "{:?} {:?} {:?}", verdict, tokens, took);
    assert!(tokens.size.width > px(0.) && tokens.size.width < wide[1].size.width, "{:?} {:?}", tokens, wide[1]);
  }

  type Seen = Rc<RefCell<Option<Bounds<Pixels>>>>;

  fn marker(seen: Seen) -> AnyElement {
    div().h(px(10.)).child(canvas(move |bounds, _, _| *seen.borrow_mut() = Some(bounds), |_, _, _, _| {}).size_full()).into_any_element()
  }

  fn round(number: usize, agent: Option<&str>) -> Round {
    Round {
      number,
      step: None,
      agent: agent.map(String::from),
      started: 0,
      ended: None,
      tokens: None,
      model: None,
      items: Vec::new(),
      result: Vec::new(),
      verdict: None,
      joined: false,
    }
  }

  #[gpui::test]
  fn a_past_and_a_live_text_line_each_draw(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let seen: Seen = Rc::new(RefCell::new(None));
    struct Shown(Seen);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = |line: &str, past: bool| {
          let entry = Entry::Text {
            line: String::from(line),
            top: false,
            bottom: false,
            past,
          };
          draw_at(&entry, 0, &gpui::ScrollHandle::new())
        };
        div()
          .flex()
          .flex_col()
          .child(text("Bash scripts/check", true))
          .child(text("", false))
          .child(printed_line(String::from("I read it."), MUTED))
          .child(marker(self.0.clone()))
      }
    }
    let view = seen.clone();
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(1_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert!(seen.borrow().is_some());
  }

  #[gpui::test]
  fn a_result_with_no_saga_lines_is_its_bar_alone(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let seen: Seen = Rc::new(RefCell::new(None));
    struct Shown(Seen);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut ended = round(2, Some("builder"));
        ended.ended = Some((1_000, String::from("approved")));
        div().flex().flex_col().child(result(&ended, Vec::new())).child(marker(self.0.clone()))
      }
    }
    let view = seen.clone();
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(1_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert_eq!(seen.borrow().map(|bounds| f32::from(bounds.top())), Some(RESULT_HEIGHT));
  }

  #[gpui::test]
  fn a_result_draws_the_marks_of_its_findings_and_of_a_skipped_one(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let mut rejected = round(1, Some("reviewer"));
    rejected.verdict = Some(Verdict::Reject(vec![agent_output::Finding {
      place: String::from("a.rs:3"),
      text: String::from("wrong"),
      marks: finding::split("high harm, certain: wrong").1,
    }]));
    let skipped = vec![String::from("skipped: low harm, likely: a.rs:4: odd (rule: it works): asked again: no")];
    for (round, said) in [(rejected, Vec::new()), (round(2, Some("reviewer")), skipped)] {
      let mut ended = round;
      ended.ended = Some((1_000, String::from("rejected")));
      cx.draw(point(px(0.), px(0.)), size(px(400.), px(1_000.)), move |_, _| result(&ended, said));

      assert!(cx.debug_bounds("finding-harm").is_some());
    }
  }

  #[gpui::test]
  fn an_exit_code_narrows_only_the_command_s_first_line(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let long = "crates/saga_window/src/components/agent_sidebar.rs:203 ".repeat(4);
    let command = Command {
      lines: vec![long.clone(), long],
      spans: Vec::new(),
      exit: Some(1),
    };
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(1_000.)), move |_, _| div().w(px(400.)).child(commands_band(&[command])).into_any_element());

    let mut right = |line| f32::from(cx.debug_bounds(line).unwrap().right());
    let (first, second) = (right("command-line-0"), right("command-line-1"));
    assert_eq!(second, 400. - EDGE);
    assert!(first < second, "the first line ends at {}", first);
  }

  #[test]
  fn a_log_with_a_run_measures_no_empty_text_while_one_without_a_run_balances_its_own() {
    let measured = |run: Option<&AgentRun>| {
      let count = std::cell::Cell::new(0);
      let input = SidebarInput {
        run,
        failure: None,
        width: 400.,
        time: None,
        none_kept: None,
        latest: None,
        fade: 0.,
        opened: false,
        open: Rc::new(|_, _, _| {}),
      };
      let _ = agent_sidebar(input, &SidebarLog::new(), &|text| {
        count.set(count.get() + 1);
        text.len() as f32
      });
      count.get() > 0
    };

    assert_eq!((measured(Some(&live(&numbered(1)).run)), measured(None)), (false, true));
  }

  #[test]
  fn a_round_is_titled_in_capitals_as_a_chapter_is() {
    assert_eq!(round_title(&round(2, Some("reviewer"))), "ROUND 2");
    assert_eq!(round_title(&round(3, Some("check"))), "CHECK");
    assert_eq!(round_title(&round(8, Some("check round 8"))), "CHECK");
  }

  #[test]
  fn text_right_under_a_round_takes_no_top_padding_since_the_round_s_foot_spaces_it() {
    let lines: Vec<String> = ["reviewer step 3: Review", "run: started 1 reviewer", "first", "second"].map(String::from).to_vec();

    let found = entries(&lines, Path::new(""));

    let text: Vec<(bool, bool)> = found
      .iter()
      .filter_map(|entry| match entry {
        Entry::Text { top, bottom, .. } => Some((*top, *bottom)),
        _ => None,
      })
      .collect();
    assert_eq!(text.first().map(|first| first.0), Some(false), "{:?}", found);
    assert_eq!(text.last().map(|last| last.1), Some(true), "{:?}", found);
  }

  #[test]
  fn a_log_s_entries_are_built_again_only_when_its_lines_change() {
    let lines: Vec<String> = ["reviewer step 3: Review", "run: started 1 reviewer", "said"].map(String::from).to_vec();
    let mut more = lines.clone();
    more.push(String::from("then more"));
    let mut log = SidebarLog::new();
    let shown = live(&lines);
    log.sync(&[], Some(&shown));
    let first = log.entries.clone();

    log.sync(&[], Some(&shown));
    let same = log.entries.clone();
    log.sync(&[], Some(&live(&more)));

    assert!(Rc::ptr_eq(&first, &same));
    assert_eq!(log.entries.entries(), entries(&more, Path::new("")));
  }

  #[test]
  fn each_line_a_numbered_check_prints_is_a_row_of_its_own() {
    let lines = ["run: started 1 check round 8", "tool: scripts/check test", "tool+ one ... ok", "tool+ two ... ok"].map(String::from);

    let found = entries(&lines, Path::new(""));

    assert!(matches!(&found[..], [Entry::Round(..), Entry::Commands(_), Entry::Text { .. }, Entry::Text { .. }]), "{:?}", found);
  }

  #[test]
  fn a_log_read_again_with_the_same_lines_keeps_its_rows() {
    let mut log = SidebarLog::new();
    log.sync(&[], Some(&live(&numbered(5))));
    let again = live(&numbered(5));
    log.sync(&[], Some(&again));

    assert_eq!((log.pane.state.item_count(), log.entries.entries()), (again.entries.entries.len(), again.entries.entries.clone()));
    assert!(Arc::ptr_eq(&log.entries.parts[0], &again.entries));
  }

  #[test]
  fn a_row_draws_the_entry_it_stands_for_in_whichever_run_holds_it() {
    let (past, short) = (live(&numbered(3)), live(&numbered(2)));
    let stack = Stack::new(&[&past], Some(&short));
    let drawn = RefCell::new(Vec::new());
    for index in 0..=stack.len() {
      stack.draw(index, |_, entry| {
        drawn.borrow_mut().push(entry.clone());
        div().into_any_element()
      });
    }

    assert_eq!(drawn.into_inner(), stack.entries());
  }

  #[test]
  fn only_the_run_that_changed_is_compared_and_spliced() {
    let lines = |count: usize| live(&numbered(count));
    let (past, short, long) = (lines(3), lines(5), lines(7));
    let stack = |runs: &[&Prepared]| Stack::new(runs, None);
    let grown = stack(&[&past, &short]).changed(&stack(&[&past, &long]));
    let read_again = stack(&[&past, &short]).changed(&stack(&[&past, &lines(5)]));
    let joined = stack(&[&short]).changed(&stack(&[&past, &short]));

    assert_eq!((grown, read_again, joined), ((13..14, 3), (14..14, 0), (0..0, 6)));
  }

  #[gpui::test]
  fn the_log_draws_only_entries_near_its_view(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let mut lines: Vec<String> = ["reviewer step 3: Review", "run: started 1 reviewer"].map(String::from).to_vec();
    lines.extend((0..2_000).map(|line| format!("line {}", line)));
    let mut log = SidebarLog::new();
    log.sync(&[], Some(&live(&lines)));
    let total = log.entries.len();
    let drawn = Rc::new(RefCell::new(0usize));
    struct Shown(Rc<RefCell<SidebarLog>>, Rc<RefCell<usize>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.1.clone();
        let count = move |_: &Entry| {
          *drawn.borrow_mut() += 1;
          div().h(px(18.)).into_any_element()
        };
        div().size_full().child(log_list(&self.0.borrow(), 100., move |_, entry| count(entry)))
      }
    }
    let log = Rc::new(RefCell::new(log));
    let view = (log.clone(), drawn.clone());
    cx.draw(point(px(0.), px(0.)), size(px(300.), px(400.)), move |_, cx| cx.new(|_| Shown(view.0, view.1)).into_any_element());

    let count = *drawn.borrow();
    assert!(count > 0 && count < total / 10, "drew {} of {}", count, total);
  }

  fn draw_log(cx: &mut gpui::VisualTestContext, log: &Rc<RefCell<SidebarLog>>) {
    struct Shown(Rc<RefCell<SidebarLog>>);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(log_list(&self.0.borrow(), 100., |_, _| div().h(px(18.)).into_any_element()))
      }
    }
    let shown = log.clone();
    cx.draw(point(px(0.), px(0.)), size(px(300.), px(400.)), move |_, cx| cx.new(|_| Shown(shown)).into_any_element());
  }

  fn draw_following(cx: &mut gpui::VisualTestContext, log: &Rc<RefCell<SidebarLog>>) {
    struct Shown(Rc<RefCell<SidebarLog>>);
    impl Render for Shown {
      fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.borrow_mut().follow(window, cx);
        div().size_full().child(log_list(&self.0.borrow(), 100., |_, _| div().h(px(18.)).into_any_element()))
      }
    }
    let shown = log.clone();
    cx.draw(point(px(0.), px(0.)), size(px(300.), px(400.)), move |_, cx| cx.new(|_| Shown(shown)).into_any_element());
  }

  #[gpui::test]
  fn lines_arriving_at_the_foot_glide_into_view_rather_than_jump(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_following(cx, &log);
    draw_following(cx, &log);

    log.borrow_mut().sync(&[], Some(&live(&numbered(260))));
    draw_following(cx, &log);
    let first_frame = log.borrow().pane.scroll.scrolled();
    let last_old = log.borrow().pane.scroll.item(202).map(|bounds| f32::from(bounds.bottom()));
    let foot = f32::from(log.borrow().pane.scroll.view().bottom());
    draw_following(cx, &log);

    let scroll = log.borrow().pane.scroll.clone();
    assert!(last_old.is_some_and(|bottom| (bottom - foot).abs() < 1.), "the last old line sat at {:?}, the foot at {}", last_old, foot);
    assert!((scroll.scrolled() - first_frame).abs() < 1., "the second frame moved from {} to {}", first_frame, scroll.scrolled());
    assert!(scroll.overflow() - scroll.landing() < 1., "glides to {} of {}", scroll.landing(), scroll.overflow());
  }

  fn numbered(count: usize) -> Vec<String> {
    let mut lines: Vec<String> = ["reviewer step 3: Review", "run: started 1 reviewer"].map(String::from).to_vec();
    lines.extend((0..count).map(|line| format!("line {}", line)));
    lines
  }

  #[gpui::test]
  fn a_log_at_its_foot_follows_the_newest_line(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_log(cx, &log);

    log.borrow_mut().sync(&[], Some(&live(&numbered(260))));
    for _ in 0..3 {
      draw_following(cx, &log);
    }

    let scroll = log.borrow().pane.scroll.clone();
    assert!(scroll.overflow() - scroll.landing() < 1., "lands on {} of {}", scroll.landing(), scroll.overflow());
  }

  #[gpui::test]
  fn a_log_scrolled_up_is_not_at_its_latest_line_and_one_at_its_foot_is(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_log(cx, &log);
    let at_foot = log.borrow().at_latest();
    log.borrow().pane.scroll.jump(360.);
    draw_log(cx, &log);

    assert_eq!((at_foot, log.borrow().at_latest()), (true, false));
  }

  #[gpui::test]
  fn a_followed_log_stays_at_its_latest_line_while_lines_stream_in_faster_than_it_glides(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_following(cx, &log);

    let mut seen = Vec::new();
    for count in [220, 260, 300] {
      log.borrow_mut().sync(&[], Some(&live(&numbered(count))));
      draw_following(cx, &log);
      draw_following(cx, &log);
      let behind = log.borrow().latest() - log.borrow().pane.scroll.scrolled() >= 1.;
      seen.push((behind, log.borrow().at_latest()));
    }

    assert_eq!(seen, vec![(true, true); 3]);
  }

  #[gpui::test]
  fn a_log_the_user_scrolls_back_up_stops_following(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_following(cx, &log);
    log.borrow().pane.scroll.jump(360.);

    log.borrow_mut().sync(&[], Some(&live(&numbered(260))));
    draw_following(cx, &log);

    let log = log.borrow();
    assert_eq!((log.at_latest(), log.latest() - log.pane.scroll.landing() >= 1.), (false, true));
  }

  #[gpui::test]
  fn a_log_the_user_returns_to_its_foot_shows_no_pill_as_the_next_lines_stream_in(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_following(cx, &log);
    log.borrow().pane.scroll.jump(360.);
    draw_following(cx, &log);
    cx.update(|window, cx| log.borrow().glide_to_latest(window, cx));
    draw_following(cx, &log);

    log.borrow_mut().sync(&[], Some(&live(&numbered(260))));
    draw_following(cx, &log);

    let log = log.borrow();
    assert_eq!((log.at_latest(), log.latest() - log.pane.scroll.landing() < 1.), (true, true));
  }

  #[gpui::test]
  fn gliding_to_latest_lands_on_the_newest_line(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_log(cx, &log);
    log.borrow().pane.scroll.jump(360.);
    draw_log(cx, &log);

    cx.update(|window, cx| log.borrow().glide_to_latest(window, cx));

    let log = log.borrow();
    assert_eq!((log.at_latest(), log.pane.scroll.landing()), (false, log.latest()));
  }

  #[gpui::test]
  fn moving_to_latest_returns_to_the_newest_line_and_follows_new_ones(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_log(cx, &log);
    log.borrow().pane.scroll.jump(360.);
    draw_log(cx, &log);

    let latest = log.borrow().latest();
    log.borrow().pane.scroll.jump(latest);
    draw_log(cx, &log);
    let returned = log.borrow().at_latest();
    log.borrow_mut().sync(&[], Some(&live(&numbered(260))));
    for _ in 0..3 {
      draw_following(cx, &log);
    }

    let scroll = log.borrow().pane.scroll.clone();
    assert_eq!((returned, scroll.overflow() - scroll.landing() < 1.), (true, true));
  }

  #[gpui::test]
  fn a_log_scrolled_up_holds_its_place_as_lines_arrive(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_log(cx, &log);
    log.borrow().pane.scroll.jump(360.);
    draw_log(cx, &log);
    let held = log.borrow().pane.state.logical_scroll_top().item_ix;

    log.borrow_mut().sync(&[], Some(&live(&numbered(260))));
    draw_log(cx, &log);

    assert_eq!(log.borrow().pane.state.logical_scroll_top().item_ix, held);
  }

  #[gpui::test]
  fn a_log_scrolled_up_holds_its_line_as_an_earlier_run_arrives_above_while_lines_arrive_below(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_log(cx, &log);
    log.borrow().pane.scroll.jump(360.);
    draw_log(cx, &log);
    let held = log.borrow().pane.state.logical_scroll_top().item_ix;
    let entry = log.borrow().entries.get(held).cloned();
    let earlier = at_step(2, &live(&numbered(40)));

    log.borrow_mut().sync(&[&earlier], Some(&live(&numbered(260))));
    draw_log(cx, &log);

    let top = log.borrow().pane.state.logical_scroll_top().item_ix;
    assert_eq!(top, held + earlier.entries.entries.len());
    assert_eq!(log.borrow().entries.get(top).cloned(), entry);
  }

  #[test]
  fn a_prepared_run_highlights_its_command_and_its_rust_diff_while_an_unknown_diff_stays_plain() {
    let log = [
      "builder step 3: Build",
      "run: started 1 builder",
      r#"tool: cargo test 2>&1 | tail "-3""#,
      "Edit src/a.rs",
      "@@ -1,1 +1,1 @@",
      "+let x = 2;",
      "Edit NOTES",
      "@@ -1,1 +1,1 @@",
      "+new",
    ]
    .map(String::from)
    .to_vec();

    let found = entries(&log, Path::new(""));
    let command = found.iter().find_map(|entry| match entry {
      Entry::Commands(commands) => commands.first().map(|command| !command.spans.is_empty()),
      _ => None,
    });
    let diffs: Vec<bool> = found
      .iter()
      .filter_map(|entry| match entry {
        Entry::Diff(rows) => Some(rows.iter().any(|row| matches!(row, Row::Line(_, _, Some(_))))),
        _ => None,
      })
      .collect();

    assert_eq!((command, diffs), (Some(true), vec![true, false]));
  }

  fn live(lines: &[String]) -> Prepared {
    let run = AgentRun {
      agent: String::from("builder"),
      step: 1,
      title: String::new(),
      running: true,
      started: 0,
      ended: None,
      outcome: None,
      lines: lines.to_vec(),
      printed: String::new(),
    };
    Prepared::new(run, entries(lines, Path::new("")))
  }

  #[gpui::test]
  fn each_diff_keeps_its_own_sideways_scroll_across_draws_while_a_plain_wheel_scrolls_the_sidebar(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let long = "+let label = format!(\"round {} of {}\", count + 1, total.max(count + 1).min(cap)).to_string();";
    let mut lines = numbered(60);
    lines.extend(["Edit src/a.rs", "@@ -1 +1 @@", long, "Edit src/b.rs", "@@ -1 +1 @@", long].map(String::from));
    let mut log = SidebarLog::new();
    log.sync(&[], Some(&live(&lines)));
    let diffs: Vec<usize> = log.entries.entries().iter().enumerate().filter_map(|(index, entry)| matches!(entry, Entry::Diff(_)).then_some(index)).collect();
    let log = Rc::new(RefCell::new(log));
    struct Shown(Rc<RefCell<SidebarLog>>);
    impl Render for Shown {
      fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.borrow_mut().follow(window, cx);
        let log = self.0.borrow();
        div().size_full().child(log_list(&log, 100., log.drawn_entries()))
      }
    }
    let redraw = |cx: &mut gpui::VisualTestContext| {
      let shown = log.clone();
      cx.draw(point(px(0.), px(0.)), size(px(300.), px(400.)), move |_, cx| cx.new(|_| Shown(shown)).into_any_element());
      cx.run_until_parked();
    };
    redraw(cx);
    redraw(cx);
    let row = |cx: &mut gpui::VisualTestContext, index: usize| cx.debug_bounds(Box::leak(format!("diff-{index}-row-1").into_boxed_str()));
    let first = row(cx, diffs[0]);
    let second = row(cx, diffs[1]).map(|bounds| f32::from(bounds.left()));

    let over = first.map(|bounds| point(bounds.left() + px(60.), bounds.center().y)).unwrap_or_default();
    cx.simulate_event(gpui::ScrollEvent {
      position: over,
      delta: gpui::ScrollDelta::Pixels(point(px(-80.), px(0.))),
      ..Default::default()
    });
    redraw(cx);
    redraw(cx);
    let first_after = row(cx, diffs[0]).map(|bounds| f32::from(bounds.left()));
    let second_after = row(cx, diffs[1]).map(|bounds| f32::from(bounds.left()));
    let sidebar_before = log.borrow().pane.scroll.scrolled();
    cx.simulate_event(gpui::ScrollEvent {
      position: over,
      delta: gpui::ScrollDelta::Pixels(point(px(0.), px(120.))),
      ..Default::default()
    });
    redraw(cx);
    let sidebar_after = log.borrow().pane.scroll.scrolled();

    let first_moved = first.map(|bounds| f32::from(bounds.left())).zip(first_after).is_some_and(|(was, now)| now < was);
    let second_kept = second.zip(second_after).is_some_and(|(was, now)| was == now);
    assert_eq!((first_moved, second_kept, sidebar_after != sidebar_before), (true, true, true));
  }

  #[gpui::test]
  fn the_run_log_sidebar_draws_a_diff_through_its_scroll(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let lines: Vec<String> = ["builder step 3: Build", "run: started 1 builder", "Edit src/a.rs", "@@ -1 +1 @@", "+let x = 2;"].map(String::from).to_vec();
    let prepared = live(&lines);
    let mut log = SidebarLog::new();
    log.sync(&[], Some(&prepared));
    let diff = log.entries.entries().iter().position(|entry| matches!(entry, Entry::Diff(_)));
    struct Shown(AgentRun, SidebarLog);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let input = SidebarInput {
          run: Some(&self.0),
          failure: None,
          width: 300.,
          time: None,
          none_kept: None,
          latest: None,
          fade: 100.,
          opened: false,
          open: Rc::new(|_, _, _| {}),
        };
        agent_sidebar(input, &self.1, &|_| 0.)
      }
    }
    let run = (*prepared.run).clone();
    cx.draw(point(px(0.), px(0.)), size(px(300.), px(400.)), move |_, cx| cx.new(|_| Shown(run, log)).into_any_element());

    let selector: &'static str = Box::leak(format!("diff-{}-row-1", diff.unwrap_or_default()).into_boxed_str());
    assert!(diff.is_some() && cx.debug_bounds(selector).is_some());
  }

  type Drawn = Option<gpui::Bounds<gpui::Pixels>>;

  fn ran(agent: &str, lines: &[&str]) -> Prepared {
    let started = format!("run: started 1 {} round 1", agent);
    live(&[&[started.as_str()], lines].concat().iter().map(|line| String::from(*line)).collect::<Vec<String>>())
  }

  fn at_step(step: usize, run: &Prepared) -> Prepared {
    let kept = AgentRun { step, ..(*run.run).clone() };
    Prepared { run: Arc::new(kept), ..run.clone() }
  }

  fn named(model: &str) -> String {
    format!("{{\"model\": \"{}\"}}", model)
  }

  fn foot(past: &[&Prepared], now: &Prepared, model: &str, width: f32, cx: &mut gpui::TestAppContext) -> (Drawn, Drawn) {
    struct Shown(AgentRun, SidebarLog, f32);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let input = SidebarInput {
          run: Some(&self.0),
          failure: None,
          width: self.2,
          time: None,
          none_kept: None,
          latest: None,
          fade: 0.,
          opened: false,
          open: Rc::new(|_, _, _| {}),
        };
        agent_sidebar(input, &self.1, &|_| 0.)
      }
    }
    let mut log = SidebarLog::new();
    let past: Vec<Prepared> = past.iter().enumerate().map(|(index, run)| at_step(index + 2, run)).collect();
    log.sync(&past.iter().collect::<Vec<_>>(), Some(now));
    let run = (*now.run).clone();
    let cx = cx.add_empty_window();
    cx.draw(point(px(0.), px(0.)), size(px(width), px(400.)), move |_, cx| cx.new(|_| Shown(run, log, width)).into_any_element());
    let selector: &'static str = Box::leak(format!("foot: Reviewer {}", model).into_boxed_str());
    (cx.debug_bounds("foot-text"), cx.debug_bounds(selector))
  }

  #[gpui::test]
  fn the_foot_names_the_model_of_the_newest_review_that_named_one(cx: &mut gpui::TestAppContext) {
    let one = ran("reviewer", &[&named("one")]);
    let silent = ran("reviewer", &["Reading."]);
    let mut names = |past: &[&Prepared], now: &Prepared| ["one", "two"].map(|model| foot(past, now, model, 448., cx).1.is_some());

    assert_eq!(names(&[], &one), [true, false]);
    assert_eq!(names(&[&one], &ran("reviewer", &[&named("two")])), [false, true]);
    assert_eq!(names(&[&one, &silent], &silent), [true, false]);
    let rounds = [
      &named("one"),
      "run: ended 2 rejected",
      "run: started 3 reviewer round 2",
      &named("two"),
      "run: ended 4 rejected",
      "run: started 5 reviewer round 3",
      "Reading.",
    ];
    assert_eq!(names(&[], &ran("reviewer", &rounds)), [false, true]);
  }

  #[gpui::test]
  fn the_foot_never_names_the_model_of_another_run_or_of_a_malformed_line(cx: &mut gpui::TestAppContext) {
    let one = ran("reviewer", &[&named("one")]);
    let printed = format!("tool+ {}", named("two"));
    for other in [
      ran("builder", &[&named("two")]),
      ran("second-opinion", &[&named("two")]),
      ran("check", &["tool: ask", &printed]),
      ran("reviewer", &[r#"{"model": "two", "extra": 1}"#]),
    ] {
      let names = ["one", "two"].map(|model| foot(&[&one], &other, model, 448., cx).1.is_some());

      assert_eq!(names, [true, false], "{:?}", other.entries.entries);
    }
  }

  #[gpui::test]
  fn the_foot_names_no_older_reviewer_once_a_review_ended_without_a_name(cx: &mut gpui::TestAppContext) {
    let one = ran("reviewer", &[&named("one")]);
    let silent = ran("reviewer", &["Reading.", "run: ended 2 approved"]);

    assert_eq!(["one", "unknown"].map(|model| foot(&[&one], &silent, model, 448., cx).1.is_some()), [false, true]);
  }

  #[gpui::test]
  fn a_foot_with_no_model_holds_its_text_alone(cx: &mut gpui::TestAppContext) {
    let (text, blank) = foot(&[], &ran("reviewer", &[&named(" ")]), " ", 448., cx);

    let room = 448. - 1. - EDGE * 2.;
    assert_eq!((text.map(|text| f32::from(text.size.width)), blank), (Some(room), None));
  }

  #[gpui::test]
  fn the_foot_keeps_the_model_whole_at_its_right_end_and_cuts_its_text_first(cx: &mut gpui::TestAppContext) {
    let model = "claude-fable-5-2";
    let run = ran("reviewer", &[&named(model)]);
    let (_, wide) = foot(&[], &run, model, 448., cx);
    let (text, narrow) = foot(&[], &run, model, 288., cx);
    let (wide, text, narrow) = (wide.unwrap(), text.unwrap(), narrow.unwrap());

    assert_eq!((wide.size.width, f32::from(wide.right()), f32::from(narrow.right())), (narrow.size.width, 448. - EDGE, 288. - EDGE));
    assert!(text.size.width > px(0.) && text.right() < narrow.left(), "{:?} {:?}", text, narrow);
  }

  #[gpui::test]
  fn the_foot_draws_the_word_reviewer_before_the_model(cx: &mut gpui::TestAppContext) {
    let model = "claude-fable-5-2";
    let (_, shown) = foot(&[], &ran("reviewer", &[&named(model)]), model, 448., cx);
    let cx = cx.add_empty_window();
    let alone = move |_: &mut Window, _: &mut gpui::App| {
      let text = div().flex_none().debug_selector(|| String::from("alone")).child(format!("Reviewer {}", model));
      div().flex().text_size(px(SMALL_SIZE)).child(text).into_any_element()
    };
    cx.draw(point(px(0.), px(0.)), size(px(448.), px(400.)), alone);

    assert_eq!(shown.map(|shown| shown.size.width), cx.debug_bounds("alone").map(|alone| alone.size.width));
  }

  #[gpui::test]
  fn a_long_model_takes_at_most_two_thirds_of_the_foot(cx: &mut gpui::TestAppContext) {
    let model = "long-model-name-".repeat(8);
    let (text, shown) = foot(&[], &ran("reviewer", &[&named(&model)]), &model, 288., cx);
    let (text, shown) = (text.unwrap(), shown.unwrap());

    let room = 288. - 1. - EDGE * 2.;
    assert!((f32::from(shown.size.width) - room * 2. / 3.).abs() < 1., "{:?}", shown);
    assert!(text.size.width > px(0.) && text.right() < shown.left(), "{:?} {:?}", text, shown);
  }

  #[test]
  fn a_diff_keeps_its_scroll_only_while_the_same_diff_grows_at_its_place() {
    let diff = |texts: &[&str]| Entry::Diff(texts.iter().map(|text| Row::Hunk(String::from(*text))).collect());
    let text = Entry::Text {
      line: String::from("read"),
      top: false,
      bottom: false,
      past: false,
    };
    let old = [diff(&["@@ a"]), diff(&["@@ b"]), diff(&["@@ c"])];
    let new = [diff(&["@@ a", "+x"]), diff(&["@@ other"]), text];
    let mut scrolls: std::collections::HashMap<usize, gpui::ScrollHandle> = (0..3).map(|index| (index, gpui::ScrollHandle::new())).collect();

    kept_diff_scrolls(|index| old.get(index), |index| new.get(index), &mut scrolls);

    let mut kept: Vec<usize> = scrolls.keys().copied().collect();
    kept.sort();
    assert_eq!(kept, vec![0]);
  }

  #[test]
  fn a_growing_run_keeps_the_scroll_of_a_diff_that_grows_in_place() {
    let mut lines: Vec<String> = ["builder step 3: Build", "run: started 1 builder", "Edit src/a.rs", "@@ -1 +1 @@", "+let x = 2;"].map(String::from).to_vec();
    let mut log = SidebarLog::new();
    log.sync(&[], Some(&live(&lines)));
    let diff = log.entries.entries().iter().position(|entry| matches!(entry, Entry::Diff(_))).unwrap_or_default();
    log.diff_scrolls.borrow_mut().insert(diff, gpui::ScrollHandle::new());

    lines.push(String::from("+let y = 3;"));
    log.sync(&[], Some(&live(&lines)));

    assert!(log.diff_scrolls.borrow().contains_key(&diff));
  }

  #[test]
  fn switching_to_another_run_with_the_same_diff_starts_its_scroll_afresh() {
    let lines: Vec<String> = ["builder step 3: Build", "run: started 1 builder", "Edit src/a.rs", "@@ -1 +1 @@", "+let x = 2;"].map(String::from).to_vec();
    let first = live(&lines);
    let mut run = (*first.run).clone();
    run.started = 5;
    run.step = 4;
    let second = Prepared::new(run, entries(&lines, Path::new("")));
    let mut log = SidebarLog::new();
    log.sync(&[], Some(&first));
    let diff = log.entries.entries().iter().position(|entry| matches!(entry, Entry::Diff(_))).unwrap_or_default();
    log.diff_scrolls.borrow_mut().insert(diff, gpui::ScrollHandle::new());

    log.sync(&[], Some(&second));

    assert!(log.diff_scrolls.borrow().is_empty());
  }

  fn earlier(run: AgentRun) -> Prepared {
    let drawn = run_entries(&run, Path::new(""));
    Prepared::new(run, drawn)
  }

  #[test]
  fn a_prepared_live_run_holds_the_entries_its_lines_draw() {
    let printed = "builder step 3: Build\nrunning 1\nrun: started 1 builder\nEdit src/a.rs\n@@ -1 +1 @@\n+let x = 2;\n";

    let prepared = prepare(printed, false, Path::new("")).map(|run| (run.run.step, run.entries.entries.clone()));
    let expected = agent_output::parse(printed).map(|run| (run.step, entries(&run.lines, Path::new(""))));

    assert_eq!(prepared, expected);
  }

  #[test]
  fn a_prepared_past_run_holds_the_faded_entries_it_draws_above_the_live_run() {
    let printed = "check step 4: Check\nended 1 2 check passed\nrun: started 1 check\nrun: ended 2 check passed\n";

    let prepared = prepare(printed, true, Path::new("")).map(|run| run.entries.entries.clone());
    let expected = agent_output::parse(printed).map(|run| past_entries(&[run], Path::new("")));

    assert_eq!(prepared, expected);
  }
}

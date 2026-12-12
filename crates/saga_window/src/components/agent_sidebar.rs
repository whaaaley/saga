// The sidebar beside the window's left column, its full height, showing the shown saga's agent log: a top bar level
// with the tab bar, which agent runs which step and its goal, the lines the agent printed in the bundled JetBrains
// Mono, and once the run ended a footer level with the status bar.

use crate::components::agent_output;
use crate::components::agent_output::{AgentRun, Command, Item, Round, Tone, Verdict};
use crate::components::diff;
use crate::components::diff::{Piece, Row};
use crate::components::diff_block;
use crate::components::fade;
use crate::components::fade::Fill;
use crate::components::highlight;
use crate::components::scroll::Scroll;
use crate::components::scroll_fade::scroll_fade;
use crate::components::section_heading;
use crate::components::shine;
use crate::list_rows;
use crate::parse;
use crate::style::{AMBER, BAND, BLUE, EDGE, FOOT_HEIGHT, GREEN, HEADING_GAP, LINE, LINE_RATIO, MONO_FAMILY, MUTED, PANEL, RED, TEXT, TOP_BAR_HEIGHT};
use gpui::{AnyElement, FontFeatures, FontWeight, IntoElement, ListAlignment, ListState, ParentElement, Styled, div, px, rgb};
use std::path::Path;
use std::rc::Rc;

// The space a round's row keeps below it, before whatever the round printed first.
const ROUND_FOOT: f32 = 8.;

pub(crate) const MONO_SIZE: f32 = 12.;
const SMALL_SIZE: f32 = 11.;
// A monospace character's width as a share of its size, for the diff's one-character sign column.
const MONO_ADVANCE: f32 = 0.6;

pub struct SidebarInput<'a> {
  pub run: Option<&'a AgentRun>,
  // The first line of stderr from a read that failed, shown above the lines last read.
  pub failure: Option<&'a str>,
  pub width: f32,
  // How long the run has gone on, or when it ended, for the top bar's right side.
  pub time: Option<String>,
  // The line a selected step with no kept run shows in place of the log.
  pub none_kept: Option<String>,
  // The width the empty state's line wraps to, balanced by the caller, which can measure the text.
  pub empty_width: f32,
  // The pill gliding the log to its newest line, shown while the log is scrolled up from it.
  pub latest: Option<AnyElement>,
  // The list's gradient height, which the log's gradient takes so both are the same height.
  pub fade: f32,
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

// The color a printed line's tone takes, `quiet` standing in for plain prose.
fn tone_color(line: &str, quiet: u32) -> u32 {
  match agent_output::tone(line) {
    Tone::Action => TEXT,
    Tone::Prose => quiet,
  }
}

// One printed line in its tone's color, `quiet` standing in for plain prose.
fn printed_line(line: String, quiet: u32) -> AnyElement {
  let color = tone_color(&line, quiet);
  // A blank line takes half a line's height, as a blank line among the agent's text does.
  if line.is_empty() {
    return div().h(px(MONO_SIZE * LINE_RATIO / 2.)).into_any_element();
  }
  div().whitespace_normal().text_color(rgb(color)).child(line).into_any_element()
}

fn round_title(round: &Round) -> String {
  match round.agent.as_deref() {
    Some("check") => String::from("CHECK"),
    _ => format!("ROUND {}", round.number),
  }
}

// A round's opening row, the chapter heading's component at the sidebar's size, further below a round before it.
fn round_row(round: &Round, spaced: bool) -> AnyElement {
  // A round from a log written before saga marked each run's start has no time to show.
  let began = (round.started > 0).then_some(round.started);
  // A round several reviewers judged names them after its number, each as its own start line wrote it.
  let names = agent_output::heading_names(round).map(section_heading::Aside::Names);
  let row = section_heading::section_heading(&round_title(round), names, began, rgb(TEXT), rgb(MUTED));
  let row = if spaced { row.pt(px(HEADING_GAP)) } else { row };
  row.px(px(EDGE)).pb(px(ROUND_FOOT)).into_any_element()
}

// One item of the log as the lazily laid out list draws it, top to bottom: bands, code blocks, diffs and results
// flush against each other, and each run of text padded 8px above its first line and below its last, which spaces it
// from the bands around it, except right under a round's row, whose own foot spaces it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Entry {
  // A round's heading, holding none of its lines, so output arriving under it leaves the entry unchanged.
  // A round's heading and whether a gap sets it apart from entries above it.
  Round(Round, bool),
  Commands(Vec<Command>),
  Diff(Vec<Row>),
  Text { line: String, top: bool, bottom: bool },
  Result(Round),
  // An entry of an earlier step's run, drawn dimmed under the live run's strength.
  Faded(Box<Entry>),
}

#[derive(Default)]
struct Log {
  entries: Vec<Entry>,
  // Whether the last entry is a round's row, whose own foot already spaces what follows it.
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
      ..round.clone()
    };
    let spaced = round.number > 1;
    self.push(Entry::Round(head, spaced));
    self.after_round = true;
  }

  // A run of text, its first line padded above unless `under_round` lets a round's foot space it.
  fn text(&mut self, lines: Vec<String>, under_round: bool) {
    let top = !(under_round && self.after_round);
    let last = lines.len().saturating_sub(1);
    for (index, line) in lines.into_iter().enumerate() {
      self.push(Entry::Text {
        line,
        top: index == 0 && top,
        bottom: index == last,
      });
    }
  }
}

// A round's commands as one full-width band.
fn commands_band(commands: &[Command]) -> AnyElement {
  let rows = commands.iter().map(|command| {
    let lines = div().flex_1().min_w(px(0.)).flex().flex_col();
    let fill = || Fill { background: rgb(BAND), hovered: None };
    let shown = command.lines.iter().enumerate().map(|(at, line)| match at {
      0 => fade::trailing(highlight::styled(line.clone(), &command.spans), fill()),
      _ => fade::trailing(line.clone(), fill()),
    });
    let lines = lines.children(shown);
    let exit = command.exit.map(|code| div().flex_none().text_color(rgb(RED)).child(format!("exit {}", code)));
    div().flex().items_start().py_1().child(div().flex_none().pr_2().text_color(rgb(MUTED)).child("$")).child(lines).children(exit)
  });
  div().px(px(EDGE)).py_1().bg(rgb(BAND)).text_color(rgb(TEXT)).flex().flex_col().children(rows).into_any_element()
}

// A round's result: a bar naming its verdict with its tokens then its duration, over saga's lines as printed.
// The bar's text sits 1px low as the status bar's does, since centering counts the descenders.
fn result(round: &Round, said: Vec<String>) -> AnyElement {
  let (at, outcome) = round.ended.clone().unwrap_or_default();
  let color = match outcome.as_str() {
    "approved" | "check passed" => GREEN,
    "rejected" | "escalated" | "check failed" | "check timed out" => RED,
    "no verdict" => AMBER,
    _ => MUTED,
  };
  let named = div().text_color(rgb(TEXT)).child(agent_output::result_label(round));
  let slash = div().text_color(rgb(MUTED)).child("/");
  let shown = div().text_color(rgb(color)).child(String::from(agent_output::outcome_word(&outcome)));
  let verdict = div().flex().font_weight(FontWeight::SEMIBOLD).child(named).child(slash.px_2()).child(shown);
  let tokens = round.tokens.map(|(new, cached)| div().child(format!("{} +{} cached", parse::compact(new), parse::compact(cached))));
  let took = div().child(agent_output::elapsed(at.saturating_sub(round.started) / 1000));
  let facts = div().flex().text_color(rgb(MUTED)).children(tokens.map(|tokens| tokens.pr(px(16.)))).child(took);
  let bar = div().flex().items_center().justify_between().h(px(FOOT_HEIGHT)).pt(px(1.)).px(px(EDGE)).bg(rgb(LINE));
  let bar = bar.text_size(px(MONO_SIZE)).line_height(px(MONO_SIZE * LINE_RATIO));
  let bar = bar.child(verdict).child(facts);
  // A round with no saga lines, as a reviewer answering with its JSON line leaves, ends at its bar.
  let lines = (!said.is_empty()).then(|| div().flex().flex_col().px(px(EDGE)).py_2().children(said.into_iter().map(|line| printed_line(line, MUTED))));
  div().bg(rgb(BAND)).child(bar).children(lines).children(round.verdict.as_ref().and_then(verdict_view)).into_any_element()
}

// What a round's verdict draws under its bar: a reject's numbered findings, an escalate's reason, an approve nothing.
fn verdict_view(verdict: &Verdict) -> Option<AnyElement> {
  let shown = match verdict {
    Verdict::Approve => return None,
    Verdict::Escalate(reason) => div().text_color(rgb(MUTED)).whitespace_normal().child(reason.clone()),
    Verdict::Reject(findings) => div().flex().flex_col().gap_2().children(findings.iter().enumerate().map(|(index, finding)| {
      let number = div().flex_none().pr_2().text_color(rgb(RED)).child(format!("{}.", index + 1));
      let place = finding.place.clone().map(|place| div().text_color(rgb(TEXT)).child(place));
      let text = div().whitespace_normal().text_color(rgb(MUTED)).child(finding.text.clone());
      div().flex().items_start().child(number).child(div().flex_1().min_w(px(0.)).flex().flex_col().children(place).child(text))
    })),
  };
  Some(div().px(px(EDGE)).py_2().bg(rgb(BAND)).child(shown).into_any_element())
}

// The agent's own lines, a diff among them drawn as a diff block and every other line exactly as printed.
fn agent_text(text: Vec<String>, into: &mut Log, project: &Path) {
  for piece in diff::split(&text, project) {
    match piece {
      Piece::Diff(rows) => into.push(Entry::Diff(rows)),
      Piece::Prose(prose) => {
        // Blank lines before the first line or after the last draw nothing, so the text sits as close to a band as any.
        let first = prose.iter().position(|line| !line.is_empty()).unwrap_or(prose.len());
        let last = prose.iter().rposition(|line| !line.is_empty()).map_or(first, |found| found + 1);
        into.text(prose[first..last].to_vec(), true);
      }
    }
  }
}

// One round as the sidebar draws it.
fn round_view(round: Round, into: &mut Log, project: &Path) {
  if !agent_output::joined(&round) {
    into.round(&round);
  }
  let mut text: Vec<String> = Vec::new();
  for item in &round.items {
    match item {
      Item::Agent(line) => text.push(line.clone()),
      // A check's command takes the band alone and what it printed follows on the sidebar's own background.
      Item::Commands(commands) if round.agent.as_deref() == Some("check") => {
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

// The log's lines as the entries the sidebar draws.
pub(crate) fn entries(lines: &[String], project: &Path) -> Vec<Entry> {
  let mut log = Log::default();
  for round in agent_output::rounds(lines) {
    round_view(round, &mut log, project);
  }
  log.entries
}

// A run read off the window's thread with the entries the sidebar draws for it, so the window's thread only lays them
// out.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Prepared {
  pub(crate) run: AgentRun,
  pub(crate) entries: std::sync::Arc<Vec<Entry>>,
}

impl Prepared {
  fn new(run: AgentRun, entries: Vec<Entry>) -> Prepared {
    Prepared { run, entries: std::sync::Arc::new(entries) }
  }
}

// The run a read printed, with its entries, as the live run, or as an earlier step's run when `past`.
pub(crate) fn prepare(printed: &str, past: bool, project: &Path) -> Option<Prepared> {
  let run = agent_output::parse(printed)?;
  let entries = if past { run_entries(&run, project) } else { self::entries(&run.lines, project) };
  Some(Prepared::new(run, entries))
}

// How strongly an earlier step's run draws, dimmed so the live run reads at full strength below it.
pub(crate) const PAST_RUN_OPACITY: f32 = 0.45;

// One earlier step's run as the entries it draws, dimmed, each round naming its step on its row.
fn run_entries(run: &AgentRun, project: &Path) -> Vec<Entry> {
  let mut log = Log::default();
  for mut round in agent_output::rounds(&run.lines) {
    round.step = Some(run.step);
    round_view(round, &mut log, project);
  }
  log.entries.into_iter().map(|entry| Entry::Faded(Box::new(entry))).collect()
}

// The earlier steps' prepared runs as the log's first entries, oldest first, each run under another opening with the gap
// a later round takes, so the runs read apart.
fn stacked(past: &[&Prepared]) -> Vec<Entry> {
  let mut found: Vec<Entry> = Vec::new();
  for run in past {
    let under = !found.is_empty();
    found.extend(run.entries.iter().cloned().map(|entry| match entry {
      Entry::Faded(inner) => match *inner {
        Entry::Round(round, spaced) => Entry::Faded(Box::new(Entry::Round(round, spaced || under))),
        inner => Entry::Faded(Box::new(inner)),
      },
      entry => entry,
    }));
  }
  found
}

// The earlier steps' runs as the log's first entries, oldest first, dimmed, each round naming its step on its row.
#[cfg(test)]
pub(crate) fn past_entries(past: &[AgentRun], project: &Path) -> Vec<Entry> {
  let prepared: Vec<Prepared> = past.iter().map(|run| Prepared::new(run.clone(), run_entries(run, project))).collect();
  stacked(&prepared.iter().collect::<Vec<_>>())
}

// One entry drawn in the log's mono text, which each entry carries itself since the list lays it out apart.
pub(crate) fn draw(entry: &Entry) -> AnyElement {
  let drawn = match entry.clone() {
    Entry::Faded(inner) => return div().opacity(PAST_RUN_OPACITY).child(draw(&inner)).into_any_element(),
    Entry::Round(round, spaced) => round_row(&round, spaced),
    Entry::Commands(commands) => commands_band(&commands),
    Entry::Diff(rows) => diff_block::diff_block(&rows, EDGE, MONO_SIZE * MONO_ADVANCE),
    Entry::Result(round) => result(&round, round.result.clone()),
    Entry::Text { line, top, bottom } => {
      let shown = div().px(px(EDGE)).child(printed_line(line, MUTED));
      let padded = if top { div().pt_2() } else { div() };
      let padded = if bottom { padded.pb_2() } else { padded };
      padded.child(shown).into_any_element()
    }
  };
  let text = div().font_family(MONO_FAMILY).font_features(FontFeatures::disable_ligatures()).text_size(px(MONO_SIZE));
  text.line_height(px(MONO_SIZE * LINE_RATIO)).text_color(rgb(TEXT)).child(drawn).into_any_element()
}

// How far past its view the log lays entries out, so a glide or notch meets entries already measured.
const OVERDRAW: f32 = 400.;

// The height an entry not yet laid out is taken to have, one line, until it is measured.
const ENTRY_ESTIMATE: f32 = MONO_SIZE * LINE_RATIO;

// The log as the lazily laid out list draws it: its lines as last read, their entries, and the scroll over them, the
// newest entry held at the foot while the view sits there.
pub(crate) struct SidebarLog {
  state: ListState,
  pub(crate) scroll: Scroll,
  lines: Vec<String>,
  // Whether the view sat at, or was landing on, the newest line when lines last arrived, so it glides after them.
  following: bool,
  // The earlier steps whose runs head the log, so a change to them lays the log out again.
  past: Vec<usize>,
  pub(crate) entries: Rc<Vec<Entry>>,
}

impl SidebarLog {
  pub(crate) fn new() -> SidebarLog {
    let state = ListState::new(0, ListAlignment::Bottom, px(OVERDRAW));
    SidebarLog {
      scroll: Scroll::over_list(state.clone(), rgb(LINE)),
      state,
      lines: Vec::new(),
      following: true,
      past: Vec::new(),
      entries: Rc::new(Vec::new()),
    }
  }

  // Takes the earlier steps' runs to draw above the lines a read printed, laying out again only what changed.
  pub(crate) fn sync(&mut self, past: &[&Prepared], live: Option<&Prepared>) {
    let steps: Vec<usize> = past.iter().map(|run| run.run.step).collect();
    let lines = live.map_or(&[][..], |run| run.run.lines.as_slice());
    if lines == self.lines.as_slice() && steps == self.past {
      return;
    }
    self.following = self.entries.is_empty() || self.scroll.overflow() - self.scroll.landing() < 1.;
    // At its foot the list names no row as its top, so the position is first turned into the row it shows, set half a
    // pixel above the foot since GPUI turns a position at the foot back into no row.
    let top = (self.following && !self.entries.is_empty()).then(|| {
      self.scroll.jump(self.scroll.scrolled().min(self.scroll.overflow()) - 0.5);
      self.state.logical_scroll_top()
    });
    let mut entries = stacked(past);
    let mut live = live.map_or_else(Vec::new, |run| run.entries.as_ref().clone());
    // Rounds count from 1 in each run, so the live run's first round under earlier runs is spaced as a later round is.
    if let Some(Entry::Round(_, spaced)) = live.first_mut() {
      *spaced |= !entries.is_empty();
    }
    entries.extend(live);
    let (range, count) = list_rows::changed_range(&self.entries, &entries);
    self.state.splice(range, count);
    // The list anchors to its foot as entries arrive, so the view is held on the row it showed and glides down from there.
    if let Some(top) = top {
      self.state.scroll_to(top);
    }
    // New entries count no height until drawn, and a glide toward them needs the list to know how tall they are, so each
    // takes the estimate while every entry already measured keeps its height as its own estimate.
    let _ = self.state.clone().with_uniform_item_height(px(ENTRY_ESTIMATE));
    self.lines = lines.to_vec();
    self.past = steps;
    self.entries = Rc::new(entries);
  }

  // Glides to the newest line while the view follows it, as the list glides to its active step; a scroll by the user
  // keeps the following only when it ends at the newest line.
  pub(crate) fn follow(&mut self, window: &mut gpui::Window) {
    if self.scroll.take_turned() {
      self.following = self.scroll.overflow() - self.scroll.landing() < 1.;
    }
    if !self.following {
      return;
    }
    self.scroll.follow(self.latest(), window);
  }

  // Whether the view sits at the newest line, where the Latest pill goes.
  pub(crate) fn at_latest(&self) -> bool {
    self.scroll.overflow() - self.scroll.scrolled() < 1.
  }

  // Where the view sits at the newest line, the place the Latest pill glides to.
  pub(crate) fn latest(&self) -> f32 {
    self.scroll.overflow()
  }
}

// The log's entries in the sidebar, each drawn by `draw`.
pub(crate) fn log_list(log: &SidebarLog, fade: f32, draw: impl Fn(&Entry) -> AnyElement + 'static) -> AnyElement {
  let entries = log.entries.clone();
  let shown = gpui::list(log.state.clone(), move |index, _: &mut gpui::Window, _: &mut gpui::App| draw(&entries[index]));
  scroll_fade(log.scroll.list_area(shown.size_full()).size_full(), log.scroll.scrolled(), rgb(PANEL), fade).size_full().into_any_element()
}

pub fn agent_sidebar(input: SidebarInput, log: &SidebarLog) -> AnyElement {
  let sidebar = div()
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
    // The message wraps to a width of its own, since a bare text in a flex row grows to its length and runs past the edge.
    let message = div().w(px(input.empty_width)).whitespace_normal().text_center().child(said);
    let empty = div().flex_1().min_h(px(0.)).flex().items_center().justify_center().text_color(rgb(MUTED)).child(message);
    return sidebar.children(failure).child(empty).into_any_element();
  };
  let named = div()
    .flex()
    .child(div().text_color(rgb(TEXT)).child(agent_output::agent_title(run)))
    .child(div().pl_1().text_color(rgb(MUTED)).child(format!("on step {}", run.step)));
  let head = div().flex_none().p(px(EDGE)).border_b_1().border_color(rgb(LINE)).child(named).child(div().text_color(rgb(MUTED)).child(run.goal.clone()));
  let footer = div()
    .flex_none()
    .flex()
    .items_center()
    .h(px(FOOT_HEIGHT))
    .px(px(EDGE))
    .pt(px(1.))
    .line_height(px(SMALL_SIZE * LINE_RATIO))
    .border_t_1()
    .border_color(rgb(LINE))
    .text_size(px(SMALL_SIZE))
    .text_color(rgb(MUTED))
    .child(shine::shine(agent_output::footer(run), rgb(MUTED), run.running));
  // The log shrinks below its content's height, so long output scrolls rather than running under the footer.
  let log = div().relative().flex_1().min_h(px(0.)).child(log_list(log, input.fade, draw)).children(input.latest);
  let shown = sidebar.child(head).children(failure).child(log).child(footer);
  shown.into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Bounds, Context, Pixels, Render, Window, canvas, point, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  #[test]
  fn an_earlier_step_s_round_names_its_step_on_its_own_row_with_no_line_above() {
    let past = agent_output::parse("check step 4: Check\nended 1 2 check passed\nrun: started 1 check\nrun: ended 2 check passed\n").unwrap();

    let entries = past_entries(&[past], Path::new(""));

    let Entry::Faded(first) = &entries[0] else { panic!("an earlier run's entries are dimmed") };
    let Entry::Round(round, _) = first.as_ref() else { panic!("the run opens with its round's row") };
    assert_eq!(agent_output::heading_names(round), Some(String::from("step 4")));
  }

  #[test]
  fn an_earlier_step_s_list_review_round_names_its_step_then_its_reviewers() {
    let log = "reviewer 2 step 4: Review\nended 1 3 approved\nrun: started 1 reviewer 1 codex\nrun: ended 2 approved\nrun: started 1 reviewer 2 agy\nrun: ended 3 approved\n";

    let entries = past_entries(&[agent_output::parse(log).unwrap()], Path::new(""));

    let Entry::Faded(first) = &entries[0] else { panic!("an earlier run's entries are dimmed") };
    let Entry::Round(round, _) = first.as_ref() else { panic!("the run opens with its round's row") };
    assert_eq!(agent_output::heading_names(round), Some(String::from("step 4 / codex, agy")));
  }

  #[test]
  fn a_later_step_s_run_opens_with_the_gap_a_later_round_takes() {
    let run = |step: usize| agent_output::parse(&format!("check step {step}: Check\nended 1 2 check passed\nrun: started 1 check\nrun: ended 2 check passed\n")).unwrap();

    let entries = past_entries(&[run(4), run(5)], Path::new(""));

    let faded = entries.iter().filter_map(|entry| if let Entry::Faded(inner) = entry { Some(inner.as_ref()) } else { None });
    let spaced: Vec<bool> = faded.filter_map(|entry| if let Entry::Round(_, spaced) = entry { Some(*spaced) } else { None }).collect();
    assert_eq!(spaced, vec![false, true]);
  }

  #[test]
  fn the_live_run_s_first_round_under_an_earlier_run_takes_the_gap_a_later_round_does() {
    let past = agent_output::parse("check step 4: Check\nended 1 2 check passed\nrun: started 1 check\ntool: scripts/check lint\nrun: ended 2 check passed\n").unwrap();
    let lines: Vec<String> = ["run: started 3 reviewer", "Looks right."].map(String::from).to_vec();
    let mut log = SidebarLog::new();

    log.sync(&[&earlier(past)], Some(&live(&lines)));

    let spaced: Vec<bool> = log.entries.iter().filter_map(|entry| if let Entry::Round(_, spaced) = entry { Some(*spaced) } else { None }).collect();
    assert_eq!(spaced, vec![true]);
  }

  type Seen = Rc<RefCell<Option<Bounds<Pixels>>>>;

  fn marker(seen: Seen) -> AnyElement {
    div().h(px(10.)).child(canvas(move |bounds, _, _| *seen.borrow_mut() = Some(bounds), |_, _, _, _| {}).size_full()).into_any_element()
  }

  // Where `after` puts a marker drawn right under round 2's row.
  fn round(number: usize, agent: Option<&str>) -> Round {
    Round {
      number,
      step: None,
      agent: agent.map(String::from),
      started: 0,
      ended: None,
      tokens: None,
      items: Vec::new(),
      result: Vec::new(),
      verdict: None,
      reviewer: None,
      names: Vec::new(),
    }
  }

  #[gpui::test]
  fn a_result_with_no_saga_lines_is_its_bar_alone(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let seen: Seen = Rc::new(RefCell::new(None));
    struct Shown(Seen);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut ended = round(2, Some("reviewer"));
        ended.ended = Some((1_000, String::from("approved")));
        div().flex().flex_col().child(result(&ended, Vec::new())).child(marker(self.0.clone()))
      }
    }
    let view = seen.clone();
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(1_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    assert_eq!(seen.borrow().map(|bounds| f32::from(bounds.top())), Some(FOOT_HEIGHT));
  }

  #[test]
  fn a_round_is_titled_in_capitals_as_a_chapter_is() {
    assert_eq!(round_title(&round(2, Some("reviewer"))), "ROUND 2");
    assert_eq!(round_title(&round(3, Some("check"))), "CHECK");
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
    log.sync(&[], Some(&live(&lines)));
    let first = log.entries.clone();

    log.sync(&[], Some(&live(&lines)));
    let same = log.entries.clone();
    log.sync(&[], Some(&live(&more)));
    let changed = log.entries.clone();
    log.sync(&[], Some(&live(&more)));

    assert!(Rc::ptr_eq(&first, &same));
    assert_eq!(*changed, entries(&more, Path::new("")));
    assert!(Rc::ptr_eq(&changed, &log.entries));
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
        div().size_full().child(log_list(&self.0.borrow(), 100., count))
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
        div().size_full().child(log_list(&self.0.borrow(), 100., |_| div().h(px(18.)).into_any_element()))
      }
    }
    let shown = log.clone();
    cx.draw(point(px(0.), px(0.)), size(px(300.), px(400.)), move |_, cx| cx.new(|_| Shown(shown)).into_any_element());
  }

  // Draws the log as the window does, following its newest line.
  fn draw_following(cx: &mut gpui::VisualTestContext, log: &Rc<RefCell<SidebarLog>>) {
    struct Shown(Rc<RefCell<SidebarLog>>);
    impl Render for Shown {
      fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.borrow_mut().follow(window);
        div().size_full().child(log_list(&self.0.borrow(), 100., |_| div().h(px(18.)).into_any_element()))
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
    let first_frame = log.borrow().scroll.scrolled();
    let last_old = log.borrow().scroll.item(202).map(|bounds| f32::from(bounds.bottom()));
    let foot = f32::from(log.borrow().scroll.view().bottom());
    draw_following(cx, &log);

    let scroll = log.borrow().scroll.clone();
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

    let scroll = log.borrow().scroll.clone();
    assert!(scroll.overflow() - scroll.landing() < 1., "lands on {} of {}", scroll.landing(), scroll.overflow());
  }

  #[gpui::test]
  fn a_log_scrolled_up_is_not_at_its_latest_line_and_one_at_its_foot_is(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_log(cx, &log);
    let at_foot = log.borrow().at_latest();
    log.borrow().scroll.jump(360.);
    draw_log(cx, &log);

    assert_eq!((at_foot, log.borrow().at_latest()), (true, false));
  }

  #[gpui::test]
  fn moving_to_latest_returns_to_the_newest_line_and_follows_new_ones(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_log(cx, &log);
    log.borrow().scroll.jump(360.);
    draw_log(cx, &log);

    let latest = log.borrow().latest();
    log.borrow().scroll.jump(latest);
    draw_log(cx, &log);
    let returned = log.borrow().at_latest();
    log.borrow_mut().sync(&[], Some(&live(&numbered(260))));
    for _ in 0..3 {
      draw_following(cx, &log);
    }

    let scroll = log.borrow().scroll.clone();
    assert_eq!((returned, scroll.overflow() - scroll.landing() < 1.), (true, true));
  }

  #[gpui::test]
  fn a_log_scrolled_up_holds_its_place_as_lines_arrive(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let log = Rc::new(RefCell::new(SidebarLog::new()));
    log.borrow_mut().sync(&[], Some(&live(&numbered(200))));
    draw_log(cx, &log);
    log.borrow().scroll.jump(360.);
    draw_log(cx, &log);
    let held = log.borrow().state.logical_scroll_top().item_ix;

    log.borrow_mut().sync(&[], Some(&live(&numbered(260))));
    draw_log(cx, &log);

    assert_eq!(log.borrow().state.logical_scroll_top().item_ix, held);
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

  // The live run a sidebar test feeds the log, its lines prepared as a read prepares them.
  fn live(lines: &[String]) -> Prepared {
    let run = AgentRun {
      agent: String::from("builder"),
      step: 1,
      goal: String::new(),
      running: true,
      started: 0,
      ended: None,
      outcome: None,
      lines: lines.to_vec(),
      printed: String::new(),
    };
    Prepared::new(run, entries(lines, Path::new("")))
  }

  // An earlier step's run prepared as a read of it prepares it.
  fn earlier(run: AgentRun) -> Prepared {
    let drawn = run_entries(&run, Path::new(""));
    Prepared::new(run, drawn)
  }

  #[test]
  fn a_prepared_live_run_holds_the_entries_its_lines_draw() {
    let printed = "builder step 3: Build\nrunning 1\nrun: started 1 builder\nEdit src/a.rs\n@@ -1 +1 @@\n+let x = 2;\n";

    let prepared = prepare(printed, false, Path::new("")).map(|run| (run.run.step, run.entries.as_ref().clone()));
    let expected = agent_output::parse(printed).map(|run| (run.step, entries(&run.lines, Path::new(""))));

    assert_eq!(prepared, expected);
  }

  #[test]
  fn a_prepared_past_run_holds_the_faded_entries_it_draws_above_the_live_run() {
    let printed = "check step 4: Check\nended 1 2 check passed\nrun: started 1 check\nrun: ended 2 check passed\n";

    let prepared = prepare(printed, true, Path::new("")).map(|run| run.entries.as_ref().clone());
    let expected = agent_output::parse(printed).map(|run| past_entries(&[run], Path::new("")));

    assert_eq!(prepared, expected);
  }
}

// The sidebar beside the window's left column, its full height, showing the shown saga's agent log: a top bar level
// with the tab bar, which agent runs which step and its goal, the lines the agent printed in the bundled JetBrains
// Mono, and once the run ended a footer level with the status bar.

use crate::components::agent_output;
use crate::components::agent_output::{AgentRun, Command, Item, Round, Tone};
use crate::components::diff;
use crate::components::diff::Piece;
use crate::components::diff_block;
use crate::components::scroll::Scroll;
use crate::parse;
use crate::style::{BAND, BLUE, FOOT_HEIGHT, GREEN, LINE, LINE_RATIO, MONO_FAMILY, MUTED, PANEL, RED, TEXT, TOP_BAR_HEIGHT};
use gpui::{AnyElement, FontFeatures, FontWeight, IntoElement, ParentElement, Styled, div, px, rgb};

const PADDING: f32 = 20.;
const MONO_SIZE: f32 = 12.;
const SMALL_SIZE: f32 = 11.;
// A monospace character's width as a share of its size, for the diff's one-character sign column.
const MONO_ADVANCE: f32 = 0.6;
// The space above every round after the first, wider than the lines within a round.
const ROUND_GAP: f32 = 28.;

pub struct SidebarInput<'a> {
  pub run: Option<&'a AgentRun>,
  // The first line of stderr from a read that failed, shown above the lines last read.
  pub failure: Option<&'a str>,
  pub width: f32,
  // How long the run has gone on, or when it ended, for the top bar's right side.
  pub time: Option<String>,
}

fn top_bar(run: Option<&AgentRun>, time: Option<String>) -> AnyElement {
  let label = div().flex_1().text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child("AGENT OUTPUT");
  let mut bar = div().flex_none().flex().items_center().h(px(TOP_BAR_HEIGHT)).px(px(PADDING)).border_b_1().border_color(rgb(LINE)).child(label);
  if let (Some(run), Some(time)) = (run, time) {
    let dot = div().flex_none().size(px(6.)).rounded_full().bg(rgb(if run.running { BLUE } else { GREEN }));
    bar = bar.child(div().flex().items_center().gap_2().text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child(dot).child(time));
  }
  bar.into_any_element()
}

// One printed line in its tone's color, `quiet` standing in for plain prose.
fn printed_line(line: String, quiet: u32) -> AnyElement {
  let color = match agent_output::tone(&line) {
    Tone::Action => TEXT,
    Tone::Prose => quiet,
    Tone::Approved => GREEN,
    Tone::Rejected => RED,
  };
  div().whitespace_normal().text_color(rgb(color)).child(if line.is_empty() { String::from(" ") } else { line }).into_any_element()
}

// A round's opening row: its number, a rule across the sidebar and when it started, further below a round before it.
fn round_row(round: &Round) -> AnyElement {
  let label = div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)).child(format!("Round {}", round.number));
  let rule = div().flex_1().h(px(1.)).bg(rgb(LINE));
  // A round from a log written before saga marked each run's start has no time to show.
  let time = (round.started > 0).then(|| div().flex_none().text_color(rgb(MUTED)).child(agent_output::clock(round.started)));
  let row = div().flex().items_center().gap(px(10.)).text_size(px(SMALL_SIZE)).child(label).child(rule).children(time);
  let row = if round.number > 1 { row.mt(px(ROUND_GAP)) } else { row };
  row.mb_1().into_any_element()
}

// A band of consecutive commands, edge to edge, each after a `$` with its further lines under it and a failure's exit.
fn commands_band(commands: &[Command]) -> AnyElement {
  let rows = commands.iter().map(|command| {
    let lines = div().flex_1().min_w(px(0.)).flex().flex_col();
    let lines = lines.children(command.lines.iter().map(|line| div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(line.clone())));
    let exit = command.exit.map(|code| div().flex_none().text_color(rgb(RED)).child(format!("exit {}", code)));
    div().flex().items_start().gap_2().py(px(2.)).child(div().flex_none().text_color(rgb(MUTED)).child("$")).child(lines).children(exit)
  });
  div().my_1().mx(px(-PADDING)).px(px(PADDING)).py_1().bg(rgb(BAND)).text_color(rgb(TEXT)).flex().flex_col().children(rows).into_any_element()
}

// A round's result: a bar naming its verdict with its tokens then its duration, over saga's lines as printed.
fn result(round: &Round, said: Vec<String>) -> AnyElement {
  let (at, outcome) = round.ended.clone().unwrap_or_default();
  let color = match outcome.as_str() {
    "approved" => GREEN,
    "rejected" | "escalated" => RED,
    _ => MUTED,
  };
  let named = div().text_color(rgb(TEXT)).child("Result");
  let slash = div().text_color(rgb(MUTED)).child("/");
  let verdict = div().flex().gap_2().font_weight(FontWeight::SEMIBOLD).child(named).child(slash).child(div().text_color(rgb(color)).child(outcome));
  let tokens = round.tokens.map(|(new, cached)| div().child(format!("{} +{} cached", parse::compact(new), parse::compact(cached))));
  let took = div().child(agent_output::elapsed(at.saturating_sub(round.started) / 1000));
  let facts = div().flex().gap(px(14.)).text_color(rgb(MUTED)).children(tokens).child(took);
  let bar = div().flex().items_center().justify_between().h(px(30.)).px(px(PADDING)).bg(rgb(LINE)).text_size(px(SMALL_SIZE + 1.));
  let bar = bar.child(verdict).child(facts);
  let lines = div().flex().flex_col().px(px(PADDING)).py_2().children(said.into_iter().map(|line| printed_line(line, MUTED)));
  div().my_1().mx(px(-PADDING)).bg(rgb(BAND)).child(bar).child(lines).into_any_element()
}

// The agent's own lines, a diff among them drawn as a diff block and every other line exactly as printed.
fn agent_text(text: Vec<String>, into: &mut Vec<AnyElement>) {
  for piece in diff::split(&text) {
    match piece {
      Piece::Diff(rows) => into.push(diff_block::diff_block(&rows, PADDING, MONO_SIZE * MONO_ADVANCE)),
      Piece::Prose(prose) => into.extend(prose.into_iter().map(|line| printed_line(line, MUTED))),
    }
  }
}

// One round as the sidebar draws it.
fn round_view(round: Round, into: &mut Vec<AnyElement>) {
  into.push(round_row(&round));
  let mut text: Vec<String> = Vec::new();
  for item in &round.items {
    match item {
      Item::Agent(line) => text.push(line.clone()),
      Item::Commands(commands) => {
        agent_text(std::mem::take(&mut text), into);
        into.push(commands_band(commands));
      }
    }
  }
  agent_text(text, into);
  if round.ended.is_some() {
    into.push(result(&round, round.result.clone()));
  }
}

pub fn agent_sidebar(input: SidebarInput, scroll: &Scroll) -> AnyElement {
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
  let failure = input.failure.map(|failure| div().px(px(PADDING)).pt(px(PADDING)).text_color(rgb(RED)).child(String::from(failure)));
  let Some(run) = input.run else {
    // The message wraps to a width of its own, since a bare text in a flex row grows to its length and runs past the edge.
    let message = div().w(px(agent_output::empty_text_width(input.width))).whitespace_normal().text_center().child(agent_output::NO_AGENT_YET);
    let empty = div().flex_1().min_h(px(0.)).flex().items_center().justify_center().text_color(rgb(MUTED)).child(message);
    return sidebar.children(failure).child(empty).into_any_element();
  };
  let named = div()
    .flex()
    .gap_1()
    .child(div().text_color(rgb(TEXT)).child(agent_output::agent_title(run)))
    .child(div().text_color(rgb(MUTED)).child(format!("on step {}", run.step)));
  let head = div().flex_none().p(px(PADDING)).border_b_1().border_color(rgb(LINE)).child(named).child(div().text_color(rgb(MUTED)).child(run.goal.clone()));
  let mut lines: Vec<AnyElement> = Vec::new();
  for round in agent_output::rounds(&run.lines) {
    round_view(round, &mut lines);
  }
  if run.running {
    lines.push(div().mt_1().w(px(7.)).h(px(MONO_SIZE * 1.2)).bg(rgb(BLUE)).into_any_element());
  }
  // The newest line sits at the foot of the sidebar, so a short log reads from the bottom as a terminal does.
  let printed = div()
    .min_h_full()
    .flex()
    .flex_col()
    .justify_end()
    .px(px(PADDING))
    .pt(px(PADDING))
    .pb_2()
    .font_family(MONO_FAMILY)
    .font_features(FontFeatures::disable_ligatures())
    .text_size(px(MONO_SIZE))
    .line_height(px(MONO_SIZE * LINE_RATIO))
    .text_color(rgb(TEXT))
    .children(lines);
  let footer = div()
    .flex_none()
    .flex()
    .items_center()
    .h(px(FOOT_HEIGHT))
    .px(px(PADDING))
    .border_t_1()
    .border_color(rgb(LINE))
    .text_size(px(SMALL_SIZE))
    .text_color(rgb(MUTED))
    .child(agent_output::footer(run));
  // The log shrinks below its content's height, so long output scrolls rather than running under the footer.
  let log = scroll.area("agent-output", printed).flex_1().min_h(px(0.));
  let shown = sidebar.child(head).children(failure).child(log).child(footer);
  shown.into_any_element()
}

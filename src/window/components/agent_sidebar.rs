// The sidebar beside the window's left column, its full height, showing the shown saga's agent log: a top bar level
// with the tab bar, which agent runs which step and its goal, the lines the agent printed in the bundled JetBrains
// Mono, and once the run ended a footer level with the status bar.

use crate::components::agent_output;
use crate::components::agent_output::{AgentRun, Kind, Tone};
use crate::components::diff;
use crate::components::diff::Piece;
use crate::components::diff_block;
use crate::components::scroll::Scroll;
use crate::icons::GATE_PATH;
use crate::style::{BLUE, FOOT_HEIGHT, GREEN, LINE, LINE_RATIO, MONO_FAMILY, MUTED, PANEL, RED, SURFACE, TEXT, TOP_BAR_HEIGHT};
use gpui::{AnyElement, FontFeatures, FontWeight, IntoElement, ParentElement, Styled, div, px, rgb, svg};

const PADDING: f32 = 20.;
const MONO_SIZE: f32 = 12.;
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

// A command the agent ran, as a compact raised row under a terminal icon.
fn tool_row(command: String) -> AnyElement {
  let glyph = svg().path(GATE_PATH).flex_none().size(px(MONO_SIZE + 2.)).text_color(rgb(MUTED));
  let text = div().flex_1().min_w(px(0.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(rgb(TEXT)).child(command);
  div().my_1().flex().items_center().gap_2().px_2().py_1().rounded(px(4.)).bg(rgb(SURFACE)).child(glyph).child(text).into_any_element()
}

// A run of saga's own lines, under a small `SAGA` label and dimmer than the agent's text.
fn saga_block(said: Vec<String>) -> AnyElement {
  let label = div().text_size(px(SMALL_SIZE - 1.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(MUTED)).child("SAGA");
  let block = div().mt_2().pl(px(10.)).border_l_2().border_color(rgb(LINE)).opacity(0.8).flex().flex_col().child(label);
  block.children(said.into_iter().map(|line| printed_line(line, MUTED))).into_any_element()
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
  for piece in diff::split(&run.lines) {
    match piece {
      Piece::Diff(rows) => lines.push(diff_block::diff_block(&rows, PADDING, MONO_SIZE * MONO_ADVANCE)),
      Piece::Prose(prose) => {
        let mut said: Vec<String> = Vec::new();
        for line in prose {
          let kind = agent_output::kind(&line);
          if let Kind::Saga(text) = kind {
            said.push(text);
            continue;
          }
          if !said.is_empty() {
            lines.push(saga_block(std::mem::take(&mut said)));
          }
          match kind {
            Kind::Tool(command) => lines.push(tool_row(command)),
            _ => lines.push(printed_line(line, MUTED)),
          }
        }
        if !said.is_empty() {
          lines.push(saga_block(said));
        }
      }
    }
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
    .p(px(PADDING))
    .font_family(MONO_FAMILY)
    .font_features(FontFeatures::disable_ligatures())
    .text_size(px(MONO_SIZE))
    .line_height(px(MONO_SIZE * LINE_RATIO))
    .text_color(rgb(TEXT))
    .children(lines);
  let mut shown = sidebar.child(head).children(failure).child(scroll.area("agent-output", printed).flex_1());
  if let Some(kept) = agent_output::footer(run) {
    shown = shown.child(
      div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(FOOT_HEIGHT))
        .px(px(PADDING))
        .border_t_1()
        .border_color(rgb(LINE))
        .text_size(px(SMALL_SIZE))
        .text_color(rgb(MUTED))
        .child(kept),
    );
  }
  shown.into_any_element()
}

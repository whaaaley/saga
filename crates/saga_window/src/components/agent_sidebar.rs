// The sidebar beside the window's left column, its full height, showing the shown saga's agent log: a top bar level
// with the tab bar, which agent runs which step and its goal, the lines the agent printed in the bundled JetBrains
// Mono, and once the run ended a footer level with the status bar.

use crate::components::agent_output;
use crate::components::agent_output::{AgentRun, Command, Item, Round, Tone};
use crate::components::diff;
use crate::components::diff::Piece;
use crate::components::diff_block;
use crate::components::fade;
use crate::components::fade::Fill;
use crate::components::markdown;
use crate::components::markdown::{Block, Part, Span, Style};
use crate::components::scroll::Scroll;
use crate::components::section_heading;
use crate::components::shine;
use crate::parse;
use crate::style::{BAND, BLUE, CODE_RATIO, EDGE, FOOT_HEIGHT, GREEN, LINE, LINE_RATIO, MONO_FAMILY, MUTED, PANEL, RED, ROUND_GAP, SANS_FAMILY, TEXT, TOP_BAR_HEIGHT};
use gpui::{AnyElement, FontFeatures, FontWeight, IntoElement, ParentElement, Rgba, Styled, div, px, rgb};

// The space a round's row keeps below it, before whatever the round printed first.
const ROUND_FOOT: f32 = 8.;

const MONO_SIZE: f32 = 12.;
// The agent's prose, its inline code 1px smaller.
const PROSE: Sizes = Sizes { text: MONO_SIZE, code: MONO_SIZE - 1. };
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
    Tone::Approved => GREEN,
    Tone::Rejected => RED,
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
  if round.agent.as_deref() == Some("check") { String::from("CHECK") } else { format!("ROUND {}", round.number) }
}

// A round's opening row, the chapter heading's component at the sidebar's size, further below a round before it.
fn round_row(round: &Round) -> AnyElement {
  // A round from a log written before saga marked each run's start has no time to show.
  let began = (round.started > 0).then_some(round.started);
  let row = section_heading::section_heading(&round_title(round), began, MONO_SIZE, rgb(TEXT), rgb(MUTED));
  let row = if round.number > 1 { row.pt(px(ROUND_GAP)) } else { row };
  row.px(px(EDGE)).pb(px(ROUND_FOOT)).into_any_element()
}

// A band of consecutive commands, edge to edge, each after a `$` with its further lines under it and a failure's exit.
// The log's elements as they are drawn, top to bottom: bands, code blocks, diffs and results flush against each other,
// and each run of the agent's text padded 8px above and below inside its own wrapper, which spaces it from the bands around it,
// except right under a round's row, whose own foot spaces it.
#[derive(Default)]
struct Log {
  items: Vec<AnyElement>,
  // Whether the last item is a round's row, whose own foot already spaces what follows it.
  after_round: bool,
}

impl Log {
  fn push(&mut self, item: AnyElement) {
    self.items.push(item);
    self.after_round = false;
  }

  fn round(&mut self, row: AnyElement) {
    self.push(row);
    self.after_round = true;
  }

  fn band(&mut self, band: AnyElement) {
    self.push(band);
  }

  fn text(&mut self, blocks: Vec<AnyElement>) {
    if !blocks.is_empty() {
      let shown = if self.after_round { div().pb_2() } else { div().py_2() };
      self.push(shown.flex().flex_col().children(blocks).into_any_element());
    }
  }
}

// A round's commands as one full-width band.
fn commands_band(commands: &[Command]) -> AnyElement {
  let rows = commands.iter().map(|command| {
    let lines = div().flex_1().min_w(px(0.)).flex().flex_col();
    let lines = lines.children(command.lines.iter().map(|line| fade::trailing(line.clone(), Fill { background: rgb(BAND), hovered: None })));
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
    _ => MUTED,
  };
  let named = div().text_color(rgb(TEXT)).child("Result");
  let slash = div().text_color(rgb(MUTED)).child("/");
  let verdict = div().flex().font_weight(FontWeight::SEMIBOLD).child(named).child(slash.px_2()).child(div().text_color(rgb(color)).child(outcome));
  let tokens = round.tokens.map(|(new, cached)| div().child(format!("{} +{} cached", parse::compact(new), parse::compact(cached))));
  let took = div().child(agent_output::elapsed(at.saturating_sub(round.started) / 1000));
  let facts = div().flex().text_color(rgb(MUTED)).children(tokens.map(|tokens| tokens.pr(px(16.)))).child(took);
  let bar = div().flex().items_center().justify_between().h(px(FOOT_HEIGHT)).pt(px(1.)).px(px(EDGE)).bg(rgb(LINE));
  let bar = bar.text_size(px(MONO_SIZE)).line_height(px(MONO_SIZE * LINE_RATIO));
  let bar = bar.child(verdict).child(facts);
  // A round with no saga lines, as a reviewer answering with its JSON line leaves, ends at its bar.
  let lines = (!said.is_empty()).then(|| div().flex().flex_col().px(px(EDGE)).py_2().children(said.into_iter().map(|line| printed_line(line, MUTED))));
  div().bg(rgb(BAND)).child(bar).children(lines).into_any_element()
}

// The sizes a paragraph of spans draws at: its text's, and its inline code's.
pub(crate) struct Sizes {
  pub(crate) text: f32,
  pub(crate) code: f32,
}

// A run of spans as one paragraph wrapping between words, each inline code span a rounded box of its own, since a text
// run can change neither its size nor the shape of its fill.
pub(crate) fn spans(spans: Vec<Span>, weight: FontWeight, base: Rgba, sizes: Sizes) -> gpui::Div {
  let piece = |span: Span| {
    if span.style == Style::Code {
      let code = div().min_w(px(0.)).rounded(px(3.)).px(px(4.)).bg(rgb(LINE)).text_color(rgb(TEXT)).text_size(px(sizes.code));
      return code.font_family(MONO_FAMILY).font_features(FontFeatures::disable_ligatures()).child(span.text);
    }
    let text = div().whitespace_nowrap().font_family(SANS_FAMILY).font_weight(weight).text_color(base);
    let text = match span.style {
      Style::Bold => text.font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT)),
      Style::Italic => text.italic(),
      _ => text,
    };
    text.child(span.text)
  };
  // A word never shrinks, but one wider than the paragraph, as a long command, wraps inside its code box.
  let word = |pieces: Vec<Span>| div().max_w_full().flex().flex_none().items_center().children(pieces.into_iter().map(piece));
  let line = px(sizes.text * LINE_RATIO);
  div().w_full().flex().flex_wrap().items_center().text_size(px(sizes.text)).line_height(line).children(words(spans).into_iter().map(word))
}

// The spans cut into words, each ending at a space, so a word whose styles change within it stays whole.
fn words(spans: Vec<Span>) -> Vec<Vec<Span>> {
  let mut words = Vec::new();
  let mut word = Vec::new();
  for span in spans {
    // Inline code joins the word around it, since its own spaces belong to the code.
    if span.style == Style::Code {
      word.push(span);
      continue;
    }
    for part in span.text.split_inclusive(' ') {
      word.push(Span { text: String::from(part), style: span.style });
      if part.ends_with(' ') {
        words.push(std::mem::take(&mut word));
      }
    }
  }
  if !word.is_empty() {
    words.push(word);
  }
  words
}

// One block of the agent's text in the sans font: a heading brighter and larger, a list item hanging under its
// marker, and a fenced block as a full-width mono band.
fn block(block: Block) -> AnyElement {
  match block {
    Block::Line(line) => {
      let written: String = line.iter().map(|span| span.text.as_str()).collect();
      // A blank line takes half a line's height, so paragraph breaks space the text without spending a whole line.
      if written.is_empty() {
        return div().h(px(MONO_SIZE * LINE_RATIO / 2.)).into_any_element();
      }
      spans(line, FontWeight::NORMAL, rgb(tone_color(&written, MUTED)), PROSE).px(px(EDGE)).into_any_element()
    }
    Block::Heading(line) => {
      let sizes = Sizes {
        text: MONO_SIZE + 2.,
        code: ((MONO_SIZE + 2.) * CODE_RATIO).round(),
      };
      spans(line, FontWeight::SEMIBOLD, rgb(TEXT), sizes).px(px(EDGE)).pt_2().into_any_element()
    }
    Block::Item { marker, spans: line } => {
      let marker = div().flex_none().w(px(24.)).pr_2().text_color(rgb(MUTED)).child(marker);
      let text = spans(line, FontWeight::NORMAL, rgb(MUTED), PROSE).flex_1().min_w(px(0.));
      div().flex().px(px(EDGE)).font_family(SANS_FAMILY).text_color(rgb(MUTED)).child(marker).child(text).into_any_element()
    }
    Block::Code(lines) => {
      let lines = lines.into_iter().map(|line| div().whitespace_nowrap().child(if line.is_empty() { String::from(" ") } else { line }));
      div().px(px(EDGE)).py_2().bg(rgb(BAND)).text_color(rgb(TEXT)).flex().flex_col().children(lines).into_any_element()
    }
  }
}

// The agent's own lines, a diff among them drawn as a diff block and every other line exactly as printed.
fn agent_text(text: Vec<String>, into: &mut Log) {
  // Fences come first, so a fenced block holding diff lines stays one code block rather than a diff.
  for part in markdown::fenced(&text) {
    let text = match part {
      Part::Fence(code) => {
        into.band(block(Block::Code(code)));
        continue;
      }
      Part::Text(text) => text,
    };
    for piece in diff::split(&text) {
      match piece {
        Piece::Diff(rows) => into.band(diff_block::diff_block(&rows, EDGE, MONO_SIZE * MONO_ADVANCE)),
        Piece::Prose(prose) => into.text(markdown::blocks(&prose).into_iter().map(block).collect()),
      }
    }
  }
}

// One round as the sidebar draws it.
fn round_view(round: Round, into: &mut Log) {
  into.round(round_row(&round));
  let mut text: Vec<String> = Vec::new();
  for item in &round.items {
    match item {
      Item::Agent(line) => text.push(line.clone()),
      // A check's command takes the band alone and what it printed follows on the sidebar's own background.
      Item::Commands(commands) if round.agent.as_deref() == Some("check") => {
        agent_text(std::mem::take(&mut text), into);
        for command in commands {
          let (run, printed) = command.lines.split_at(command.lines.len().min(1));
          into.band(commands_band(&[Command { lines: run.to_vec(), exit: command.exit }]));
          let printed = printed.iter().map(|line| printed_line(line.clone(), MUTED));
          into.push(div().px(px(EDGE)).py_2().flex().flex_col().children(printed).into_any_element());
        }
      }
      Item::Commands(commands) => {
        agent_text(std::mem::take(&mut text), into);
        into.band(commands_band(commands));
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
  let failure = input.failure.map(|failure| div().px(px(EDGE)).pt(px(EDGE)).text_color(rgb(RED)).child(String::from(failure)));
  let Some(run) = input.run else {
    let said = input.none_kept.unwrap_or_else(|| String::from(agent_output::NO_AGENT_YET));
    // The message wraps to a width of its own, since a bare text in a flex row grows to its length and runs past the edge.
    let message = div().w(px(agent_output::empty_text_width(input.width))).whitespace_normal().text_center().child(said);
    let empty = div().flex_1().min_h(px(0.)).flex().items_center().justify_center().text_color(rgb(MUTED)).child(message);
    return sidebar.children(failure).child(empty).into_any_element();
  };
  let named = div()
    .flex()
    .child(div().text_color(rgb(TEXT)).child(agent_output::agent_title(run)))
    .child(div().pl_1().text_color(rgb(MUTED)).child(format!("on step {}", run.step)));
  let head = div().flex_none().p(px(EDGE)).border_b_1().border_color(rgb(LINE)).child(named).child(div().text_color(rgb(MUTED)).child(run.goal.clone()));
  let mut log = Log::default();
  for round in agent_output::rounds(&run.lines) {
    round_view(round, &mut log);
  }
  let lines = log.items;
  // The newest line sits at the foot of the sidebar, so a short log reads from the bottom as a terminal does.
  let printed = div()
    .min_h_full()
    .flex()
    .flex_col()
    .justify_end()
    .pt(px(EDGE))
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
    .px(px(EDGE))
    .pt(px(1.))
    .line_height(px(SMALL_SIZE * LINE_RATIO))
    .border_t_1()
    .border_color(rgb(LINE))
    .text_size(px(SMALL_SIZE))
    .text_color(rgb(MUTED))
    .child(shine::shine(agent_output::footer(run), rgb(MUTED), run.running));
  // The log shrinks below its content's height, so long output scrolls rather than running under the footer.
  let log = scroll.area("agent-output", div().size_full().child(printed)).flex_1().min_h(px(0.));
  let shown = sidebar.child(head).children(failure).child(log).child(footer);
  shown.into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Bounds, Context, Pixels, Render, Window, canvas, point, size};
  use std::cell::RefCell;
  use std::rc::Rc;

  type Seen = Rc<RefCell<Option<Bounds<Pixels>>>>;

  fn marker(seen: Seen) -> AnyElement {
    div().h(px(10.)).child(canvas(move |bounds, _, _| *seen.borrow_mut() = Some(bounds), |_, _, _, _| {}).size_full()).into_any_element()
  }

  // Where `after` puts a marker drawn right under round 2's row.
  fn under_round(cx: &mut gpui::TestAppContext, after: fn(&mut Log, AnyElement)) -> Option<f32> {
    let cx = cx.add_empty_window();
    let seen: Seen = Rc::new(RefCell::new(None));
    struct Shown(Seen, fn(&mut Log, AnyElement));
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let round = Round {
          number: 2,
          agent: None,
          started: 0,
          ended: None,
          tokens: None,
          items: Vec::new(),
          result: Vec::new(),
        };
        let mut log = Log::default();
        log.round(round_row(&round));
        (self.1)(&mut log, marker(self.0.clone()));
        div().flex().flex_col().text_size(px(MONO_SIZE)).line_height(px(MONO_SIZE * LINE_RATIO)).children(log.items)
      }
    }
    let view = seen.clone();
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(1_000.)), move |_, cx| cx.new(|_| Shown(view, after)).into_any_element());
    seen.borrow().map(|bounds| f32::from(bounds.top()))
  }

  fn round(number: usize, agent: Option<&str>) -> Round {
    Round {
      number,
      agent: agent.map(String::from),
      started: 0,
      ended: None,
      tokens: None,
      items: Vec::new(),
      result: Vec::new(),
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

  fn span(text: &str, style: Style) -> Span {
    Span { text: String::from(text), style }
  }

  #[gpui::test]
  fn inline_code_wider_than_its_paragraph_wraps_inside_it(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let seen: Seen = Rc::new(RefCell::new(None));
    struct Shown(Seen);
    impl Render for Shown {
      fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let line = vec![span("cargo test --features window --bin saga-window agent_sidebar", Style::Code)];
        div().w(px(120.)).flex().flex_col().child(spans(line, FontWeight::NORMAL, rgb(MUTED), PROSE)).child(marker(self.0.clone()))
      }
    }
    let view = seen.clone();
    cx.draw(point(px(0.), px(0.)), size(px(400.), px(1_000.)), move |_, cx| cx.new(|_| Shown(view)).into_any_element());

    let top = seen.borrow().map(|bounds| f32::from(bounds.top()));
    assert!(top.is_some_and(|top| top >= 2. * MONO_SIZE * LINE_RATIO), "{:?}", top);
  }

  #[test]
  fn a_word_whose_style_changes_within_it_stays_one_word() {
    let line = vec![span("un", Style::Plain), span("break", Style::Bold), span("able more", Style::Plain)];

    let cut = words(line);

    assert_eq!(cut, vec![vec![span("un", Style::Plain), span("break", Style::Bold), span("able ", Style::Plain)], vec![span("more", Style::Plain)]]);
  }

  #[test]
  fn inline_code_keeps_its_spaces_and_joins_the_word_around_it() {
    let line = vec![span("run ", Style::Plain), span("cargo test", Style::Code), span(". Then", Style::Plain)];

    let cut = words(line);

    assert_eq!(cut, vec![vec![span("run ", Style::Plain)], vec![span("cargo test", Style::Code), span(". ", Style::Plain)], vec![span("Then", Style::Plain)]]);
  }

  #[test]
  fn a_round_is_titled_in_capitals_as_a_chapter_is() {
    assert_eq!(round_title(&round(2, Some("reviewer"))), "ROUND 2");
    assert_eq!(round_title(&round(3, Some("check"))), "CHECK");
  }

  #[gpui::test]
  fn a_round_rows_own_padding_spaces_it_from_what_follows_so_text_and_a_band_sit_alike(cx: &mut gpui::TestAppContext) {
    let text = under_round(cx, |log, marker| log.text(vec![marker]));
    let band = under_round(cx, |log, marker| log.band(marker));

    assert_eq!(text, band);
    // Layout rounds the row's line to the pixel grid, so the gap is checked to within a pixel.
    let foot = band.map(|top| top - ROUND_GAP - MONO_SIZE * LINE_RATIO);
    assert!(foot.is_some_and(|foot| (foot - ROUND_FOOT).abs() < 1.), "{:?}", foot);
  }
}

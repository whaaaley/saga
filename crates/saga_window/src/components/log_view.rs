use crate::components::day_grid;
use crate::components::day_grid::GridInput;
use crate::components::fade;
use crate::components::fade::Fill;
use crate::components::scroll_fade;
use crate::icons::{CHECK_PATH, CHECKED_PATH, CLOCK_PATH, FIXED_PATH, RETURNED_PATH, SKIPPED_PATH};
use crate::log::{Count, Entry, Kind, LogList, LogRow};
use crate::style::{AMBER, BACKGROUND, BLUE, EDGE, FAINT, GREEN, HOVERED, LINE, LINE_RATIO, MARK_SIZE, MONO_FAMILY, MUTED, RED, TEXT};
use gpui::{AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, list, px, rgb, svg};
use std::rc::Rc;

const MARGIN: f32 = 48.;
const GAP: f32 = 14.;
const ROW_HEIGHT: f32 = 28.;
const HOUR_HEIGHT: f32 = 44.;
const TIME_WIDTH: f32 = 62.;
const NAME_WIDTH: f32 = 96.;
const TIME_SIZE: f32 = 12.;

pub(crate) type PickLine = Rc<dyn Fn(&Entry, &mut Window, &mut App)>;

pub(crate) type Live = Rc<dyn Fn(&Entry) -> bool>;

pub(crate) type Glanced = Rc<dyn Fn(&Entry) -> Option<String>>;

pub(crate) struct LogInput {
  pub(crate) narrow: bool,
  pub(crate) live: Live,
  pub(crate) glanced: Glanced,
  pub(crate) on_pick: PickLine,
  pub(crate) grid: GridInput,
}

fn face(kind: Kind) -> (&'static str, u32) {
  match kind {
    Kind::Step => (CHECK_PATH, GREEN),
    Kind::Chapter | Kind::Complete => (CHECKED_PATH, GREEN),
    Kind::Rejected => (RETURNED_PATH, RED),
    Kind::Answered => (FIXED_PATH, BLUE),
    Kind::Waiting | Kind::Stuck => (CLOCK_PATH, AMBER),
    Kind::Skipped => (SKIPPED_PATH, MUTED),
  }
}

fn text_color(kind: Kind) -> u32 {
  match kind {
    Kind::Chapter | Kind::Complete => TEXT,
    Kind::Waiting | Kind::Stuck => AMBER,
    Kind::Step | Kind::Rejected | Kind::Answered | Kind::Skipped => MUTED,
  }
}

pub(crate) fn margin(narrow: bool) -> f32 {
  if narrow { EDGE } else { MARGIN }
}

fn hour_row(index: usize, label: &str, count: Count, narrow: bool) -> Div {
  let label = String::from(label);
  let words = count.words();
  let drawn = format!("hour {}: {}", index, words);
  let row = div().debug_selector(move || drawn).flex().items_center().gap(px(EDGE)).w_full().h(px(HOUR_HEIGHT)).px(px(margin(narrow)));
  let named = format!("hour-label-{index} {label}");
  let name = div().debug_selector(move || named).text_color(rgb(TEXT)).font_weight(FontWeight::SEMIBOLD).child(label);
  let rule = div().flex_1().h(px(1.)).bg(rgb(LINE));
  let row = row.text_size(px(TIME_SIZE)).text_color(rgb(MUTED));
  row.child(name).child(rule).child(words)
}

fn entry_row(index: usize, entry: &Rc<Entry>, input: &LogInput) -> AnyElement {
  let kind = entry.said.kind;
  let live = (input.live)(entry);
  let hovered = live.then(|| (SharedString::from("log-line"), rgb(HOVERED)));
  let faded = |text: &str| {
    let fill = Fill {
      background: rgb(BACKGROUND),
      hovered: hovered.clone(),
    };
    fade::trailing(String::from(text), fill)
  };
  let clock = entry.when.to_second();
  let drawn = format!("log {}: {:?} {} | {}", index, kind, entry.name, entry.said.text);
  let timed = format!("log-time-{index} {clock}");
  let time = div()
    .debug_selector(move || timed)
    .flex_none()
    .w(px(TIME_WIDTH))
    .font_family(MONO_FAMILY)
    .text_size(px(TIME_SIZE))
    .text_color(rgb(FAINT))
    .child(clock);
  let (path, color) = face(kind);
  let mark = svg().path(path).flex_none().size(px(MARK_SIZE)).text_color(rgb(color));
  let name = faded(&entry.name);
  let text = faded(&entry.said.text).debug_selector(move || format!("log-text-{index}"));
  let glance = (input.glanced)(entry).filter(|text| !entry.said.text.starts_with(text.as_str()));
  let glance = glance.map(|text| {
    let drawn = format!("log-glance-{index} {text}");
    div().debug_selector(move || drawn).flex_none().text_size(px(TIME_SIZE)).font_weight(FontWeight::NORMAL).text_color(rgb(MUTED)).child(text)
  });
  let head = div().flex().items_center().gap(px(GAP)).h(px(ROW_HEIGHT)).child(time).child(mark);
  let line = if input.narrow {
    div().flex().flex_col().child(head.child(name.flex_1()).children(glance)).child(text.h(px(ROW_HEIGHT)))
  } else {
    head.child(name.flex_none().w(px(NAME_WIDTH))).child(text.flex_1()).children(glance)
  };
  let line = line.w_full().px(px(margin(input.narrow))).text_color(rgb(text_color(kind)));
  let line = if matches!(kind, Kind::Chapter | Kind::Complete) { line.font_weight(FontWeight::SEMIBOLD) } else { line };
  let mut line = line.id(("log-line", index)).group("log-line").debug_selector(move || drawn);
  if live {
    let (entry, on_pick) = (entry.clone(), input.on_pick.clone());
    line = line.cursor_pointer().hover(|style| style.bg(rgb(HOVERED))).on_click(move |_, window, cx| on_pick(&entry, window, cx));
  }
  line.into_any_element()
}

pub(crate) fn log_view(log: &LogList, input: LogInput) -> AnyElement {
  let side = margin(input.narrow);
  let today = format!("today: {} done", log.today.words());
  let counted = today.clone();
  let title = div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child("Log");
  let head = div().flex_none().flex().items_baseline().justify_between().px(px(side)).pt(px(if input.narrow { EDGE } else { 28. })).pb(px(EDGE));
  let head = head.child(title).child(div().debug_selector(move || counted).text_color(rgb(MUTED)).child(today));
  let rows = log.rows.clone();
  let drawn = list(log.state.clone(), move |index, _, _| match &rows[index] {
    LogRow::Grid => div().w_full().px(px(side)).pb(px(EDGE)).child(day_grid::day_grid(&input.grid)).into_any_element(),
    LogRow::Hour { label, count, .. } => hour_row(index - 1, label, *count, input.narrow).into_any_element(),
    LogRow::Entry(entry) => entry_row(index - 1, entry, &input),
  });
  let fade = scroll_fade::fade_height(f32::from(log.scroll.view().size.height));
  let area = scroll_fade::scroll_fade(log.scroll.list_area(drawn), log.scroll.scrolled(), rgb(BACKGROUND), fade).flex_1();
  div().flex_1().min_h(px(0.)).flex().flex_col().line_height(px(14. * LINE_RATIO)).child(head).child(area.pb_2()).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_skipped_step_is_muted_with_the_skip_icon() {
    assert_eq!((face(Kind::Skipped), text_color(Kind::Skipped)), ((SKIPPED_PATH, MUTED), MUTED));
  }
}

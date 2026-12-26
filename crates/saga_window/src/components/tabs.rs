use crate::animation;
use crate::components::close_button;
use crate::components::fade;
use crate::components::fade::{Fill, Shade};
use crate::components::moving;
use crate::components::scroll_fade;
use crate::icons::{BELL_PATH, CHECKED_PATH, CLOCK_PATH, LOG_PATH, ROBOT_PATH, WARNING_PATH};
use crate::style;
use crate::style::{AMBER, ATTENTION, BLUE, DING, HOVERED, LINE, LINE_RATIO, MUTED, RED, SURFACE, TEXT, TOP_BAR_HEIGHT, WAITING};
use crate::tabs::bar_shown;
use gpui::{
  AnyElement, App, Bounds, Div, ElementId, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Pixels, Rgba, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, Window, div, px, rgb, svg,
};
use std::rc::Rc;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum TabState {
  Running,
  Working,
  Quiet,
  Waits,
  Paused,
  Unstarted,
  Complete,
  Bell,
  Problem,
}

pub struct Tab {
  pub name: String,
  pub detail: String,
  pub glance: Option<String>,
  pub state: TabState,
  pub since_ding: Option<std::time::Duration>,
  pub waiting: bool,
}

pub const TAB_ICON: f32 = 16.;
const TAB_ROUNDING: f32 = 6.;
const TAB_GAPS: f32 = 8. * 2. + 8. + 4.;
const TAB_MAX: f32 = 240.;
const TAB_NAME_MIN: f32 = 72.;
const NAME_SIZE: f32 = 13.;
const NAME_LINE: f32 = 16.;
const GLANCE_SIZE: f32 = 10.;
const GLANCE_LINE: f32 = 14.;
const TAB_MIN: f32 = TAB_ICON + TAB_NAME_MIN + close_button::CLOSE_SIZE + TAB_GAPS;

#[derive(Default)]
pub struct TabScroll {
  handle: ScrollHandle,
  placed: Option<(usize, Bounds<Pixels>, Bounds<Pixels>)>,
}

impl TabScroll {
  pub fn following(&mut self, shown: Option<usize>) -> ScrollHandle {
    let place = shown.and_then(|index| Some((index, self.handle.bounds(), self.handle.bounds_for_item(index)?)));
    if let Some(index) = shown.filter(|_| place.is_none() || place != self.placed) {
      self.handle.scroll_to_item(index);
    }
    self.placed = place;
    self.handle.clone()
  }
}

fn paused(size: f32) -> AnyElement {
  let bar = || div().w(px(size * 0.2)).h(px(size * 0.7)).rounded(px(1.)).bg(rgb(MUTED));
  div().size(px(size)).flex().items_center().justify_center().gap(px(size * 0.2)).child(bar()).child(bar()).into_any_element()
}

pub fn state_icon(state: &TabState, size: f32) -> AnyElement {
  let glyph = |path: &'static str, color: u32| svg().path(path).size(px(size)).text_color(rgb(color));
  match state {
    TabState::Running => moving::spinner(size, BLUE).into_any_element(),
    TabState::Working => glyph(ROBOT_PATH, BLUE).into_any_element(),
    TabState::Quiet => glyph(ROBOT_PATH, MUTED).into_any_element(),
    TabState::Waits => glyph(CLOCK_PATH, AMBER).into_any_element(),
    TabState::Paused => paused(size),
    TabState::Complete => glyph(CHECKED_PATH, BLUE).into_any_element(),
    TabState::Bell => glyph(BELL_PATH, BLUE).into_any_element(),
    TabState::Problem => glyph(WARNING_PATH, RED).into_any_element(),
    TabState::Unstarted => div().size(px(size)).into_any_element(),
  }
}

pub struct TabFillInput {
  pub shown: bool,
  pub bell: bool,
  pub waiting: bool,
  pub step: f64,
  pub since_ding: Option<std::time::Duration>,
}

pub fn tab_fill(input: &TabFillInput) -> Option<Rgba> {
  let TabFillInput { shown, bell, waiting, step, since_ding } = input;
  if !*shown && let Some(since) = since_ding.filter(|since| *since < animation::DING_FADE) {
    let faded = since.as_secs_f32() / animation::DING_FADE.as_secs_f32();
    return Some(style::blend(rgb(DING), rgb(SURFACE), faded));
  }
  if *waiting {
    return Some(style::blend(rgb(SURFACE), rgb(WAITING), animation::pulse_level(*step)));
  }
  if *shown {
    return Some(rgb(SURFACE));
  }
  bell.then(|| style::blend(rgb(SURFACE), rgb(ATTENTION), animation::pulse_level(*step)))
}

pub fn pulses(input: &TabFillInput) -> bool {
  let dings = !input.shown && input.since_ding.is_some_and(|since| since < animation::DING_FADE);
  !dings && (input.waiting || (input.bell && !input.shown))
}

fn pulse(shade: Shade) -> impl IntoElement {
  let draw: moving::Draw = Rc::new(move |bounds, _, _, window, _| {
    window.paint_quad(gpui::fill(bounds, shade()).corner_radii(px(TAB_ROUNDING)));
  });
  moving::under(draw).absolute().top_0().left_0().size_full()
}

pub fn tab_frame(id: impl Into<ElementId>) -> Stateful<Div> {
  div().id(id).flex().items_center().gap_2().h(px(32.)).line_height(px(14. * LINE_RATIO)).rounded(px(TAB_ROUNDING))
}

pub type Picked = Rc<dyn Fn(usize, &mut Window, &mut App)>;

pub struct TabBarInput {
  pub log: SidebarToggle,
  pub tabs: Vec<Tab>,
  pub shown: Option<usize>,
  pub scroll: ScrollHandle,
  pub on_show: Picked,
  pub on_close: Picked,
}

pub type Toggled = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct SidebarToggle {
  pub open: bool,
  pub on_toggle: Toggled,
}

fn log_fill(shown: bool) -> Option<Rgba> {
  tab_fill(&TabFillInput {
    shown,
    bell: false,
    waiting: false,
    step: 0.,
    since_ding: None,
  })
}

fn log_button(toggle: SidebarToggle, tabs: usize) -> AnyElement {
  let on_toggle = toggle.on_toggle;
  let icon = svg().path(LOG_PATH).size(px(TAB_ICON)).text_color(rgb(TEXT));
  let button = tab_frame("log-button").flex_none().px(px(10.)).cursor_pointer().text_color(rgb(TEXT)).debug_selector(|| String::from("log-button"));
  let button = match log_fill(toggle.open) {
    Some(fill) => button.bg(fill),
    None => button.hover(|style| style.bg(rgb(HOVERED))),
  };
  let button = button.child(icon).child("Log").on_click(move |_, window, cx| on_toggle(window, cx));
  let line = bar_shown(tabs).then(|| div().w(px(1.)).h(px(20.)).mx_1().bg(rgb(LINE)));
  div().flex_none().flex().items_center().gap_2().child(button).children(line).into_any_element()
}

pub fn tab_bar(input: TabBarInput) -> AnyElement {
  let TabBarInput { log, tabs, shown, scroll, on_show, on_close } = input;
  let count = tabs.len();
  let log = log_button(log, count);
  let mut bar = div()
    .id("tab-bar")
    .debug_selector(|| String::from("tab-bar"))
    .flex()
    .size_full()
    .overflow_x_scroll()
    .track_scroll(&scroll)
    .items_center()
    .gap_2()
    .h_full();
  for (index, tab) in tabs.into_iter().enumerate() {
    let label = format!("{}  {}", tab.name, tab.detail);
    let detail = HighlightStyle {
      color: Some(rgb(MUTED).into()),
      ..HighlightStyle::default()
    };
    let text = StyledText::new(label.clone()).with_highlights([(tab.name.len()..label.len(), detail)]);
    let looks = TabFillInput {
      shown: Some(index) == shown,
      bell: matches!(tab.state, TabState::Bell),
      waiting: tab.waiting,
      step: animation::animation_step(),
      since_ding: tab.since_ding,
    };
    let still = tab_fill(&looks).filter(|_| !pulses(&looks));
    let shade: Option<Shade> = pulses(&looks).then(|| {
      let shade = move || {
        let step = animation::animation_step();
        tab_fill(&TabFillInput { step, ..looks }).unwrap_or(rgb(style::BACKGROUND))
      };
      Rc::new(shade) as Shade
    });
    let hovered = (Some(index) != shown).then(|| (SharedString::from("tab"), rgb(HOVERED)));
    let background = still.unwrap_or(rgb(style::BACKGROUND));
    let faded = |text: AnyElement| match shade.clone() {
      Some(shade) => fade::trailing_pulse(text, shade, hovered.clone()),
      None => fade::trailing(text, Fill { background, hovered: hovered.clone() }),
    };
    let name = faded(text.into_any_element()).text_color(rgb(TEXT));
    let words = div().flex().flex_col().min_w(px(0.));
    let words = match tab.glance {
      Some(glance) => {
        let drawn = format!("tab-glance-{index} {glance}");
        let glance = faded(glance.into_any_element()).debug_selector(move || drawn).text_color(rgb(MUTED));
        let name = name.text_size(px(NAME_SIZE)).line_height(px(NAME_LINE));
        words.child(name).child(glance.text_size(px(GLANCE_SIZE)).line_height(px(GLANCE_LINE)))
      }
      None => words.child(name),
    };
    let close_picked = on_close.clone();
    let close = (count > 1).then(|| close_button::close_button(("close", index), move |window, cx| close_picked(index, window, cx)).debug_selector(move || format!("close-{index}")));
    let show_picked = on_show.clone();
    let mut button = tab_frame(("tab", index))
      .group("tab")
      .relative()
      .children(shade.map(pulse))
      .flex_initial()
      .debug_selector(move || format!("tab-{index}"))
      .min_w(px(TAB_MIN))
      .max_w(px(TAB_MAX))
      .pl_2()
      .pr_1()
      .child(div().flex_none().child(state_icon(&tab.state, TAB_ICON)))
      .child(words)
      .children(close)
      .on_click(move |_, window, cx| show_picked(index, window, cx));
    if let Some(fill) = still {
      button = button.bg(fill);
    }
    if Some(index) != shown {
      button = button.hover(|style| style.bg(rgb(HOVERED)));
    }
    bar = bar.child(button);
  }
  let area = div().relative().flex_1().min_w(px(0.)).h_full().child(bar).child(scroll_fade::side_fades(scroll, rgb(style::BACKGROUND)));
  let row = div().flex().flex_none().w_full().items_center().gap_2().px_2().h(px(TOP_BAR_HEIGHT)).border_b_1().border_color(rgb(LINE));
  row.child(log).child(area).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::animation::{DING_FADE, PULSE_STEPS};
  use gpui::AppContext;
  use std::time::Duration;

  fn unseen(bell: bool, step: f64, since_ding: Option<Duration>) -> TabFillInput {
    TabFillInput {
      shown: false,
      bell,
      waiting: false,
      step,
      since_ding,
    }
  }

  fn waiting(shown: bool, step: f64) -> TabFillInput {
    TabFillInput {
      shown,
      bell: false,
      waiting: true,
      step,
      since_ding: None,
    }
  }

  #[test]
  fn the_shown_tab_fills_its_surface_whatever_rings_in_it() {
    let input = TabFillInput {
      shown: true,
      bell: true,
      waiting: false,
      step: PULSE_STEPS / 2.,
      since_ding: Some(Duration::ZERO),
    };

    assert_eq!(tab_fill(&input), Some(rgb(SURFACE)));
  }

  #[test]
  fn an_unseen_tab_with_no_bell_or_ding_has_no_fill() {
    assert_eq!(tab_fill(&unseen(false, PULSE_STEPS / 2., None)), None);
  }

  #[test]
  fn a_belled_tab_starts_its_pulse_at_its_surface() {
    assert_eq!(tab_fill(&unseen(true, 0., None)), Some(rgb(SURFACE)));
  }

  #[test]
  fn a_belled_tab_peaks_its_pulse_at_attention_orange() {
    assert_eq!(tab_fill(&unseen(true, PULSE_STEPS / 2., None)), Some(rgb(ATTENTION)));
  }

  #[test]
  fn a_ding_turns_an_unseen_tab_blue_at_once() {
    assert_eq!(tab_fill(&unseen(false, 0., Some(Duration::ZERO))), Some(rgb(DING)));
  }

  #[test]
  fn a_ding_has_faded_to_the_surface_just_before_ding_fade_ends() {
    let bytes = |color: Rgba| [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u32);
    let fill = tab_fill(&unseen(false, 0., Some(DING_FADE - Duration::from_millis(1)))).map(bytes);

    assert_eq!(fill, Some(bytes(rgb(SURFACE))));
  }

  #[test]
  fn a_ding_on_a_belled_tab_shows_blue_over_the_pulse() {
    assert_eq!(tab_fill(&unseen(true, PULSE_STEPS / 2., Some(Duration::ZERO))), Some(rgb(DING)));
  }

  #[test]
  fn a_ding_on_a_belled_tab_fades_to_the_surface_not_the_pulse() {
    let bytes = |color: Rgba| [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u32);
    let fill = tab_fill(&unseen(true, PULSE_STEPS / 2., Some(DING_FADE - Duration::from_millis(1)))).map(bytes);

    assert_eq!(fill, Some(bytes(rgb(SURFACE))));
  }

  #[test]
  fn a_tab_waiting_on_the_user_peaks_its_pulse_at_waiting_amber_even_while_shown() {
    let drawn = (tab_fill(&waiting(true, PULSE_STEPS / 2.)), tab_fill(&waiting(false, PULSE_STEPS / 2.)));

    assert_eq!(drawn, (Some(rgb(WAITING)), Some(rgb(WAITING))));
  }

  #[test]
  fn a_tab_waiting_on_the_user_starts_its_pulse_at_its_surface() {
    assert_eq!(tab_fill(&waiting(false, 0.)), Some(rgb(SURFACE)));
  }

  #[test]
  fn a_belled_tab_pulses_again_once_its_ding_has_faded() {
    assert_eq!(tab_fill(&unseen(true, PULSE_STEPS / 2., Some(DING_FADE))), Some(rgb(ATTENTION)));
  }

  fn log_closed() -> SidebarToggle {
    SidebarToggle { open: false, on_toggle: Rc::new(|_, _| {}) }
  }

  struct LongAndShort;

  impl gpui::Render for LongAndShort {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      let tab = |name: &str| Tab {
        name: String::from(name),
        detail: String::new(),
        glance: None,
        state: TabState::Running,
        since_ding: None,
        waiting: false,
      };
      let tabs = tab_bar(TabBarInput {
        log: log_closed(),
        tabs: vec![tab(&"Export every report to CSV ".repeat(8)), tab("Export")],
        shown: Some(0),
        scroll: ScrollHandle::new(),
        on_show: Rc::new(|_, _, _| {}),
        on_close: Rc::new(|_, _, _| {}),
      });
      div().w(px(700.)).child(tabs)
    }
  }

  #[gpui::test]
  fn a_long_name_leaves_a_short_one_its_room(cx: &mut gpui::TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| LongAndShort);
    cx.run_until_parked();

    let long = cx.debug_bounds("tab-0").unwrap().size.width;
    let short = cx.debug_bounds("tab-1").unwrap().size.width;

    assert_eq!(long, px(TAB_MAX));
    assert!(short > px(TAB_MIN) && short < long);
  }

  #[test]
  fn a_tab_pulses_while_it_waits_or_rings_unseen_once_its_ding_has_faded() {
    let dinged = |since: Duration| TabFillInput {
      since_ding: Some(since),
      ..waiting(false, 0.)
    };
    let ringing = |shown: bool| TabFillInput { shown, ..unseen(true, 0., None) };
    let looks = [waiting(false, 0.), waiting(true, 0.), dinged(Duration::ZERO), dinged(DING_FADE), ringing(false), ringing(true), unseen(false, 0., None)];

    assert_eq!(looks.map(|look| pulses(&look)), [true, true, false, true, true, false, false]);
  }

  struct Waiting {
    drawn: Rc<std::cell::Cell<usize>>,
    marks: moving::Marks,
    name: String,
  }

  impl gpui::Render for Waiting {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      self.drawn.set(self.drawn.get() + 1);
      let waits = Tab {
        name: self.name.clone(),
        detail: String::new(),
        glance: None,
        state: TabState::Unstarted,
        since_ding: None,
        waiting: true,
      };
      let bar = tab_bar(TabBarInput {
        log: log_closed(),
        tabs: vec![waits],
        shown: None,
        scroll: ScrollHandle::new(),
        on_show: Rc::new(|_, _, _| {}),
        on_close: Rc::new(|_, _, _| {}),
      });
      div().w(px(700.)).child(moving::opened(self.marks.clone())).child(bar).child(moving::closed())
    }
  }

  struct Layers {
    bar: gpui::Entity<Waiting>,
    under: gpui::Entity<moving::Moving>,
    over: gpui::Entity<moving::Moving>,
  }

  impl gpui::Render for Layers {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      let bar = self.bar.clone().cached(gpui::StyleRefinement::default().size_full());
      div().size_full().relative().child(self.under.clone()).child(bar).child(self.over.clone())
    }
  }

  fn frames_of_a_waiting_tab(name: String, cx: &mut gpui::TestAppContext) -> ([usize; 3], usize) {
    let drawn = Rc::new(std::cell::Cell::new(0));
    let counted = drawn.clone();
    let (_, cx) = cx.add_window_view(move |_, cx| {
      let marks = moving::Marks::default();
      let kept = vec![marks.clone()];
      Layers {
        bar: cx.new(|_| Waiting { drawn: counted, marks, name }),
        under: cx.new(|_| moving::Moving::new(moving::Layer::Under, kept.clone())),
        over: cx.new(|_| moving::Moving::new(moving::Layer::Over, kept)),
      }
    });
    cx.run_until_parked();
    let first = drawn.get();
    let asked = [(); 3].map(|()| {
      let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
      cx.run_until_parked();
      asked
    });
    (asked, drawn.get() - first)
  }

  #[gpui::test]
  fn a_waiting_tab_pulses_on_every_frame_without_the_bar_drawn_again(cx: &mut gpui::TestAppContext) {
    assert_eq!(frames_of_a_waiting_tab(String::from("Export"), cx), ([1; 3], 0));
  }

  #[gpui::test]
  fn a_waiting_tab_s_long_name_fades_into_its_pulse_on_every_frame(cx: &mut gpui::TestAppContext) {
    assert_eq!(frames_of_a_waiting_tab("Export every report to CSV ".repeat(8), cx), ([2; 3], 0));
  }

  struct Edges {
    scroll: ScrollHandle,
    marks: moving::Marks,
    count: usize,
  }

  impl gpui::Render for Edges {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      let tab = |_| Tab {
        name: String::from("Export"),
        detail: String::new(),
        glance: Some(String::from("Checking step 2")),
        state: TabState::Paused,
        since_ding: None,
        waiting: false,
      };
      let bar = tab_bar(TabBarInput {
        log: log_closed(),
        tabs: (0..self.count).map(tab).collect(),
        shown: None,
        scroll: self.scroll.clone(),
        on_show: Rc::new(|_, _, _| {}),
        on_close: Rc::new(|_, _, _| {}),
      });
      div().w(px(700.)).child(moving::opened(self.marks.clone())).child(bar).child(moving::closed())
    }
  }

  fn faded_edges(count: usize, scrolled: f32, cx: &mut gpui::TestAppContext) -> Vec<(moving::From, f32)> {
    let (scroll, marks) = (ScrollHandle::new(), moving::Marks::default());
    let (held, kept) = (scroll.clone(), marks.clone());
    let (root, cx) = cx.add_window_view(move |_, _| Edges { scroll: held, marks: kept, count });
    cx.run_until_parked();
    let reach = scroll.max_offset().x;
    scroll.set_offset(gpui::point(-reach * scrolled, px(0.)));
    root.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    moving::fades(&marks)
  }

  #[gpui::test]
  fn the_bar_fades_only_where_tabs_run_past_it(cx: &mut gpui::TestAppContext) {
    let (left, right) = ((moving::From::Left, 1.), (moving::From::Right, 1.));

    assert_eq!(faded_edges(2, 0., cx), []);
    assert_eq!(faded_edges(12, 0., cx), [right]);
    assert_eq!(faded_edges(12, 0.5, cx), [left, right]);
    assert_eq!(faded_edges(12, 1., cx), [left]);
  }

  #[test]
  fn the_log_button_is_filled_as_a_tab_is_and_never_blue() {
    assert_eq!((log_fill(true), log_fill(false)), (tab_fill(&TabFillInput { shown: true, ..unseen(false, 0., None) }), tab_fill(&unseen(false, 0., None))));
  }
}

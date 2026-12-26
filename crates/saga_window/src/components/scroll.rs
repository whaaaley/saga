use gpui::{App, Bounds, Div, ElementId, InteractiveElement, List, ListOffset, ListState, ParentElement, Pixels, Rgba, ScrollEvent, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, point, px};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

const WHEEL_TIME: Duration = Duration::from_millis(150);
const FOLLOW_TIME: Duration = Duration::from_millis(300);
const GLIDE_PER_PIXEL: f32 = 0.00025;
const LONGEST_GLIDE: Duration = Duration::from_millis(900);
pub const FAST_SCROLL: f32 = 5.;
const THUMB_INSET: f32 = 4.;

#[derive(Clone)]
enum Goal {
  At(f32),
  Foot,
  Row(ListState, usize),
}

#[derive(Clone)]
struct Glide {
  goal: Goal,
  to: Option<f32>,
  left: f32,
  started: Instant,
  duration: Duration,
}

#[derive(Clone)]
enum Track {
  Div(ScrollHandle),
  List(ListState),
}

#[derive(Clone)]
pub struct Scroll {
  track: Track,
  glide: Rc<RefCell<Option<Glide>>>,
  shown: Rc<Cell<Option<f32>>>,
  turned: Rc<Cell<bool>>,
  thumb: Rgba,
}

fn notch(delta: f32, alt: bool) -> f32 {
  if alt { delta * FAST_SCROLL } else { delta }
}

fn glide_time(distance: f32) -> Duration {
  (FOLLOW_TIME + Duration::from_secs_f32(distance.abs() * GLIDE_PER_PIXEL)).min(LONGEST_GLIDE)
}

fn aim(goal: &Goal, view: f32, overflow: f32) -> f32 {
  match goal {
    Goal::At(to) => *to,
    Goal::Foot => overflow,
    Goal::Row(rows, index) => {
      let (top, height) = row_place(rows, *index);
      (top + height / 2. - view / 2.).clamp(0., overflow.max(0.))
    }
  }
}

fn row_place(rows: &ListState, index: usize) -> (f32, f32) {
  let read_from = rows.logical_scroll_top();
  rows.scroll_to(ListOffset { item_ix: index, offset_in_item: px(0.) });
  let top = -f32::from(rows.scroll_px_offset_for_scrollbar().y);
  let height = rows.bounds_for_item(index).map_or(0., |row| f32::from(row.size.height));
  rows.scroll_to(read_from);
  (top, height)
}

fn left_at(progress: f32) -> f32 {
  (1. - progress.clamp(0., 1.)).powi(3)
}

impl Scroll {
  pub fn new(thumb: Rgba) -> Scroll {
    Scroll::tracking(Track::Div(ScrollHandle::new()), thumb)
  }

  pub fn over_list(state: ListState, thumb: Rgba) -> Scroll {
    Scroll::tracking(Track::List(state), thumb)
  }

  fn tracking(track: Track, thumb: Rgba) -> Scroll {
    Scroll {
      track,
      glide: Rc::default(),
      shown: Rc::new(Cell::new(None)),
      turned: Rc::new(Cell::new(false)),
      thumb,
    }
  }

  pub fn scrolled(&self) -> f32 {
    match &self.track {
      Track::Div(handle) => -f32::from(handle.offset().y),
      Track::List(state) => (-f32::from(state.scroll_px_offset_for_scrollbar().y)).min(self.overflow()),
    }
  }

  pub fn overflow(&self) -> f32 {
    match &self.track {
      Track::Div(handle) => f32::from(handle.max_offset().y),
      Track::List(state) => f32::from(state.max_offset_for_scrollbar().y),
    }
  }

  pub fn view(&self) -> Bounds<Pixels> {
    match &self.track {
      Track::Div(handle) => handle.bounds(),
      Track::List(state) => state.viewport_bounds(),
    }
  }

  pub fn item(&self, index: usize) -> Option<Bounds<Pixels>> {
    match &self.track {
      Track::Div(handle) => handle.bounds_for_item(index),
      Track::List(state) => state.bounds_for_item(index).or_else(|| resting_item(state, index)),
    }
  }

  pub fn turned(&self) -> bool {
    self.turned.get()
  }

  /// Whether the user, and not the list itself, moved the view last.
  pub fn set_turned(&self, turned: bool) {
    self.turned.set(turned);
  }

  pub fn take_turned(&self) -> bool {
    self.turned.replace(false)
  }

  /// Whether the user moved the view since this was last asked, told once the glide that took it there has ended.
  pub fn take_ended_turn(&self) -> bool {
    self.glide.borrow().is_none() && self.take_turned()
  }

  pub fn landing(&self) -> f32 {
    self.glide.borrow().as_ref().map_or_else(|| self.scrolled(), |glide| self.aimed(&glide.goal))
  }

  fn aimed(&self, goal: &Goal) -> f32 {
    aim(goal, f32::from(self.view().size.height), self.overflow())
  }

  pub fn jump(&self, distance: f32) {
    self.turned.set(true);
    self.hold(distance);
  }

  pub fn hold(&self, distance: f32) {
    self.glide.take();
    self.set(distance);
  }

  pub fn glide(&self, distance: f32, window: &mut Window, cx: &App) {
    self.turned.set(true);
    self.start(distance, glide_time(distance - self.scrolled()), window, cx);
  }

  pub fn glide_to_row(&self, rows: &ListState, index: usize, window: &mut Window, cx: &App) {
    self.turned.set(true);
    self.start_toward(Goal::Row(rows.clone(), index), glide_time, window, cx);
  }

  pub fn follow(&self, distance: f32, window: &mut Window, cx: &App) {
    if (self.landing() - distance).abs() >= 1. {
      self.start(distance, glide_time(distance - self.scrolled()), window, cx);
    }
  }

  pub fn area(&self, id: &str, content: Div) -> Div {
    let Track::Div(handle) = &self.track else { return div() };
    let content = content.id(ElementId::Name(id.to_string().into())).overflow_y_scroll().track_scroll(handle);
    self.overlaid(self.gliding(content))
  }

  pub fn list_area(&self, list: List) -> Div {
    self.overlaid(self.gliding(list.size_full()))
  }

  fn gliding(&self, scrolling: impl gpui::IntoElement) -> Div {
    let wheel = self.wheel();
    let listener = move |event: &ScrollEvent, window: &mut Window, cx: &mut App| wheel(event.delta.precise(), event.modifiers.alt, window, cx);
    div().size_full().flex().flex_col().on_scroll(listener).child(scrolling)
  }

  fn overlaid(&self, content: impl gpui::IntoElement) -> Div {
    let mut area = div().relative().min_h(px(0.)).child(content);
    let scrolled = self.scrolled();
    let overflow = self.overflow();
    if overflow > 0.5 {
      let height = f32::from(self.view().size.height);
      let content = height + overflow;
      let track = height - THUMB_INSET * 2.;
      let top = THUMB_INSET + scrolled / content * track;
      let length = track * height / content;
      let thumb = div().absolute().right(px(THUMB_INSET)).w(px(4.)).rounded_full().bg(self.thumb).top(px(top)).h(px(length));
      area = area.child(thumb);
    }
    area
  }

  fn set(&self, distance: f32) {
    match &self.track {
      Track::Div(handle) => handle.set_offset(point(handle.offset().x, px(-distance))),
      Track::List(state) => state.set_offset_from_scrollbar(point(px(0.), px(-distance))),
    }
  }

  fn start(&self, distance: f32, duration: Duration, window: &mut Window, cx: &App) {
    let goal = if distance >= self.overflow() - 0.5 { Goal::Foot } else { Goal::At(distance) };
    self.start_toward(goal, |_| duration, window, cx);
  }

  fn start_toward(&self, goal: Goal, duration: impl Fn(f32) -> Duration, window: &mut Window, cx: &App) {
    let duration = duration(self.aimed(&goal) - self.scrolled());
    let glide = Glide {
      goal,
      to: None,
      left: 1.,
      started: cx.background_executor().now(),
      duration,
    };
    let moving = self.glide.replace(Some(glide)).is_some();
    if !moving {
      let scroll = self.clone();
      window.on_next_frame(move |window, cx| scroll.step(window, cx));
    }
  }

  fn step(&self, window: &mut Window, cx: &mut App) {
    let Some(glide) = self.glide.take() else { return };
    let progress = cx.background_executor().now().duration_since(glide.started).as_secs_f32() / glide.duration.as_secs_f32();
    let left = left_at(progress);
    let to = self.aimed(&glide.goal);
    let still_off = if left > 0. { (to - self.scrolled()) * left / glide.left } else { 0. };
    self.set(to - still_off);
    window.refresh();
    let settled = glide.to.is_some_and(|before| (to - before).abs() < 0.5);
    if progress >= 1. && settled {
      return;
    }
    self.glide.replace(Some(Glide { left, to: Some(to), ..glide }));
    let scroll = self.clone();
    window.on_next_frame(move |window, cx| scroll.step(window, cx));
  }

  fn wheel(&self) -> impl Fn(bool, bool, &mut Window, &mut App) + 'static {
    self.shown.set(Some(self.scrolled()));
    let scroll = self.clone();
    move |precise, alt, window, cx| {
      scroll.turned.set(true);
      if precise {
        scroll.glide.take();
        scroll.shown.set(Some(scroll.scrolled()));
        return;
      }
      let jumped = scroll.scrolled();
      let shown = match scroll.shown.get() {
        Some(shown) => shown,
        None => jumped,
      };
      let delta = notch(jumped - shown, alt);
      if delta == 0. {
        return;
      }
      if scroll.overflow() <= 0. {
        return;
      }
      let base = match scroll.glide.borrow().as_ref() {
        Some(glide) => scroll.aimed(&glide.goal),
        None => shown,
      };
      let target = (base + delta).clamp(0., scroll.overflow());
      scroll.set(shown);
      scroll.shown.set(Some(shown));
      scroll.start(target, WHEEL_TIME, window, cx);
    }
  }
}

fn resting_item(state: &ListState, index: usize) -> Option<Bounds<Pixels>> {
  let end = state.logical_scroll_top();
  if index >= state.item_count() || end.item_ix < state.item_count() {
    return None;
  }
  let view = state.viewport_bounds();
  state.scroll_to(ListOffset { item_ix: index, offset_in_item: px(0.) });
  let (row, last) = (state.bounds_for_item(index), state.bounds_for_item(state.item_count() - 1));
  state.scroll_to(end);
  let (row, last) = (row?, last?);
  let row = Bounds::new(point(row.left(), row.top() + view.bottom() - last.bottom()), row.size);
  Some(row).filter(|row| row.bottom() > view.top())
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Context, IntoElement, ListAlignment, Render, TestAppContext, VisualTestContext, list};

  const VIEW: f32 = 400.;
  const TALL: f32 = 90.;
  const GUESS: f32 = 36.;

  struct Rows {
    state: ListState,
    scroll: Scroll,
  }

  impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let rows = list(self.state.clone(), |_, _, _| div().w_full().h(px(TALL)).into_any_element());
      div().size_full().child(self.scroll.list_area(rows).size_full())
    }
  }

  fn rows_read_from(first: usize, cx: &mut TestAppContext) -> (ListState, Scroll, &mut VisualTestContext) {
    let state = ListState::new(200, ListAlignment::Top, px(200.));
    state.scroll_to(ListOffset { item_ix: first, offset_in_item: px(0.) });
    rows_of(state, cx)
  }

  fn rows_of(state: ListState, cx: &mut TestAppContext) -> (ListState, Scroll, &mut VisualTestContext) {
    let scroll = Scroll::over_list(state.clone(), gpui::rgb(0));
    let (rows, drawn) = (state.clone(), scroll.clone());
    let bounds = Bounds::new(point(px(0.), px(0.)), gpui::size(px(300.), px(VIEW)));
    let options = gpui::WindowOptions {
      window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
      ..Default::default()
    };
    let window = cx.update(|cx| cx.open_window(options, |_, cx| cx.new(|_| Rows { state: rows, scroll: drawn }))).expect("a window");
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.run_until_parked();
    let _ = state.clone().with_uniform_item_height(px(GUESS));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    (state, scroll, cx)
  }

  fn first_rows_while_gliding(state: &ListState, scroll: &Scroll, target: usize, cx: &mut VisualTestContext) -> Vec<f32> {
    first_rows_at(Duration::from_millis(8), state, scroll, target, cx)
  }

  fn first_rows_at(frame: Duration, state: &ListState, scroll: &Scroll, target: usize, cx: &mut VisualTestContext) -> Vec<f32> {
    let read = |state: &ListState| {
      let top = state.logical_scroll_top();
      top.item_ix as f32 + f32::from(top.offset_in_item) / TALL
    };
    let mut seen = vec![read(state)];
    cx.update(|window, cx| scroll.glide_to_row(state, target, window, cx));
    while scroll.glide.borrow().is_some() {
      cx.executor().advance_clock(frame);
      cx.update(|window, cx| window.simulate_next_frame(cx));
      cx.run_until_parked();
      seen.push(read(state));
    }
    seen
  }

  #[gpui::test]
  fn a_list_resting_at_its_end_knows_where_the_rows_in_view_are(cx: &mut TestAppContext) {
    for (rows, first) in [(3, 0), (200, 196)] {
      let (state, scroll, _) = rows_of(ListState::new(rows, ListAlignment::Bottom, px(200.)), cx);

      let tops = [first, rows - 1].map(|row| scroll.item(row).map(|row| f32::from(row.top())));
      assert_eq!(tops, [Some(VIEW - TALL * (rows - first) as f32), Some(VIEW - TALL)]);
      assert_eq!((state.logical_scroll_top().item_ix, scroll.scrolled()), (rows, scroll.overflow()));
    }
  }

  #[gpui::test]
  fn a_list_resting_at_its_end_has_no_place_for_a_row_out_of_view(cx: &mut TestAppContext) {
    let (_, scroll, _) = rows_of(ListState::new(200, ListAlignment::Bottom, px(200.)), cx);

    assert_eq!([100, 194, 200].map(|row| scroll.item(row)), [None; 3]);
  }

  #[gpui::test]
  fn a_row_above_the_view_never_measured_is_glided_to_and_lands_centered(cx: &mut TestAppContext) {
    let (state, scroll, cx) = rows_read_from(150, cx);

    let seen = first_rows_while_gliding(&state, &scroll, 100, cx);

    assert!(seen.len() > 5, "{:?}", seen);
    assert!(seen.windows(2).all(|pair| pair[1] <= pair[0]), "the list went back on its way: {:?}", seen);
    assert!(seen.windows(2).all(|pair| pair[0] - pair[1] < 25.), "the list jumped: {:?}", seen);
    let row = scroll.item(100).expect("the row is in view");
    assert!((f32::from(row.center().y) - VIEW / 2.).abs() < 1., "the row landed at {:?}", row);
  }

  #[gpui::test]
  fn a_row_below_the_view_never_measured_lands_centered_too(cx: &mut TestAppContext) {
    let (state, scroll, cx) = rows_read_from(0, cx);

    let seen = first_rows_while_gliding(&state, &scroll, 60, cx);

    assert!(seen.windows(2).all(|pair| pair[1] >= pair[0]), "the list went back on its way: {:?}", seen);
    let row = scroll.item(60).expect("the row is in view");
    assert!((f32::from(row.center().y) - VIEW / 2.).abs() < 1., "the row landed at {:?}", row);
  }

  #[gpui::test]
  fn the_first_and_the_last_row_land_at_the_ends_of_the_list(cx: &mut TestAppContext) {
    let (state, scroll, cx) = rows_read_from(150, cx);

    first_rows_while_gliding(&state, &scroll, 199, cx);
    let at_the_foot = scroll.overflow() - scroll.scrolled();
    first_rows_while_gliding(&state, &scroll, 0, cx);

    assert!(at_the_foot.abs() < 1., "{} short of the foot", at_the_foot);
    assert_eq!(scroll.scrolled(), 0.);
  }

  #[gpui::test]
  fn a_notch_of_the_wheel_glides_from_where_the_list_was_to_its_place(cx: &mut TestAppContext) {
    let (_, scroll, cx) = rows_read_from(0, cx);

    cx.simulate_event(ScrollEvent {
      position: point(px(150.), px(VIEW / 2.)),
      delta: gpui::ScrollDelta::Lines(point(0., -3.)),
      ..Default::default()
    });
    let (from, goal) = (scroll.scrolled(), scroll.landing());
    let mut seen = vec![from];
    while scroll.glide.borrow().is_some() {
      cx.executor().advance_clock(Duration::from_millis(8));
      cx.update(|window, cx| window.simulate_next_frame(cx));
      cx.run_until_parked();
      seen.push(scroll.scrolled());
    }

    assert!(from == 0. && goal > 0., "from {} to {}", from, goal);
    assert!(seen.len() > 5 && seen.windows(2).all(|pair| pair[1] >= pair[0]), "{:?}", seen);
    assert!((scroll.scrolled() - goal).abs() < 1., "{} instead of {}", scroll.scrolled(), goal);
  }

  #[gpui::test]
  fn a_glide_lands_in_its_place_however_slow_its_frames_are(cx: &mut TestAppContext) {
    for frame in [50, 150, 400, 2_000].map(Duration::from_millis) {
      let (state, scroll, cx) = rows_read_from(150, cx);

      first_rows_at(frame, &state, &scroll, 199, cx);
      let foot = scroll.overflow() - scroll.scrolled();
      first_rows_at(frame, &state, &scroll, 100, cx);
      let row = scroll.item(100).map(|row| f32::from(row.center().y) - VIEW / 2.);
      first_rows_at(frame, &state, &scroll, 0, cx);

      assert!(foot.abs() < 1., "{:?} a frame: {} short of the foot", frame, foot);
      assert!(row.is_some_and(|off| off.abs() < 1.), "{:?} a frame: row 100 is {:?} off the center", frame, row);
      assert_eq!(scroll.scrolled(), 0.);
    }
  }

  #[test]
  fn a_glide_aimed_at_the_foot_follows_it_as_rows_measured_below_move_it() {
    assert_eq!(aim(&Goal::Foot, 400., 860.), 860.);
  }

  #[test]
  fn a_glide_aimed_above_the_foot_keeps_its_place_as_the_foot_moves() {
    assert_eq!(aim(&Goal::At(300.), 400., 860.), 300.);
  }

  #[test]
  fn a_glide_only_moves_forward_from_its_start_to_its_end() {
    let path: Vec<f32> = (0..=20).map(|step| left_at(step as f32 / 20.)).collect();

    assert_eq!((path[0], path[20]), (1., 0.));
    assert!(path.windows(2).all(|pair| pair[1] < pair[0]), "{:?}", path);
  }

  #[test]
  fn a_glide_has_some_way_left_until_its_time_is_up() {
    assert!(left_at(1_f32.next_down()) > 0.);
  }

  #[test]
  fn a_short_glide_runs_the_follow_time() {
    assert_eq!(glide_time(0.), FOLLOW_TIME);
  }

  #[test]
  fn a_longer_glide_runs_longer_whichever_way_it_goes() {
    assert!(glide_time(2_000.) > glide_time(200.));
    assert_eq!(glide_time(-2_000.), glide_time(2_000.));
  }

  #[test]
  fn no_glide_runs_past_the_longest_glide() {
    assert_eq!(glide_time(1_000_000.), LONGEST_GLIDE);
  }

  #[test]
  fn a_notch_with_alt_held_glides_fast_scroll_times_as_far() {
    assert_eq!(notch(40., true), 40. * FAST_SCROLL);
  }

  #[test]
  fn a_notch_without_alt_glides_its_own_distance() {
    assert_eq!(notch(40., false), 40.);
  }
}

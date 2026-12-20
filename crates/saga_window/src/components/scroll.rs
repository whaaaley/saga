use gpui::{App, Bounds, Div, ElementId, InteractiveElement, List, ListState, ParentElement, Pixels, Rgba, ScrollEvent, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, point, px};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const WHEEL_TIME: Duration = Duration::from_millis(150);
const FOLLOW_TIME: Duration = Duration::from_millis(300);
const GLIDE_PER_PIXEL: f32 = 0.00025;
const LONGEST_GLIDE: Duration = Duration::from_millis(900);
pub const FAST_SCROLL: f32 = 5.;
const THUMB_INSET: f32 = 4.;

#[derive(Clone, Copy)]
struct Glide {
  from: f32,
  to: f32,
  foot: bool,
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
  glide: Rc<Cell<Option<Glide>>>,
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

fn aim(to: f32, foot: bool, overflow: f32) -> f32 {
  if foot { overflow } else { to }
}

fn ease_out(progress: f32) -> f32 {
  let progress = progress.clamp(0., 1.);
  1. - (1. - progress).powi(3)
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
      glide: Rc::new(Cell::new(None)),
      shown: Rc::new(Cell::new(None)),
      turned: Rc::new(Cell::new(false)),
      thumb,
    }
  }

  pub fn scrolled(&self) -> f32 {
    match &self.track {
      Track::Div(handle) => -f32::from(handle.offset().y),
      Track::List(state) => -f32::from(state.scroll_px_offset_for_scrollbar().y),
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
      Track::List(state) => state.bounds_for_item(index),
    }
  }

  pub fn turned(&self) -> bool {
    self.turned.get()
  }

  pub fn take_turned(&self) -> bool {
    self.turned.replace(false)
  }

  pub fn landing(&self) -> f32 {
    self.glide.get().map_or_else(|| self.scrolled(), |glide| aim(glide.to, glide.foot, self.overflow()))
  }

  pub fn jump(&self, distance: f32) {
    self.turned.set(true);
    self.hold(distance);
  }

  pub fn hold(&self, distance: f32) {
    self.glide.set(None);
    self.set(distance);
  }

  pub fn glide(&self, distance: f32, window: &mut Window) {
    self.turned.set(true);
    self.start(distance, glide_time(distance - self.scrolled()), window);
  }

  pub fn follow(&self, distance: f32, window: &mut Window) {
    if (self.landing() - distance).abs() >= 1. {
      self.start(distance, glide_time(distance - self.scrolled()), window);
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

  fn start(&self, distance: f32, duration: Duration, window: &mut Window) {
    let moving = self.glide.get().is_some();
    let glide = Glide {
      from: self.scrolled(),
      to: distance,
      foot: distance >= self.overflow() - 0.5,
      started: Instant::now(),
      duration,
    };
    self.glide.set(Some(glide));
    if !moving {
      let scroll = self.clone();
      window.on_next_frame(move |window, cx| scroll.step(window, cx));
    }
  }

  fn step(&self, window: &mut Window, _cx: &mut App) {
    let Some(glide) = self.glide.get() else { return };
    let progress = glide.started.elapsed().as_secs_f32() / glide.duration.as_secs_f32();
    let to = aim(glide.to, glide.foot, self.overflow());
    self.set(glide.from + (to - glide.from) * ease_out(progress));
    window.refresh();
    if progress >= 1. {
      self.glide.set(None);
      return;
    }
    let scroll = self.clone();
    window.on_next_frame(move |window, cx| scroll.step(window, cx));
  }

  fn wheel(&self) -> impl Fn(bool, bool, &mut Window, &mut App) + 'static {
    self.shown.set(Some(self.scrolled()));
    let scroll = self.clone();
    move |precise, alt, window, _| {
      scroll.turned.set(true);
      if precise {
        scroll.glide.set(None);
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
      let base = match scroll.glide.get() {
        Some(glide) => aim(glide.to, glide.foot, scroll.overflow()),
        None => shown,
      };
      let target = (base + delta).clamp(0., scroll.overflow());
      scroll.set(shown);
      scroll.shown.set(Some(shown));
      scroll.start(target, WHEEL_TIME, window);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_glide_aimed_at_the_foot_follows_it_as_rows_measured_below_move_it() {
    assert_eq!(aim(420., true, 860.), 860.);
  }

  #[test]
  fn a_glide_aimed_above_the_foot_keeps_its_place_as_the_foot_moves() {
    assert_eq!(aim(300., false, 860.), 300.);
  }

  #[test]
  fn a_glide_only_moves_forward_from_its_start_to_its_end() {
    let path: Vec<f32> = (0..=20).map(|step| ease_out(step as f32 / 20.)).collect();

    assert_eq!((path[0], path[20]), (0., 1.));
    assert!(path.windows(2).all(|pair| pair[1] > pair[0]), "{:?}", path);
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

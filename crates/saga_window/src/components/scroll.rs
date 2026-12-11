// A scroll area that glides as Chromium's smooth scrolling does, adapted from components-gpui's
// smooth_scroll: GPUI moves the content a whole wheel notch at once, so a notch here glides to its
// target instead, and a notch during a glide extends that glide's target. Trackpad and touch
// deltas, which arrive many to a gesture, pass through to GPUI unchanged.

use gpui::{App, Bounds, Div, ElementId, InteractiveElement, List, ListState, ParentElement, Pixels, Rgba, ScrollEvent, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, point, px};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

// Chromium settles a wheel notch in about 150ms.
const WHEEL_TIME: Duration = Duration::from_millis(150);
const FOLLOW_TIME: Duration = Duration::from_millis(300);
// How much longer a glide runs per pixel it travels, and the longest any glide runs, so a glide from far away stays
// visible rather than crossing the whole list in one frame's blur.
const GLIDE_PER_PIXEL: f32 = 0.00025;
const LONGEST_GLIDE: Duration = Duration::from_millis(900);
// How many times as far a notch glides with Alt held, as in VS Code and Zed.
pub const FAST_SCROLL: f32 = 5.;
const THUMB_INSET: f32 = 4.;

#[derive(Clone, Copy)]
struct Glide {
  from: f32,
  to: f32,
  // Whether it aims at the foot, which it follows as rows measured on the way move it.
  foot: bool,
  started: Instant,
  duration: Duration,
}

// What scrolls: a `div`'s scroll handle, every child laid out, or a list's state, which lays out only the rows near
// its view.
#[derive(Clone)]
enum Track {
  Div(ScrollHandle),
  List(ListState),
}

// Every distance here is how far the content is scrolled down from its top, never GPUI's negative offset.
// The cells are shared with the wheel listener and each glide frame, which GPUI keeps past the render.
#[derive(Clone)]
pub struct Scroll {
  track: Track,
  glide: Rc<Cell<Option<Glide>>>,
  shown: Rc<Cell<Option<f32>>>,
  // Whether the user's wheel or trackpad moved the area since it was last asked, so following content can stop.
  turned: Rc<Cell<bool>>,
  thumb: Rgba,
}

// The distance one notch glides, `FAST_SCROLL` times as far with Alt held.
fn notch(delta: f32, alt: bool) -> f32 {
  if alt { delta * FAST_SCROLL } else { delta }
}

// How long a glide over `distance` pixels runs: `FOLLOW_TIME` for a short one, longer with the distance, up to
// `LONGEST_GLIDE`.
fn glide_time(distance: f32) -> Duration {
  (FOLLOW_TIME + Duration::from_secs_f32(distance.abs() * GLIDE_PER_PIXEL)).min(LONGEST_GLIDE)
}

// Where a glide is headed with the area `overflow` deep: a glide aimed at the foot keeps aiming at it, since rows
// measured on the way down move the foot past where the glide began aiming.
fn aim(to: f32, foot: bool, overflow: f32) -> f32 {
  if foot { overflow } else { to }
}

// Fast at first and settling softly, the curve Chromium's smooth scroll approximates.
fn ease_out(progress: f32) -> f32 {
  let progress = progress.clamp(0., 1.);
  1. - (1. - progress).powi(3)
}

impl Scroll {
  pub fn new(thumb: Rgba) -> Scroll {
    Scroll::tracking(Track::Div(ScrollHandle::new()), thumb)
  }

  // A scroll over `state`'s list, drawn with `list_area`.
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

  // Whether the user scrolled the area since the last ask, clearing it.
  pub fn take_turned(&self) -> bool {
    self.turned.replace(false)
  }

  // Where the list comes to rest: a glide's end while one runs, else where it is.
  pub fn landing(&self) -> f32 {
    self.glide.get().map_or_else(|| self.scrolled(), |glide| aim(glide.to, glide.foot, self.overflow()))
  }

  pub fn jump(&self, distance: f32) {
    self.glide.set(None);
    self.set(distance);
  }

  pub fn glide(&self, distance: f32, window: &mut Window) {
    self.start(distance, glide_time(distance - self.scrolled()), window);
  }

  // Glides to `distance` unless the view already rests or is landing there, so content added to an area moves the view
  // the same way in the list and the sidebar, each render calling it while the view follows.
  pub fn follow(&self, distance: f32, window: &mut Window) {
    if (self.landing() - distance).abs() >= 1. {
      self.glide(distance, window);
    }
  }

  // Wraps `content`, already sized by the caller, as the scrolling element, with the scrollbar and
  // the gradient over it; the caller sizes the returned container too.
  pub fn area(&self, id: &str, content: Div) -> Div {
    let Track::Div(handle) = &self.track else { return div() };
    let content = content.id(ElementId::Name(id.to_string().into())).overflow_y_scroll().track_scroll(handle);
    self.overlaid(self.gliding(content))
  }

  // Wraps `list` as `area` wraps a `div`, its wheel notches gliding the same way.
  pub fn list_area(&self, list: List) -> Div {
    self.overlaid(self.gliding(list.size_full()))
  }

  // The scrolling element inside a wrapper that turns its wheel notches into glides; the wheel reaches the wrapper
  // only after the element inside has scrolled by the whole notch, which the glide then takes back.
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
      // The thumb runs in a track inset from the top and bottom as far as it sits from the right.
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

  // Moves the glide one frame along and asks for the next until it lands.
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

  // GPUI's own scroll listener runs first and has already moved the whole notch, so this puts the
  // content back where the last frame showed it, before anything draws, and glides by that much.
  fn wheel(&self) -> impl Fn(bool, bool, &mut Window, &mut App) + 'static {
    // Each render builds a new listener, so this is the distance the last frame showed.
    self.shown.set(Some(self.scrolled()));
    let scroll = self.clone();
    move |precise, alt, window, _| {
      scroll.turned.set(true);
      // A trackpad scrolls by itself, so it ends any glide that would carry on over it.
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
      // A notch during a glide adds to where that glide was going.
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

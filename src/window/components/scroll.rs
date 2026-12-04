// A scroll area that glides as Chromium's smooth scrolling does, adapted from components-gpui's
// smooth_scroll: GPUI moves the content a whole wheel notch at once, so a notch here glides to its
// target instead, and a notch during a glide extends that glide's target. Trackpad and touch
// deltas, which arrive many to a gesture, pass through to GPUI unchanged.

use gpui::{App, Bounds, Div, ElementId, InteractiveElement, ParentElement, Pixels, Rgba, ScrollEvent, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, linear_color_stop, linear_gradient, point, px, relative};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

// Chromium settles a wheel notch in about 150ms.
const WHEEL_TIME: Duration = Duration::from_millis(150);
const FOLLOW_TIME: Duration = Duration::from_millis(300);
// The share of the view's height, from its top, that the gradient covers.
pub const FADE_SHARE: f32 = 0.25;
// How far the content scrolls before the gradient shows in full, so it fades out over the last of the way back to the top.
const FADE_DISTANCE: f32 = 48.;
const THUMB_INSET: f32 = 4.;

#[derive(Clone, Copy)]
struct Glide {
  from: f32,
  to: f32,
  started: Instant,
  duration: Duration,
}

// Every distance here is how far the content is scrolled down from its top, never GPUI's negative offset.
// The cells are shared with the wheel listener and each glide frame, which GPUI keeps past the render.
#[derive(Clone)]
pub struct Scroll {
  handle: ScrollHandle,
  glide: Rc<Cell<Option<Glide>>>,
  shown: Rc<Cell<Option<f32>>>,
  fade: Option<Rgba>,
  thumb: Rgba,
}

// The gradient's strength at a scroll distance: none at the top, rising evenly to full at the fade distance.
fn fade_strength(scrolled: f32) -> f32 {
  (scrolled / FADE_DISTANCE).clamp(0., 1.)
}

// The distance that centers a row `height` tall, whose top sits `top` down the content, in a view
// `view` tall, as far as the content's `overflow` allows.
fn centering(top: f32, height: f32, view: f32, overflow: f32) -> f32 {
  (top + height / 2. - view / 2.).clamp(0., overflow)
}

// The distance that centers `item`, measured as GPUI lays children out, in `view`.
fn item_distance(item: Bounds<Pixels>, view: Bounds<Pixels>, overflow: f32) -> f32 {
  centering(f32::from(item.top() - view.top()), f32::from(item.size.height), f32::from(view.size.height), overflow)
}

// Fast at first and settling softly, the curve Chromium's smooth scroll approximates.
fn ease_out(progress: f32) -> f32 {
  let progress = progress.clamp(0., 1.);
  1. - (1. - progress).powi(3)
}

impl Scroll {
  // `fade` is the background a gradient fades the top to while content sits above the view.
  pub fn new(fade: Option<Rgba>, thumb: Rgba) -> Scroll {
    Scroll {
      handle: ScrollHandle::new(),
      glide: Rc::new(Cell::new(None)),
      shown: Rc::new(Cell::new(None)),
      fade,
      thumb,
    }
  }

  pub fn scrolled(&self) -> f32 {
    -f32::from(self.handle.offset().y)
  }

  pub fn overflow(&self) -> f32 {
    f32::from(self.handle.max_offset().y)
  }

  pub fn view(&self) -> Bounds<Pixels> {
    self.handle.bounds()
  }

  pub fn item(&self, index: usize) -> Option<Bounds<Pixels>> {
    self.handle.bounds_for_item(index)
  }

  // The distance that centers the item at `index`, as far as the content allows.
  pub fn placing(&self, index: usize) -> Option<f32> {
    let item = self.item(index)?;
    Some(item_distance(item, self.view(), self.overflow()))
  }

  pub fn jump(&self, distance: f32) {
    self.glide.set(None);
    self.set(distance);
  }

  pub fn glide(&self, distance: f32, window: &mut Window) {
    self.start(distance, FOLLOW_TIME, window);
  }

  // Wraps `content`, already sized by the caller, as the scrolling element, with the scrollbar and
  // the gradient over it; the caller sizes the returned container too.
  pub fn area(&self, id: &str, content: Div) -> Div {
    let list = content.id(ElementId::Name(id.to_string().into())).overflow_y_scroll().track_scroll(&self.handle).on_scroll(self.wheel());
    let mut area = div().relative().min_h(px(0.)).child(list);
    let scrolled = self.scrolled();
    match self.fade {
      Some(background) if fade_strength(scrolled) > 0. => {
        let shown = Rgba {
          a: background.a * fade_strength(scrolled),
          ..background
        };
        let clear = Rgba { a: 0., ..background };
        let gradient = linear_gradient(180., linear_color_stop(shown, 0.), linear_color_stop(clear, 1.));
        area = area.child(div().absolute().top_0().left_0().right_0().h(relative(FADE_SHARE)).bg(gradient));
      }
      _ => {}
    }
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
    let x = self.handle.offset().x;
    self.handle.set_offset(point(x, px(-distance)));
  }

  fn start(&self, distance: f32, duration: Duration, window: &mut Window) {
    let moving = self.glide.get().is_some();
    let glide = Glide {
      from: self.scrolled(),
      to: distance,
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
    self.set(glide.from + (glide.to - glide.from) * ease_out(progress));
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
  fn wheel(&self) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    // Each render builds a new listener, so this is the distance the last frame showed.
    self.shown.set(Some(self.scrolled()));
    let scroll = self.clone();
    move |event, window, _| {
      // A trackpad scrolls by itself, so it ends any glide that would carry on over it.
      if event.delta.precise() {
        scroll.glide.set(None);
        scroll.shown.set(Some(scroll.scrolled()));
        return;
      }
      let jumped = scroll.scrolled();
      let shown = match scroll.shown.get() {
        Some(shown) => shown,
        None => jumped,
      };
      let delta = jumped - shown;
      if delta == 0. {
        return;
      }
      if scroll.overflow() <= 0. {
        return;
      }
      // A notch during a glide adds to where that glide was going.
      let base = match scroll.glide.get() {
        Some(glide) => glide.to,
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
  use gpui::size;

  #[test]
  fn an_item_s_bounds_are_read_as_unscrolled_content_positions() {
    let view = Bounds::new(point(px(0.), px(50.)), size(px(300.), px(400.)));
    let item = Bounds::new(point(px(0.), px(1050.)), size(px(300.), px(36.)));

    assert_eq!(item_distance(item, view, 2000.), 818.);
  }

  #[test]
  fn a_row_mid_list_sits_at_the_view_s_center() {
    assert_eq!(centering(1000., 36., 400., 2000.), 818.);
  }

  #[test]
  fn a_taller_row_centers_by_its_own_height() {
    assert_eq!(centering(1000., 84., 400., 2000.), 842.);
  }

  #[test]
  fn a_row_near_the_list_s_top_stays_at_the_top() {
    assert_eq!(centering(100., 36., 400., 2000.), 0.);
  }

  #[test]
  fn a_row_near_the_list_s_end_stops_at_the_end() {
    assert_eq!(centering(1990., 36., 400., 1500.), 1500.);
  }

  #[test]
  fn a_list_shorter_than_its_view_never_scrolls() {
    assert_eq!(centering(300., 36., 400., 0.), 0.);
  }

  #[test]
  fn the_gradient_is_gone_at_the_top() {
    assert_eq!(fade_strength(0.), 0.);
  }

  #[test]
  fn the_gradient_strengthens_evenly_as_the_list_leaves_the_top() {
    assert_eq!(fade_strength(FADE_DISTANCE / 4.), 0.25);
  }

  #[test]
  fn the_gradient_is_full_from_the_fade_distance_on() {
    assert_eq!(fade_strength(FADE_DISTANCE), 1.);
    assert_eq!(fade_strength(FADE_DISTANCE * 10.), 1.);
  }
}

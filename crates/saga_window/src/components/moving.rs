use crate::animation;
use crate::icons::{IconSize, SPINNER_PATH};
use gpui::{App, Bounds, Canvas, ContentMask, Context, EntityId, IntoElement, ParentElement, Pixels, Render, Rgba, Styled, TextStyle, TransformationMatrix, Window, canvas, div, fill, percentage, point, px, rgb};
use std::cell::RefCell;
use std::rc::Rc;

pub type Draw = Rc<dyn Fn(Bounds<Pixels>, &TextStyle, f32, &mut Window, &mut App)>;

struct Mark {
  bounds: Bounds<Pixels>,
  mask: ContentMask<Pixels>,
  text: TextStyle,
  draw: Draw,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum From {
  Top,
  Left,
  Right,
}

struct Cover {
  bounds: Bounds<Pixels>,
  fading: Option<(From, f32)>,
  under: usize,
}

#[derive(Default)]
pub struct Kept {
  under: Vec<Mark>,
  marks: Vec<Mark>,
  covers: Vec<Cover>,
}

pub type Marks = Rc<RefCell<Kept>>;

thread_local! {
  static KEEPING: RefCell<Option<Marks>> = const { RefCell::new(None) };
}

fn keeping() -> Option<Marks> {
  KEEPING.with_borrow(Clone::clone)
}

pub fn opened(marks: Marks) -> impl IntoElement {
  let placing = marks.clone();
  let place = move |_, _: &mut Window, _: &mut App| {
    placing.borrow_mut().under.clear();
    KEEPING.set(Some(placing));
  };
  let start = move |_, (), _: &mut Window, _: &mut App| {
    let mut kept = marks.borrow_mut();
    kept.marks.clear();
    kept.covers.clear();
    drop(kept);
    KEEPING.set(Some(marks));
  };
  canvas(place, start).absolute().size_0()
}

pub fn forget(marks: &Marks) {
  *marks.borrow_mut() = Kept::default();
}

pub fn closed() -> impl IntoElement {
  canvas(|_, _, _| KEEPING.set(None), |_, (), _, _| KEEPING.set(None)).absolute().size_0()
}

pub fn mark(draw: Draw) -> Canvas<()> {
  let paint = move |bounds, (), window: &mut Window, cx: &mut App| {
    let text = window.text_style();
    match keeping() {
      Some(marks) => marks.borrow_mut().marks.push(Mark {
        bounds,
        mask: window.content_mask(),
        text,
        draw,
      }),
      None => draw(bounds, &text, 1., window, cx),
    }
  };
  canvas(|_, _, _| (), paint)
}

pub fn under(draw: Draw) -> Canvas<bool> {
  let kept = draw.clone();
  let place = move |bounds, window: &mut Window, _: &mut App| {
    let Some(marks) = keeping() else { return false };
    marks.borrow_mut().under.push(Mark {
      bounds,
      mask: window.content_mask(),
      text: window.text_style(),
      draw: kept,
    });
    true
  };
  let paint = move |bounds, kept: bool, window: &mut Window, cx: &mut App| {
    if !kept {
      draw(bounds, &window.text_style(), 1., window, cx);
    }
  };
  canvas(place, paint)
}

#[cfg(test)]
pub fn kept(marks: &Marks) -> usize {
  marks.borrow().marks.len()
}

fn cover_over(bounds: Bounds<Pixels>, fading: Option<(From, f32)>) {
  if let Some(marks) = keeping() {
    let mut kept = marks.borrow_mut();
    let under = kept.marks.len();
    kept.covers.push(Cover { bounds, fading, under });
  }
}

pub fn fade_over(bounds: Bounds<Pixels>, from: From, strength: f32) {
  cover_over(bounds, Some((from, strength)));
}

#[cfg(test)]
pub fn fades(marks: &Marks) -> Vec<(From, f32)> {
  marks.borrow().covers.iter().filter_map(|cover| cover.fading).collect()
}

fn covering(fading: Option<(From, f32)>) -> Canvas<()> {
  let paint = move |bounds, (), _: &mut Window, _: &mut App| cover_over(bounds, fading);
  canvas(|_, _, _| (), paint).absolute().top_0().left_0().size_full()
}

pub fn cover() -> impl IntoElement {
  covering(None)
}

pub fn fading_cover(strength: f32) -> impl IntoElement {
  covering(Some((From::Top, strength)))
}

fn around(bounds: Bounds<Pixels>, cover: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
  let hidden = bounds.intersect(&cover);
  if hidden.is_empty() {
    return vec![bounds];
  }
  let pieces = [
    Bounds::from_corners(bounds.origin, point(bounds.right(), hidden.top())),
    Bounds::from_corners(point(bounds.left(), hidden.bottom()), bounds.bottom_right()),
    Bounds::from_corners(point(bounds.left(), hidden.top()), point(hidden.left(), hidden.bottom())),
    Bounds::from_corners(point(hidden.right(), hidden.top()), point(bounds.right(), hidden.bottom())),
  ];
  pieces.into_iter().filter(|piece| !piece.is_empty()).collect()
}

fn seen(mark: Bounds<Pixels>, cover: Bounds<Pixels>, from: From, strength: f32) -> f32 {
  let center = mark.center();
  if !cover.contains(&center) {
    return 1.;
  }
  let away = match from {
    From::Top => (center.y - cover.top()) / cover.size.height,
    From::Left => (center.x - cover.left()) / cover.size.width,
    From::Right => (cover.right() - center.x) / cover.size.width,
  };
  1. - strength * (1. - away)
}

fn placed(index: usize, mark: &Mark, covers: &[Cover]) -> (Vec<Bounds<Pixels>>, f32) {
  let mut pieces = vec![mark.bounds.intersect(&mark.mask.bounds)];
  let mut opacity = 1.;
  for cover in covers.iter().filter(|cover| index < cover.under) {
    match cover.fading {
      Some((from, strength)) => opacity *= seen(mark.bounds, cover.bounds, from, strength),
      None => pieces = pieces.into_iter().flat_map(|piece| around(piece, cover.bounds)).collect(),
    }
  }
  pieces.retain(|piece| !piece.is_empty());
  (pieces, opacity)
}

#[derive(Clone, Copy)]
pub enum Layer {
  Under,
  Over,
}

pub struct Moving {
  layer: Layer,
  parts: Vec<Marks>,
  waiting: animation::Waiting,
}

impl Moving {
  pub fn new(layer: Layer, parts: Vec<Marks>) -> Moving {
    Moving {
      layer,
      parts,
      waiting: animation::Waiting::default(),
    }
  }
}

fn repaint(layer: Layer, parts: &[Marks], (view, waiting): (EntityId, &animation::Waiting), window: &mut Window, cx: &mut App) {
  let mut moves = false;
  for part in parts {
    let kept = part.borrow();
    let (marks, covers) = match layer {
      Layer::Under => (&kept.under, &[][..]),
      Layer::Over => (&kept.marks, &kept.covers[..]),
    };
    for (index, mark) in marks.iter().enumerate() {
      let (pieces, opacity) = placed(index, mark, covers);
      moves |= !pieces.is_empty();
      for bounds in pieces {
        window.with_content_mask(Some(ContentMask { bounds }), |window| (mark.draw)(mark.bounds, &mark.text, opacity, window, cx));
      }
    }
  }
  if moves {
    animation::keep_turning(view, waiting, window, cx);
  }
}

impl Render for Moving {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let parts = self.parts.clone();
    let (layer, view, waiting) = (self.layer, cx.entity_id(), self.waiting.clone());
    let paint = canvas(|_, _, _| (), move |_, (), window, cx| repaint(layer, &parts, (view, &waiting), window, cx)).size_full();
    div().absolute().top_0().left_0().size_full().child(paint)
  }
}

pub fn spinner(size: IconSize, color: u32) -> Canvas<()> {
  let draw: Draw = Rc::new(move |bounds, _, opacity, window, cx| {
    let scale = window.scale_factor();
    let center = bounds.center();
    let turn = percentage(animation::spinner_turn(animation::animation_step()));
    let turned = TransformationMatrix::unit().translate(center.scale(scale)).rotate(turn.into()).translate(center.scale(-scale));
    let color: gpui::Hsla = rgb(color).into();
    let _ = window.paint_svg(bounds, SPINNER_PATH.into(), None, turned, color.opacity(opacity), cx);
  });
  mark(draw).flex_none().size(px(size.pixels()))
}

pub fn filled(color: impl Fn() -> Rgba + 'static) -> Canvas<()> {
  mark(Rc::new(move |bounds, _, opacity, window, _| {
    let color: gpui::Hsla = color().into();
    window.paint_quad(fill(bounds, color.opacity(opacity)));
  }))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::icons::SMALL_ICON;
  use crate::style::BLUE;
  use gpui::{AppContext, Entity, InteractiveElement, TestAppContext, VisualTestContext, size, transparent_black};
  use std::cell::Cell;

  fn boxed(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
  }

  fn area(pieces: &[Bounds<Pixels>]) -> f32 {
    pieces.iter().map(|piece| f32::from(piece.size.width) * f32::from(piece.size.height)).sum()
  }

  fn still(bounds: Bounds<Pixels>) -> Mark {
    Mark {
      bounds,
      mask: ContentMask { bounds: boxed(0., 0., 100., 100.) },
      text: TextStyle::default(),
      draw: Rc::new(|_, _, _, _, _| {}),
    }
  }

  fn over(bounds: Bounds<Pixels>, fading: Option<(From, f32)>, under: usize) -> Cover {
    Cover { bounds, fading, under }
  }

  #[test]
  fn a_mark_nothing_covers_is_drawn_whole() {
    let mark = still(boxed(10., 10., 20., 20.));

    assert_eq!(placed(0, &mark, &[over(boxed(50., 50., 10., 10.), None, 1)]), (vec![mark.bounds], 1.));
  }

  #[test]
  fn a_mark_under_a_side_s_fade_is_fainter_the_nearer_it_is_to_that_side() {
    let mark = still(boxed(15., 0., 10., 10.));
    let seen = [From::Left, From::Right].map(|from| placed(0, &mark, &[over(boxed(0., 0., 80., 10.), Some((from, 1.)), 1)]).1);

    assert_eq!(seen, [0.25, 0.75]);
  }

  #[test]
  fn a_mark_is_drawn_only_around_what_lies_over_it() {
    let mark = still(boxed(10., 10., 20., 20.));

    let (pieces, _) = placed(0, &mark, &[over(boxed(15., 15., 5., 5.), None, 1)]);

    assert_eq!((pieces.len(), area(&pieces)), (4, 375.));
    assert!(pieces.iter().all(|piece| piece.intersect(&boxed(15., 15., 5., 5.)).is_empty()), "{:?}", pieces);
  }

  #[test]
  fn a_mark_wholly_covered_is_not_drawn() {
    let mark = still(boxed(10., 10., 20., 20.));

    assert!(placed(0, &mark, &[over(boxed(0., 0., 50., 50.), None, 1)]).0.is_empty());
  }

  #[test]
  fn a_mark_drawn_after_a_cover_lies_over_it() {
    let mark = still(boxed(10., 10., 20., 20.));

    assert_eq!(placed(1, &mark, &[over(boxed(0., 0., 50., 50.), None, 1)]).0, vec![mark.bounds]);
  }

  #[test]
  fn a_mark_scrolled_past_its_view_is_not_drawn() {
    assert!(placed(0, &still(boxed(10., 120., 20., 20.)), &[]).0.is_empty());
  }

  #[test]
  fn a_mark_under_a_scroll_fade_dims_by_how_deep_it_lies() {
    let fade = [over(boxed(0., 0., 100., 80.), Some((From::Top, 1.)), 1)];
    let opacity = |y: f32| placed(0, &still(boxed(10., y, 20., 20.)), &fade).1;

    assert_eq!((opacity(10.), opacity(50.), opacity(80.)), (0.25, 0.75, 1.));
  }

  struct Counted {
    drawn: Rc<Cell<usize>>,
    seen: Rc<Cell<usize>>,
    marks: Marks,
    kept: bool,
  }

  impl Render for Counted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      self.drawn.set(self.drawn.get() + 1);
      let seen = self.seen.clone();
      let turning = mark(Rc::new(move |_, _, _, _, _| seen.set(seen.get() + 1))).size(px(16.));
      let shown = div().size_full().child(turning).child(filled(|| rgb(BLUE)).size(px(4.))).child(spinner(SMALL_ICON, BLUE));
      let shown = shown.child(div().relative().size_full().child(fading_cover(0.5)).child(cover()));
      if self.kept { div().size_full().child(opened(self.marks.clone())).child(shown).child(closed()) } else { shown }
    }
  }

  struct Root {
    part: Entity<Counted>,
    layer: Entity<Moving>,
  }

  impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let part = self.part.clone().cached(gpui::StyleRefinement::default().size_full());
      div().id("root").size_full().relative().bg(transparent_black()).child(part).child(self.layer.clone())
    }
  }

  type Counts = (Rc<Cell<usize>>, Rc<Cell<usize>>);

  fn window(cx: &mut TestAppContext, kept: bool) -> (Entity<Root>, Counts, &mut VisualTestContext) {
    let counts = Counts::default();
    let (drawn, seen) = counts.clone();
    let (root, cx) = cx.add_window_view(move |_, cx| {
      let marks = Marks::default();
      let part = cx.new(|_| Counted { drawn, seen, marks: marks.clone(), kept });
      Root {
        part,
        layer: cx.new(|_| Moving::new(Layer::Over, vec![marks])),
      }
    });
    cx.run_until_parked();
    (root, counts, cx)
  }

  fn frame(root: &Entity<Root>, cx: &mut VisualTestContext) {
    root.update(cx, |root, cx| root.layer.update(cx, |_, cx| cx.notify()));
    cx.run_until_parked();
  }

  #[gpui::test]
  fn a_frame_that_only_moves_a_mark_draws_the_mark_alone(cx: &mut TestAppContext) {
    let (root, (drawn, seen), cx) = window(cx, true);
    let first = (drawn.get(), seen.get());

    frame(&root, cx);
    frame(&root, cx);

    assert_eq!((drawn.get() - first.0, seen.get() - first.1), (0, 2));
  }

  fn shown_at_sixty(cx: &mut VisualTestContext) -> usize {
    cx.executor().advance_clock(std::time::Duration::from_micros(16_667));
    next_frame(cx)
  }

  fn next_frame(cx: &mut VisualTestContext) -> usize {
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    asked
  }

  #[gpui::test]
  fn a_mark_turns_sixty_times_a_second_on_a_faster_display(cx: &mut TestAppContext) {
    let (_, (_, seen), cx) = window(cx, true);

    assert_eq!(fast_frames(cx, &seen, 165), 55);
  }

  fn fast_frames(cx: &mut VisualTestContext, seen: &Cell<usize>, frames: usize) -> usize {
    let first = seen.get();
    for _ in 0..frames {
      cx.executor().advance_clock(std::time::Duration::from_micros(6_061));
      next_frame(cx);
    }
    seen.get() - first
  }

  #[gpui::test]
  fn frames_drawn_for_something_else_leave_a_mark_at_its_own_rate(cx: &mut TestAppContext) {
    let (root, (_, seen), cx) = window(cx, true);
    for _ in 0..12 {
      fast_frames(cx, &seen, 1);
      frame(&root, cx);
    }

    assert_eq!(fast_frames(cx, &seen, 165), 55);
  }

  #[gpui::test]
  fn a_mark_moves_on_every_frame_of_a_sixty_hertz_display_with_or_without_the_focus(cx: &mut TestAppContext) {
    let (_, (_, seen), cx) = window(cx, true);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    shown_at_sixty(cx);
    let first = seen.get();
    let focused = [(); 4].map(|()| shown_at_sixty(cx));
    assert_eq!((focused, seen.get() - first), ([1; 4], 4));

    cx.deactivate_window();
    shown_at_sixty(cx);
    let left = seen.get();
    let unfocused = [(); 4].map(|()| shown_at_sixty(cx));
    assert_eq!((unfocused, seen.get() - left), ([1; 4], 4));
  }

  #[gpui::test]
  fn a_part_that_changes_keeps_its_marks_once(cx: &mut TestAppContext) {
    let (root, (drawn, _), cx) = window(cx, true);
    let first = drawn.get();

    root.update(cx, |root, cx| root.part.update(cx, |_, cx| cx.notify()));
    cx.run_until_parked();

    let kept = root.read_with(cx, |root, cx| root.part.read(cx).marks.borrow().marks.len());
    assert_eq!((drawn.get() - first, kept), (1, 3));
  }

  #[gpui::test]
  fn a_mark_outside_a_kept_part_draws_itself(cx: &mut TestAppContext) {
    let (_, (drawn, seen), _) = window(cx, false);

    assert!(drawn.get() > 0 && seen.get() == drawn.get(), "{} {}", drawn.get(), seen.get());
  }
}

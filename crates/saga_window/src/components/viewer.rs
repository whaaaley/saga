use crate::components::close_button;
use crate::icons;
use crate::icons::{ARROW_UP_PATH, BIG_ICON};
use crate::picture;
use crate::picture::Picture;
use crate::screens::{Screen, shown_name, undecodable};
use crate::style;
use crate::style::{EDGE, LINE, MONO_FAMILY, MUTED, PANEL, SURFACE, TEXT, TOP_BAR_HEIGHT};
use gpui::{
  AnyElement, App, Bounds, Corners, CursorStyle, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, ScrollDelta, ScrollEvent, Size, StatefulInteractiveElement, Styled,
  Transformation, Window, canvas, div, percentage, point, px, rgb, size,
};
use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

const NOTCH_ZOOM: f32 = 1.25;
const PIXELS_A_NOTCH: f32 = 60.;
const FURTHEST_ZOOM: f32 = 8.;
const DRAG_STARTS: f32 = 3.;
const PICTURE_INSET: f32 = 24.;
const BUTTON_SIZE: f32 = 40.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
  Close,
  Step(isize),
  Zoom { notches: f32, at: Point<Pixels> },
  Grab(Point<Pixels>),
  Drag(Point<Pixels>),
  Release(Point<Pixels>),
}

pub type OnAct = Rc<dyn Fn(Act, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct Viewer {
  screens: Vec<Screen>,
  asked: HashSet<PathBuf>,
  whole: Option<Size<Pixels>>,
  pub(crate) at: usize,
  pub(crate) zoom: f32,
  pub(crate) offset: Point<Pixels>,
  held: Option<(Point<Pixels>, bool)>,
  pub(crate) area: Rc<Cell<Bounds<Pixels>>>,
}

fn rest(picture: Size<Pixels>, area: Size<Pixels>) -> f32 {
  let inset = px(PICTURE_INSET * 2.);
  let room = size((area.width - inset).max(px(1.)), (area.height - inset).max(px(1.)));
  (room.width / picture.width).min(room.height / picture.height).min(1.)
}

fn placed(picture: Size<Pixels>, area: Bounds<Pixels>, zoom: f32, offset: Point<Pixels>) -> Bounds<Pixels> {
  let ratio = rest(picture, area.size) * zoom;
  let shown = size(picture.width * ratio, picture.height * ratio);
  Bounds::centered_at(area.center() + offset, shown)
}

fn kept(offset: Pixels, shown: Pixels, area: Pixels) -> Pixels {
  let spare = ((shown - area) / 2.).max(px(0.));
  offset.clamp(-spare, spare)
}

impl Viewer {
  pub fn new(screens: Vec<Screen>, at: usize) -> Viewer {
    let whole = screens.get(at).and_then(|screen| image::image_dimensions(&screen.path).ok());
    Viewer {
      screens,
      asked: HashSet::new(),
      whole: whole.map(|(width, height)| size(px(width as f32), px(height as f32))),
      at,
      zoom: 1.,
      offset: point(px(0.), px(0.)),
      held: None,
      area: Rc::new(Cell::new(Bounds::default())),
    }
  }

  fn picture(&self) -> Option<&Arc<Picture>> {
    self.screens.get(self.at)?.image.as_ref()
  }

  fn size(&self) -> Option<Size<Pixels>> {
    let picture = self.picture()?;
    Some(self.whole.unwrap_or_else(|| picture.size()))
  }

  pub fn wanted(&mut self) -> Option<PathBuf> {
    let path = self.screens.get(self.at)?.path.clone();
    self.asked.insert(path.clone()).then_some(path)
  }

  pub fn load(&mut self, path: &Path, image: Option<Arc<Picture>>) {
    let Some(image) = image else { return };
    for screen in self.screens.iter_mut().filter(|screen| screen.path == path) {
      screen.image = Some(image.clone());
    }
  }

  fn cursor(&self) -> CursorStyle {
    let area = self.area.get().size;
    let shown = self.size().map(|picture| placed(picture, self.area.get(), self.zoom, self.offset).size);
    match shown {
      Some(shown) if shown.width > area.width || shown.height > area.height => match self.held {
        Some(_) => CursorStyle::ClosedHand,
        None => CursorStyle::OpenHand,
      },
      _ => CursorStyle::Arrow,
    }
  }

  fn step(&mut self, by: isize) {
    let last = self.screens.len().saturating_sub(1);
    let at = self.at.saturating_add_signed(by).min(last);
    if at != self.at {
      *self = Viewer {
        at,
        area: self.area.clone(),
        asked: std::mem::take(&mut self.asked),
        ..Viewer::new(std::mem::take(&mut self.screens), at)
      };
    }
  }

  fn move_to(&mut self, offset: Point<Pixels>) {
    let Some(picture) = self.size() else { return };
    let area = self.area.get();
    let shown = placed(picture, area, self.zoom, offset).size;
    self.offset = point(kept(offset.x, shown.width, area.size.width), kept(offset.y, shown.height, area.size.height));
  }

  fn zoom_at(&mut self, notches: f32, at: Point<Pixels>) {
    let Some(picture) = self.size() else { return };
    let area = self.area.get();
    let furthest = FURTHEST_ZOOM / rest(picture, area.size);
    let zoom = (self.zoom * NOTCH_ZOOM.powf(notches)).clamp(1., furthest);
    let from = at - area.center();
    let grown = zoom / self.zoom;
    let offset = point(from.x - (from.x - self.offset.x) * grown, from.y - (from.y - self.offset.y) * grown);
    self.zoom = zoom;
    self.move_to(offset);
  }

  fn release(&mut self, at: Point<Pixels>) -> bool {
    let clicked = self.held.take().is_some_and(|(_, dragged)| !dragged);
    let on_picture = self.size().is_some_and(|picture| placed(picture, self.area.get(), self.zoom, self.offset).contains(&at));
    clicked && !on_picture
  }

  pub fn act(&mut self, act: Act) -> bool {
    match act {
      Act::Close => return true,
      Act::Step(by) => self.step(by),
      Act::Zoom { notches, at } => self.zoom_at(notches, at),
      Act::Grab(at) => self.held = Some((at, false)),
      Act::Drag(to) => {
        if let Some((from, dragged)) = self.held
          && (dragged || (to - from).magnitude() > f64::from(DRAG_STARTS))
        {
          self.held = Some((to, true));
          self.move_to(self.offset + (to - from));
        }
      }
      Act::Release(at) => return self.release(at),
    }
    false
  }
}

fn notches(delta: ScrollDelta) -> f32 {
  match delta {
    ScrollDelta::Lines(lines) => lines.y.clamp(-1., 1.),
    ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / PIXELS_A_NOTCH,
  }
}

fn fit(picture: Arc<Picture>, width: u32, window: &Window, cx: &App) {
  let fitted = cx.background_executor().spawn(async move { picture.fitted(width) });
  window
    .spawn(cx, async move |cx| {
      fitted.await;
      let _ = cx.update(|window, _| window.refresh());
    })
    .detach();
}

fn drawn(viewer: &Viewer) -> AnyElement {
  let Some(picture) = viewer.picture().cloned() else {
    let said = viewer.screens.get(viewer.at).map(|screen| undecodable(&screen.path));
    return div().size_full().flex().items_center().justify_center().text_color(rgb(MUTED)).children(said).into_any_element();
  };
  let whole = viewer.size().unwrap_or_else(|| picture.size());
  let (measured, zoom, offset) = (viewer.area.clone(), viewer.zoom, viewer.offset);
  let paint = move |area: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
    let placed = placed(whole, area, zoom, offset);
    let width = picture::device_width(placed.size.width, window);
    let fitted = if zoom == 1. { picture.fitted_already(width) } else { None };
    if zoom == 1. && fitted.is_none() && picture.starts_fitting(width) {
      fit(picture.clone(), width, window, cx);
    }
    let image = fitted.unwrap_or_else(|| picture.level(width));
    let _ = window.paint_image(area, placed, Corners::default(), image, 0, false);
  };
  canvas(move |area, _, _| measured.set(area), paint).size_full().into_any_element()
}

fn step_button(name: &'static str, by: isize, on_act: &OnAct) -> AnyElement {
  let act = on_act.clone();
  let turn = Transformation::rotate(percentage(if by < 0 { 0.75 } else { 0.25 }));
  let arrow = icons::icon(ARROW_UP_PATH, BIG_ICON).text_color(rgb(TEXT)).with_transformation(turn);
  let button = div().id(name).debug_selector(move || String::from(name)).occlude().absolute().top_1_2().mt(px(-BUTTON_SIZE / 2.)).size(px(BUTTON_SIZE));
  let button = if by < 0 { button.left(px(EDGE)) } else { button.right(px(EDGE)) };
  button
    .flex()
    .items_center()
    .justify_center()
    .rounded_full()
    .bg(rgb(SURFACE))
    .border_1()
    .border_color(rgb(LINE))
    .cursor_pointer()
    .hover(close_button::lit)
    .on_click(move |_, window, cx| act(Act::Step(by), window, cx))
    .child(arrow)
    .into_any_element()
}

pub fn viewer(viewer: &Viewer, opacity: f32, on_act: OnAct) -> AnyElement {
  let send = |make: fn(Point<Pixels>) -> Act| {
    let act = on_act.clone();
    move |at: Point<Pixels>, window: &mut Window, cx: &mut App| act(make(at), window, cx)
  };
  let (grab, drag, release, zoom, close) = (send(Act::Grab), send(Act::Drag), send(Act::Release), on_act.clone(), on_act.clone());
  let last = viewer.screens.len().saturating_sub(1);
  let name = viewer.screens.get(viewer.at).map(|screen| shown_name(&screen.path));
  let place = (last > 0).then(|| div().pl_3().text_color(rgb(MUTED)).child(format!("{} of {}", viewer.at + 1, last + 1)));
  let closing = close_button::close_button("viewer-close", move |window, cx| close(Act::Close, window, cx)).debug_selector(|| String::from("viewer-close"));
  let bar = div().flex_none().flex().items_center().h(px(TOP_BAR_HEIGHT)).px(px(EDGE)).bg(rgb(PANEL)).border_b_1().border_color(rgb(LINE));
  let bar = bar.child(div().font_family(MONO_FAMILY).text_size(px(12.)).children(name)).children(place).child(div().flex_1()).child(closing);
  let stage = div()
    .id("viewer-stage")
    .debug_selector(|| String::from("viewer-stage"))
    .relative()
    .flex_1()
    .min_h(px(0.))
    .overflow_hidden()
    .cursor(viewer.cursor())
    .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| grab(event.position, window, cx))
    .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
      if event.dragging() {
        drag(event.position, window, cx);
      }
    })
    .on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, window, cx| release(event.position, window, cx))
    .on_scroll(move |event: &ScrollEvent, window, cx| {
      cx.stop_propagation();
      let (notches, at) = (notches(event.delta), event.position);
      zoom(Act::Zoom { notches, at }, window, cx);
    })
    .child(drawn(viewer))
    .children((viewer.at > 0).then(|| step_button("viewer-previous", -1, &on_act)))
    .children((viewer.at < last).then(|| step_button("viewer-next", 1, &on_act)));
  let over = div().id("viewer").occlude().absolute().top_0().left_0().size_full().flex().flex_col();
  over.bg(style::scrim(style::VIEWER_SCRIM_ALPHA)).opacity(opacity).child(bar).child(stage).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{Context, Modifiers, Render, TestAppContext, VisualTestContext};
  use image::{Frame, RgbaImage};
  use std::cell::RefCell;

  fn screen(name: &str, width: u32, height: u32) -> Screen {
    let pixels = RgbaImage::new(width, height);
    Screen {
      path: PathBuf::from(name),
      image: Some(Arc::new(Picture::new(Arc::new(gpui::RenderImage::new(vec![Frame::new(pixels)]))))),
    }
  }

  fn opened(screens: Vec<Screen>, at: usize) -> Viewer {
    let viewer = Viewer::new(screens, at);
    viewer.area.set(Bounds::new(point(px(0.), px(0.)), size(px(1_048.), px(848.))));
    viewer
  }

  fn shown(viewer: &Viewer) -> Bounds<Pixels> {
    placed(viewer.size().unwrap(), viewer.area.get(), viewer.zoom, viewer.offset)
  }

  fn near(left: f32, right: f32) -> bool {
    (left - right).abs() < 0.1
  }

  #[test]
  fn a_picture_opens_whole_and_centered_and_a_small_one_at_its_own_size() {
    let large = shown(&opened(vec![screen("large.png", 2_000, 1_000)], 0));
    let small = shown(&opened(vec![screen("small.png", 200, 100)], 0));

    assert_eq!((large.size, large.center()), (size(px(1_000.), px(500.)), point(px(524.), px(424.))));
    assert_eq!(small.size, size(px(200.), px(100.)));
  }

  #[test]
  fn a_viewer_opens_on_the_thumbnail_at_the_full_picture_s_place_and_asks_for_each_picture_once() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let path = folder.join("window.png");
    let mut thumb = screen("thumb.png", 320, 200);
    thumb.path = path.clone();
    let mut viewer = opened(vec![thumb, screen("next.png", 10, 10)], 0);
    let before = shown(&viewer);

    assert_eq!(viewer.wanted(), Some(path.clone()));
    assert_eq!(viewer.wanted(), None);
    viewer.act(Act::Step(1));
    assert_eq!(viewer.wanted(), Some(PathBuf::from("next.png")));
    viewer.load(&path, crate::screens::decode(&path));
    viewer.load(Path::new("next.png"), None);
    viewer.act(Act::Step(-1));

    assert_eq!(viewer.wanted(), None);
    assert!(viewer.picture().unwrap().size().width > px(320.));
    assert_eq!(shown(&viewer), before);
  }

  #[test]
  fn a_picture_past_the_view_shows_an_open_hand_that_closes_while_held() {
    let mut viewer = opened(vec![screen("large.png", 2_000, 1_000)], 0);
    let at = point(px(524.), px(424.));
    let mut cursors = vec![viewer.cursor()];
    for act in [Act::Grab(at), Act::Release(at), Act::Zoom { notches: 3., at }, Act::Grab(at), Act::Release(at)] {
      viewer.act(act);
      cursors.push(viewer.cursor());
    }

    assert_eq!(cursors, [CursorStyle::Arrow, CursorStyle::Arrow, CursorStyle::Arrow, CursorStyle::OpenHand, CursorStyle::ClosedHand, CursorStyle::OpenHand]);
  }

  #[test]
  fn scrolling_zooms_around_the_pointer() {
    let mut viewer = opened(vec![screen("large.png", 2_000, 1_600)], 0);
    let at = point(px(700.), px(300.));
    let under = |viewer: &Viewer| {
      let shown = shown(viewer);
      ((at.x - shown.origin.x) / shown.size.width, (at.y - shown.origin.y) / shown.size.height)
    };
    viewer.act(Act::Zoom { notches: 4., at });
    let before = (under(&viewer), shown(&viewer).size.width);

    viewer.act(Act::Zoom { notches: 1., at });

    let after = (under(&viewer), shown(&viewer).size.width);
    assert!(near(before.0.0, after.0.0) && near(before.0.1, after.0.1), "{:?} {:?}", before, after);
    assert!(near(f32::from(after.1), f32::from(before.1) * NOTCH_ZOOM), "{:?} {:?}", before, after);
  }

  #[test]
  fn zoom_stops_at_the_whole_picture_and_at_its_furthest() {
    let mut viewer = opened(vec![screen("large.png", 2_000, 1_000)], 0);
    let at = point(px(900.), px(700.));

    viewer.act(Act::Zoom { notches: 100., at });
    let furthest = shown(&viewer).size.width;
    viewer.act(Act::Zoom { notches: -100., at });

    assert!(near(f32::from(furthest), 2_000. * FURTHEST_ZOOM), "{:?}", furthest);
    assert_eq!((viewer.zoom, viewer.offset), (1., point(px(0.), px(0.))));
  }

  #[test]
  fn a_drag_moves_a_zoomed_picture_no_further_than_its_edge() {
    let mut viewer = opened(vec![screen("large.png", 2_000, 1_000)], 0);
    viewer.act(Act::Zoom { notches: 4., at: viewer.area.get().center() });
    viewer.act(Act::Grab(point(px(500.), px(400.))));

    viewer.act(Act::Drag(point(px(540.), px(410.))));
    let moved = viewer.offset;
    viewer.act(Act::Drag(point(px(9_000.), px(410.))));
    let closes = viewer.act(Act::Release(point(px(9_000.), px(410.))));

    assert_eq!(moved, point(px(40.), px(10.)));
    assert!(near(f32::from(shown(&viewer).origin.x), 0.), "{:?}", shown(&viewer));
    assert!(!closes);
  }

  #[test]
  fn a_press_that_barely_moves_drags_nothing() {
    let mut viewer = opened(vec![screen("large.png", 2_000, 1_000)], 0);
    viewer.act(Act::Zoom { notches: 4., at: viewer.area.get().center() });
    viewer.act(Act::Grab(point(px(500.), px(400.))));

    viewer.act(Act::Drag(point(px(502.), px(400.))));

    assert_eq!(viewer.offset, point(px(0.), px(0.)));
  }

  #[test]
  fn a_click_beside_the_picture_closes_the_viewer_and_one_on_it_does_not() {
    let mut viewer = opened(vec![screen("small.png", 200, 100)], 0);
    let mut click = |at| {
      viewer.act(Act::Grab(at));
      viewer.act(Act::Release(at))
    };

    assert_eq!((click(point(px(20.), px(20.))), click(point(px(524.), px(424.)))), (true, false));
  }

  #[test]
  fn stepping_shows_the_next_picture_whole_and_stops_at_either_end() {
    let mut viewer = opened(vec![screen("a.png", 2_000, 1_000), screen("b.png", 2_000, 1_000)], 0);
    viewer.act(Act::Zoom { notches: 3., at: point(px(0.), px(0.)) });

    viewer.act(Act::Step(1));
    let second = (viewer.at, viewer.zoom, viewer.screens.len(), viewer.area.get().size.width);
    viewer.act(Act::Step(1));
    let end = viewer.at;
    viewer.act(Act::Step(-1));
    viewer.act(Act::Step(-1));

    assert_eq!((second, end, viewer.at), ((1, 1., 2, px(1_048.)), 1, 0));
  }

  #[test]
  fn an_unreadable_screenshot_takes_no_zoom_or_drag() {
    let mut viewer = opened(
      vec![Screen {
        path: PathBuf::from("gone.png"),
        image: None,
      }],
      0,
    );

    viewer.act(Act::Zoom { notches: 2., at: point(px(0.), px(0.)) });
    viewer.act(Act::Grab(point(px(0.), px(0.))));
    viewer.act(Act::Drag(point(px(90.), px(0.))));

    assert_eq!((viewer.zoom, viewer.offset), (1., point(px(0.), px(0.))));
  }

  #[test]
  fn a_touchpad_zooms_by_its_distance_and_a_wheel_by_its_notch() {
    let found = [ScrollDelta::Lines(point(0., 3.)), ScrollDelta::Lines(point(0., -3.)), ScrollDelta::Pixels(point(px(0.), px(30.)))].map(notches);

    assert_eq!(found, [1., -1., 0.5]);
  }

  struct Shown(Rc<RefCell<Viewer>>, Rc<RefCell<Vec<Act>>>);

  impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let (state, acts) = (self.0.clone(), self.1.clone());
      let on_act: OnAct = Rc::new(move |act, window, _| {
        acts.borrow_mut().push(act);
        state.borrow_mut().act(act);
        window.refresh();
      });
      div().relative().size_full().child(viewer(&self.0.borrow(), 1., on_act))
    }
  }

  type Acted = (Rc<RefCell<Viewer>>, Rc<RefCell<Vec<Act>>>);

  fn draw(cx: &mut TestAppContext, state: Viewer) -> (Acted, &mut VisualTestContext) {
    let (state, acts) = (Rc::new(RefCell::new(state)), Rc::new(RefCell::new(Vec::new())));
    let view = (state.clone(), acts.clone());
    let (_, cx) = cx.add_window_view(|_, _| Shown(view.0, view.1));
    cx.run_until_parked();
    ((state, acts), cx)
  }

  fn click(cx: &mut VisualTestContext, name: &'static str) {
    let bounds = cx.debug_bounds(name).unwrap();
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
  }

  #[gpui::test]
  fn the_buttons_step_and_each_goes_at_its_end_of_the_list(cx: &mut TestAppContext) {
    let ((state, _), cx) = draw(
      cx,
      Viewer::new(
        vec![
          screen("a.png", 90, 90),
          Screen {
            path: PathBuf::from("gone.png"),
            image: None,
          },
        ],
        0,
      ),
    );
    let first = (cx.debug_bounds("viewer-previous").is_some(), cx.debug_bounds("viewer-next").is_some());

    click(cx, "viewer-next");

    let second = (cx.debug_bounds("viewer-previous").is_some(), cx.debug_bounds("viewer-next").is_some());
    assert_eq!((first, second, state.borrow().at), ((false, true), (true, false), 1));
  }

  #[gpui::test]
  fn a_picture_is_fitted_after_it_is_drawn_and_never_while(cx: &mut TestAppContext) {
    let ((state, _), cx) = draw(cx, Viewer::new(vec![screen("a.png", 90, 90), screen("b.png", 6_000, 200)], 0));

    cx.update(|window, _| {
      state.borrow_mut().act(Act::Step(1));
      window.refresh();
    });
    let state = state.borrow();
    let picture = state.picture().unwrap();
    let shown = placed(state.size().unwrap(), state.area.get(), state.zoom, state.offset).size.width;
    let width = cx.update(|window, _| picture::device_width(shown, window));
    let drawn = picture.fitted_already(width).is_some();
    cx.run_until_parked();

    assert!(width < 6_000);
    assert_eq!((drawn, picture.fitted_already(width).is_some()), (false, true));
  }

  #[gpui::test]
  fn the_close_button_the_wheel_and_a_drag_each_reach_the_viewer(cx: &mut TestAppContext) {
    let ((state, acts), cx) = draw(cx, Viewer::new(vec![screen("a.png", 4_000, 4_000)], 0));
    let center = cx.debug_bounds("viewer-stage").unwrap().center();

    cx.simulate_event(ScrollEvent {
      position: center,
      delta: ScrollDelta::Lines(point(0., 1.)),
      ..ScrollEvent::default()
    });
    cx.simulate_mouse_move(center + point(px(0.), px(90.)), None, Modifiers::none());
    let hovered = acts.borrow().iter().any(|act| matches!(act, Act::Drag(_)));
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(center + point(px(0.), px(20.)), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(center + point(px(0.), px(20.)), MouseButton::Left, Modifiers::none());
    click(cx, "viewer-close");

    assert!(near(state.borrow().zoom, NOTCH_ZOOM), "{}", state.borrow().zoom);
    let seen = acts.borrow();
    assert!(!hovered);
    assert!(seen.iter().any(|act| matches!(act, Act::Drag(_))), "{:?}", seen);
    assert_eq!(seen.last(), Some(&Act::Close));
  }
}

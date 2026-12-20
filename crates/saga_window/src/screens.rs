use crate::list_rows::ListRow;
use crate::picture;
use crate::picture::Picture;
use crate::style::{LINE, MONO_FAMILY, MUTED, PANEL};
use gpui::{AnyElement, App, Image, ImageFormat, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, SvgRenderer, Window, div, px, rgb};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

pub(crate) type Open = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Screen {
  pub(crate) path: PathBuf,
  pub(crate) image: Option<Arc<Picture>>,
}

pub(crate) fn screens_command(saga: &str, step: usize) -> Vec<String> {
  vec![String::from("status"), String::from("--saga"), String::from(saga), String::from("--screens"), step.to_string()]
}

pub(crate) fn screens(printed: &str) -> Vec<PathBuf> {
  printed.lines().filter(|line| !line.is_empty()).map(PathBuf::from).collect()
}

pub(crate) fn read_screens(read: Result<&str, &str>) -> Vec<PathBuf> {
  read.map(screens).unwrap_or_default()
}

pub(crate) fn shown_name(path: &Path) -> String {
  path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub(crate) fn undecodable(path: &Path) -> String {
  format!("cannot show {}", shown_name(path))
}

pub(crate) fn decode(path: &Path) -> Option<Arc<Picture>> {
  let bytes = std::fs::read(path).ok()?;
  let full = Image::from_bytes(ImageFormat::Png, bytes).to_image_data(SvgRenderer::new(Arc::new(()))).ok()?;
  Some(Arc::new(Picture::new(full)))
}

pub(crate) fn decoded(paths: Vec<PathBuf>) -> Vec<Screen> {
  paths.into_iter().map(|path| Screen { image: decode(&path), path }).collect()
}

pub(crate) fn with_screens(rows: Vec<ListRow>, screens: &[(usize, Vec<Screen>)]) -> Vec<ListRow> {
  let mut placed = Vec::with_capacity(rows.len());
  for row in rows {
    let found = match &row {
      ListRow::Buttons(number) => screens.iter().find(|(step, paths)| step == number && !paths.is_empty()),
      _ => None,
    };
    placed.push(row);
    if let Some((number, paths)) = found {
      placed.push(ListRow::Screens(*number, paths.clone()));
    }
  }
  placed
}

fn caption(path: &Path) -> AnyElement {
  div().text_xs().font_family(MONO_FAMILY).text_color(rgb(MUTED)).child(shown_name(path)).into_any_element()
}

fn thumbnail(screen: &Screen) -> AnyElement {
  let frame = div().w(px(160.)).h(px(90.)).overflow_hidden().bg(rgb(PANEL)).border_1().border_color(rgb(LINE));
  match &screen.image {
    Some(image) => frame.child(picture::shown(image.clone())).into_any_element(),
    None => frame.p(px(6.)).text_xs().text_color(rgb(MUTED)).child(undecodable(&screen.path)).into_any_element(),
  }
}

pub(crate) fn screens_strip(screens: &[Screen], on_open: Open) -> AnyElement {
  let thumbs = screens.iter().enumerate().map(|(place, screen)| {
    let open = on_open.clone();
    div()
      .id(("screen", place))
      .debug_selector(move || format!("screen-thumb-{}", place))
      .flex()
      .flex_col()
      .gap(px(4.))
      .cursor_pointer()
      .child(thumbnail(screen))
      .child(caption(&screen.path))
      .on_click(move |_, window, cx| open(place, window, cx))
  });
  let label = div().text_sm().text_color(rgb(MUTED)).child("screens");
  div().flex().flex_col().gap(px(6.)).child(label).child(div().flex().flex_row().flex_wrap().gap(px(10.)).children(thumbs)).into_any_element()
}

pub(crate) fn screens_shown(screens: &[Screen], on_open: Open) -> AnyElement {
  let shown = screens.iter().enumerate().map(|(place, screen)| {
    let body = match &screen.image {
      Some(image) => {
        let size = image.size();
        let ratio = size.width / size.height;
        div().debug_selector(move || format!("screen-image-{}", place)).w_full().aspect_ratio(ratio).child(
          div()
            .debug_selector(move || format!("screen-picture-{}", place))
            .size_full()
            .border_1()
            .border_color(rgb(LINE))
            .child(picture::shown(image.clone())),
        )
      }
      None => div().debug_selector(move || format!("screen-missing-{}", place)).text_sm().text_color(rgb(MUTED)).child(undecodable(&screen.path)),
    };
    let open = on_open.clone();
    let body = body.id(("screen-shown", place)).cursor_pointer().on_click(move |_, window, cx| open(place, window, cx));
    div().flex().flex_col().gap(px(6.)).child(caption(&screen.path)).child(body)
  });
  div().flex().flex_col().gap(px(14.)).children(shown).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{Modifiers, Render};
  use std::cell::Cell;

  #[test]
  fn the_screens_command_names_the_saga_and_the_step() {
    assert_eq!(screens_command("plan", 5), ["status", "--saga", "plan", "--screens", "5"].map(String::from).to_vec());
  }

  #[test]
  fn a_read_lists_each_printed_path_in_order_skipping_blank_lines() {
    let printed = "/p/.saga/screens/a.png\n\n/p/.saga/screens/b.png\n";

    assert_eq!(screens(printed), vec![PathBuf::from("/p/.saga/screens/a.png"), PathBuf::from("/p/.saga/screens/b.png")]);
  }

  #[test]
  fn a_read_that_printed_nothing_lists_no_screen() {
    assert!(screens("").is_empty());
  }

  #[test]
  fn a_screen_is_shown_under_its_file_name() {
    assert_eq!(shown_name(std::path::Path::new("/p/.saga/screens/band.png")), "band.png");
  }

  #[test]
  fn a_read_that_exited_2_lists_no_screen() {
    assert!(read_screens(Err("plan holds no step 9")).is_empty());
  }

  #[test]
  fn a_read_that_exited_0_lists_what_it_printed() {
    assert_eq!(read_screens(Ok("/p/.saga/screens/a.png\n")), vec![PathBuf::from("/p/.saga/screens/a.png")]);
  }

  #[test]
  fn a_screen_that_cannot_be_decoded_reads_cannot_show_its_file() {
    assert_eq!(undecodable(std::path::Path::new("/p/.saga/screens/band.png")), "cannot show band.png");
  }

  #[test]
  fn a_held_step_s_screens_sit_right_under_its_buttons() {
    let screens = decoded(vec![PathBuf::from("/p/.saga/screens/a.png")]);
    let rows = vec![ListRow::Buttons(3), ListRow::Buttons(5)];

    let placed = with_screens(rows, &[(3, screens.clone()), (5, Vec::new())]);

    assert_eq!(placed, vec![ListRow::Buttons(3), ListRow::Screens(3, screens), ListRow::Buttons(5)]);
  }

  fn written(name: &str, bytes: &[u8]) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("saga-window-screens-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
  }

  const DOT: &[u8] = include_bytes!("../tests/fixtures/dot.png");

  struct Shown(Rc<dyn Fn() -> AnyElement>);

  impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      (self.0)()
    }
  }

  fn draw(cx: &mut gpui::TestAppContext, element: Rc<dyn Fn() -> AnyElement>) -> &mut gpui::VisualTestContext {
    let (_, cx) = cx.add_window_view(|_, _| Shown(element));
    cx.run_until_parked();
    cx
  }

  #[gpui::test]
  fn a_held_row_draws_a_thumbnail_per_screen_and_a_click_opens_the_one_clicked(cx: &mut gpui::TestAppContext) {
    let screens = decoded(vec![written("one.png", DOT), written("two.png", DOT)]);
    let opened = Rc::new(Cell::new(None));
    let counted = opened.clone();
    let cx = draw(
      cx,
      Rc::new(move || {
        let counted = counted.clone();
        screens_strip(&screens, Rc::new(move |place, _, _| counted.set(Some(place))))
      }),
    );
    let first = cx.debug_bounds("screen-thumb-0");
    let second = cx.debug_bounds("screen-thumb-1");

    if let Some(bounds) = second {
      cx.simulate_click(bounds.center(), Modifiers::none());
    }

    assert!(first.is_some() && second.is_some(), "{:?} {:?}", first, second);
    assert_eq!(opened.get(), Some(1));
  }

  #[gpui::test]
  fn the_dialog_draws_each_screen_and_names_one_it_cannot_decode(cx: &mut gpui::TestAppContext) {
    let screens = decoded(vec![written("shown.png", DOT), written("broken.png", &DOT[..12])]);
    let cx = draw(cx, Rc::new(move || screens_shown(&screens, Rc::new(|_, _, _| {}))));

    assert!(cx.debug_bounds("screen-image-0").is_some());
    assert!(cx.debug_bounds("screen-missing-1").is_some());
    assert!(cx.debug_bounds("screen-image-1").is_none());
  }

  #[gpui::test]
  fn a_click_on_a_dialog_s_screen_opens_it(cx: &mut gpui::TestAppContext) {
    let screens = decoded(vec![written("first.png", DOT), written("second.png", DOT)]);
    let opened = Rc::new(Cell::new(None));
    let clicked = opened.clone();
    let on_open: Open = Rc::new(move |place, _, _| clicked.set(Some(place)));
    let cx = draw(cx, Rc::new(move || div().w(px(40.)).child(screens_shown(&screens, on_open.clone())).into_any_element()));

    let second = cx.debug_bounds("screen-image-1").unwrap();
    cx.simulate_click(second.center(), Modifiers::none());

    assert_eq!(opened.get(), Some(1));
  }

  #[gpui::test]
  fn a_shown_screen_is_as_tall_as_its_width_keeps_its_aspect(cx: &mut gpui::TestAppContext) {
    let screens = decoded(vec![written("wide.png", include_bytes!("../tests/fixtures/wide.png"))]);
    let cx = draw(cx, Rc::new(move || div().w(px(400.)).child(screens_shown(&screens, Rc::new(|_, _, _| {}))).into_any_element()));

    let bounds = cx.debug_bounds("screen-image-0").unwrap();
    let picture = cx.debug_bounds("screen-picture-0").unwrap();

    assert_eq!(bounds.size.width, px(400.));
    assert!((f32::from(bounds.size.height) - 100.).abs() <= 2., "{:?}", bounds.size);
    assert_eq!(picture, bounds);
  }

  #[test]
  fn a_png_decodes_and_a_file_holding_only_its_signature_does_not() {
    let shown = written("decodes.png", DOT);
    let corrupt = written("corrupt.png", &DOT[..12]);

    assert!(decode(&shown).is_some());
    assert!(decode(&corrupt).is_none());
  }
}

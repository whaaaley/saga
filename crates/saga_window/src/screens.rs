// The screenshots a held step's chapter captured, as `saga status --screens` lists them, which the held row and the
// sign-off dialog show.

use crate::list_rows::ListRow;
use crate::style::{LINE, MONO_FAMILY, MUTED, PANEL};
use gpui::{AnyElement, App, Image, ImageFormat, InteractiveElement, IntoElement, ParentElement, RenderImage, StatefulInteractiveElement, Styled, SvgRenderer, Window, div, img, px, rgb};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

// What a click on a thumbnail runs.
pub(crate) type Open = Rc<dyn Fn(&mut Window, &mut App)>;

// A screenshot with its image decoded where it was read, none when the window cannot draw the file.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Screen {
  pub(crate) path: PathBuf,
  pub(crate) image: Option<Arc<RenderImage>>,
}

// The command that lists step `step`'s screenshots in saga `saga`.
pub(crate) fn screens_command(saga: &str, step: usize) -> Vec<String> {
  vec![String::from("status"), String::from("--saga"), String::from(saga), String::from("--screens"), step.to_string()]
}

// The paths a `--screens` read printed, one per line, a blank line skipped.
pub(crate) fn screens(printed: &str) -> Vec<PathBuf> {
  printed.lines().filter(|line| !line.is_empty()).map(PathBuf::from).collect()
}

// The screenshots a held step lists after a `--screens` read: what it printed, or none when the read exited 2.
pub(crate) fn read_screens(read: Result<&str, &str>) -> Vec<PathBuf> {
  read.map(screens).unwrap_or_default()
}

// The name a screenshot is shown under: its file name, or the whole path when it has none.
pub(crate) fn shown_name(path: &Path) -> String {
  path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

// The muted line drawn in place of a screenshot the window cannot decode as a PNG.
pub(crate) fn undecodable(path: &Path) -> String {
  format!("cannot show {}", shown_name(path))
}

// A screenshot decoded once where it is read, none when the file is no PNG the window can draw.
pub(crate) fn decode(path: &Path) -> Option<Arc<RenderImage>> {
  let bytes = std::fs::read(path).ok()?;
  Image::from_bytes(ImageFormat::Png, bytes).to_image_data(SvgRenderer::new(Arc::new(()))).ok()
}

// Each listed path with its image decoded.
pub(crate) fn decoded(paths: Vec<PathBuf>) -> Vec<Screen> {
  paths.into_iter().map(|path| Screen { image: decode(&path), path }).collect()
}

// The list's rows with each held step's screenshots placed right under its buttons, a step with none left as it was.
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

// A thumbnail of the screenshot, or the muted line naming one the window cannot draw.
fn thumbnail(screen: &Screen) -> AnyElement {
  let frame = div().w(px(160.)).h(px(90.)).overflow_hidden().bg(rgb(PANEL)).border_1().border_color(rgb(LINE));
  match &screen.image {
    Some(image) => frame.child(img(image.clone()).size_full()).into_any_element(),
    None => frame.p(px(6.)).text_xs().text_color(rgb(MUTED)).child(undecodable(&screen.path)).into_any_element(),
  }
}

// A held row's thumbnails, each under its file name, a click on any calling `on_open`.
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
      .on_click(move |_, window, cx| open(window, cx))
  });
  let label = div().text_sm().text_color(rgb(MUTED)).child("screens");
  div().flex().flex_col().gap(px(6.)).child(label).child(div().flex().flex_row().flex_wrap().gap(px(10.)).children(thumbs)).into_any_element()
}

// The sign-off dialog's screenshots, each full width under its file name, or `cannot show <file>` for one that is no PNG.
pub(crate) fn screens_shown(screens: &[Screen]) -> AnyElement {
  let shown = screens.iter().enumerate().map(|(place, screen)| {
    let body = match &screen.image {
      Some(image) => div().debug_selector(move || format!("screen-image-{}", place)).w_full().child(img(image.clone()).w_full().border_1().border_color(rgb(LINE))),
      None => div().debug_selector(move || format!("screen-missing-{}", place)).text_sm().text_color(rgb(MUTED)).child(undecodable(&screen.path)),
    };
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

  // A file under the system's temp folder holding `bytes`, named `name`.
  fn written(name: &str, bytes: &[u8]) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("saga-window-screens-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
  }

  const DOT: &[u8] = include_bytes!("../tests/fixtures/dot.png");

  // A view drawing `element` again each frame.
  struct Shown(Rc<dyn Fn() -> AnyElement>);

  impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      (self.0)()
    }
  }

  // Opens a window whose root view draws `element`, so its elements take clicks.
  fn draw(cx: &mut gpui::TestAppContext, element: Rc<dyn Fn() -> AnyElement>) -> &mut gpui::VisualTestContext {
    let (_, cx) = cx.add_window_view(|_, _| Shown(element));
    cx.run_until_parked();
    cx
  }

  #[gpui::test]
  fn a_held_row_draws_a_thumbnail_per_screen_and_a_click_opens_the_dialog(cx: &mut gpui::TestAppContext) {
    let screens = decoded(vec![written("one.png", DOT), written("two.png", DOT)]);
    let opened = Rc::new(Cell::new(0));
    let counted = opened.clone();
    let cx = draw(
      cx,
      Rc::new(move || {
        let counted = counted.clone();
        screens_strip(&screens, Rc::new(move |_, _| counted.set(counted.get() + 1)))
      }),
    );
    let first = cx.debug_bounds("screen-thumb-0");
    let second = cx.debug_bounds("screen-thumb-1");

    if let Some(bounds) = second {
      cx.simulate_click(bounds.center(), Modifiers::none());
    }

    assert!(first.is_some() && second.is_some(), "{:?} {:?}", first, second);
    assert_eq!(opened.get(), 1);
  }

  #[gpui::test]
  fn the_dialog_draws_each_screen_and_names_one_it_cannot_decode(cx: &mut gpui::TestAppContext) {
    let screens = decoded(vec![written("shown.png", DOT), written("broken.png", &DOT[..12])]);
    let cx = draw(cx, Rc::new(move || screens_shown(&screens)));

    assert!(cx.debug_bounds("screen-image-0").is_some());
    assert!(cx.debug_bounds("screen-missing-1").is_some());
    assert!(cx.debug_bounds("screen-image-1").is_none());
  }

  #[test]
  fn a_png_decodes_and_a_file_holding_only_its_signature_does_not() {
    let shown = written("decodes.png", DOT);
    let corrupt = written("corrupt.png", &DOT[..12]);

    assert!(decode(&shown).is_some());
    assert!(decode(&corrupt).is_none());
  }
}

use crate::components::file_name;
use crate::list_rows::ListRow;
use crate::parse::{Label, Mark, Run, View};
use crate::picture;
use crate::picture::Picture;
use crate::style::{LINE, MONO_FAMILY, MUTED, PANEL};
use gpui::{AnyElement, App, Image, ImageFormat, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, SvgRenderer, Window, div, px, rgb};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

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

pub(crate) fn listed(run: Run) -> Option<Vec<PathBuf>> {
  match run {
    Run::Exited { code: 0, stdout, .. } => Some(read_screens(Ok(&stdout))),
    _ => None,
  }
}

pub(crate) fn shown_name(path: &Path) -> String {
  path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub(crate) fn undecodable(path: &Path) -> String {
  format!("cannot show {}", shown_name(path))
}

fn full_image(path: &Path) -> Option<Arc<gpui::RenderImage>> {
  let bytes = std::fs::read(path).ok()?;
  Image::from_bytes(ImageFormat::Png, bytes).to_image_data(SvgRenderer::new(Arc::new(()))).ok()
}

pub(crate) fn decode(path: &Path) -> Option<Arc<Picture>> {
  Some(Arc::new(Picture::new(full_image(path)?)))
}

const THUMB_PIXELS: u32 = 2 * THUMB_WIDTH as u32;

type Stamp = (Option<std::time::SystemTime>, u64);

type Thumbnails = HashMap<PathBuf, (Stamp, Option<Arc<Picture>>)>;

static THUMBNAILS: Mutex<Option<Thumbnails>> = Mutex::new(None);

fn stamp(path: &Path) -> Stamp {
  std::fs::metadata(path).map_or((None, 0), |meta| (meta.modified().ok(), meta.len()))
}

fn thumbnail_of(path: &Path) -> Option<Arc<Picture>> {
  let now = stamp(path);
  let mut cache = THUMBNAILS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
  let held = cache.get_or_insert_with(HashMap::new);
  if let Some((_, image)) = held.get(path).filter(|(at, _)| *at == now) {
    return image.clone();
  }
  let image = full_image(path).map(|full| Arc::new(Picture::at_most(full, THUMB_PIXELS)));
  held.insert(path.to_path_buf(), (now, image.clone()));
  image
}

pub(crate) fn decoded(paths: Vec<PathBuf>) -> Vec<Screen> {
  paths.into_iter().map(|path| Screen { image: thumbnail_of(&path), path }).collect()
}

pub(crate) struct ShownStep {
  pub(crate) number: usize,
  pub(crate) title: String,
  pub(crate) settled: bool,
}

pub(crate) fn shown_steps(view: &View, signing: &[usize]) -> Vec<ShownStep> {
  let View::Saga { status, .. } = view else { return Vec::new() };
  let mut chapter = Label::Active;
  let mut shown = Vec::new();
  for line in &status.chapters {
    if let Some((_, _, state)) = &line.group {
      chapter = state.clone();
    }
    let passed_user = line.label == Label::Passed && line.mark == Some(Mark::User);
    if signing.contains(&line.number) || passed_user {
      shown.push(ShownStep {
        number: line.number,
        title: line.title.clone(),
        settled: passed_user && chapter == Label::Passed,
      });
    }
  }
  shown
}

type Listed = HashMap<(String, usize, String), Vec<PathBuf>>;

static LISTED: Mutex<Option<Listed>> = Mutex::new(None);

pub(crate) fn step_screens(run: &str, shown: Vec<ShownStep>, list: impl Fn(usize) -> Option<Vec<PathBuf>>) -> Vec<(usize, Vec<Screen>)> {
  shown
    .into_iter()
    .map(|step| {
      let key = (String::from(run), step.number, step.title);
      let kept = step.settled.then(|| LISTED.lock().ok().and_then(|cache| cache.as_ref()?.get(&key).cloned())).flatten();
      let paths = kept.unwrap_or_else(|| {
        let paths = list(step.number);
        if step.settled
          && let (Some(paths), Ok(mut cache)) = (&paths, LISTED.lock())
        {
          cache.get_or_insert_with(HashMap::new).insert(key, paths.clone());
        }
        paths.unwrap_or_default()
      });
      (step.number, decoded(paths))
    })
    .collect()
}

pub(crate) fn with_screens(rows: Vec<ListRow>, screens: &[(usize, Vec<Screen>)]) -> Vec<ListRow> {
  let found = |number: usize| screens.iter().find(|(step, paths)| *step == number && !paths.is_empty());
  let mut placed = Vec::with_capacity(rows.len());
  let mut pending: Option<&(usize, Vec<Screen>)> = None;
  for row in rows {
    let ends = matches!(row, ListRow::Step(_) | ListRow::Header(_) | ListRow::Milestone(_));
    if ends && let Some((number, paths)) = pending.take() {
      placed.push(ListRow::Screens(*number, paths.clone()));
    }
    let starts = match &row {
      ListRow::Step(line) => found(line.number),
      _ => None,
    };
    let buttons = match &row {
      ListRow::Buttons(number) => pending.filter(|(step, _)| step == number),
      _ => None,
    };
    placed.push(row);
    if let Some((number, paths)) = buttons {
      placed.push(ListRow::Screens(*number, paths.clone()));
      pending = None;
    }
    if starts.is_some() {
      pending = starts;
    }
  }
  if let Some((number, paths)) = pending {
    placed.push(ListRow::Screens(*number, paths.clone()));
  }
  placed
}

const THUMB_WIDTH: f32 = 160.;

fn caption(path: &Path) -> AnyElement {
  div().w(px(THUMB_WIDTH)).text_xs().font_family(MONO_FAMILY).text_color(rgb(MUTED)).child(file_name::cut(shown_name(path))).into_any_element()
}

fn thumbnail(screen: &Screen) -> AnyElement {
  let frame = div().w(px(THUMB_WIDTH)).h(px(90.)).overflow_hidden().bg(rgb(PANEL)).border_1().border_color(rgb(LINE));
  match &screen.image {
    Some(image) => frame.child(picture::shown(image.clone())).into_any_element(),
    None => frame.p(px(6.)).text_xs().text_color(rgb(MUTED)).child(undecodable(&screen.path)).into_any_element(),
  }
}

pub(crate) fn screens_strip(step: usize, screens: &[Screen], on_open: Open) -> AnyElement {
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
  div()
    .id(("screens", step))
    .flex()
    .flex_col()
    .gap(px(6.))
    .child(label)
    .child(div().flex().flex_row().flex_wrap().gap(px(10.)).children(thumbs))
    .into_any_element()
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
  fn a_listing_that_exited_2_lists_no_screen_and_one_that_exited_0_lists_its_paths() {
    assert_eq!(listed(crate::fixtures::exited(2, "/p/a.png\n")), None);
    assert_eq!(listed(crate::fixtures::exited(0, "/p/a.png\n")), Some(vec![PathBuf::from("/p/a.png")]));
  }

  #[test]
  fn a_screen_that_cannot_be_decoded_reads_cannot_show_its_file() {
    assert_eq!(undecodable(std::path::Path::new("/p/.saga/screens/band.png")), "cannot show band.png");
  }

  fn line(number: usize, label: Label) -> crate::parse::ChapterLine {
    crate::parse::ChapterLine {
      number,
      ..crate::fixtures::chapter(label, 0)
    }
  }

  fn finding() -> crate::parse::Step {
    crate::parse::Step {
      label: crate::parse::StepLabel::Answered,
      title: "a finding".into(),
    }
  }

  #[test]
  fn a_waiting_step_s_screens_sit_right_under_its_buttons() {
    let screens = decoded(vec![PathBuf::from("/p/.saga/screens/a.png")]);
    let rows = vec![
      ListRow::Step(line(3, Label::Waiting)),
      ListRow::Buttons(3),
      ListRow::Detail(finding()),
      ListRow::Step(line(5, Label::Waiting)),
      ListRow::Buttons(5),
    ];

    let placed = with_screens(rows, &[(3, screens.clone()), (5, Vec::new())]);

    let expected = vec![
      ListRow::Step(line(3, Label::Waiting)),
      ListRow::Buttons(3),
      ListRow::Screens(3, screens),
      ListRow::Detail(finding()),
      ListRow::Step(line(5, Label::Waiting)),
      ListRow::Buttons(5),
    ];
    assert_eq!(placed, expected);
  }

  #[test]
  fn a_passed_step_s_screens_sit_after_its_rounds_before_the_next_step() {
    let screens = decoded(vec![PathBuf::from("/p/.saga/screens/a.png")]);
    let rows = vec![ListRow::Step(line(3, Label::Passed)), ListRow::Detail(finding()), ListRow::Step(line(4, Label::Passed))];

    let placed = with_screens(rows, &[(3, screens.clone())]);

    let expected = vec![ListRow::Step(line(3, Label::Passed)), ListRow::Detail(finding()), ListRow::Screens(3, screens), ListRow::Step(line(4, Label::Passed))];
    assert_eq!(placed, expected);
  }

  #[test]
  fn the_last_step_s_screens_close_the_list() {
    let screens = decoded(vec![PathBuf::from("/p/.saga/screens/a.png")]);

    let placed = with_screens(vec![ListRow::Step(line(7, Label::Passed))], &[(7, screens.clone())]);

    assert_eq!(placed, vec![ListRow::Step(line(7, Label::Passed)), ListRow::Screens(7, screens)]);
  }

  fn user(number: usize, label: Label, chapter: Option<Label>) -> crate::parse::ChapterLine {
    crate::parse::ChapterLine {
      mark: Some(Mark::User),
      group: chapter.map(|state| (1, String::from("c"), state)),
      ..line(number, label)
    }
  }

  fn numbers(shown: &[ShownStep]) -> Vec<(usize, bool)> {
    shown.iter().map(|step| (step.number, step.settled)).collect()
  }

  #[test]
  fn waiting_steps_and_passed_user_steps_show_screens_settled_once_their_chapter_passed() {
    let mut command = line(2, Label::Passed);
    command.mark = Some(Mark::Check);
    let chapters = vec![
      user(1, Label::Passed, Some(Label::Passed)),
      command,
      user(3, Label::Passed, Some(Label::Active)),
      user(4, Label::Waiting, None),
      user(5, Label::Locked, None),
    ];

    let shown = shown_steps(&crate::fixtures::asked_view(chapters), &[4]);

    assert_eq!(numbers(&shown), vec![(1, true), (3, false), (4, false)]);
  }

  #[test]
  fn a_settled_step_s_listing_is_read_once_and_an_unsettled_one_each_time() {
    let reads = std::cell::RefCell::new(Vec::new());
    let list = |number: usize| {
      reads.borrow_mut().push(number);
      Some(Vec::new())
    };
    let steps = || {
      vec![
        ShownStep { number: 1, title: "a".into(), settled: true },
        ShownStep {
          number: 2,
          title: "b".into(),
          settled: false,
        },
      ]
    };

    step_screens("settled-once", steps(), list);
    step_screens("settled-once", steps(), list);

    assert_eq!(*reads.borrow(), vec![1, 2, 2]);
  }

  #[test]
  fn a_settled_step_whose_listing_failed_is_read_again_until_one_lands() {
    let reads = std::cell::RefCell::new(0);
    let list = |_: usize| {
      *reads.borrow_mut() += 1;
      (*reads.borrow() > 1).then(|| vec![PathBuf::from("/p/.saga/screens/late.png")])
    };
    let steps = || vec![ShownStep { number: 1, title: "a".into(), settled: true }];

    let failed = step_screens("failed-then-landed", steps(), list);
    let landed = step_screens("failed-then-landed", steps(), list);
    let kept = step_screens("failed-then-landed", steps(), list);

    let paths = |screens: &[(usize, Vec<Screen>)]| screens[0].1.iter().map(|screen| screen.path.clone()).collect::<Vec<_>>();
    assert_eq!(paths(&failed), Vec::<PathBuf>::new());
    assert_eq!(paths(&landed), vec![PathBuf::from("/p/.saga/screens/late.png")]);
    assert_eq!((paths(&kept), *reads.borrow()), (paths(&landed), 2));
  }

  #[test]
  fn a_thumbnail_is_at_most_twice_the_thumb_width_and_opening_it_reads_it_whole() {
    let pixels = image::RgbaImage::from_pixel(1000, 500, image::Rgba([10, 20, 30, 255]));
    let path = std::env::temp_dir().join(format!("saga-window-thumb-{}.png", std::process::id()));
    pixels.save(&path).unwrap();

    let thumbs = decoded(vec![path.clone()]);
    let whole = decode(&path);

    let width = |screens: &[Screen]| screens[0].image.as_ref().map(|image| image.size().width);
    assert_eq!(width(&thumbs), Some(px(THUMB_PIXELS as f32)));
    assert_eq!(whole.map(|image| image.size().width), Some(px(1000.)));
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
  fn a_picture_opens_on_a_click_while_another_step_s_pictures_show_beside_it(cx: &mut gpui::TestAppContext) {
    let screens = decoded(vec![written("one.png", DOT)]);
    let opened = Rc::new(std::cell::RefCell::new(Vec::new()));
    let counted = opened.clone();
    let cx = draw(
      cx,
      Rc::new(move || {
        let strip = |step: usize| {
          let counted = counted.clone();
          let strip = screens_strip(step, &screens, Rc::new(move |_, _, _| counted.borrow_mut().push(step)));
          div().debug_selector(move || format!("strip-{}", step)).child(strip)
        };
        div().flex().flex_col().children([strip(3), strip(7), strip(9)]).into_any_element()
      }),
    );

    for step in ["strip-3", "strip-7", "strip-9"] {
      let bounds = cx.debug_bounds(step).unwrap();
      cx.simulate_click(gpui::point(bounds.left() + px(20.), bounds.bottom() - px(40.)), Modifiers::none());
    }

    assert_eq!(*opened.borrow(), vec![3, 7, 9]);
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
        screens_strip(1, &screens, Rc::new(move |place, _, _| counted.set(Some(place))))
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

  #[test]
  fn a_png_decodes_and_a_file_holding_only_its_signature_does_not() {
    let shown = written("decodes.png", DOT);
    let corrupt = written("corrupt.png", &DOT[..12]);

    assert!(decode(&shown).is_some());
    assert!(decode(&corrupt).is_none());
  }
}

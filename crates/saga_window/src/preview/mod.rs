use crate::components::scroll::Scroll;
use crate::sign_off;
use crate::style;
use crate::style::{BACKGROUND, HOVERED, LINE, LINE_RATIO, MUTED, PANEL, SURFACE, TEXT};
use gpui::{AnyElement, App, Context, FocusHandle, FontWeight, IntoElement, KeyDownEvent, Pixels, Render, Window, div, prelude::*, px, rgb};

use std::path::PathBuf;

mod catalog;
mod samples;
pub(crate) mod stress;
mod text_field;

const LIST_WIDTH: f32 = 220.;
const STATES_WIDTH: f32 = 960.;

type Draw = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

pub(crate) struct State {
  name: &'static str,
  width: f32,
  height: Option<f32>,
  draw: Draw,
}

pub(crate) struct Component {
  name: &'static str,
  group: &'static str,
  files: &'static [&'static str],
  states: Vec<State>,
}

impl State {
  fn size(&self) -> String {
    match self.height {
      Some(height) => format!("{} x {}", self.width, height),
      None => format!("{} wide", self.width),
    }
  }
}

thread_local! {
  static VISIT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(super) fn visit() -> u64 {
  VISIT.get()
}

pub(super) fn next_visit() {
  VISIT.set(VISIT.get() + 1);
}

fn slug(name: &str) -> String {
  name.to_lowercase().replace(' ', "-")
}

pub(crate) fn names() -> Vec<String> {
  catalog::components().iter().map(|component| slug(component.name)).collect()
}

pub(crate) fn chosen(args: &[String]) -> Result<usize, String> {
  let names = names();
  let usage = || format!("usage: saga-window-preview [--list | <component> | --measure <component> <seconds>]\ncomponents: {}", names.join(", "));
  match args {
    [] => Ok(0),
    [name] => names.iter().position(|known| known == name).ok_or_else(|| format!("no component {}\n{}", name, usage())),
    _ => Err(usage()),
  }
}

fn stepped(shown: usize, key: &str, count: usize) -> usize {
  match key {
    "up" => shown.saturating_sub(1),
    "down" => (shown + 1).min(count.saturating_sub(1)),
    "home" => 0,
    "end" => count.saturating_sub(1),
    _ => shown,
  }
}

fn revealed(scrolled: f32, height: f32, top: f32, bottom: f32) -> f32 {
  top.min(scrolled).max(bottom - height)
}

fn reveal(list: &Scroll, index: usize) -> Option<f32> {
  let (view, item) = (list.view(), list.item(index)?);
  let to = revealed(list.landing(), f32::from(view.size.height), f32::from(item.top() - view.top()), f32::from(item.bottom() - view.top()));
  (to != list.landing()).then_some(to)
}

pub(crate) struct Preview {
  pub(crate) focus: FocusHandle,
  components: Vec<Component>,
  shown: usize,
  list: Scroll,
  fitted: Option<Pixels>,
  states: Scroll,
  executable: PathBuf,
  started_build: Option<u64>,
  failed_build: Option<u64>,
}

impl Preview {
  pub(crate) fn new(shown: usize, cx: &mut Context<Self>) -> Preview {
    let executable = std::env::current_exe().unwrap_or_default();
    Preview {
      focus: cx.focus_handle(),
      components: catalog::components(),
      shown,
      list: Scroll::new(rgb(LINE)),
      fitted: None,
      states: Scroll::new(rgb(LINE)),
      started_build: sign_off::standing_at(&executable).map(|standing| standing.inode),
      executable,
      failed_build: None,
    }
  }

  pub(crate) fn shown_name(&self) -> String {
    slug(self.components[self.shown].name)
  }

  pub(crate) fn newer_build(&self) -> Option<(u64, PathBuf, PathBuf)> {
    let inode = sign_off::replacement(self.started_build, sign_off::standing_at(&self.executable), false, self.failed_build)?;
    Some((inode, self.executable.clone(), PathBuf::from(self.shown_name())))
  }

  pub(crate) fn keep_running(&mut self, failed: u64) {
    self.failed_build = Some(failed);
  }

  fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
    self.shown = index;
    next_visit();
    if let Some(to) = reveal(&self.list, index) {
      self.list.glide(to, window, cx);
    }
    self.states.jump(0.);
    cx.notify();
  }

  fn keep_shown_in_view(&self, cx: &mut Context<Self>) {
    if let Some(to) = reveal(&self.list, self.shown) {
      self.list.jump(to);
      cx.notify();
    }
  }

  fn component_list(&self, cx: &mut Context<Self>) -> AnyElement {
    let rows = self.components.iter().enumerate().map(|(index, component)| {
      let opens = index == 0 || self.components[index - 1].group != component.group;
      let heading = opens.then(|| {
        div()
          .px_2()
          .pt(px(16.))
          .pb_1()
          .text_size(px(11.))
          .font_weight(FontWeight::SEMIBOLD)
          .text_color(rgb(MUTED))
          .child(component.group.to_uppercase())
      });
      let line = div()
        .id(("component", index))
        .debug_selector(move || format!("component-{}", index))
        .flex()
        .items_center()
        .h(px(28.))
        .px_2()
        .rounded(px(6.))
        .cursor_pointer();
      let line = if index == self.shown {
        line.bg(rgb(SURFACE)).text_color(rgb(TEXT))
      } else {
        line.text_color(rgb(MUTED)).hover(|style| style.bg(rgb(HOVERED)))
      };
      let line = line.child(component.name).on_click(cx.listener(move |this, _, window, cx| this.show(index, window, cx)));
      div().flex_none().flex().flex_col().children(heading).child(line)
    });
    let list = div().size_full().px_2().pb(px(16.)).flex().flex_col().children(rows);
    self.list.area("components", list).flex_none().w(px(LIST_WIDTH)).h_full().bg(rgb(PANEL)).border_r_1().border_color(rgb(LINE)).into_any_element()
  }

  fn shown_states(&self, window: &mut Window, cx: &mut App) -> AnyElement {
    let component = &self.components[self.shown];
    let title = div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(component.name);
    let files = component.files.iter().map(|file| format!("src/{}.rs", file)).collect::<Vec<String>>().join(", ");
    let head = div().flex_none().flex().flex_col().gap_1().child(title).child(div().text_size(px(12.)).text_color(rgb(MUTED)).child(files));
    let states = component.states.iter().enumerate().map(|(index, state)| {
      let label = div()
        .flex()
        .gap_2()
        .text_size(px(12.))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(state.name))
        .child(div().text_color(rgb(MUTED)).child(state.size()));
      let frame = div()
        .id((component.name, index))
        .debug_selector(move || format!("state-{}", index))
        .relative()
        .flex_none()
        .flex()
        .flex_col()
        .overflow_hidden()
        .w(px(state.width))
        .bg(rgb(BACKGROUND));
      let frame = match state.height {
        Some(height) => frame.h(px(height)),
        None => frame,
      };
      let edged = div().flex().border_1().border_color(rgb(LINE)).child(frame.child((state.draw)(window, cx)));
      div().flex_none().flex().flex_col().items_start().gap_2().child(label).child(edged)
    });
    let body = div().size_full().p(px(24.)).flex().flex_col().items_start().gap(px(28.));
    let body = body.child(head).children(states.collect::<Vec<_>>());
    let page = self.states.area("states", body).flex_1().min_w(px(STATES_WIDTH)).h_full();
    div().id("page").flex_1().min_w_0().h_full().flex().overflow_x_scroll().child(page).into_any_element()
  }
}

impl Render for Preview {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let height = window.viewport_size().height;
    if self.fitted.replace(height) != Some(height) {
      cx.on_next_frame(window, |this, _, cx| this.keep_shown_in_view(cx));
    }
    stress::begin_frame();
    crate::animation::tick(std::time::Instant::now());
    window.request_animation_frame();
    let list = self.component_list(cx);
    let states = self.shown_states(window, cx);
    div()
      .size_full()
      .flex()
      .track_focus(&self.focus)
      .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.show(stepped(this.shown, &event.keystroke.key, this.components.len()), window, cx)))
      .bg(rgb(PANEL))
      .font_family(style::SANS_FAMILY)
      .font_features(style::tabular_figures())
      .text_color(rgb(TEXT))
      .text_size(px(14.))
      .line_height(px(14. * LINE_RATIO))
      .child(list)
      .child(states)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::icons::{BIG_ICON, SMALL_ICON};
  use gpui::{Modifiers, TestAppContext};
  use std::collections::HashSet;

  const DRAWS_NOTHING_ITSELF: [&str; 5] = ["agent_output", "diff", "highlight", "log_pane", "raw_text"];

  fn source_files(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    entries.flat_map(|path| if path.is_dir() { source_files(&path) } else { vec![path] }).collect()
  }

  fn writes_a_color(line: &str) -> bool {
    let hex = line.split("0x").skip(1).any(|rest| rest.chars().take_while(char::is_ascii_hexdigit).count() == 6);
    let called = |name: &&str| line.match_indices(&format!("{}(", name)).any(|(at, _)| !line[..at].ends_with('_'));
    hex || ["black", "white", "hsla"].iter().any(called)
  }

  #[test]
  fn every_icon_is_drawn_through_the_two_sizes() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = source_files(&folder).into_iter().filter(|path| !path.ends_with("icons.rs") && !path.ends_with("preview/mod.rs"));
    let own: Vec<_> = files.filter(|path| std::fs::read_to_string(path).unwrap().contains("svg()")).collect();

    assert_eq!((BIG_ICON.pixels(), SMALL_ICON.pixels()), (20., 16.));
    assert!(own.is_empty(), "{own:?} draws an icon past icons::icon");
  }

  #[test]
  fn only_the_palette_writes_a_color() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = source_files(&folder).into_iter().filter(|path| !path.ends_with("style.rs"));
    let found: Vec<String> = files
      .flat_map(|path| {
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<String> = text.lines().filter(|line| writes_a_color(line)).map(|line| format!("{}: {}", path.display(), line.trim())).collect();
        lines
      })
      .collect();

    assert!(found.is_empty(), "{:#?}", found);
  }

  #[test]
  fn the_palette_page_shows_every_color_of_the_palette() {
    let style = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/style.rs")).unwrap();
    let named = |value: &str| -> HashSet<String> {
      let lines = style.lines().filter(|line| line.contains(value));
      lines.filter_map(|line| line.split("const ").nth(1)?.split(':').next()).map(String::from).collect()
    };
    let colors: HashSet<String> = catalog::COLORS.iter().map(|(name, ..)| String::from(*name)).collect();
    let mixes: HashSet<String> = catalog::MIXES.iter().map(|(name, ..)| String::from(*name)).collect();

    assert_eq!((named(": u32 = 0x"), named(": u32 = mix(")), (colors, mixes));
  }

  #[test]
  fn each_mix_on_the_palette_page_is_made_as_it_says() {
    for (name, color, from, percent, _) in catalog::MIXES {
      let (_, from, _) = catalog::COLORS.into_iter().find(|(known, ..)| *known == from).unwrap();
      assert_eq!(color, crate::style::mix(from, percent), "{}", name);
    }
  }

  #[test]
  fn every_component_file_is_shown_or_draws_nothing_itself() {
    let shown: HashSet<String> = catalog::components().iter().flat_map(|component| component.files).map(|file| String::from(*file)).collect();
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/components");
    let names = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path().file_stem().unwrap().to_string_lossy().into_owned());
    let missing: Vec<String> = names.filter(|name| !DRAWS_NOTHING_ITSELF.contains(&name.as_str()) && !shown.contains(&format!("components/{}", name))).collect();

    assert!(missing.is_empty(), "{:?}", missing);
  }

  #[test]
  fn every_file_a_component_names_exists() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for component in catalog::components() {
      for file in component.files {
        assert!(root.join(format!("{}.rs", file)).is_file(), "{}", file);
      }
    }
  }

  #[test]
  fn each_group_s_components_sit_together_and_no_name_repeats() {
    let components = catalog::components();
    let mut groups: Vec<&str> = components.iter().map(|component| component.group).collect();
    groups.dedup();
    let names: HashSet<String> = components.iter().map(|component| slug(component.name)).collect();

    assert_eq!(groups.len(), groups.iter().collect::<HashSet<_>>().len());
    assert_eq!(names.len(), components.len());
  }

  #[test]
  fn a_named_component_is_chosen_and_an_unknown_one_is_refused_with_every_name() {
    let names = catalog::components();
    let last = names.len() - 1;

    assert_eq!(chosen(&[]), Ok(0));
    assert_eq!(chosen(&[slug(names[last].name)]), Ok(last));
    assert!(chosen(&[String::from("nothing")]).unwrap_err().contains("run-log"));
    assert!(chosen(&[String::from("a"), String::from("b")]).unwrap_err().starts_with("usage"));
  }

  #[test]
  fn the_arrow_keys_step_through_the_list_and_stop_at_its_ends() {
    let steps = [(0, "up"), (0, "down"), (2, "down"), (1, "up"), (2, "home"), (0, "end"), (1, "a")].map(|(shown, key)| stepped(shown, key, 3));

    assert_eq!(steps, [0, 1, 2, 0, 0, 2, 1]);
  }

  #[gpui::test]
  fn every_component_draws_each_of_its_states_at_its_size(cx: &mut TestAppContext) {
    for (index, component) in catalog::components().into_iter().enumerate() {
      let (_, cx) = cx.add_window_view(|_, cx| Preview::new(index, cx));
      cx.run_until_parked();
      for (at, state) in component.states.iter().enumerate() {
        let selector: &'static str = format!("state-{}", at).leak();
        let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{} {}", component.name, state.name));

        assert_eq!(bounds.size.width, px(state.width), "{} {}", component.name, state.name);
        assert!(bounds.size.height > px(0.), "{} {}", component.name, state.name);
        assert!(state.height.is_none_or(|height| bounds.size.height == px(height)), "{} {}", component.name, state.name);
      }
    }
  }

  #[test]
  fn the_list_moves_only_as_far_as_the_chosen_component_needs() {
    let moves = [(100., 120.), (40., 68.), (380., 408.)].map(|(top, bottom)| revealed(50., 300., top, bottom));

    assert_eq!(moves, [50., 40., 108.]);
  }

  #[gpui::test]
  fn choosing_a_component_below_the_view_glides_the_list_to_it(cx: &mut TestAppContext) {
    let (preview, cx) = cx.add_window_view(|window, cx| {
      let preview = Preview::new(0, cx);
      window.focus(&preview.focus, cx);
      preview
    });
    cx.simulate_resize(gpui::size(px(1280.), px(400.)));
    cx.run_until_parked();

    cx.simulate_keystrokes("end");

    let (landing, foot) = preview.read_with(cx, |preview, _| (preview.list.landing(), preview.list.overflow()));
    assert!(landing > 0. && landing <= foot, "{} of {}", landing, foot);
  }

  fn open_on(component: usize, height: f32, cx: &mut TestAppContext) -> (&'static str, &mut gpui::VisualTestContext) {
    let bounds = gpui::Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(1280.), px(height)));
    let options = gpui::WindowOptions {
      window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
      ..Default::default()
    };
    let window = cx.update(|cx| cx.open_window(options, |_, cx| cx.new(|cx| Preview::new(component, cx)))).expect("a window");
    let cx = gpui::VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.run_until_parked();
    (format!("component-{}", component).leak(), cx)
  }

  fn run_next_frame(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
  }

  #[gpui::test]
  fn the_list_opens_on_a_component_named_below_the_view(cx: &mut TestAppContext) {
    let (row, cx) = open_on(names().len() - 1, 400., cx);
    let before = cx.debug_bounds(row).expect("the named row");

    run_next_frame(cx);

    let after = cx.debug_bounds(row).expect("the named row");
    assert!(before.top() >= px(400.), "the row starts in view at {:?}", before);
    assert!(after.top() >= px(0.) && after.bottom() <= px(400.), "the row opens at {:?}", after);
  }

  #[gpui::test]
  fn the_list_stays_still_as_the_window_shrinks_with_the_shown_component_in_view(cx: &mut TestAppContext) {
    let (row, cx) = open_on(0, 900., cx);
    run_next_frame(cx);
    let before = cx.debug_bounds(row).expect("the shown row");

    cx.simulate_resize(gpui::size(px(1280.), px(400.)));
    cx.run_until_parked();
    run_next_frame(cx);

    assert_eq!(cx.debug_bounds(row), Some(before));
  }

  #[gpui::test]
  fn the_list_keeps_the_shown_component_in_view_as_the_window_shrinks(cx: &mut TestAppContext) {
    let (row, cx) = open_on(names().len() - 1, 900., cx);
    run_next_frame(cx);

    cx.simulate_resize(gpui::size(px(1280.), px(400.)));
    cx.run_until_parked();
    let before = cx.debug_bounds(row).expect("the shown row");
    run_next_frame(cx);

    let after = cx.debug_bounds(row).expect("the shown row");
    assert!(before.bottom() > px(400.), "the row never left the view: {:?}", before);
    assert!(after.top() >= px(0.) && after.bottom() <= px(400.), "the row sits at {:?}", after);
  }

  #[gpui::test]
  fn the_screenshot_viewer_s_page_works_as_the_window_s_does(cx: &mut TestAppContext) {
    let place = catalog::components().iter().position(|component| component.name == "Screenshot viewer").unwrap();
    let (_, cx) = cx.add_window_view(|_, cx| Preview::new(place, cx));
    cx.simulate_resize(gpui::size(px(1280.), px(4_000.)));
    cx.run_until_parked();
    let next = cx.debug_bounds("viewer-next").unwrap();

    cx.simulate_click(next.center(), Modifiers::none());
    cx.run_until_parked();

    assert_ne!(cx.debug_bounds("viewer-next"), Some(next));
  }

  #[gpui::test]
  fn a_click_and_an_arrow_key_each_change_the_shown_component(cx: &mut TestAppContext) {
    let (preview, cx) = cx.add_window_view(|window, cx| {
      let preview = Preview::new(0, cx);
      window.focus(&preview.focus, cx);
      preview
    });
    cx.run_until_parked();
    let second = cx.debug_bounds("component-2").unwrap();

    cx.simulate_click(second.center(), Modifiers::none());
    let clicked = preview.read_with(cx, |preview, _| preview.shown);
    cx.simulate_keystrokes("down");
    let stepped = preview.read_with(cx, |preview, _| preview.shown);

    assert_eq!((clicked, stepped), (2, 3));
  }

  #[gpui::test]
  fn a_run_log_scrolled_up_or_opened_at_its_top_shows_its_latest_button(cx: &mut TestAppContext) {
    let run_log = names().iter().position(|name| name == "run-log").unwrap();
    let (preview, cx) = cx.add_window_view(|_, cx| Preview::new(run_log, cx));
    cx.simulate_resize(gpui::size(px(1280.), px(2600.)));
    let redraw = |cx: &mut gpui::VisualTestContext| {
      for _ in 0..3 {
        preview.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
      }
    };
    redraw(cx);
    let opened_at_top = cx.debug_bounds("latest-pill").unwrap();
    assert!(cx.debug_bounds("state-2").unwrap().contains(&opened_at_top.center()));
    let frame = cx.debug_bounds("state-3").unwrap();

    cx.simulate_event(gpui::ScrollEvent {
      position: frame.center(),
      delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(200.))),
      ..Default::default()
    });
    redraw(cx);
    let offered = cx.debug_bounds("latest-pill").unwrap();

    assert!(frame.contains(&offered.center()));
  }

  #[gpui::test]
  fn a_replaced_executable_is_a_newer_build_shown_on_the_same_component_until_it_fails(cx: &mut TestAppContext) {
    let executable = std::env::temp_dir().join(format!("saga-preview-build-{}", std::process::id()));
    std::fs::write(&executable, "old").unwrap();
    let (preview, cx) = cx.add_window_view(|_, cx| Preview::new(1, cx));
    let inode = sign_off::standing_at(&executable).map(|standing| standing.inode);

    let (same, newer, failed) = preview.update(cx, |preview, _| {
      (preview.executable, preview.started_build) = (executable.clone(), inode);
      let same = preview.newer_build();
      preview.started_build = Some(0);
      let newer = preview.newer_build();
      preview.keep_running(inode.unwrap());
      (same, newer, preview.newer_build())
    });
    std::fs::remove_file(&executable).unwrap();

    assert_eq!((same, failed), (None, None));
    assert_eq!(newer, Some((inode.unwrap(), executable, PathBuf::from("tab-bar"))));
  }
}

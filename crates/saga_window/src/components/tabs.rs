// A bar of rounded tabs under a 1px border, each a state icon, a name and a muted detail: the shown
// tab filled with its name white, the others' names muted, a hovered tab lit with an X that closes it.

use crate::animation;
use crate::components::close_button;
use crate::components::fade;
use crate::components::fade::Fill;
use crate::icons::{BELL_PATH, CHECKED_PATH, ISSUES_OPEN_PATH, ISSUES_PATH, SIDEBAR_OPEN_PATH, SIDEBAR_PATH, SPINNER_PATH, WARNING_PATH};
use crate::style;
use crate::style::{ATTENTION, BLUE, DING, HOVERED, LINE, LINE_RATIO, MUTED, RED, SURFACE, TEXT, TOP_BAR_HEIGHT, WAITING};
use gpui::{
  AnyElement, App, Div, ElementId, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Rgba, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, Transformation, Window, div, percentage, px, rgb, svg,
};
use std::rc::Rc;

pub enum TabState {
  Running,
  Complete,
  // Complete and not yet seen.
  Bell,
  Problem,
}

pub struct Tab {
  pub name: String,
  pub detail: String,
  pub state: TabState,
  pub since_ding: Option<std::time::Duration>,
  // Whether the tab's saga waits on the user: a held step, a drop or accept request, or Begin.
  pub waiting: bool,
}

const TAB_ICON: f32 = 16.;
// Gaps of 8px between the icon, text and X, and 8px and 4px of side padding.
const TAB_GAPS: f32 = 8. * 2. + 8. + 4.;
// A tab shrinks no narrower than its icon, X, gaps and padding, so its controls never overlap the next tab.
const TAB_MIN: f32 = TAB_ICON + close_button::CLOSE_SIZE + TAB_GAPS;

pub fn state_icon(state: &TabState) -> AnyElement {
  let glyph = |path: &'static str, color: u32| svg().path(path).size(px(TAB_ICON)).text_color(rgb(color));
  match state {
    TabState::Running => glyph(SPINNER_PATH, BLUE)
      .with_transformation(Transformation::rotate(percentage(animation::spinner_turn(animation::animation_step()))))
      .into_any_element(),
    TabState::Complete => glyph(CHECKED_PATH, BLUE).into_any_element(),
    TabState::Bell => glyph(BELL_PATH, BLUE).into_any_element(),
    TabState::Problem => glyph(WARNING_PATH, RED).into_any_element(),
  }
}

pub struct TabFillInput {
  pub shown: bool,
  pub bell: bool,
  pub waiting: bool,
  pub step: u64,
  // How long ago a step last passed in the tab's saga, while that ding is still fading.
  pub since_ding: Option<std::time::Duration>,
}

pub fn tab_fill(input: &TabFillInput) -> Option<Rgba> {
  let TabFillInput { shown, bell, waiting, step, since_ding } = input;
  if !*shown && let Some(since) = since_ding.filter(|since| *since < animation::DING_FADE) {
    let faded = since.as_secs_f32() / animation::DING_FADE.as_secs_f32();
    return Some(style::blend(rgb(DING), rgb(SURFACE), faded));
  }
  // A saga waiting on the user pulses its tab even while shown, so the wait reads from anywhere in the window.
  if *waiting {
    return Some(style::blend(rgb(SURFACE), rgb(WAITING), animation::pulse_level(*step)));
  }
  if *shown {
    return Some(rgb(SURFACE));
  }
  bell.then(|| style::blend(rgb(SURFACE), rgb(ATTENTION), animation::pulse_level(*step)))
}

// A tab's shell, which the tab bar and the pill leading back to the active step both draw: a 32px row with 6px
// corners holding an icon, text and any controls 8px apart.
pub fn tab_frame(id: impl Into<ElementId>) -> Stateful<Div> {
  div().id(id).flex().items_center().gap_2().h(px(32.)).line_height(px(14. * LINE_RATIO)).rounded(px(6.))
}

// Called with the index of the tab clicked; the bar calls each from any number of click listeners.
pub type Picked = Rc<dyn Fn(usize, &mut Window, &mut App)>;

pub struct TabBarInput {
  pub tabs: Vec<Tab>,
  pub shown: usize,
  pub on_show: Picked,
  pub on_close: Picked,
  // The issues toggle at the bar's left end, none while the shown saga's project has no backlog.
  pub issues: Option<SidebarToggle>,
  // The sidebar toggle at the bar's right end, none while the shown saga's project turned the sidebar off.
  pub sidebar: Option<SidebarToggle>,
  // The bar's text while the window's first read has projects left, none once every project is read.
  pub reading: Option<String>,
}

pub type Toggled = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct SidebarToggle {
  pub open: bool,
  pub on_toggle: Toggled,
}

// A filled icon while its sidebar is open and a muted outline while it is closed, `paths` the open and closed icons.
fn sidebar_toggle(id: &'static str, paths: (&str, &str), toggle: SidebarToggle) -> AnyElement {
  let (path, color) = if toggle.open { (paths.0, TEXT) } else { (paths.1, MUTED) };
  let on_toggle = toggle.on_toggle;
  let icon = svg().path(String::from(path)).size(px(16.)).text_color(rgb(color));
  let button = div().id(id).flex_none().size(px(32.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer();
  let button = if toggle.open { button.bg(rgb(SURFACE)) } else { button.hover(|style| style.bg(rgb(HOVERED))) };
  button.child(icon).on_click(move |_, window, cx| on_toggle(window, cx)).into_any_element()
}

pub fn tab_bar(input: TabBarInput) -> AnyElement {
  let TabBarInput {
    tabs,
    shown,
    on_show,
    on_close,
    issues,
    sidebar,
    reading,
  } = input;
  // Tabs share the window's width, each fading its text out at its edge, and once each is down to its controls the bar scrolls sideways.
  let mut bar = div().id("tab-bar").flex().flex_1().min_w(px(0.)).overflow_x_scroll().items_center().gap_2().h_full();
  for (index, tab) in tabs.into_iter().enumerate() {
    // The name and detail are one line of text, so a narrow tab fades them out once at the end rather than each.
    // Only the shown tab's name is white, so it stands out without a heavier weight changing its width.
    let label = format!("{}  {}", tab.name, tab.detail);
    let detail = HighlightStyle {
      color: Some(rgb(MUTED).into()),
      ..HighlightStyle::default()
    };
    let text = StyledText::new(label.clone()).with_highlights([(tab.name.len()..label.len(), detail)]);
    let fill = tab_fill(&TabFillInput {
      shown: index == shown,
      bell: matches!(tab.state, TabState::Bell),
      waiting: tab.waiting,
      step: animation::animation_step(),
      since_ding: tab.since_ding,
    });
    let hovered = (index != shown).then(|| (SharedString::from("tab"), rgb(HOVERED)));
    let behind = Fill {
      background: fill.unwrap_or(rgb(style::BACKGROUND)),
      hovered,
    };
    let name = fade::trailing(text, behind).text_color(rgb(if index == shown { TEXT } else { MUTED }));
    let close_picked = on_close.clone();
    // The X shows only while its tab is hovered, so a row of tabs reads as names until the pointer reaches one.
    let close = close_button::close_button(("close", index), move |window, cx| close_picked(index, window, cx))
      .invisible()
      .group_hover("tab", |style| style.visible());
    let show_picked = on_show.clone();
    let mut button = tab_frame(("tab", index))
      .group("tab")
      .flex_initial()
      .min_w(px(TAB_MIN))
      .pl_2()
      .pr_1()
      .child(div().flex_none().child(state_icon(&tab.state)))
      .child(name)
      .child(close)
      .on_click(move |_, window, cx| show_picked(index, window, cx));
    if let Some(fill) = fill {
      button = button.bg(fill);
    }
    if index != shown {
      button = button.hover(|style| style.bg(rgb(HOVERED)));
    }
    bar = bar.child(button);
  }
  // The toggles sit outside the scrolling tabs, so overflowing tabs never push them out of view, and the bar keeps the
  // same 8px on every side of its 32px buttons.
  let row = div().flex().flex_none().w_full().items_center().gap_2().px_2().h(px(TOP_BAR_HEIGHT)).border_b_1().border_color(rgb(LINE));
  let issues = issues.map(|toggle| sidebar_toggle("issues-toggle", (ISSUES_OPEN_PATH, ISSUES_PATH), toggle));
  let sidebar = sidebar.map(|toggle| sidebar_toggle("sidebar-toggle", (SIDEBAR_OPEN_PATH, SIDEBAR_PATH), toggle));
  let reading = reading.map(|text| {
    let turn = Transformation::rotate(percentage(animation::spinner_turn(animation::animation_step())));
    let icon = svg().path(SPINNER_PATH).size(px(12.)).text_color(rgb(MUTED)).with_transformation(turn);
    let spinner = div().debug_selector(|| String::from("tab-bar-reading-spinner")).child(icon);
    let label = div().debug_selector(|| String::from("tab-bar-reading")).flex_none().flex().items_center().gap_1();
    label.text_xs().text_color(rgb(MUTED)).child(spinner).child(text)
  });
  row.children(issues).child(bar).children(reading).children(sidebar).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::animation::{DING_FADE, PULSE_STEPS};
  use std::time::Duration;

  fn unseen(bell: bool, step: u64, since_ding: Option<Duration>) -> TabFillInput {
    TabFillInput {
      shown: false,
      bell,
      waiting: false,
      step,
      since_ding,
    }
  }

  fn waiting(shown: bool, step: u64) -> TabFillInput {
    TabFillInput {
      shown,
      bell: false,
      waiting: true,
      step,
      since_ding: None,
    }
  }

  #[test]
  fn the_shown_tab_fills_its_surface_whatever_rings_in_it() {
    let input = TabFillInput {
      shown: true,
      bell: true,
      waiting: false,
      step: PULSE_STEPS / 2,
      since_ding: Some(Duration::ZERO),
    };

    assert_eq!(tab_fill(&input), Some(rgb(SURFACE)));
  }

  #[test]
  fn an_unseen_tab_with_no_bell_or_ding_has_no_fill() {
    assert_eq!(tab_fill(&unseen(false, PULSE_STEPS / 2, None)), None);
  }

  #[test]
  fn a_belled_tab_starts_its_pulse_at_its_surface() {
    assert_eq!(tab_fill(&unseen(true, 0, None)), Some(rgb(SURFACE)));
  }

  #[test]
  fn a_belled_tab_peaks_its_pulse_at_attention_orange() {
    assert_eq!(tab_fill(&unseen(true, PULSE_STEPS / 2, None)), Some(rgb(ATTENTION)));
  }

  #[test]
  fn a_ding_turns_an_unseen_tab_blue_at_once() {
    assert_eq!(tab_fill(&unseen(false, 0, Some(Duration::ZERO))), Some(rgb(DING)));
  }

  #[test]
  fn a_ding_has_faded_to_the_surface_just_before_ding_fade_ends() {
    let bytes = |color: Rgba| [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u32);
    let fill = tab_fill(&unseen(false, 0, Some(DING_FADE - Duration::from_millis(1)))).map(bytes);

    assert_eq!(fill, Some(bytes(rgb(SURFACE))));
  }

  #[test]
  fn a_ding_on_a_belled_tab_shows_blue_over_the_pulse() {
    assert_eq!(tab_fill(&unseen(true, PULSE_STEPS / 2, Some(Duration::ZERO))), Some(rgb(DING)));
  }

  #[test]
  fn a_ding_on_a_belled_tab_fades_to_the_surface_not_the_pulse() {
    let bytes = |color: Rgba| [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u32);
    let fill = tab_fill(&unseen(true, PULSE_STEPS / 2, Some(DING_FADE - Duration::from_millis(1)))).map(bytes);

    assert_eq!(fill, Some(bytes(rgb(SURFACE))));
  }

  #[test]
  fn a_tab_waiting_on_the_user_peaks_its_pulse_at_waiting_amber_even_while_shown() {
    let drawn = (tab_fill(&waiting(true, PULSE_STEPS / 2)), tab_fill(&waiting(false, PULSE_STEPS / 2)));

    assert_eq!(drawn, (Some(rgb(WAITING)), Some(rgb(WAITING))));
  }

  #[test]
  fn a_tab_waiting_on_the_user_starts_its_pulse_at_its_surface() {
    assert_eq!(tab_fill(&waiting(false, 0)), Some(rgb(SURFACE)));
  }

  #[test]
  fn a_belled_tab_pulses_again_once_its_ding_has_faded() {
    assert_eq!(tab_fill(&unseen(true, PULSE_STEPS / 2, Some(DING_FADE))), Some(rgb(ATTENTION)));
  }

  // A view drawing the tab bar again each frame, the bar reading `reading`.
  struct Bar(Option<String>);

  impl gpui::Render for Bar {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
      let picked: Picked = Rc::new(|_, _, _| {});
      let input = TabBarInput {
        tabs: Vec::new(),
        shown: 0,
        on_show: picked.clone(),
        on_close: picked,
        issues: None,
        sidebar: None,
        reading: self.0.clone(),
      };
      tab_bar(input)
    }
  }

  #[gpui::test]
  fn the_bar_draws_its_reading_text_only_while_projects_are_left(cx: &mut gpui::TestAppContext) {
    let (_, reading) = cx.add_window_view(|_, _| Bar(Some(String::from("reading 2 more projects"))));
    reading.run_until_parked();
    let shown = reading.debug_bounds("tab-bar-reading");
    let (_, done) = cx.add_window_view(|_, _| Bar(None));
    done.run_until_parked();

    assert!(shown.is_some());
    assert!(done.debug_bounds("tab-bar-reading").is_none());
  }

  #[gpui::test]
  fn the_bar_draws_a_spinner_beside_its_reading_text(cx: &mut gpui::TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Bar(Some(String::from("reading 2 more projects"))));
    cx.run_until_parked();

    assert!(cx.debug_bounds("tab-bar-reading-spinner").is_some());
  }
}

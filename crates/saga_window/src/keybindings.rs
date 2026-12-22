use crate::components::shortcuts::Shortcut;
use gpui::{KeyBinding, actions};

actions!(
  saga,
  [
    PreviousTab,
    NextTab,
    MoveTabLeft,
    MoveTabRight,
    FirstTab,
    LastTab,
    CloseTab,
    PageDown,
    PageUp,
    ToggleSwitcher,
    SwitcherUp,
    SwitcherDown,
    StepUp,
    StepDown,
    SwitcherPick,
    ShowShortcuts,
    CloseShortcuts,
    OpenSignOff,
    SignOffFocus,
    SignOffFocusBack,
    GoToActive,
    ToggleSidebar,
    ToggleIssues,
    JumpToLatest,
    PreviousScreen,
    NextScreen
  ]
);

struct Entry {
  binding: KeyBinding,
  keys: &'static str,
  also: Option<&'static str>,
  does: Option<&'static str>,
}

fn entry<A: gpui::Action>(keys: &'static str, action: A, does: Option<&'static str>) -> Entry {
  Entry {
    binding: KeyBinding::new(keys, action, None),
    keys,
    also: None,
    does,
  }
}

fn entry_or<A: gpui::Action>(keys: &'static str, also: &'static str, action: A, does: &'static str) -> Entry {
  Entry {
    also: Some(also),
    ..entry(keys, action, Some(does))
  }
}

fn table() -> Vec<Entry> {
  vec![
    entry("ctrl-h", PreviousTab, Some("Show the tab to the left")),
    entry("ctrl-l", NextTab, Some("Show the tab to the right")),
    entry("ctrl-shift-h", MoveTabLeft, Some("Move the shown tab left")),
    entry("ctrl-shift-l", MoveTabRight, Some("Move the shown tab right")),
    entry("ctrl-pageup", PreviousTab, None),
    entry("ctrl-pagedown", NextTab, None),
    entry("ctrl-shift-pageup", MoveTabLeft, None),
    entry("ctrl-shift-pagedown", MoveTabRight, None),
    entry("ctrl-1", FirstTab, Some("Show the first tab")),
    entry("ctrl-9", LastTab, Some("Show the last tab")),
    entry("ctrl-w", CloseTab, Some("Close the shown tab")),
    entry("ctrl-p", ToggleSwitcher, Some("Show a saga in progress")),
    entry("ctrl-enter", OpenSignOff, Some("Sign off what waits on you")),
    entry("ctrl-g", GoToActive, Some("Go to the active step")),
    entry_or("up", "k", SwitcherUp, "Select the step above that ran"),
    entry_or("down", "j", SwitcherDown, "Select the step below that ran"),
    entry("k", StepUp, None),
    entry("j", StepDown, None),
    entry("ctrl-b", ToggleIssues, Some("Show or hide the issues")),
    entry("ctrl-r", ToggleSidebar, Some("Show or hide the run log")),
    entry("ctrl-j", JumpToLatest, Some("Glide the run log to its newest line")),
    entry("left", PreviousScreen, Some("Show the previous screenshot")),
    entry("right", NextScreen, Some("Show the next screenshot")),
    entry("space", PageDown, Some("Scroll the list down a page")),
    entry("shift-space", PageUp, Some("Scroll the list up a page")),
    entry("pagedown", PageDown, None),
    entry("pageup", PageUp, None),
    entry("ctrl-?", ShowShortcuts, Some("Show these shortcuts")),
    entry("ctrl-shift-/", ShowShortcuts, None),
    entry("escape", CloseShortcuts, Some("Close this dialog")),
    entry("enter", SwitcherPick, None),
    entry("tab", SignOffFocus, None),
    entry("shift-tab", SignOffFocusBack, None),
  ]
}

pub(crate) fn bindings() -> Vec<KeyBinding> {
  table().into_iter().map(|entry| entry.binding).collect()
}

pub(crate) fn shortcuts() -> Vec<Shortcut> {
  table()
    .into_iter()
    .filter_map(|entry| {
      Some(Shortcut {
        keys: match entry.also {
          Some(also) => format!("{} or {}", shown_keys(entry.keys), shown_keys(also)),
          None => shown_keys(entry.keys),
        },
        action: String::from(entry.does?),
      })
    })
    .collect()
}

pub(crate) fn shown_keys(keys: &str) -> String {
  let word = |part: &str| match part {
    "escape" => String::from("Esc"),
    "pageup" => String::from("PageUp"),
    "pagedown" => String::from("PageDown"),
    _ => {
      let mut letters = part.chars();
      letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    }
  };
  keys.split('-').map(word).collect::<Vec<String>>().join("+")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_shortcut_shows_its_keys_as_the_dialog_names_them() {
    assert_eq!(shown_keys("ctrl-shift-h"), "Ctrl+Shift+H");
    assert_eq!(shown_keys("escape"), "Esc");
    assert_eq!(shown_keys("shift-space"), "Shift+Space");
  }

  fn listed(keys: &str) -> Option<String> {
    shortcuts().into_iter().find(|shortcut| shortcut.keys == keys).map(|shortcut| shortcut.action)
  }

  fn binds(keys: &str, action: &dyn gpui::Action) -> bool {
    table().iter().any(|entry| entry.keys == keys && entry.binding.action().partial_eq(action))
  }

  #[test]
  fn ctrl_b_shows_or_hides_the_issues_sidebar() {
    assert!(binds("ctrl-b", &ToggleIssues));
    assert_eq!(listed("Ctrl+B").as_deref(), Some("Show or hide the issues"));
  }

  #[test]
  fn ctrl_j_glides_the_run_log_to_its_newest_line() {
    assert!(binds("ctrl-j", &JumpToLatest));
    assert_eq!(listed("Ctrl+J").as_deref(), Some("Glide the run log to its newest line"));
  }

  #[test]
  fn left_and_right_show_the_screenshots_beside_the_viewer_s() {
    assert!(binds("left", &PreviousScreen));
    assert!(binds("right", &NextScreen));
    assert_eq!(listed("Left").as_deref(), Some("Show the previous screenshot"));
    assert_eq!(listed("Right").as_deref(), Some("Show the next screenshot"));
  }

  #[test]
  fn ctrl_1_and_9_show_the_first_and_last_tab_as_chrome_does() {
    assert!(binds("ctrl-1", &FirstTab));
    assert!(binds("ctrl-9", &LastTab));
    assert_eq!(listed("Ctrl+1").as_deref(), Some("Show the first tab"));
    assert_eq!(listed("Ctrl+9").as_deref(), Some("Show the last tab"));
  }

  #[test]
  fn ctrl_page_up_and_down_step_the_tabs_as_ctrl_h_and_l_do() {
    assert!(binds("ctrl-pageup", &PreviousTab));
    assert!(binds("ctrl-pagedown", &NextTab));
    assert!(binds("ctrl-shift-pageup", &MoveTabLeft));
    assert!(binds("ctrl-shift-pagedown", &MoveTabRight));
  }

  #[test]
  fn page_up_and_down_scroll_the_list_as_space_does() {
    assert!(binds("pagedown", &PageDown));
    assert!(binds("pageup", &PageUp));
  }

  #[test]
  fn ctrl_r_shows_or_hides_the_run_log() {
    assert!(binds("ctrl-r", &ToggleSidebar));
    assert_eq!(listed("Ctrl+R").as_deref(), Some("Show or hide the run log"));
  }

  #[test]
  fn k_and_j_move_the_step_selection_and_up_and_down_do_too() {
    assert!(binds("k", &StepUp));
    assert!(binds("j", &StepDown));
    assert!(binds("up", &SwitcherUp));
    assert!(binds("down", &SwitcherDown));
  }

  #[test]
  fn the_dialog_names_both_keys_of_each_direction_right_after_ctrl_g() {
    let keys: Vec<String> = shortcuts().into_iter().map(|shortcut| shortcut.keys).collect();
    let go = keys.iter().position(|keys| keys == "Ctrl+G").expect("Ctrl+G is listed");
    assert_eq!(keys[go + 1..go + 3], ["Up or K", "Down or J"]);
    assert_eq!(listed("Up or K").as_deref(), Some("Select the step above that ran"));
    assert_eq!(listed("Down or J").as_deref(), Some("Select the step below that ran"));
  }

  struct Typing {
    focus: gpui::FocusHandle,
    reason: crate::reason::Reason,
  }

  impl gpui::Render for Typing {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
      use gpui::{InteractiveElement, Styled};
      gpui::div().size_full().track_focus(&self.focus).on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, _| {
        this.reason.typed(&event.keystroke);
      }))
    }
  }

  #[gpui::test]
  fn a_key_bound_to_an_action_the_open_dialog_leaves_alone_is_typed_into_its_reason(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| cx.bind_keys(bindings()));
    let (view, cx) = cx.add_window_view(|_, cx| Typing {
      focus: cx.focus_handle(),
      reason: crate::reason::Reason::default(),
    });
    let focus = view.read_with(cx, |view, _| view.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.run_until_parked();

    cx.simulate_keystrokes("k space j");

    let written = view.read_with(cx, |view, _| view.reason.sent());
    assert_eq!(written, Some(String::from("k j")));
  }
}

// Every shortcut the window answers, in one table the key bindings and the shortcuts dialog both read, so a key bound
// is a key listed.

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
    SwitcherPick,
    ShowShortcuts,
    CloseShortcuts,
    OpenSignOff,
    SignOffFocus,
    SignOffFocusBack,
    GoToActive,
    ToggleSidebar,
    ToggleIssues,
    JumpToLatest
  ]
);

// One shortcut: its keys as GPUI parses them, and what the shortcuts dialog says it does, none for a key it leaves out.
struct Entry {
  binding: KeyBinding,
  keys: &'static str,
  does: Option<&'static str>,
}

fn entry<A: gpui::Action>(keys: &'static str, action: A, does: Option<&'static str>) -> Entry {
  Entry {
    binding: KeyBinding::new(keys, action, None),
    keys,
    does,
  }
}

// The order the shortcuts dialog lists them in.
fn table() -> Vec<Entry> {
  vec![
    entry("ctrl-h", PreviousTab, Some("Show the tab to the left")),
    entry("ctrl-l", NextTab, Some("Show the tab to the right")),
    entry("ctrl-shift-h", MoveTabLeft, Some("Move the shown tab left")),
    entry("ctrl-shift-l", MoveTabRight, Some("Move the shown tab right")),
    // A desktop that turns Ctrl+H and Ctrl+L into tab keys for every app sends these instead, so both reach the tabs.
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
    entry("ctrl-b", ToggleIssues, Some("Show or hide the issues")),
    entry("ctrl-r", ToggleSidebar, Some("Show or hide the run log")),
    entry("ctrl-j", JumpToLatest, Some("Glide the run log to its newest line")),
    entry("space", PageDown, Some("Scroll the list down a page")),
    entry("shift-space", PageUp, Some("Scroll the list up a page")),
    entry("pagedown", PageDown, None),
    entry("pageup", PageUp, None),
    entry("ctrl-?", ShowShortcuts, Some("Show these shortcuts")),
    entry("ctrl-shift-/", ShowShortcuts, None),
    entry("escape", CloseShortcuts, Some("Close this dialog")),
    entry("up", SwitcherUp, None),
    entry("down", SwitcherDown, None),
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
        keys: shown_keys(entry.keys),
        action: String::from(entry.does?),
      })
    })
    .collect()
}

// Keys as the dialog names them, from GPUI's form, as `ctrl-shift-h` reads `Ctrl+Shift+H`.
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

  // Whether `keys` is bound to `action` in the table the window binds.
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
}

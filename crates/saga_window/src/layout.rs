use crate::components::scroll_fade::fade_height;
use crate::tabs::{Listed, SagaTab};
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Default, Clone)]
pub(crate) struct Layout {
  pub(crate) order: Vec<SagaTab>,
  pub(crate) closed: Vec<(SagaTab, u64)>,
  pub(crate) rest: toml::Table,
}

pub(crate) fn layout_path(config_home: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
  match config_home.filter(|folder| !folder.is_empty()) {
    Some(folder) => Some(Path::new(folder).join("saga/tabs.toml")),
    None => home.filter(|folder| !folder.is_empty()).map(|home| Path::new(home).join(".config/saga/tabs.toml")),
  }
}

pub(crate) fn config_path(config_home: Option<&std::ffi::OsStr>, home: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
  layout_path(config_home, home).map(|path| path.with_file_name("config.toml"))
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedTab {
  pub(crate) project: PathBuf,
  pub(crate) saga: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedClosed {
  pub(crate) project: PathBuf,
  pub(crate) saga: String,
  pub(crate) run: u64,
}

pub(crate) fn parse_layout(text: &str) -> Option<Layout> {
  let mut rest = toml::from_str::<toml::Table>(text).ok()?;
  let order: Vec<SavedTab> = rest.remove("order").map_or(Ok(Vec::new()), toml::Value::try_into).ok()?;
  let closed: Vec<SavedClosed> = rest.remove("closed").map_or(Ok(Vec::new()), toml::Value::try_into).ok()?;
  Some(Layout {
    order: order.into_iter().map(|tab| SagaTab { project: tab.project, saga: tab.saga }).collect(),
    closed: closed.into_iter().map(|tab| (SagaTab { project: tab.project, saga: tab.saga }, tab.run)).collect(),
    rest,
  })
}

pub(crate) fn loaded_layout(read: std::io::Result<String>) -> Option<Layout> {
  match read {
    Ok(text) => parse_layout(&text),
    Err(error) if error.kind() == ErrorKind::NotFound => Some(Layout::default()),
    Err(_) => None,
  }
}

pub(crate) fn saved_tab(tab: &SagaTab) -> SavedTab {
  let SagaTab { project, saga } = tab.clone();
  SavedTab { project, saga }
}

pub(crate) fn saved_closed(tab: &SagaTab, run: u64) -> SavedClosed {
  let SagaTab { project, saga } = tab.clone();
  SavedClosed { project, saga, run }
}

#[derive(Serialize)]
struct SavedLayout<'a> {
  order: Vec<SavedTab>,
  closed: Vec<SavedClosed>,
  #[serde(flatten)]
  rest: &'a toml::Table,
}

pub(crate) fn layout_text(layout: &Layout) -> String {
  let saved = SavedLayout {
    order: layout.order.iter().map(saved_tab).collect(),
    closed: layout.closed.iter().map(|(tab, run)| saved_closed(tab, *run)).collect(),
    rest: &layout.rest,
  };
  toml::to_string(&saved).unwrap_or_default()
}

pub(crate) fn ordered(saved: &[SagaTab], tabs: Vec<SagaTab>) -> Vec<SagaTab> {
  let mut placed: Vec<SagaTab> = saved.iter().filter(|tab| tabs.contains(tab)).cloned().collect();
  for tab in tabs {
    if !placed.contains(&tab) {
      placed.push(tab);
    }
  }
  placed
}

pub(crate) fn paged(scrolled: f32, height: f32, overflow: f32, direction: f32) -> f32 {
  (scrolled + direction * (height - fade_height(height))).clamp(0., overflow)
}

pub(crate) fn merged_order(saved: &[SagaTab], shown: &[SagaTab]) -> Vec<SagaTab> {
  let mut placing = shown.iter().filter(|tab| saved.contains(tab));
  let mut order: Vec<SagaTab> = saved.iter().map(|tab| if shown.contains(tab) { placing.next().unwrap_or(tab).clone() } else { tab.clone() }).collect();
  for tab in shown {
    if !order.contains(tab) {
      order.push(tab.clone());
    }
  }
  order.retain(|tab| crate::unstarted::previewed(&tab.saga).is_none());
  order
}

pub(crate) fn next_event(before: Option<(u64, String)>, read: std::io::Result<String>) -> Option<(u64, String)> {
  match read {
    Ok(text) => last_event(&text),
    Err(error) if error.kind() == ErrorKind::NotFound => None,
    Err(_) => before,
  }
}

fn has_state(tab: &SagaTab) -> bool {
  tab.project.join(".saga/state").join(format!("{}.toml", tab.saga)).is_file()
}

pub(crate) fn still_closed(closed: &[(SagaTab, u64)], found: &[(PathBuf, Vec<Listed>)]) -> Vec<(SagaTab, u64)> {
  let kept = |(tab, run): &&(SagaTab, u64)| match found.iter().find(|(project, _)| *project == tab.project) {
    None => true,
    Some((_, sagas)) => match sagas.iter().find(|saga| saga.name == tab.saga) {
      Some(saga) => saga.run == *run,
      None => has_state(tab),
    },
  };
  closed.iter().filter(kept).cloned().collect()
}

pub(crate) fn still_started(order: &[SagaTab], found: &[(PathBuf, Vec<Listed>)]) -> Vec<SagaTab> {
  let kept = |tab: &&SagaTab| match found.iter().find(|(project, _)| *project == tab.project) {
    None => true,
    Some((_, sagas)) => sagas.iter().any(|saga| saga.name == tab.saga) || has_state(tab),
  };
  order.iter().filter(kept).cloned().collect()
}

pub(crate) fn last_event(history: &str) -> Option<(u64, String)> {
  let line = history.lines().rev().find(|line| !line.is_empty())?;
  let mut fields = line.splitn(4, ' ');
  let time = fields.nth(2)?.parse().ok()?;
  Some((time, String::from(fields.next()?)))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures;
  use crate::fixtures::LAYOUT_TOML;

  #[test]
  fn a_preview_tab_is_never_saved_in_the_order() {
    let work = SagaTab {
      project: PathBuf::from("/w/demo"),
      saga: String::from("work"),
    };
    let preview = SagaTab {
      project: PathBuf::from("/w/demo"),
      saga: crate::unstarted::tab_saga("export"),
    };

    assert_eq!(merged_order(&[], &[preview.clone(), work.clone()]), vec![work.clone()]);
    assert_eq!(merged_order(std::slice::from_ref(&work), &[work.clone(), preview]), vec![work]);
  }

  #[test]
  fn a_saved_layout_keeps_the_sound_command_beside_it() {
    let text = "sound_command = [\"aplay\", \"-q\"]\norder = []\n";

    let rewritten = parse_layout(text).map(|layout| layout_text(&layout));

    assert!(rewritten.is_some_and(|saved| saved.contains("sound_command = [\"aplay\", \"-q\"]")));
  }

  #[test]
  fn a_window_toml_holding_a_sound_command_loads_its_tabs_and_keeps_the_key_when_saved() {
    let text = "sound_command = [\"paplay\"]\n\n[[order]]\nproject = \"/p\"\nsaga = \"one\"\n";

    let loaded = loaded_layout(Ok(String::from(text)));
    let saved = loaded.as_ref().map(layout_text);

    assert_eq!(loaded.map(|layout| layout.order.len()), Some(1));
    assert!(saved.is_some_and(|saved| saved.contains("sound_command = [\"paplay\"]") && saved.contains("saga = \"one\"")));
  }

  #[test]
  fn a_saved_layout_keeps_every_key_it_does_not_write() {
    let text = "theme = \"dark\"\norder = []\n";

    let rewritten = parse_layout(text).map(|layout| layout_text(&layout));

    assert!(rewritten.is_some_and(|saved| saved.contains("theme = \"dark\"")));
  }

  #[test]
  fn the_last_event_is_the_historys_last_line_with_its_time() {
    let history = "7 1 100 Chapter 1 passed: Write it\n7 2 200 Saga complete\n";

    assert_eq!(last_event(history), Some((200, String::from("Saga complete"))));
  }

  #[test]
  fn an_empty_history_has_no_event() {
    assert_eq!(last_event(""), None);
  }

  #[test]
  fn a_saved_tab_whose_project_lists_no_such_saga_is_dropped_while_an_unread_project_keeps_its_tabs() {
    let tab = |project: &str, saga: &str| SagaTab {
      project: PathBuf::from(project),
      saga: String::from(saga),
    };
    let listed = |name: &str| Listed {
      name: String::from(name),
      lifecycle: crate::tabs::Lifecycle::Running,
      run: 1,
    };
    let order = vec![tab("/a", "gone"), tab("/a", "kept"), tab("/b", "other")];

    let pruned = still_started(&order, &[(PathBuf::from("/a"), vec![listed("kept")])]);

    assert_eq!(pruned, vec![tab("/a", "kept"), tab("/b", "other")]);
  }

  #[test]
  fn a_saga_left_out_of_a_listing_while_its_state_stands_keeps_its_place_and_its_closure() {
    let project = crate::fixtures::socket_folder("unlisted");
    std::fs::create_dir_all(project.join(".saga/state")).unwrap();
    std::fs::write(project.join(".saga/state/unread.toml"), "").unwrap();
    let tab = |saga: &str| SagaTab {
      project: project.clone(),
      saga: String::from(saga),
    };
    let found = [(project.clone(), Vec::new())];

    let order = still_started(&[tab("ended"), tab("unread")], &found);
    let closed = still_closed(&[(tab("ended"), 1), (tab("unread"), 1)], &found);
    let _ = std::fs::remove_dir_all(&project);

    assert_eq!(order, vec![tab("unread")]);
    assert_eq!(closed, vec![(tab("unread"), 1)]);
  }

  #[test]
  fn the_config_sits_beside_the_saved_tabs() {
    let home = std::ffi::OsString::from("/home/user");
    assert_eq!(config_path(None, Some(&home)), Some(PathBuf::from("/home/user/.config/saga/config.toml")));
  }

  #[test]
  fn the_layout_lives_under_the_config_folder() {
    let config = std::ffi::OsString::from("/config");
    let home = std::ffi::OsString::from("/home/user");

    assert_eq!(layout_path(Some(&config), Some(&home)), Some(PathBuf::from("/config/saga/tabs.toml")));
    assert_eq!(layout_path(None, Some(&home)), Some(PathBuf::from("/home/user/.config/saga/tabs.toml")));
    assert_eq!(layout_path(None, None), None);
  }

  #[test]
  fn a_layout_reads_back_as_it_was_written() {
    let layout = super::Layout {
      order: vec![fixtures::tab("/a b", "plan"), fixtures::tab("/q\"uote", "build")],
      closed: vec![(fixtures::tab("/a b", "old"), 42)],
      ..super::Layout::default()
    };

    assert_eq!(parse_layout(&layout_text(&layout)), Some(layout));
  }

  #[test]
  fn a_written_layout_file_reads_as_its_tabs() {
    let expected = super::Layout {
      order: vec![fixtures::tab("/a b", "plan"), fixtures::tab("/q\"uote", "build")],
      closed: vec![(fixtures::tab("/a b", "old"), 42)],
      ..super::Layout::default()
    };

    assert_eq!(parse_layout(LAYOUT_TOML), Some(expected));
  }

  #[test]
  fn a_layout_is_written_as_the_toml_it_is_read_from() {
    let Some(layout) = parse_layout(LAYOUT_TOML) else { panic!("the layout does not parse") };

    let written: toml::Table = toml::from_str(&layout_text(&layout)).unwrap();

    assert_eq!(written, toml::from_str::<toml::Table>(LAYOUT_TOML).unwrap());
  }

  #[test]
  fn an_invalid_layout_is_refused_so_it_is_never_overwritten() {
    assert_eq!(loaded_layout(Ok(String::from("order = 5"))), None);
  }

  #[test]
  fn a_missing_layout_starts_empty() {
    assert_eq!(loaded_layout(Err(std::io::Error::from(ErrorKind::NotFound))), Some(super::Layout::default()));
  }

  #[test]
  fn an_unreadable_layout_is_refused_so_it_is_never_overwritten() {
    assert_eq!(loaded_layout(Err(std::io::Error::from(ErrorKind::PermissionDenied))), None);
  }

  #[test]
  fn a_valid_layout_loads_as_written() {
    assert_eq!(loaded_layout(Ok(String::from(LAYOUT_TOML))), parse_layout(LAYOUT_TOML));
  }

  #[test]
  fn saved_tabs_come_first_in_their_order_then_new_ones_as_polled() {
    let saved = vec![fixtures::tab("/b", "two"), fixtures::tab("/gone", "x"), fixtures::tab("/a", "one")];

    assert_eq!(
      ordered(&saved, vec![fixtures::tab("/a", "one"), fixtures::tab("/b", "two"), fixtures::tab("/c", "three")]),
      vec![fixtures::tab("/b", "two"), fixtures::tab("/a", "one"), fixtures::tab("/c", "three")]
    );
  }

  #[test]
  fn a_page_down_moves_the_view_less_its_top_gradient() {
    assert_eq!(paged(100., 400., 1000., 1.), 400.);
  }

  #[test]
  fn a_page_up_moves_back_the_same_distance() {
    assert_eq!(paged(400., 400., 1000., -1.), 100.);
  }

  #[test]
  fn a_page_stops_at_the_list_s_ends() {
    assert_eq!(paged(900., 400., 1000., 1.), 1000.);
    assert_eq!(paged(100., 400., 1000., -1.), 0.);
  }

  #[test]
  fn a_tab_unshown_while_others_move_keeps_its_saved_place() {
    let saved = vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b"), fixtures::tab("/c", "c")];

    let order = merged_order(&saved, &[fixtures::tab("/c", "c"), fixtures::tab("/a", "a")]);

    assert_eq!(order, vec![fixtures::tab("/c", "c"), fixtures::tab("/b", "b"), fixtures::tab("/a", "a")]);
    assert_eq!(ordered(&order, vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b"), fixtures::tab("/c", "c")]), order);
  }

  #[test]
  fn a_new_tab_moved_ahead_of_an_old_one_stays_there_through_a_poll_and_a_reload() {
    let saved = vec![fixtures::tab("/a", "a")];
    let polled = ordered(&saved, vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b")]);
    let known = merged_order(&saved, &polled);

    let saved = merged_order(&known, &[fixtures::tab("/b", "b"), fixtures::tab("/a", "a")]);
    let reordered = super::Layout {
      order: saved.clone(),
      ..super::Layout::default()
    };
    let written = layout_text(&reordered);
    let Some(reloaded) = parse_layout(&written) else { panic!("the layout does not parse") };

    assert_eq!(ordered(&saved, vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b")]), vec![fixtures::tab("/b", "b"), fixtures::tab("/a", "a")]);
    assert_eq!(ordered(&reloaded.order, vec![fixtures::tab("/a", "a"), fixtures::tab("/b", "b")]), vec![fixtures::tab("/b", "b"), fixtures::tab("/a", "a")]);
  }

  #[test]
  fn a_shown_tab_the_save_lacks_goes_last() {
    let saved = vec![fixtures::tab("/a", "a")];

    assert_eq!(merged_order(&saved, &[fixtures::tab("/n", "new"), fixtures::tab("/a", "a")]), vec![fixtures::tab("/a", "a"), fixtures::tab("/n", "new")]);
  }

  #[test]
  fn a_history_read_gives_its_last_event() {
    assert_eq!(next_event(None, Ok(String::from("7 1 5 Saga complete\n"))), Some((5, String::from("Saga complete"))));
  }

  #[test]
  fn a_history_gone_shows_no_event() {
    let gone = std::io::Error::from(ErrorKind::NotFound);

    assert_eq!(next_event(Some((5, String::from("old"))), Err(gone)), None);
  }

  #[test]
  fn a_failed_history_read_keeps_the_last_event() {
    let failed = std::io::Error::from(ErrorKind::PermissionDenied);

    assert_eq!(next_event(Some((5, String::from("old"))), Err(failed)), Some((5, String::from("old"))));
  }
}

use crate::animation::ANIMATION_STEP;
use crate::components::agent_sidebar::SidebarInput;
use crate::components::band::BandInput;
use crate::components::pill::Clicked;
use crate::components::requests::RequestRow;
use crate::components::scroll::Scroll;
use crate::components::sign_off::{Fact, Open, Pressed, SignOffButtons, SignOffDialog};
use crate::components::switcher::SwitcherRow;
use crate::components::tabs::{Picked, SidebarToggle, Tab, TabBarInput, TabState};
use crate::components::toasts::{Dismissed, ToastCard};
use crate::components::{agent_output, agent_sidebar, band, chapter_row, header, issues_sidebar, message, pill, raw_view, requests, saga_view, scroll_fade, shortcuts, status_bar, switcher};
use crate::focus::Ringed;
use crate::go_to::Toward;
use crate::icons::{Assets, INTER_REGULAR, INTER_SEMIBOLD, JETBRAINS_MONO_REGULAR, SEARCH_PATH, TOAST_CHAPTER_PATH, TOAST_FAILED_PATH, TOAST_SAGA_PATH, TOAST_WAITING_PATH};
use crate::keybindings::{
  CloseShortcuts, CloseTab, FirstTab, GoToActive, JumpToLatest, LastTab, MoveTabLeft, MoveTabRight, NextTab, OpenSignOff, PageDown, PageUp, PreviousTab, ShowShortcuts, SignOffFocus, SignOffFocusBack, StepDown, StepUp, SwitcherDown,
  SwitcherPick, SwitcherUp, ToggleIssues, ToggleSidebar, ToggleSwitcher,
};
use crate::layout::Layout;
use crate::list_rows::{LazyList, ListRow, Placing};
use crate::notices::{HeardPoll, Notices, Polled};
use crate::parse::{ChapterLine, Label, Mark, View};
use crate::sign_off::{Busy, DialogTarget, Focus, Opened, SignOff, SignOffs, Waited, Waiting};
use crate::sign_off_facts::ChapterFacts;
use crate::socket::{Filed, StripRow};
use crate::style::{AMBER, BACKGROUND, BLUE, GREEN, LINE, LINE_RATIO, MARK_SIZE, MUTED, RED, TEXT};
use crate::tabs::{Inputs, Lifecycle, Project, SagaTab, SagaTabs};
use crate::toasts::{TOAST_TOP, ToastKind, Toasts};
use crate::watch::Wanted;
use gpui::{AnyElement, App, Bounds, Context, FocusHandle, IntoElement, Render, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size};

mod animation;
mod columns;
#[cfg(test)]
mod fixtures;
mod focus;
mod go_to;
mod icons;
mod issues;
mod keybindings;
mod layout;
mod list_rows;
mod notices;
mod parse;
use saga_format::projects;
mod screens;
mod sidebar;
mod sign_off;
mod sign_off_facts;
mod smoothing;
mod socket;
mod sound;
mod style;
mod tabs;
mod toasts;
use saga_format::version;
mod watch;

mod components {
  pub mod agent_output;
  pub mod agent_sidebar;
  pub mod band;
  pub mod chapter_row;
  pub mod close_button;
  pub mod dialog;
  pub mod diff;
  pub mod diff_block;
  pub mod fade;
  pub mod header;
  pub mod highlight;
  pub mod issues_sidebar;
  pub mod message;
  pub mod pill;
  pub mod raw_text;
  pub mod raw_view;
  pub mod requests;
  pub mod saga_view;
  pub mod scroll;
  pub mod scroll_fade;
  pub mod section_heading;
  pub mod shine;
  pub mod shortcuts;
  pub mod sign_off;
  pub mod status_bar;
  pub mod switcher;
  pub mod tabs;
  pub mod toasts;
}

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::process::exit;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

const USAGE: &str = "usage: saga-window [--all] [-C <dir>]... [--tab <saga> [--show <step|chapter:k|milestone:k>]] [<project>...]";

fn legend() -> Vec<(AnyElement, String)> {
  vec![
    (chapter_row::mark_glyph(Some(Mark::Check), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::Check))),
    (chapter_row::mark_glyph(Some(Mark::Review), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::Review))),
    (chapter_row::mark_glyph(Some(Mark::Build), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::Build))),
    (chapter_row::mark_glyph(Some(Mark::User), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::User))),
  ]
}

struct AgentPane {
  tab: Option<SagaTab>,
  log: agent_sidebar::SidebarLog,
}

impl AgentPane {
  fn new() -> AgentPane {
    AgentPane {
      tab: None,
      log: agent_sidebar::SidebarLog::new(),
    }
  }
}

struct SagaWindow {
  launching: Option<tabs::Launching>,
  opening: Option<SagaTab>,
  projects: Vec<PathBuf>,
  watching: Vec<PathBuf>,
  layout_file: Option<PathBuf>,
  layout: Layout,
  player: Vec<String>,
  runs: HashMap<SagaTab, u64>,
  tabs: SagaTabs,
  states: HashMap<SagaTab, Project>,
  empty: View,
  first_read: tabs::FirstRead,
  lazy: std::cell::RefCell<LazyList>,
  agent_pane: std::cell::RefCell<AgentPane>,
  selected: HashMap<SagaTab, usize>,
  past_runs: HashMap<SagaTab, (u64, HashMap<usize, Option<agent_sidebar::Prepared>>)>,
  revealing: bool,
  band: Scroll,
  place: Option<bool>,
  height: f32,
  focus: FocusHandle,
  showing_shortcuts: bool,
  dialog_shown: Option<std::time::Instant>,
  listing: Vec<(SagaTab, Lifecycle)>,
  switcher: Option<usize>,
  signing: Option<(DialogTarget, Focus, Option<Opened>)>,
  signing_request: Option<(PathBuf, socket::Filed)>,
  chapter_facts: Option<ChapterFacts>,
  openings: u64,
  ring: Option<Ringed>,
  ring_bound: Option<Opened>,
  pill: Option<Toward>,
  placing_item: Option<usize>,
  gliding_held: bool,
  busy: Busy,
  polls_started: u64,
  sagas: Vec<PathBuf>,
  notices: Notices,
  dings: HashMap<SagaTab, std::time::Instant>,
  pulses: HashMap<(SagaTab, usize), std::time::Instant>,
  executable: PathBuf,
  started_build: Option<u64>,
  failed_build: Option<u64>,
  others: HashMap<PathBuf, Vec<Filed>>,
  others_pressing: Option<String>,
  others_batch: Option<(socket::Line, bool, Arc<AtomicUsize>, usize)>,
  signing_shown: Vec<String>,
  waited: Option<HashSet<Waited>>,
  sidebar_open: bool,
  raw: bool,
  raw_scroll: gpui::ScrollHandle,
  issues_open: bool,
  backlogs: HashMap<PathBuf, issues::Backlog>,
  muted: HashSet<PathBuf>,
  auto_accept: HashMap<PathBuf, HashSet<String>>,
  auto_tried: HashSet<String>,
  others_failure: Option<String>,
  toasts: Toasts,
  toast_wake: Option<std::time::Instant>,
}

type DialogView = (String, Vec<String>, (&'static str, &'static str), bool);

impl SagaWindow {
  fn toggle_switcher(&mut self, cx: &mut Context<Self>) {
    let first = tabs::first_selected(&tabs::switcher_rows(&self.listing), self.tabs.tabs.get(self.tabs.shown));
    self.switcher = sign_off::toggled_switcher(self.switcher, self.signing.is_some(), first);
    self.showing_shortcuts = false;
    cx.notify();
  }

  fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
    let Some(index) = self.switcher else { return };
    self.switcher = Some(tabs::selection_moved(index, tabs::switcher_rows(&self.listing).len(), step));
    cx.notify();
  }

  fn pick_switched(&mut self, cx: &mut Context<Self>) {
    let Some(index) = self.switcher.take() else { return };
    if let Some(tab) = tabs::switcher_rows(&self.listing).get(index) {
      self.tabs = tabs::switched(&self.tabs, tab);
      self.layout.closed.retain(|(closed, _)| closed != tab);
      self.place = Some(false);
      self.save_layout();
    }
    cx.notify();
  }

  fn jump_to_held(&mut self, id: u64, cx: &mut Context<Self>) {
    let Some(tab) = self.toasts.showing.iter().find(|(shown, _, _)| *shown == id).and_then(|(_, toast, _)| toasts::jump_target(toast)).cloned() else {
      return;
    };
    self.toasts.dismiss(id);
    if self.tabs.tabs.get(self.tabs.shown) != Some(&tab) {
      self.tabs = tabs::switched(&self.tabs, &tab);
      self.layout.closed.retain(|(closed, _)| closed != &tab);
      self.placing_item = None;
      self.save_layout();
    }
    self.gliding_held = true;
    cx.notify();
  }

  fn close_dialogs(&mut self, cx: &mut Context<Self>) {
    self.switcher = None;
    self.showing_shortcuts = false;
    let open = self.signing.take().map(|(target, _, _)| target);
    if sign_off::dismissal(open.as_ref()).is_some() {
      self.record_dismissal(cx);
    }
    self.open_new_sign_off(cx);
    cx.notify();
  }

  fn shown_request(&self, target: &DialogTarget) -> Option<(PathBuf, socket::Filed)> {
    if let DialogTarget::Request { .. } = target {
      return sign_off::requested(&self.others, target).map(|(project, filed)| (project.clone(), filed.clone()));
    }
    let (tab, sign_off) = self.dialog_sign_off(target)?;
    let run = self.runs.get(&tab).copied().unwrap_or_default();
    let (_, command) = sign_off::press(&self.busy, &tab, run, &sign_off, true)?;
    socket::pressed_request(&tab.project, &command).map(|filed| (tab.project, filed))
  }

  fn record_dismissal(&mut self, cx: &mut Context<Self>) {
    let Some((project, filed)) = self.signing_request.take() else { return };
    cx.background_executor().spawn(async move { socket::record_dismissal(&project, &filed) }).detach();
  }

  fn shown_sign_off(&self) -> Option<(SagaTab, SignOff)> {
    let tab = self.tabs.tabs.get(self.tabs.shown)?.clone();
    let sign_off = self.states.get(&tab)?.sign_off.clone()?;
    Some((tab, sign_off))
  }

  fn open_sign_off(&mut self, cx: &mut Context<Self>) {
    let shown = self.shown_sign_off();
    let busy = shown.as_ref().is_some_and(|(tab, _)| self.busy.contains_key(tab));
    if !busy {
      let rows = self.tabs.tabs.get(self.tabs.shown).and_then(|tab| self.states.get(tab)).map(|state| state.rows.clone()).unwrap_or_default();
      let sign_offs = SignOffs {
        target: shown.map(|(_, sign_off)| sign_off),
        rows,
        agent: None,
        agent_step: None,
        screens: Vec::new(),
      };
      if let Some(target) = sign_off::keyboard_target(&sign_offs) {
        self.open_dialog(target, cx);
      }
    }
  }

  fn open_dialog(&mut self, target: DialogTarget, cx: &mut Context<Self>) {
    let busy = match &target {
      DialogTarget::Request { .. } => self.others_pressing.is_some(),
      _ => self.dialog_sign_off(&target).is_some_and(|(tab, _)| self.busy.contains_key(&tab)),
    };
    if !sign_off::dialog_opens(self.dialog_view(&target).is_some(), busy) {
      return;
    }
    let opened = self.bound(&target);
    self.openings += 1;
    self.chapter_facts = self.read_chapter_facts(&target, cx);
    self.signing_shown = self.fold_of(&target).into_iter().map(|filed| filed.id).collect();
    self.signing_request = self.shown_request(&target);
    self.signing = Some((target, sign_off::OPENING_FOCUS, opened));
    self.showing_shortcuts = false;
    cx.notify();
  }

  fn dialog_view(&self, target: &DialogTarget) -> Option<DialogView> {
    match target {
      DialogTarget::Request { .. } => {
        let (_, filed) = sign_off::requested(&self.others, target)?;
        let fold = self.fold_of(target);
        if fold.len() > 1 {
          let mut lines = vec![format!("{} {}", fold.len(), filed.title)];
          lines.extend(fold.iter().map(|filed| filed.title.clone()));
          return Some((format!("{} REQUESTS FROM {}", fold.len(), filed.tool.to_uppercase()), lines, ("Reject all", "Accept all"), true));
        }
        let labels = match filed.kind.as_str() {
          "drop" => ("Keep", "Drop"),
          "restore" => ("Leave", "Restore"),
          _ => ("Reject", "Accept"),
        };
        let mut lines = vec![filed.title.clone()];
        lines.extend(filed.detail.lines().filter(|line| !line.trim().is_empty()).map(String::from));
        Some((sign_off::request_title(&filed.tool), lines, labels, true))
      }
      _ => {
        let (tab, sign_off) = self.dialog_sign_off(target)?;
        let lines = match &sign_off.waiting {
          Waiting::Changed(goals) => goals.clone(),
          Waiting::ChangedConfig(changes) => changes.iter().flat_map(|change| [format!("{} was: {}", change.key, change.was), format!("{} now: {}", change.key, change.now)]).collect(),
          Waiting::Drop(reason) | Waiting::DropChapter { reason, .. } => vec![reason.clone()],
          Waiting::Held { goal, .. } | Waiting::Failed { goal, .. } => vec![goal.clone()],
          Waiting::Complete | Waiting::Begin => vec![tab.saga.clone()],
        };
        Some((sign_off::sign_off_title(&sign_off.waiting), lines, sign_off::button_labels(&sign_off.waiting), sign_off.reject.is_some()))
      }
    }
  }

  fn read_chapter_facts(&self, target: &DialogTarget, cx: &mut Context<Self>) -> Option<ChapterFacts> {
    let (tab, sign_off) = self.dialog_sign_off(target)?;
    let Waiting::Held { number, goal } = &sign_off.waiting else { return None };
    let Some(View::Saga { status, .. }) = &self.states.get(&tab)?.view else { return None };
    let held = status.chapters.iter().find(|line| line.number == *number)?;
    if held.mark != Some(Mark::User) {
      return None;
    }
    let (chapter, label) = sign_off_facts::chapter_of(&status.chapters, *number)?;
    let project = tab.project.clone();
    let opening = self.openings;
    cx.spawn(async move |this, cx| {
      let read = cx.background_executor().spawn(async move { project_facts(&project) }).await;
      let _ = this.update(cx, |window: &mut SagaWindow, cx| {
        let still = window.signing.is_some() && window.openings == opening;
        if let (true, Some(facts)) = (still, window.chapter_facts.as_mut()) {
          (facts.changed, facts.screenshot, facts.design) = read;
        }
        cx.notify();
      });
    })
    .detach();
    Some(ChapterFacts {
      number: chapter,
      label,
      step: format!("Step {}: {}", number, goal),
      changed: None,
      reviews: sign_off_facts::reviews(&status.chapters, chapter),
      screenshot: None,
      design: None,
      on_accept: sign_off_facts::on_accept(&status.chapters, *number),
    })
  }

  fn dialog_screens(&self, target: &DialogTarget) -> Option<AnyElement> {
    let DialogTarget::Row(number) = target else { return None };
    let state = self.shown_state()?;
    let (_, paths) = state.screens.iter().find(|(held, paths)| held == number && !paths.is_empty())?;
    Some(screens::screens_shown(paths))
  }

  fn dialog_sign_off(&self, target: &DialogTarget) -> Option<(SagaTab, SignOff)> {
    match target {
      DialogTarget::Header => self.shown_sign_off(),
      DialogTarget::Row(number) => {
        let tab = self.tabs.tabs.get(self.tabs.shown)?.clone();
        let (_, sign_off) = self.states.get(&tab)?.rows.iter().find(|(held, _)| held == number)?.clone();
        Some((tab, sign_off))
      }
      DialogTarget::Request { .. } => None,
    }
  }

  fn move_sign_off_focus(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some((target, focus, opened)) = self.signing.clone() else {
      if self.switcher.is_none() {
        self.ring = focus::ring_moved(&focus::focus_order(&self.focus_pairs()), self.ring.as_ref(), back);
        self.ring_bound = self.ring.as_ref().and_then(|(target, _)| self.bound(target));
        if let Some((DialogTarget::Row(number), _)) = &self.ring {
          self.reveal_step(*number, window, cx);
        }
        cx.notify();
      }
      return;
    };
    let Some((_, _, _, rejectable)) = self.dialog_view(&target) else { return };
    self.signing = Some((target, sign_off::focus_moved(focus, rejectable), opened));
    cx.notify();
  }

  fn focus_pairs(&self) -> Vec<(DialogTarget, bool)> {
    let strip: Vec<DialogTarget> = self.shown_strip().iter().map(strip_target).collect();
    let header = self.shown_sign_off().filter(|(_, sign_off)| sign_off::unheld(sign_off)).map(|(_, sign_off)| sign_off.reject.is_some());
    let state = self.tabs.tabs.get(self.tabs.shown).and_then(|tab| self.states.get(tab));
    let rows: Vec<(usize, bool)> = state.map(|state| state.rows.iter().map(|(number, sign_off)| (*number, sign_off.reject.is_some())).collect()).unwrap_or_default();
    focus::drawn_pairs(&strip, header, &rows)
  }

  fn glide_to_held(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(Project { view: Some(View::Saga { status, .. }), .. }) = self.shown_state() else { return };
    self.revealing = false;
    let Some(index) = go_to::first_held(&status.chapters) else { return self.place_list(false, window, cx) };
    self.reveal_step(status.chapters[index].number, window, cx);
  }

  fn reveal_step(&mut self, number: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(target) = list_rows::buttons_item(&self.lazy.borrow().rows, number) else { return };
    let list = self.list();
    let view = list.view();
    let height = f32::from(view.size.height);
    let measured = list.item(target).map(|row| (f32::from(row.top() - view.top()), f32::from(row.size.height)));
    let (scrolled, landing) = (list.scrolled(), list.landing());
    if measured.is_some_and(|(top, size)| list_rows::shown_at_rest(list_rows::RowSpot { top, size, view: height, scrolled, landing })) {
      return;
    }
    self.placing_item = Some(target);
    self.place_list(true, window, cx);
  }

  fn go_to(&self, chapters: &[ChapterLine], lazy: &LazyList, cx: &mut Context<Self>) -> Option<AnyElement> {
    if lazy.from_top {
      return None;
    }
    let label = go_to::pill_label(chapters)?;
    let toward = self.pill?;
    let window = cx.entity();
    let clicked: Clicked = Rc::new(move |_, _, cx| window.update(cx, |this, cx| this.go_to_active(cx)));
    Some(pill::go_to_pill(label, toward, clicked))
  }

  fn read_pill(&mut self, cx: &mut Context<Self>) {
    let Some(Project { view: Some(View::Saga { status, .. }), .. }) = self.shown_state() else { return };
    let lazy = self.lazy.borrow();
    let view = lazy.scroll.view();
    let height = f32::from(view.size.height);
    let resting = lazy.state.logical_scroll_top().item_ix >= lazy.rows.len();
    if resting && lazy.state.max_offset_for_scrollbar().y > px(0.) {
      lazy.state.scroll_by(-lazy.state.viewport_bounds().size.height);
      cx.notify();
    }
    let target = centered_index(&status.chapters).map(|index| row_of(&lazy.rows, index));
    let toward = target.filter(|_| height > 0.).and_then(|target| {
      let measured = lazy.scroll.item(target).map(|row| (f32::from(row.top() - view.top()), f32::from(row.size.height)));
      go_to::pill_toward(target, measured, height, go_to::first_shown(lazy.state.logical_scroll_top().item_ix, lazy.rows.len()))
    });
    drop(lazy);
    if toward != self.pill {
      self.pill = toward;
      cx.notify();
    }
  }

  fn ring_on(&self, target: &DialogTarget) -> Option<bool> {
    self.ring.as_ref().filter(|(ringed, _)| ringed == target).map(|(_, accept)| *accept)
  }

  fn bound(&self, target: &DialogTarget) -> Option<Opened> {
    self.dialog_sign_off(target).map(|(tab, sign_off)| Opened {
      run: self.runs.get(&tab).copied().unwrap_or_default(),
      tab,
      sign_off,
    })
  }

  fn ring_stands(&self) -> bool {
    let Some((target, _)) = &self.ring else { return false };
    match (target, &self.ring_bound, self.dialog_sign_off(target)) {
      (DialogTarget::Request { .. }, _, _) => true,
      (_, Some(opened), Some((tab, sign_off))) => sign_off::still_bound(opened, &tab, self.runs.get(&tab).copied().unwrap_or_default(), &sign_off),
      _ => false,
    }
  }

  fn press_ringed(&mut self, cx: &mut Context<Self>) {
    if !self.ring_stands() {
      self.ring = None;
      cx.notify();
      return;
    }
    let Some((target, accept)) = self.ring.clone() else { return };
    match (&target, self.ring_bound.clone()) {
      (DialogTarget::Request { .. }, _) => self.press_request(&target, accept, cx),
      (_, Some(seen)) => self.press_seen(&target, seen, accept, cx),
      (_, None) => {}
    }
  }

  fn confirm(&mut self, cx: &mut Context<Self>) {
    match self.signing.clone() {
      Some((_, focus, _)) => {
        self.press_dialog(focus == Focus::Accept, cx);
      }
      None if self.switcher.is_none() && self.ring.is_some() => self.press_ringed(cx),
      None => self.pick_switched(cx),
    }
  }

  fn close_stale_dialog(&mut self, cx: &mut Context<Self>) {
    let Some((target, _, opened)) = self.signing.clone() else { return };
    let stands = match (&target, self.dialog_sign_off(&target), opened) {
      (DialogTarget::Request { .. }, _, _) => self.dialog_view(&target).is_some(),
      (_, Some((tab, sign_off)), Some(opened)) => sign_off::still_bound(&opened, &tab, self.runs.get(&tab).copied().unwrap_or_default(), &sign_off),
      _ => false,
    };
    if !stands {
      self.signing = None;
      self.record_dismissal(cx);
    }
  }

  fn press_seen(&mut self, target: &DialogTarget, seen: Opened, accept: bool, cx: &mut Context<Self>) {
    let Some((tab, sign_off)) = self.dialog_sign_off(target) else { return };
    let run = self.runs.get(&tab).copied().unwrap_or_default();
    if self.busy.contains_key(&tab) || !sign_off::still_bound(&seen, &tab, run, &sign_off) {
      cx.notify();
      return;
    }
    self.press_with(tab, sign_off, accept, cx);
    cx.notify();
  }

  fn press_request(&mut self, target: &DialogTarget, accept: bool, cx: &mut Context<Self>) {
    if self.others_pressing.is_some() {
      return;
    }
    if self.fold_of(target).len() > 1 {
      self.open_dialog(target.clone(), cx);
      return;
    }
    if let Some((project, filed)) = sign_off::requested(&self.others, target).map(|(project, filed)| (project.clone(), filed.clone())) {
      self.press_other(project, filed, accept, cx);
    }
    cx.notify();
  }

  fn click_dialog(&mut self, accept: bool, cx: &mut Context<Self>) {
    if self.signing.is_none() {
      return;
    }
    self.press_dialog(accept, cx);
  }

  fn press_dialog(&mut self, accept: bool, cx: &mut Context<Self>) {
    let Some((target, _, opened)) = self.signing.take() else { return };
    self.signing_request = None;
    if let DialogTarget::Request { .. } = &target {
      let fold = self.fold_of(&target);
      if let Some((project, filed)) = sign_off::requested(&self.others, &target).map(|(project, filed)| (project.clone(), filed.clone())) {
        if fold.len() > 1 {
          let seen = socket::seen_only(&fold, &self.signing_shown);
          self.press_batch(project, seen, accept, cx);
        } else {
          self.press_other(project, filed, accept, cx);
        }
      }
      cx.notify();
      return;
    }
    if let (Some((tab, sign_off)), Some(opened)) = (self.dialog_sign_off(&target), opened) {
      let run = self.runs.get(&tab).copied().unwrap_or_default();
      if sign_off::still_bound(&opened, &tab, run, &sign_off) {
        self.press_with(tab, sign_off, accept, cx);
      }
    }
    cx.notify();
  }

  fn press_with(&mut self, tab: SagaTab, sign_off: SignOff, accept: bool, cx: &mut Context<Self>) {
    let run_id = self.runs.get(&tab).copied().unwrap_or_default();
    let Some((busy, command)) = sign_off::press(&self.busy, &tab, run_id, &sign_off, accept) else { return };
    let Some(command) = socket::with_key(&tab.project, "saga", command) else { return };
    self.busy = busy;
    let sagas = self.sagas.clone();
    let project = tab.project.clone();
    let waiting = sign_off.waiting.clone();
    cx.spawn(async move |this, cx| {
      let run = async move {
        let filed = socket::pressed_request(&project, &command);
        let result = parse::run_with_input(&sagas, &project, &command, None);
        socket::record_press(&project, filed.as_ref(), &command, &result);
        result
      };
      let result = cx.background_executor().spawn(run).await;
      let _ = this.update(cx, |window: &mut SagaWindow, cx| {
        let (busy, failure) = sign_off::completed(&window.busy, &tab, window.runs.get(&tab).copied(), window.polls_started, &result);
        window.busy = busy;
        if let Some(failure) = &failure {
          window.failed(sign_off::pressed_label(&waiting, accept), "saga", &tab.project, failure);
        }
        if let (Some(failure), Some(state)) = (failure, window.states.get_mut(&tab)) {
          state.failure = Some(failure);
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  fn toast_stack(&self, top: f32, cx: &mut Context<Self>) -> AnyElement {
    let cards = self
      .toasts
      .showing
      .iter()
      .map(|(id, toast, _)| {
        let (icon, color) = match toast.kind {
          ToastKind::Failed => (TOAST_FAILED_PATH, RED),
          ToastKind::Waiting => (TOAST_WAITING_PATH, AMBER),
          ToastKind::ChapterDone => (TOAST_CHAPTER_PATH, GREEN),
          ToastKind::SagaComplete => (TOAST_SAGA_PATH, GREEN),
        };
        ToastCard {
          id: *id,
          icon,
          color,
          title: toast.title.clone(),
          body: toast.body.clone(),
          jumps: toasts::jump_target(toast).is_some(),
        }
      })
      .collect();
    let window = cx.entity();
    let on_dismiss: Dismissed = Rc::new(move |id, _, cx| {
      window.update(cx, |this, cx| {
        this.toasts.dismiss(id);
        cx.notify();
      })
    });
    let window = cx.entity();
    let on_jump: Dismissed = Rc::new(move |id, _, cx| window.update(cx, |this, cx| this.jump_to_held(id, cx)));
    components::toasts::toast_stack(cards, top, on_dismiss, on_jump)
  }

  fn show_shortcuts(&mut self, showing: bool, cx: &mut Context<Self>) {
    self.showing_shortcuts = showing;
    cx.notify();
  }

  fn show_tabs(&mut self, tabs: SagaTabs, cx: &mut Context<Self>) {
    self.tabs = tabs;
    self.placing_item = None;
    self.place = Some(false);
    cx.notify();
  }

  fn list(&self) -> Scroll {
    self.lazy.borrow().scroll.clone()
  }

  fn page(&mut self, direction: f32, window: &mut Window) {
    let list = self.list();
    let height = f32::from(list.view().size.height);
    list.glide(layout::paged(list.scrolled(), height, list.overflow(), direction), window);
  }

  fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
    let was = self.tabs.clone();
    self.tabs = tabs::closed(&self.tabs, index);
    for tab in self.tabs.closed.iter().filter(|tab| !was.closed.contains(tab)) {
      if let Some(run) = self.runs.get(tab) {
        self.layout.closed.push((tab.clone(), *run));
      }
    }
    self.place = Some(false);
    self.save_layout();
    cx.notify();
  }

  fn move_tabs(&mut self, tabs: SagaTabs, cx: &mut Context<Self>) {
    self.show_tabs(tabs, cx);
    self.save_layout();
  }

  fn save_layout(&mut self) {
    self.layout.order = layout::merged_order(&self.layout.order, &self.tabs.tabs);
    let Some(path) = &self.layout_file else { return };
    let Some(folder) = path.parent() else { return };
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = fs::create_dir_all(folder).and_then(|_| fs::write(&temporary, layout::layout_text(&self.layout))).and_then(|_| fs::rename(&temporary, path));
    if written.is_err() {
      let _ = fs::remove_file(&temporary);
    }
  }

  fn check_build(&mut self) {
    let standing = sign_off::standing_at(&self.executable);
    let Some(inode) = sign_off::replacement(self.started_build, standing, !self.busy.is_empty(), self.failed_build) else {
      return;
    };
    let projects = self.projects.clone();
    let executable = self.executable.clone();
    let reason = sign_off::restart(&executable, &projects, &mut || self.save_layout());
    eprintln!("warning: {}", reason);
    self.failed_build = Some(inode);
  }

  fn select_step(&mut self, step: Option<usize>, cx: &mut Context<Self>) {
    let Some(tab) = self.tabs.tabs.get(self.tabs.shown).cloned() else { return };
    match step {
      Some(step) => self.selected.insert(tab.clone(), step),
      None => self.selected.remove(&tab),
    };
    self.read_agent(tab, step, cx);
  }

  fn reread_agent_logs(&mut self, logs: &[(PathBuf, String)], cx: &mut Context<Self>) {
    for tab in self.tabs.tabs.clone() {
      if logs.iter().any(|(project, saga)| *project == tab.project && *saga == tab.saga) {
        let step = self.selected.get(&tab).copied();
        self.read_agent(tab, step, cx);
      }
    }
  }

  fn read_agent(&mut self, tab: SagaTab, step: Option<usize>, cx: &mut Context<Self>) {
    let command = sidebar::agent_command(&tab.saga, step);
    let sagas = self.sagas.clone();
    let project = tab.project.clone();
    cx.spawn(async move |this, cx| {
      let read = cx
        .background_executor()
        .spawn(async move { tabs::agent_read(parse::run(&sagas, &project, &command), false, std::path::Path::new(&project)) })
        .await;
      let _ = this.update(cx, |this, cx| {
        if this.selected.get(&tab).copied() != step {
          return;
        }
        let Some(state) = this.states.get_mut(&tab) else { return };
        match read {
          Ok(read) => {
            state.agent = if state.sidebar_off { None } else { read.prepared };
            state.agent_failure = None;
          }
          Err(problem) => state.agent_failure = Some(problem),
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  fn read_past(&mut self, cx: &mut Context<Self>) {
    for tab in self.tabs.tabs.clone() {
      self.read_tab_past(tab, cx);
    }
  }

  fn read_tab_past(&mut self, tab: SagaTab, cx: &mut Context<Self>) {
    let shown = self.states.get(&tab).filter(|state| !state.sidebar_off).and_then(|state| state.view.as_ref());
    let Some(View::Saga { status, complete, .. }) = shown else { return };
    let past = sidebar::past_steps(&status.chapters, parse::active_number(status, *complete));
    let run = self.runs.get(&tab).copied().unwrap_or_default();
    let kept = self.past_runs.entry(tab.clone()).or_default();
    if kept.0 != run {
      *kept = (run, HashMap::new());
    }
    for step in sidebar::unread(&past, &kept.1) {
      kept.1.insert(step, None);
      let command = sidebar::agent_command(&tab.saga, Some(step));
      let (sagas, project, tab) = (self.sagas.clone(), tab.project.clone(), tab.clone());
      cx.spawn(async move |this, cx| {
        let read = cx
          .background_executor()
          .spawn(async move { tabs::agent_read(parse::run(&sagas, &project, &command), true, std::path::Path::new(&project)) })
          .await;
        let _ = this.update(cx, |this, cx| {
          let Ok(read) = read else { return };
          if let Some((kept_run, kept)) = this.past_runs.get_mut(&tab)
            && *kept_run == run
          {
            kept.insert(step, read.prepared);
            cx.notify();
          }
        });
      })
      .detach();
    }
  }

  fn past_shown(&self, tab: &SagaTab, chapters: &[ChapterLine], active: usize) -> Vec<&agent_sidebar::Prepared> {
    if self.selected.contains_key(tab) {
      return Vec::new();
    }
    let Some((_, kept)) = self.past_runs.get(tab) else { return Vec::new() };
    sidebar::past_steps(chapters, active).iter().filter_map(|step| kept.get(step).and_then(Option::as_ref)).collect()
  }

  fn shown_state(&self) -> Option<Project> {
    let tab = self.tabs.tabs.get(self.tabs.shown)?.clone();
    self.states.get(&tab).cloned()
  }

  fn arrow(&mut self, up: bool, arrow: bool, window: &mut Window, cx: &mut Context<Self>) {
    let open = sidebar::Open {
      switcher: self.switcher.is_some(),
      dialog: self.showing_shortcuts || self.signing.is_some(),
      raw: self.raw,
    };
    match sidebar::key_route(open, arrow) {
      sidebar::KeyRoute::Switcher => self.move_selection(if up { -1 } else { 1 }, cx),
      sidebar::KeyRoute::Step => self.step_key(up, window, cx),
      sidebar::KeyRoute::Nothing => {}
    }
  }

  fn step_key(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(tab) = self.tabs.tabs.get(self.tabs.shown).cloned() else { return };
    let Some(Project {
      view: Some(View::Saga { status, complete, .. }),
      ..
    }) = self.shown_state()
    else {
      return;
    };
    let active = status.chapters.iter().find(|chapter| chapter.label == Label::Active).map(|chapter| chapter.number).filter(|_| !complete);
    let walk = sidebar::walked_steps(&status.chapters, active);
    let selected = self.selected.get(&tab).copied();
    let chosen = sidebar::stepped(selected, &walk, up);
    if chosen == selected {
      return;
    }
    self.select_step(chosen, cx);
    let Some(step) = chosen else { return };
    let Ok(item) = list_rows::shown_item(&self.lazy.borrow().rows, tabs::Row::Step(step)) else { return };
    let list = self.list();
    let view = list.view();
    let measured = list.item(item).map(|row| (f32::from(row.top() - view.top()), f32::from(row.size.height)));
    if !list_rows::key_glides(measured, f32::from(view.size.height), list.scrolled(), list.landing()) {
      return;
    }
    self.placing_item = Some(item);
    self.place_list(true, window, cx);
  }

  fn go_to_active(&mut self, cx: &mut Context<Self>) {
    self.select_step(None, cx);
    self.placing_item = None;
    self.place = Some(true);
    cx.notify();
  }

  fn place_list(&mut self, smooth: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(Project { view: Some(View::Saga { status, .. }), .. }) = self.shown_state() else {
      return;
    };
    let showing = self.launching.as_ref().filter(|_| self.opening.is_none()).and_then(|launching| Some((launching.show?, launching.placed)));
    let target = match (self.placing_item, showing) {
      (Some(item), _) => item,
      (None, Some((row, false))) => match list_rows::shown_item(&self.lazy.borrow().rows, row) {
        Ok(item) => item,
        Err(refused) => {
          eprintln!("{} {}", self.launching.as_ref().map_or("", |launching| launching.saga.as_str()), refused);
          exit(2);
        }
      },
      (None, _) => {
        let Some(index) = centered_index(&status.chapters) else { return };
        let active = row_of(&self.lazy.borrow().rows, index);
        let Some(item) = list_rows::glide_target(showing.is_some(), Some(active)) else { return };
        item
      }
    };
    let list = self.list();
    let view = list.view();
    let measured = list.item(target).map(|row| (f32::from(row.top() - view.top()), f32::from(row.size.height)));
    let placing = match showing {
      Some((_, false)) if self.placing_item.is_none() => list_rows::showing(target, measured, f32::from(view.size.height)),
      _ => list_rows::placing(target, measured, f32::from(view.size.height)),
    };
    match placing {
      Placing::Reveal(_) if self.revealing => {
        self.revealing = false;
        self.placing_item = None;
      }
      Placing::Reveal(index) => {
        self.lazy.borrow().state.scroll_to(gpui::ListOffset { item_ix: index, offset_in_item: px(0.) });
        self.revealing = true;
        self.place = Some(false);
        cx.notify();
      }
      Placing::Shift(shift) => {
        self.revealing = false;
        self.placing_item = None;
        let distance = (list.scrolled() + shift).clamp(0., list.overflow());
        if let Some(launching) = self.launching.as_mut().filter(|launching| !launching.placed && launching.show.is_some()) {
          if list_rows::settled(shift, distance, list.overflow()) {
            launching.place();
          } else {
            self.place = Some(false);
            cx.notify();
          }
          list.jump(distance);
          window.refresh();
          return;
        }
        if smooth {
          list.glide(distance, window);
        } else {
          list.jump(distance);
          window.refresh();
        }
      }
    }
  }

  fn animates(&self) -> bool {
    let running = |tab: &SagaTab| matches!(self.states.get(tab).map(|project| tabs::tab_state(project.view.as_ref())), None | Some(TabState::Running));
    let switching = self.switcher.is_some() && !tabs::switcher_rows(&self.listing).is_empty();
    let fading = self.dings.values().any(|at| at.elapsed() < animation::DING_FADE);
    let pulsing = self.pulses.values().any(|at| at.elapsed() < animation::DING_FADE);
    let dialog_fading = self.dialog_shown.is_some_and(|at| at.elapsed() < animation::DIALOG_FADE);
    let ringing = self.tabs.tabs.iter().any(|tab| notices::rings(&self.notices, tab));
    let waiting = self.tabs.tabs.iter().any(|tab| self.states.get(tab).is_some_and(tabs::waits_on_user));
    let loading = self.first_read.reading();
    switching || fading || pulsing || dialog_fading || ringing || waiting || loading || self.tabs.tabs.iter().any(running)
  }

  fn tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
    let mut tabs = Vec::new();
    for tab in self.tabs.tabs.clone() {
      let state = match self.states.get(&tab) {
        _ if notices::rings(&self.notices, &tab) => TabState::Bell,
        Some(project) => tabs::tab_state(project.view.as_ref()),
        None => TabState::Running,
      };
      let (name, detail) = tabs::saga_tab(&tab.saga, &tab.project, self.watching.len());
      let since_ding = self.dings.get(&tab).map(|at| at.elapsed());
      let waiting = self.states.get(&tab).is_some_and(tabs::waits_on_user);
      tabs.push(Tab { name, detail, state, since_ding, waiting });
    }
    let window = cx.entity();
    let shown_window = window.clone();
    let on_show: Picked = Rc::new(move |index, _, cx| {
      shown_window.update(cx, |this, cx| {
        this.tabs.shown = index;
        this.place = Some(false);
        cx.notify();
      })
    });
    let toggled = window.clone();
    let toggled_issues = window.clone();
    let on_close: Picked = Rc::new(move |index, _, cx| window.update(cx, |this, cx| this.close_tab(index, cx)));
    let sidebar = self.sidebar_available().then(|| SidebarToggle {
      open: self.sidebar_open,
      on_toggle: Rc::new(move |_, cx| toggled.update(cx, |this, cx| this.toggle_sidebar(cx))),
    });
    let issues = Some(SidebarToggle {
      open: self.issues_open,
      on_toggle: Rc::new(move |_, cx| toggled_issues.update(cx, |this, cx| this.toggle_issues(cx))),
    });
    components::tabs::tab_bar(TabBarInput {
      tabs,
      shown: self.tabs.shown,
      on_show,
      on_close,
      issues,
      sidebar,
      reading: self.first_read.tab_bar(!self.tabs.tabs.is_empty()),
    })
  }

  fn shown_backlog(&self) -> Option<&issues::Backlog> {
    let tab = self.tabs.tabs.get(self.tabs.shown)?;
    self.backlogs.get(&tab.project).filter(|backlog| backlog.issues.is_some())
  }

  fn toggle_issues(&mut self, cx: &mut Context<Self>) {
    self.issues_open = !self.issues_open;
    cx.notify();
  }

  fn issues_shown(&self, window_width: f32) -> bool {
    agent_output::issues_fit(window_width, issues_sidebar::ISSUES_SIDEBAR_WIDTH, (self.issues_open, self.sidebar_open && self.sidebar_available()))
  }

  fn issues_sidebar(&self, window_width: f32) -> Option<AnyElement> {
    if !self.issues_shown(window_width) {
      return None;
    }
    let backlog = self.shown_backlog();
    let project = &self.tabs.tabs.get(self.tabs.shown)?.project;
    let input = issues_sidebar::IssuesInput {
      issues: backlog.and_then(|backlog| backlog.issues.as_deref()).unwrap_or_default(),
      project,
      failure: backlog.and_then(|backlog| backlog.failure.as_deref()),
    };
    Some(issues_sidebar::issues_sidebar(input))
  }

  fn glide_to_latest(&self, window: &mut Window) {
    let pane = self.agent_pane.borrow();
    pane.log.scroll.glide(pane.log.latest(), window);
  }

  fn sidebar_available(&self) -> bool {
    self.tabs.tabs.get(self.tabs.shown).and_then(|tab| self.states.get(tab)).is_some_and(|state| !state.sidebar_off)
  }

  fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
    if self.sidebar_available() {
      self.sidebar_open = !self.sidebar_open;
      cx.notify();
    }
  }

  fn status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
    let shown = self.shown_state();
    let event = match &shown {
      Some(Project { event: Some(event), .. }) => Some(event),
      _ => None,
    };
    let toggle = cx.listener(|this, _, _, cx| {
      this.raw = !this.raw;
      for tab in sidebar::cleared_by_raw(&this.selected, this.raw) {
        this.selected.remove(&tab);
        this.read_agent(tab, None, cx);
      }
      cx.notify();
    });
    status_bar::status_bar(event, self.raw, toggle)
  }

  fn sign_off_buttons(&self, unheld_only: bool, cx: &mut Context<Self>) -> Option<SignOffButtons> {
    let (tab, sign_off) = self.shown_sign_off()?;
    if unheld_only && !sign_off::unheld(&sign_off) {
      return None;
    }
    let window = cx.entity();
    let seen = self.bound(&DialogTarget::Header)?;
    let on_press: Pressed = Rc::new(move |accept, _, cx| window.update(cx, |this, cx| this.press_seen(&DialogTarget::Header, seen.clone(), accept, cx)));
    Some(SignOffButtons {
      rejectable: sign_off.reject.is_some(),
      busy: self.busy.contains_key(&tab),
      on_press,
      title: None,
      labels: sign_off::button_labels(&sign_off.waiting),
      row: None,
      ringed: self.ring_on(&DialogTarget::Header),
      accent: if matches!(sign_off.waiting, Waiting::Begin | Waiting::Drop(_) | Waiting::DropChapter { .. }) { AMBER } else { BLUE },
    })
  }

  fn auto_press(&mut self, cx: &mut Context<Self>) {
    if self.others_pressing.is_some() {
      return;
    }
    let next = self.others.iter().find_map(|(project, requests)| {
      let always = self.auto_accept.get(project)?;
      let filed = socket::auto_presses(always, requests, &self.auto_tried).into_iter().next()?;
      Some((project.clone(), filed))
    });
    let Some((project, filed)) = next else { return };
    self.auto_tried.insert(filed.id.clone());
    if !socket::plain_tool(&filed.tool) {
      return;
    }
    let Some(command) = socket::with_key(&project, &filed.tool, socket::decide_command(&filed, true)) else { return };
    self.others_pressing = Some(filed.id.clone());
    let tool = vec![PathBuf::from(&filed.tool)];
    let (tool_name, failed_in, sagas) = (filed.tool.clone(), project.clone(), self.sagas.clone());
    cx.spawn(async move |this, cx| {
      let run = async move {
        let approved = socket::auto_accepted(&parse::run(&sagas, &project, &[String::from("status"), String::from("--auto-accept")]));
        if !approved.contains(&format!("{}:{}", filed.tool, filed.kind)) {
          return parse::Run::Exited {
            code: 0,
            stdout: String::new(),
            stderr: String::new(),
          };
        }
        let result = parse::run_with_input(&tool, &project, &command, None);
        let recorded = [String::from("decide"), filed.id.clone(), String::from("auto-accept")];
        socket::record_press(&project, Some(&filed), &recorded, &result);
        result
      };
      let result = cx.background_executor().spawn(run).await;
      let _ = this.update(cx, |window: &mut SagaWindow, cx| {
        window.others_pressing = None;
        if let Some(failure) = sign_off::tool_failure(&result, &tool_name) {
          window.failed("Accept", &tool_name, &failed_in, &failure);
        }
        window.auto_press(cx);
        cx.notify();
      });
    })
    .detach();
  }

  fn press_other(&mut self, project: PathBuf, filed: Filed, accept: bool, cx: &mut Context<Self>) {
    if self.others_pressing.is_some() {
      return;
    }
    if !socket::plain_tool(&filed.tool) {
      return;
    }
    let command = socket::decide_command(&filed, accept);
    let Some(command) = socket::with_key(&project, &filed.tool, command) else { return };
    self.others_pressing = Some(filed.id.clone());
    let tool = vec![PathBuf::from(&filed.tool)];
    let label = match (filed.kind.as_str(), accept) {
      ("drop", true) => "Drop",
      ("drop", false) => "Keep",
      (_, true) => "Accept",
      (_, false) => "Reject",
    };
    let (tool_name, failed_in) = (filed.tool.clone(), project.clone());
    cx.spawn(async move |this, cx| {
      let run = async move {
        let filed = socket::pressed_request(&project, &command);
        let result = parse::run_with_input(&tool, &project, &command, None);
        socket::record_press(&project, filed.as_ref(), &command, &result);
        result
      };
      let result = cx.background_executor().spawn(run).await;
      let _ = this.update(cx, |window: &mut SagaWindow, cx| {
        window.others_pressing = None;
        window.others_failure = sign_off::tool_failure(&result, &tool_name);
        if let Some(failure) = window.others_failure.clone() {
          window.failed(label, &tool_name, &failed_in, &failure);
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  fn fold_of(&self, target: &DialogTarget) -> Vec<Filed> {
    let DialogTarget::Request { project, tool, id } = target else { return Vec::new() };
    let line = self.shown_strip().into_iter().find(|row| &row.project == project && &row.filed.tool == tool && &row.filed.id == id);
    line.map(|row| row.requests).unwrap_or_default()
  }

  fn press_batch(&mut self, project: PathBuf, batch: Vec<Filed>, accept: bool, cx: &mut Context<Self>) {
    let label = if accept { "Accept all" } else { "Reject all" };
    let Some(first) = batch.first() else { return };
    let presses = socket::state_home().and_then(|home| socket::batch_presses(&home, &project, &batch, accept));
    let Some(presses) = presses else {
      let failed = String::from("a request's key could not be read, so nothing was pressed");
      self.failed(label, &first.tool, &project, &failed);
      cx.notify();
      return;
    };
    let passed = Arc::new(AtomicUsize::new(0));
    self.others_pressing = Some(first.id.clone());
    self.others_batch = Some((socket::Line::of(&project, first), accept, passed.clone(), presses.len()));
    let counted = passed.clone();
    let run_in = project.clone();
    let run = async move {
      let mut failure = None;
      socket::run_batch(&presses, |(filed, command)| {
        let result = parse::run_with_input(&[PathBuf::from(&filed.tool)], &run_in, command, None);
        socket::record_press(&run_in, Some(filed), command, &result);
        failure = sign_off::tool_failure(&result, &filed.tool).map(|failed| (filed.tool.clone(), failed));
        if failure.is_none() {
          counted.fetch_add(1, Ordering::SeqCst);
        }
        failure.is_none()
      });
      failure
    };
    cx.spawn(async move |this, cx| {
      let task = cx.background_executor().spawn(run);
      let ticking = this.clone();
      let ticks = cx.spawn(async move |cx| {
        loop {
          cx.background_executor().timer(ANIMATION_STEP).await;
          if ticking.update(cx, |_, cx| cx.notify()).is_err() {
            break;
          }
        }
      });
      let failure = task.await;
      drop(ticks);
      let _ = this.update(cx, |window: &mut SagaWindow, cx| {
        window.others_pressing = None;
        window.others_batch = None;
        window.others_failure = failure.as_ref().map(|(_, failed)| failed.clone());
        if let Some((tool, failed)) = &failure {
          window.failed(label, tool, &project, failed);
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  fn strip_project(&self) -> Option<PathBuf> {
    self.tabs.tabs.get(self.tabs.shown).map(|tab| tab.project.clone()).or_else(|| self.watching.first().cloned())
  }

  fn shown_strip(&self) -> Vec<StripRow> {
    let mut requests: Vec<(PathBuf, Vec<Filed>)> = self.others.iter().map(|(folder, filed)| (folder.clone(), filed.clone())).collect();
    requests.sort_by(|a, b| a.0.cmp(&b.0));
    let known: Vec<SagaTab> = self.tabs.tabs.iter().chain(&self.tabs.closed).cloned().collect();
    socket::strip_rows(&requests, &known)
  }

  fn other_requests(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let project = self.strip_project()?;
    let strip = self.shown_strip();
    if strip.is_empty() {
      return None;
    }
    let rows = strip.into_iter().enumerate().map(|(index, row)| {
      let window = cx.entity();
      let names_folder = row.filed.tool == "saga" || row.project != project;
      let tool = if names_folder { format!("{}, {}", row.filed.tool, tabs::tab_name(&row.project)) } else { row.filed.tool.clone() };
      let target = strip_target(&row);
      let ringed = self.ring_on(&target);
      let on_press: Pressed = Rc::new(move |accept, _, cx| window.update(cx, |this, cx| this.press_request(&target, accept, cx)));
      let mut title = row.filed.title.clone();
      if row.requests.len() > 1 {
        title = format!("{} {}", row.requests.len(), title);
      }
      if let Some((line, accept, passed, total)) = &self.others_batch
        && line.holds(&row)
      {
        let doing = if *accept { "accepting" } else { "rejecting" };
        title = format!("{}, {} {} of {}", title, doing, passed.load(Ordering::SeqCst) + 1, total);
      }
      RequestRow {
        tool,
        title,
        buttons: SignOffButtons {
          rejectable: true,
          busy: self.others_pressing.is_some(),
          on_press,
          title: None,
          labels: row.labels,
          row: Some(usize::MAX / 4 + index),
          accent: BLUE,
          ringed,
        },
      }
    });
    Some(requests::requests_strip(rows.collect(), self.others_failure.clone()))
  }

  fn row_buttons(&self, cx: &mut Context<Self>) -> Vec<(usize, SignOffButtons)> {
    let Some(tab) = self.tabs.tabs.get(self.tabs.shown) else { return Vec::new() };
    let Some(state) = self.states.get(tab) else { return Vec::new() };
    let busy = self.busy.contains_key(tab);
    let rows = state.rows.iter().map(|(number, sign_off)| {
      let window = cx.entity();
      let number = *number;
      let target = DialogTarget::Row(number);
      let seen = Opened {
        tab: tab.clone(),
        run: self.runs.get(tab).copied().unwrap_or_default(),
        sign_off: sign_off.clone(),
      };
      let on_press: Pressed = Rc::new(move |accept, _, cx| window.update(cx, |this, cx| this.press_seen(&target, seen.clone(), accept, cx)));
      let buttons = SignOffButtons {
        rejectable: sign_off.reject.is_some(),
        busy,
        on_press,
        title: None,
        labels: sign_off::button_labels(&sign_off.waiting),
        row: Some(number),
        accent: if matches!(sign_off.waiting, Waiting::Failed { .. }) { RED } else { AMBER },
        ringed: self.ring_on(&DialogTarget::Row(number)),
      };
      (number, buttons)
    });
    rows.collect()
  }

  fn body(&self, strip: &mut Option<AnyElement>, toasts: &mut Option<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
    let (view, failure) = match self.shown_state() {
      Some(Project { view: Some(view), failure, .. }) => (view, failure),
      Some(_) => return div().flex_1().into_any_element(),
      None => (self.empty.clone(), None),
    };
    let mut buttons = self.sign_off_buttons(true, cx);
    let waiting = self.shown_sign_off().map(|(_, sign_off)| sign_off.waiting);
    let reason = match &waiting {
      Some(Waiting::Drop(reason)) => Some(reason.clone()),
      _ => None,
    };
    let (status, current, complete, held) = match view {
      View::NotFound => return message::centered(SEARCH_PATH, MUTED, "saga not found".into()),
      View::NoSaga => {
        if let Some(text) = self.first_read.loading() {
          return message::loading(text, tabs::bar_share(self.first_read.read, self.first_read.total));
        }
        return message::centered(SEARCH_PATH, MUTED, String::from("no saga is started"));
      }
      View::Refused(reason) => {
        let Some(buttons) = buttons else { return message::refused(&reason) };
        return message::refused_with_buttons(&reason, &buttons, failure);
      }
      View::Saga { status, current, complete, held } => (status, current, complete, held),
    };
    let line = waiting.as_ref().and_then(sign_off::header_line);
    let lined = line.is_some();
    let signing = match (line, buttons.take_if(|_| reason.is_none() && lined)) {
      (Some(line), Some(taken)) => Some((line, components::sign_off::band_buttons(&taken))),
      _ => None,
    };
    let mut rows = self.row_buttons(cx);
    if let (Some(reason), Some(mut taken)) = (&reason, buttons.take_if(|_| reason.is_some())) {
      taken.title = Some(format!("drop {} asked: {}", status.name, reason));
      taken.row = Some(parse::active_number(&status, complete));
      rows.push((parse::active_number(&status, complete), taken));
    }
    let chapter_drop = match &waiting {
      Some(Waiting::DropChapter { numbers, reason }) => status.chapters.iter().find_map(|line| {
        line.group.as_ref().filter(|group| numbers.first() == Some(&group.0))?;
        Some((crate::sign_off::chapters_named(numbers), line.number, reason.clone()))
      }),
      _ => None,
    };
    if let (Some((number, row, reason)), Some(mut taken)) = (&chapter_drop, buttons.take_if(|_| chapter_drop.is_some())) {
      taken.title = Some(format!("drop {} asked: {}", number, reason));
      taken.row = Some(*row);
      rows.push((*row, taken));
    }
    let begins = current.as_ref().is_some_and(|current| current.waiting);
    let titled: Vec<(usize, Option<String>)> = rows.iter().map(|(number, buttons)| (*number, buttons.title.clone())).collect();
    let mut lazy = self.lazy.borrow_mut();
    let screens = self.shown_state().map(|state| state.screens.clone()).unwrap_or_default();
    let mut listed = screens::with_screens(list_rows::list_rows(&status.chapters, &titled), &screens);
    for row in &mut listed {
      let list_rows::ListRow::Header(header) = row else { continue };
      let first = status.chapters.iter().find(|chapter| chapter.group.as_ref().is_some_and(|(number, ..)| *number == header.number));
      header.began = first.and_then(|chapter| chapter.began);
      header.kind = status.kinds.iter().find(|(number, _)| *number == header.number).map(|(_, kind)| kind.clone());
    }
    lazy.sync(listed, begins);
    let row_buttons: HashMap<usize, SignOffButtons> = rows.into_iter().collect();
    let chaptered = lazy.rows.iter().any(|row| matches!(row, list_rows::ListRow::Header(_)));
    let selected = self.tabs.tabs.get(self.tabs.shown).and_then(|tab| self.selected.get(tab).copied());
    let active = (!complete).then(|| parse::active_number(&status, complete));
    let entity = cx.entity().downgrade();
    let pick: chapter_row::Pick = std::rc::Rc::new(move |number, ran, _, cx| {
      let _ = entity.update(cx, |this, cx| {
        let chosen = sidebar::selection_after_click(selected, number, active, ran);
        if chosen != selected {
          this.select_step(chosen, cx);
        }
      });
    });
    let numbers = status.chapters.iter().map(|chapter| chapter.number.to_string());
    let words = status.chapters.iter().filter_map(|chapter| chapter.mark).map(|mark| String::from(parse::mark_word(mark)));
    let columns = columns::Columns {
      number: columns::widest(numbers, &|text| columns::measure(cx, text, 14., gpui::FontWeight::SEMIBOLD)),
      key: 0.,
      mark: columns::mark_column(columns::widest(words, &|text| columns::measure(cx, text, 12., gpui::FontWeight::NORMAL))),
    };
    let shown_tab = self.tabs.tabs.get(self.tabs.shown);
    let pulses: HashMap<usize, gpui::Rgba> = self
      .pulses
      .iter()
      .filter(|((tab, _), _)| Some(tab) == shown_tab)
      .filter_map(|((_, number), at)| Some((*number, animation::pass_pulse(at.elapsed())?)))
      .collect();
    let opens = screens
      .iter()
      .map(|(number, _)| {
        let (window, number) = (cx.entity(), *number);
        let open: screens::Open = Rc::new(move |_, cx| window.update(cx, |this, cx| this.open_dialog(DialogTarget::Row(number), cx)));
        (number, open)
      })
      .collect();
    let drawn = chapter_row::Drawn {
      buttons: row_buttons,
      opens,
      pulses,
      chaptered,
      selected,
      columns,
    };
    let list = list_rows::rows_list(&lazy.state, lazy.rows.clone(), move |row| chapter_row::list_row(row, &drawn, &pick)).pb_2();
    let mut area = scroll_fade::scroll_fade(lazy.scroll.list_area(list), lazy.scroll.scrolled(), rgb(BACKGROUND), scroll_fade::fade_height(f32::from(lazy.scroll.view().size.height))).flex_1();
    if let Some(pill) = self.go_to(&status.chapters, &lazy, cx) {
      area = area.child(pill);
    }
    drop(lazy);
    let band = BandInput {
      current: current.as_deref(),
      chapters: &status.chapters,
      total: status.chapters.len(),
      active: parse::active_number(&status, complete),
      mark: parse::active_mark(&status, complete),
      failure,
      dropping: reason.is_some(),
      dropping_chapter: chapter_drop.as_ref().map(|found| found.0.clone()),
    };
    let beside = buttons.take_if(|_| begins && reason.is_none()).map(|taken| components::sign_off::band_buttons(&taken));
    let key = |text: &str| columns::measure(cx, text, 14., gpui::FontWeight::NORMAL);
    let band = band::band_view(band, &self.band, columns, &key);
    if self.raw {
      let output = self.shown_state().and_then(|shown| shown.agent).map(|agent| agent.run.printed).unwrap_or_default();
      let said = current.as_ref().map_or_else(|| String::from("complete"), |current| current.printed.clone());
      let following = raw_view::at_foot(f32::from(self.raw_scroll.offset().y), f32::from(self.raw_scroll.max_offset().y));
      if following {
        self.raw_scroll.scroll_to_bottom();
      }
      let raw = raw_view::raw_view(&said, &output, &self.raw_scroll);
      let header = header::header(&status, complete, held, reason.is_some(), begins, signing, beside);
      return saga_view::saga_view(header, strip.take(), raw, div(), toasts.take());
    }
    saga_view::saga_view(header::header(&status, complete, held, reason.is_some(), begins, signing, beside), strip.take(), area, band, toasts.take())
  }

  fn agent_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
    if !self.sidebar_open || !self.sidebar_available() {
      return None;
    }
    let window_width = f32::from(window.viewport_size().width);
    let issues_width = if self.issues_shown(window_width) { issues_sidebar::ISSUES_SIDEBAR_WIDTH } else { 0. };
    let (_, width) = agent_output::columns(window_width - issues_width);
    if width <= 0. {
      return None;
    }
    let tab = self.tabs.tabs.get(self.tabs.shown)?;
    let state = self.states.get(tab)?;
    let past = match state.view.as_ref() {
      Some(View::Saga { current, status, complete, .. }) if !current.as_ref().is_some_and(|current| current.waiting) => self.past_shown(tab, &status.chapters, parse::active_number(status, *complete)),
      _ => Vec::new(),
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default();
    let time = state.agent.as_ref().map(|agent| &agent.run).map(|run| {
      let seconds = agent_output::seconds_since(run, now);
      agent_output::top_bar_time(run, seconds, &parse::ago(seconds))
    });
    let mut pane = self.agent_pane.borrow_mut();
    if pane.tab.as_ref() != Some(tab) {
      *pane = AgentPane { tab: Some(tab.clone()), ..AgentPane::new() };
    }
    pane.log.sync(&past, state.agent.as_ref());
    pane.log.follow(window);
    let chosen = self.selected.get(tab).copied();
    let none_kept = chosen.filter(|_| state.agent.is_none()).map(sidebar::no_kept_run);
    let entity = cx.entity();
    let clicked: Clicked = Rc::new(move |_, shown, cx| entity.update(cx, |this, _| this.glide_to_latest(shown)));
    let latest = (state.agent.is_some() && !pane.log.at_latest()).then(|| pill::latest_pill(clicked));
    let said = none_kept.clone().unwrap_or_else(|| String::from(agent_output::NO_AGENT_YET));
    let empty_width = agent_output::balanced_width(&said, agent_output::empty_text_width(width), &|text| columns::measure(cx, text, 14., gpui::FontWeight::NORMAL));
    let input = SidebarInput {
      run: state.agent.as_ref().map(|agent| &agent.run),
      failure: state.agent_failure.as_deref(),
      width,
      time,
      none_kept,
      empty_width,
      latest,
      fade: scroll_fade::fade_height(f32::from(self.lazy.borrow().scroll.view().size.height)),
    };
    Some(agent_sidebar::agent_sidebar(input, &pane.log))
  }
}

impl Render for SagaWindow {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    if let Some(launching) = self.launching.as_mut() {
      if let Some(line) = launching.frame() {
        println!("{}", line);
      }
      if launching.waiting() {
        window.refresh();
      }
    }
    if let Some(shown) = self.tabs.tabs.get(self.tabs.shown) {
      self.notices = notices::acknowledged(&self.notices, shown);
    }
    let height = f32::from(self.list().view().size.height);
    if height != self.height {
      self.height = height;
      self.place = Some(false);
    }
    self.ring = focus::ring_kept(&focus::focus_order(&self.focus_pairs()), self.ring.as_ref()).filter(|_| self.ring_stands());
    cx.on_next_frame(window, |this, _, cx| this.read_pill(cx));
    let place = self.place.take();
    if std::mem::take(&mut self.gliding_held) {
      cx.on_next_frame(window, |this, window, cx| this.glide_to_held(window, cx));
    } else if let Some(smooth) = place {
      cx.on_next_frame(window, move |this, window, cx| this.place_list(smooth, window, cx));
    }
    let mut shown = div()
      .size_full()
      .flex()
      .flex_row()
      .bg(rgb(BACKGROUND))
      .font_family(style::SANS_FAMILY)
      .font_features(style::tabular_figures())
      .text_color(rgb(TEXT))
      .text_size(px(14.))
      .line_height(px(14. * LINE_RATIO));
    let mut left = div().flex_1().min_w_0().h_full().flex().flex_col();
    if tabs::bar_shown(self.tabs.tabs.len()) {
      left = left.child(self.tab_bar(cx));
    }
    shown = shown
      .track_focus(&self.focus)
      .on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
          if this.ring.take().is_some() {
            cx.notify();
          }
        }),
      )
      .on_action(cx.listener(|this, _: &ToggleSwitcher, _, cx| this.toggle_switcher(cx)))
      .on_action(cx.listener(|this, _: &SwitcherUp, window, cx| this.arrow(true, true, window, cx)))
      .on_action(cx.listener(|this, _: &SwitcherDown, window, cx| this.arrow(false, true, window, cx)))
      .on_action(cx.listener(|this, _: &StepUp, window, cx| this.arrow(true, false, window, cx)))
      .on_action(cx.listener(|this, _: &StepDown, window, cx| this.arrow(false, false, window, cx)))
      .on_action(cx.listener(|this, _: &SwitcherPick, _, cx| this.confirm(cx)))
      .on_action(cx.listener(|this, _: &SignOffFocus, window, cx| this.move_sign_off_focus(false, window, cx)))
      .on_action(cx.listener(|this, _: &SignOffFocusBack, window, cx| this.move_sign_off_focus(true, window, cx)))
      .on_action(cx.listener(|this, _: &CloseShortcuts, _, cx| this.close_dialogs(cx)));
    if self.switcher.is_none() && self.signing.is_none() {
      shown = shown
        .on_action(cx.listener(|this, _: &PreviousTab, _, cx| this.show_tabs(tabs::stepped(&this.tabs, -1), cx)))
        .on_action(cx.listener(|this, _: &NextTab, _, cx| this.show_tabs(tabs::stepped(&this.tabs, 1), cx)))
        .on_action(cx.listener(|this, _: &MoveTabLeft, _, cx| this.move_tabs(tabs::moved(&this.tabs, -1), cx)))
        .on_action(cx.listener(|this, _: &MoveTabRight, _, cx| this.move_tabs(tabs::moved(&this.tabs, 1), cx)))
        .on_action(cx.listener(|this, _: &FirstTab, _, cx| this.show_tabs(tabs::ended(&this.tabs, false), cx)))
        .on_action(cx.listener(|this, _: &LastTab, _, cx| this.show_tabs(tabs::ended(&this.tabs, true), cx)))
        .on_action(cx.listener(|this, _: &CloseTab, _, cx| this.close_tab(this.tabs.shown, cx)))
        .on_action(cx.listener(|this, _: &PageDown, window, _| this.page(1., window)))
        .on_action(cx.listener(|this, _: &PageUp, window, _| this.page(-1., window)))
        .on_action(cx.listener(|this, _: &ShowShortcuts, _, cx| this.show_shortcuts(true, cx)))
        .on_action(cx.listener(|this, _: &OpenSignOff, _, cx| this.open_sign_off(cx)))
        .on_action(cx.listener(|this, _: &GoToActive, _, cx| this.go_to_active(cx)))
        .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
        .on_action(cx.listener(|this, _: &ToggleIssues, _, cx| this.toggle_issues(cx)))
        .on_action(cx.listener(|this, _: &JumpToLatest, window, _| this.glide_to_latest(window)));
    }
    let mut strip = self.other_requests(cx);
    self.toasts.expire(std::time::Instant::now());
    let mut toasts = (!self.toasts.showing.is_empty()).then(|| self.toast_stack(TOAST_TOP, cx));
    let shown_body = self.body(&mut strip, &mut toasts, cx);
    let shown_body = saga_view::plain_view(shown_body, strip.take(), toasts.take());
    let fade = self.toasts.next_fade();
    if let Some(at) = fade.filter(|at| self.toast_wake != Some(*at)) {
      cx.spawn(async move |this, cx| {
        cx.background_executor().timer(at.saturating_duration_since(std::time::Instant::now())).await;
        let _ = this.update(cx, |_, cx| cx.notify());
      })
      .detach();
    }
    self.toast_wake = fade;
    left = left.child(shown_body).child(self.status_bar(cx));
    shown = shown.relative().children(self.issues_sidebar(f32::from(window.viewport_size().width))).child(left).children(self.agent_sidebar(window, cx));
    let open = self.showing_shortcuts || self.switcher.is_some() || self.signing.is_some();
    self.dialog_shown = self.dialog_shown.filter(|_| open).or_else(|| open.then(std::time::Instant::now));
    let opacity = self.dialog_shown.map_or(1., |at| animation::dialog_opacity(animation::dialog_fade_share(at.elapsed())));
    if self.showing_shortcuts {
      shown = shown.child(shortcuts::shortcuts_dialog(keybindings::shortcuts(), legend(), opacity));
    }
    if let Some(selected) = self.switcher {
      let rows = tabs::switcher_rows(&self.listing)
        .into_iter()
        .map(|tab| SwitcherRow {
          folder: tabs::tab_name(&tab.project),
          name: tab.saga,
        })
        .collect();
      shown = shown.child(switcher::switcher_dialog(rows, selected, opacity));
    }
    if let Some((target, focus, _)) = self.signing.clone()
      && let Some((mut title, mut lines, labels, rejectable)) = self.dialog_view(&target)
    {
      let mut note = None;
      let mut facts = Vec::new();
      let mut listed = Vec::new();
      if self.fold_of(&target).len() > 1 {
        listed = lines.split_off(1);
      }
      if let Some(chapter) = self.chapter_facts.clone() {
        title = format!("SIGN OFF ON CHAPTER {}", chapter.number);
        lines = vec![chapter.label];
        note = Some(chapter.step);
        facts = fact_rows(chapter.changed, chapter.reviews, chapter.screenshot, chapter.design, chapter.on_accept);
      }
      let window = cx.entity();
      let on_press: Pressed = Rc::new(move |accept, _, cx| window.update(cx, |this, cx| this.click_dialog(accept, cx)));
      let buttons = SignOffButtons {
        rejectable,
        busy: false,
        on_press,
        title: None,
        labels,
        row: None,
        accent: BLUE,
        ringed: None,
      };
      let dialog = SignOffDialog {
        title,
        lines,
        listed,
        note,
        facts,
        screens: self.dialog_screens(&target),
        focus: match focus {
          Focus::Accept => Some(true),
          Focus::Reject => Some(false),
        },
        buttons,
        hint: sign_off::dialog_hint(labels, focus),
      };
      shown = shown.child(components::sign_off::sign_off_dialog(dialog, opacity));
    }
    shown
  }
}

fn project_facts(project: &Path) -> (Option<String>, Option<PathBuf>, Option<PathBuf>) {
  let since = git(project, &["log", "-1", "--format=%ct"]).trim().parse::<u64>().unwrap_or(0) * 1000;
  let untracked: Vec<usize> = git(project, &["ls-files", "--others", "--exclude-standard", "-z"])
    .split('\0')
    .filter(|name| !name.is_empty())
    .map(|name| fs::read(project.join(name)).map_or(0, |bytes| line_count(&bytes)))
    .collect();
  let newest_in = |folder: &str| {
    let folder = project.join(".saga").join(folder);
    sign_off_facts::newest(&written_files(&folder), since).map(|name| folder.join(name))
  };
  let changed = sign_off_facts::changed(sign_off_facts::shortstat(&git(project, &["diff", "--shortstat", "HEAD"])), &untracked);
  (changed, newest_in("screens"), newest_in("design"))
}

fn line_count(bytes: &[u8]) -> usize {
  let breaks = bytes.iter().filter(|byte| **byte == b'\n').count();
  breaks + usize::from(bytes.last().is_some_and(|byte| *byte != b'\n'))
}

fn git(project: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(project).args(arguments).output();
  output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
}

const VIEWABLE: [(&str, &[u8]); 3] = [("png", b"\x89PNG\r\n\x1a\n"), ("jpg", b"\xff\xd8\xff"), ("jpeg", b"\xff\xd8\xff")];

const SNAPSHOT_LIMIT: u64 = 64 * 1024 * 1024;

fn image_snapshot(path: &Path) -> Option<PathBuf> {
  use std::io::{Read, Write};
  use std::os::unix::fs::OpenOptionsExt;
  let kind = path.extension()?.to_string_lossy().to_lowercase();
  let (_, magic) = VIEWABLE.iter().find(|(name, _)| *name == kind)?;
  let mut source = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).ok()?;
  if !source.metadata().ok()?.file_type().is_file() {
    return None;
  }
  let mut bytes = Vec::new();
  Read::by_ref(&mut source).take(SNAPSHOT_LIMIT + 1).read_to_end(&mut bytes).ok()?;
  if !bytes.starts_with(magic) || bytes.len() as u64 > SNAPSHOT_LIMIT {
    return None;
  }
  let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
  let snapshot = env::temp_dir().join(format!("saga-open-{}-{}.{}", std::process::id(), stamp, kind));
  let mut copy = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&snapshot).ok()?;
  copy.write_all(&bytes).ok()?;
  Some(snapshot)
}

fn written_files(folder: &Path) -> Vec<(String, u64)> {
  let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
  let viewable = |path: &Path| path.extension().is_some_and(|kind| VIEWABLE.iter().any(|(name, _)| *name == kind.to_string_lossy().to_lowercase()));
  let written = |entry: fs::DirEntry| {
    if !viewable(&entry.path()) {
      return None;
    }
    let metadata = entry.metadata().ok().filter(|metadata| metadata.is_file() && metadata.len() <= SNAPSHOT_LIMIT)?;
    let modified = metadata.modified().ok()?;
    let at = modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    Some((entry.file_name().to_string_lossy().into_owned(), u64::try_from(at).ok()?))
  };
  entries.filter_map(Result::ok).filter_map(written).collect()
}

fn opener(path: PathBuf) -> Open {
  Rc::new(move |_, _| {
    let path = path.clone();
    std::thread::spawn(move || {
      if let Some(snapshot) = image_snapshot(&path) {
        let _ = Command::new("xdg-open").arg(snapshot).spawn();
      }
    });
  })
}

fn file_fact(key: &'static str, path: Option<PathBuf>) -> Option<Fact> {
  let path = path?;
  let value = path.file_name()?.to_string_lossy().into_owned();
  Some(Fact {
    key,
    value,
    color: BLUE,
    open: Some(opener(path)),
  })
}

fn fact_rows(changed: Option<String>, reviews: Option<String>, screenshot: Option<PathBuf>, design: Option<PathBuf>, on_accept: String) -> Vec<Fact> {
  let plain = |key, value, color| Fact { key, value, color, open: None };
  let mut rows: Vec<Fact> = changed.map(|value| plain("Changed", value, TEXT)).into_iter().collect();
  rows.extend(reviews.map(|value| plain("Reviews", value, GREEN)));
  rows.extend(file_fact("Screenshot", screenshot));
  rows.extend(file_fact("Design", design));
  rows.push(plain("On accept", on_accept, TEXT));
  rows
}

fn strip_target(row: &StripRow) -> DialogTarget {
  DialogTarget::Request {
    project: row.project.clone(),
    tool: row.filed.tool.clone(),
    id: row.filed.id.clone(),
  }
}

fn centered_line(chapters: &[ChapterLine], buttons: &[(usize, Option<String>)]) -> usize {
  let Some(index) = centered_index(chapters) else { return 0 };
  row_of(&list_rows::list_rows(chapters, buttons), index)
}

fn centered_index(chapters: &[ChapterLine]) -> Option<usize> {
  let active = chapters.iter().position(|chapter| chapter.label == Label::Active);
  let held = chapters.iter().position(|chapter| chapter.label == Label::Held);
  let unreached = chapters.iter().position(|chapter| chapter.label == Label::Locked);
  held.or(active).or(unreached).or(chapters.len().checked_sub(1))
}

fn row_of(rows: &[ListRow], index: usize) -> usize {
  let mut steps = rows.iter().enumerate().filter(|(_, row)| matches!(row, ListRow::Step(_)));
  steps.nth(index).map_or(0, |(item, _)| item)
}

fn placement(before: Option<&View>, after: &View) -> Option<bool> {
  let Some(before) = before else { return Some(false) };
  if parse::restarted(before, after) {
    return Some(false);
  }
  let View::Saga { status, complete, .. } = after else { return None };
  let View::Saga { status: was, complete: was_complete, .. } = before else { return Some(false) };
  if parse::active_number(status, *complete) != parse::active_number(was, *was_complete) {
    return Some(true);
  }
  if status.chapters.len() != was.chapters.len() || centered_line(&status.chapters, &[]) != centered_line(&was.chapters, &[]) {
    return Some(true);
  }
  None
}

async fn next_batch(batches: &std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<watch::Batch>>>, cx: &mut gpui::AsyncApp) -> Option<watch::Batch> {
  let receiver = batches.clone();
  let batch = cx.background_executor().spawn(async move { receiver.lock().ok().and_then(|found| watch::next_batches(&found)) }).await;
  if batch.is_none() {
    cx.background_executor().timer(Duration::from_secs(1)).await;
  }
  batch
}

impl SagaWindow {
  fn failed(&mut self, label: &str, tool: &str, project: &Path, error: &str) {
    let (_, noticed) = notices::notice(&self.notices, &notices::Event::Failed { label, tool, project, error });
    for toast in noticed.toasts {
      self.toasts.push(toast, std::time::Instant::now());
    }
  }

  fn polled(&mut self, (results, heard): (Vec<Polled>, Vec<HeardPoll>), open: Vec<PathBuf>, started: u64, cx: &mut Context<Self>) {
    let mut found = tabs::unwatched(&self.tabs, &open);
    self.watching = open;
    let notice_polls = notices::notice_polls(&results);
    let mut views = Vec::new();
    let mut listing = Vec::new();
    let mut empty = View::NoSaga;
    for (project, result) in results {
      match result {
        Ok(sagas) => {
          let mut names = Vec::new();
          for (saga, saga_view, waiting) in sagas {
            let tab = SagaTab {
              project: project.clone(),
              saga: saga.name.clone(),
            };
            listing.push((tab.clone(), saga.lifecycle));
            views.push((tab, saga_view, waiting));
            names.push(saga);
          }
          found.push((project, names));
        }
        Err(problem) => {
          views.extend(tabs::failed_views(&self.tabs, &project, &problem).into_iter().map(|(tab, view)| (tab, view, SignOffs::default())));
          empty = problem;
        }
      }
    }
    self.empty = empty;
    for (project, sagas) in &found {
      for saga in sagas {
        let tab = SagaTab {
          project: project.clone(),
          saga: saga.name.clone(),
        };
        self.runs.insert(tab, saga.run);
      }
    }
    if let Some(index) = self.switcher {
      self.switcher = Some(tabs::reselected(&tabs::switcher_rows(&self.listing), &tabs::switcher_rows(&listing), index));
    }
    self.listing = listing;
    let mut still = layout::still_closed(&self.layout.closed, &found);
    still.retain(|(tab, _)| Some(tab) != self.opening.as_ref());
    let reopened = still != self.layout.closed;
    self.layout.closed = still;
    self.tabs.closed = self.layout.closed.iter().map(|(tab, _)| tab.clone()).collect();
    let was_shown = self.tabs.tabs.get(self.tabs.shown).cloned();
    let pruned = layout::still_started(&self.layout.order, &found);
    let reopened = reopened || pruned != self.layout.order;
    self.layout.order = pruned;
    self.tabs = tabs::reconciled(&self.tabs, found);
    self.tabs.tabs = layout::ordered(&self.layout.order, self.tabs.tabs.clone());
    self.layout.order = layout::merged_order(&self.layout.order, &self.tabs.tabs);
    if let Some(index) = was_shown.as_ref().and_then(|was| self.tabs.tabs.iter().position(|tab| tab == was)) {
      self.tabs.shown = index;
    }
    if reopened {
      self.save_layout();
    }
    if let Some(index) = self.opening.as_ref().and_then(|opening| self.tabs.tabs.iter().position(|tab| tab == opening)) {
      self.tabs.shown = index;
      self.opening = None;
    }
    let shown = self.tabs.tabs.get(self.tabs.shown).cloned();
    if shown != was_shown {
      self.place = Some(false);
    }
    let event = notices::Event::Poll {
      polls: &notice_polls,
      heard: &heard,
      muted: &self.muted,
      shown: shown.as_ref(),
    };
    let (seen, noticed) = notices::notice(&self.notices, &event);
    self.notices = seen;
    let now = std::time::Instant::now();
    for toast in noticed.toasts {
      self.toasts.push(toast, now);
    }
    for tab in noticed.dinged {
      self.dings.insert(tab, now);
    }
    if let Some(tab) = &shown {
      for number in noticed.pulsed {
        self.pulses.insert((tab.clone(), number), now);
      }
    }
    self.pulses.retain(|_, at| at.elapsed() < animation::DING_FADE);
    if let Some(ding) = noticed.ding {
      let player = self.player.clone();
      std::thread::spawn(move || sound::played_through(&player, ding));
    }

    self.busy = sign_off::released(&self.busy, started);
    let mut cleared = Vec::new();
    for (tab, view, waiting) in views {
      let state = self.states.entry(tab.clone()).or_insert(Project {
        view: None,
        event: None,
        sign_off: None,
        rows: Vec::new(),
        failure: None,
        agent: None,
        agent_failure: None,
        sidebar_off: false,
        screens: Vec::new(),
      });
      state.sign_off = waiting.target;
      state.rows = waiting.rows;
      state.screens = waiting.screens;
      if let View::Saga { status, .. } = &view {
        let steps: Vec<usize> = status.chapters.iter().map(|chapter| chapter.number).collect();
        if sidebar::kept_selection(self.selected.get(&tab).copied(), &steps).is_none() && self.selected.remove(&tab).is_some() {
          cleared.push(tab.clone());
        }
      }
      let agent = waiting.agent.filter(|_| sidebar::read_applies(waiting.agent_step, self.selected.get(&tab).copied()));
      match agent {
        Some(Ok(read)) => {
          state.sidebar_off = sidebar::turned_off(&read.printed);
          state.agent = if state.sidebar_off { None } else { read.prepared };
          state.agent_failure = None;
        }
        Some(Err(problem)) => state.agent_failure = Some(problem),
        None => {}
      }
      if !self.busy.contains_key(&tab) {
        state.failure = None;
      }
      let moved = if Some(tab.clone()) == shown { placement(state.view.as_ref(), &view) } else { None };
      if let Some(smooth) = moved {
        self.place = Some(smooth);
      }
      if matches!(view, View::Saga { .. }) {
        let history = tab.project.join(".saga/history").join(format!("{}.log", tab.saga));
        let read = fs::read_to_string(history);
        state.event = layout::next_event(state.event.take(), read);
      }
      state.view = Some(view);
    }
    for tab in cleared {
      self.read_agent(tab, None, cx);
    }
    self.read_past(cx);
    self.open_new_sign_off(cx);
    cx.notify();
  }

  fn auto_pending(&self) -> HashSet<String> {
    let mut pending = HashSet::new();
    for (project, requests) in &self.others {
      let Some(always) = self.auto_accept.get(project) else { continue };
      for filed in requests {
        let approved = always.contains(&format!("{}:{}", filed.tool, filed.kind));
        let untried = !self.auto_tried.contains(&filed.id) || self.others_pressing.as_ref() == Some(&filed.id);
        if approved && untried {
          pending.insert(filed.id.clone());
        }
      }
    }
    pending
  }

  fn waiting_now(&self) -> Vec<Waited> {
    let pending = self.auto_pending();
    let pressed_by_window = |sign_off: &SignOff| socket::pressed(&sign_off.accept).is_some_and(|(id, _)| pending.contains(id));
    let mut now = Vec::new();
    let mut asked = std::collections::HashSet::new();
    for tab in &self.tabs.tabs {
      let Some(state) = self.states.get(tab) else { continue };
      let run = self.runs.get(tab).copied().unwrap_or_default();
      if let Some(sign_off) = state
        .sign_off
        .as_ref()
        .filter(|sign_off| sign_off::header_own(&sign_off.waiting) && !pressed_by_window(sign_off) && sign_off::first_ask(&mut asked, &sign_off.accept))
      {
        now.push(sign_off::header_waited(tab, run, sign_off));
      }
      let mut waited = |target: DialogTarget, sign_off: &SignOff| {
        now.push(Waited {
          tab: Some(tab.clone()),
          run,
          target,
          waiting: Some(sign_off.waiting.clone()),
          request: String::new(),
        })
      };
      for (number, sign_off) in state.rows.iter().filter(|(_, sign_off)| !pressed_by_window(sign_off)) {
        waited(DialogTarget::Row(*number), sign_off);
      }
    }
    for (project, filed) in &self.others {
      for request in filed.iter().filter(|request| !pending.contains(&request.id)) {
        let target = DialogTarget::Request {
          project: project.clone(),
          tool: request.tool.clone(),
          id: request.id.clone(),
        };
        let identity = format!("{}\t{}\t{}\t{}", project.display(), request.tool, request.kind, request.title);
        now.push(Waited {
          tab: None,
          run: 0,
          target,
          waiting: None,
          request: identity,
        });
      }
    }
    now
  }

  fn open_new_sign_off(&mut self, cx: &mut Context<Self>) {
    if self.first_read.holds_sign_offs() {
      return;
    }
    let (mut seen, opened) = sign_off::newly_waiting(self.waited.as_ref(), &self.waiting_now());
    if let Some(opened) = opened
      && self.signing.is_none()
    {
      if let Some(index) = opened.tab.as_ref().and_then(|tab| self.tabs.tabs.iter().position(|shown| shown == tab)) {
        self.tabs.shown = index;
      }
      self.open_dialog(opened.target.clone(), cx);
      if self.signing.is_some() {
        seen.insert(opened);
      }
    }
    self.waited = Some(seen);
  }
}

fn opened_tab(sagas: &[PathBuf], projects: &[PathBuf], launching: &tabs::Launching) -> Result<SagaTab, String> {
  let list = |project: &PathBuf| (project.clone(), parse::output(parse::run(sagas, project, &[String::from("list")])).map(|(_, text)| tabs::listed(&text)).unwrap_or_default());
  let tab = tabs::launched_tab(&projects.iter().map(list).collect::<Vec<_>>(), &launching.saga)?;
  let Some(row) = launching.show else { return Ok(tab) };
  let asked = [String::from("status"), String::from("--saga"), tab.saga.clone()];
  let status = parse::output(parse::run(sagas, &tab.project, &asked)).map(|(_, text)| text).unwrap_or_default();
  tabs::held_row(&status, row).map_err(|refused| format!("{} {}", tab.saga, refused))?;
  Ok(tab)
}

fn main() {
  let args: Vec<String> = env::args().skip(1).collect();
  let launch = match tabs::launch(&args) {
    Ok(launch) => launch,
    Err(refused) => {
      eprintln!("{}", refused);
      exit(2);
    }
  };
  let all = launch.all;
  let launching = launch.tab.map(|saga| tabs::Launching::new(saga, launch.show));
  let projects: Vec<PathBuf> = launch.projects.iter().map(|project| fs::canonicalize(project).unwrap_or_else(|_| project.clone())).collect();
  let sagas = match env::current_exe() {
    Ok(executable) => parse::candidates(&executable),
    Err(_) => vec![PathBuf::from("saga")],
  };
  let opening = match launching.as_ref().map(|launching| opened_tab(&sagas, &projects, launching)).transpose() {
    Ok(opening) => opening,
    Err(refused) => {
      eprintln!("{}", refused);
      exit(2);
    }
  };
  let socket = socket::socket_path(env::var_os("XDG_RUNTIME_DIR").as_deref(), launch.all, &projects).filter(|_| opening.is_none());
  let listener = match &socket {
    Some(path) if socket::send(path, &projects) => exit(0),
    Some(path) => match socket::listen(path) {
      Ok(listener) => Some(listener),
      Err(error) if error.kind() == ErrorKind::AddrInUse && socket::send(path, &projects) => exit(0),
      Err(error) => {
        eprintln!("cannot share a window through {}: {}", path.display(), error);
        exit(2);
      }
    },
    None => None,
  };
  let (requests, received) = mpsc::channel();
  if let Some(listener) = listener {
    std::thread::spawn(move || socket::receive(listener, requests));
  }
  let (player, warning) = sound::configured_player(env::var_os("XDG_CONFIG_HOME").as_deref(), env::var_os("HOME").as_deref());
  if let Some(line) = warning {
    eprintln!("{}", line);
  }
  let (smoothing, warning) = smoothing::configured_smoothing(env::var_os("XDG_CONFIG_HOME").as_deref(), env::var_os("HOME").as_deref());
  if let Some(line) = warning {
    eprintln!("{}", line);
  }
  let layout_file = layout::layout_path(env::var_os("XDG_CONFIG_HOME").as_deref(), env::var_os("HOME").as_deref());
  let (layout_file, layout) = match layout_file {
    Some(path) => match layout::loaded_layout(fs::read_to_string(&path)) {
      Some(layout) => (Some(path), layout),
      None => {
        eprintln!("cannot read {}; tab order and closed tabs are not saved this run", path.display());
        (None, Layout::default())
      }
    },
    None => (None, Layout::default()),
  };
  let executable = env::current_exe().unwrap_or_default();
  let started_build = sign_off::standing_at(&executable).map(|standing| standing.inode);

  let application = gpui_platform::application().with_assets(Assets);
  application.run(move |cx: &mut App| {
    cx.set_text_rendering_mode(smoothing);
    let inter = vec![Cow::Borrowed(INTER_REGULAR), Cow::Borrowed(INTER_SEMIBOLD)];
    if let Err(error) = cx.text_system().add_fonts(inter) {
      eprintln!("cannot load Inter: {}", error);
    }
    if let Err(error) = cx.text_system().add_fonts(vec![Cow::Borrowed(JETBRAINS_MONO_REGULAR)]) {
      eprintln!("cannot load JetBrains Mono: {}", error);
    }
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    cx.bind_keys(keybindings::bindings());
    let options = WindowOptions {
      window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(720.), px(760.)), cx))),
      ..WindowOptions::default()
    };
    let opened = cx.open_window(options, |window, cx| {
      cx.new(|cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let polled_sagas = sagas.clone();
        let (watch_sets, set_receiver) = std::sync::mpsc::channel::<(PathBuf, Vec<Wanted>)>();
        for folder in watch::window_folders() {
          let _ = watch_sets.send((folder.clone(), vec![Wanted { folder, name: None }]));
        }
        let batches = watch::start_watcher(set_receiver);
        cx.spawn(async move |this, cx| {
          let mut cache: HashMap<PathBuf, (Polled, HeardPoll)> = HashMap::new();
          let mut inputs: Inputs = HashMap::new();
          let mut changed: HashSet<PathBuf> = HashSet::new();
          let mut woken = true;
          let mut issues_read: HashMap<PathBuf, u64> = HashMap::new();
          let mut discovering: HashSet<PathBuf> = HashSet::new();
          let mut first = true;
          loop {
            let (asked, senders): (Vec<Vec<PathBuf>>, Vec<UnixStream>) = received.try_iter().unzip();
            let added = |window: &mut SagaWindow, _: &mut Context<SagaWindow>| {
              window.projects = socket::with_requested(&window.projects, asked.into_iter().flatten().collect());
              window.polls_started += 1;
              (window.projects.clone(), window.polls_started, window.selected.clone())
            };
            let Ok((given, started, selected)) = this.update(cx, added) else { break };
            socket::answer(senders);
            let registry = projects::registry_under(env::var_os("XDG_STATE_HOME").as_deref(), env::var_os("HOME").as_deref());
            let registered = registry.filter(|_| all).and_then(|path| fs::read(path).ok()).map(|bytes| projects::listed_projects(&bytes)).unwrap_or_default();
            if let Some(home) = socket::state_home() {
              for project in &registered {
                if discovering.insert(project.clone()) {
                  let _ = watch_sets.send((project.clone(), watch::project_watches(&home, project, &[])));
                }
              }
            }
            let open = socket::watched(&given, registered);
            cache.retain(|project, _| open.contains(project));
            issues_read.retain(|project, _| open.contains(project));
            let reading: Vec<PathBuf> = open.iter().filter(|project| changed.contains(*project) || !cache.contains_key(*project)).cloned().collect();
            changed.clear();
            if reading.is_empty() && !woken {
              let batch = next_batch(&batches, cx).await;
              woken = batch.as_ref().is_none_or(|found| !found.projects.is_empty());
              if let Some(found) = &batch {
                let logs = found.agent_logs.clone();
                let _ = this.update(cx, |window, cx| window.reread_agent_logs(&logs, cx));
              }
              changed.extend(batch.map_or_else(|| open.clone(), |found| found.projects));
              continue;
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default();
            let backlog_reads = tabs::issue_reads(&reading, &mut issues_read, now);
            let sagas = polled_sagas.clone();
            if first {
              let total = reading.len();
              let _ = this.update(cx, |window, cx| {
                window.first_read = tabs::FirstRead { read: 0, total, settled: false };
                cx.notify();
              });
            }
            let (sent, landing) = std::sync::mpsc::channel();
            let (progress_sent, progress) = std::sync::mpsc::channel();
            if first {
              let progress = std::sync::Arc::new(std::sync::Mutex::new(progress));
              let this = this.clone();
              cx.spawn(async move |cx| {
                loop {
                  let receiver = progress.clone();
                  let next = cx.background_executor().spawn(async move { receiver.lock().ok().and_then(|found| found.recv().ok()) }).await;
                  let Some(landed) = next else { break };
                  let advanced = |window: &mut SagaWindow, cx: &mut Context<SagaWindow>| {
                    window.first_read = window.first_read.progressed(landed);
                    cx.notify();
                  };
                  if this.update(cx, advanced).is_err() {
                    break;
                  }
                }
              })
              .detach();
            }
            let (each_sagas, each_reading, known) = (sagas.clone(), reading.clone(), inputs.clone());
            cx.background_executor()
              .spawn(async move {
                let progress_sent = std::sync::Mutex::new(progress_sent);
                let report = |landed: tabs::ReadLanded| drop(progress_sent.lock().map(|sent| sent.send(landed)));
                let read = |project: &Path| tabs::poll_with_inputs(&each_sagas, &[project.to_path_buf()], known.clone(), &selected, &report);
                tabs::read_each(&each_reading, read, |_, polled| drop(sent.send(polled)));
              })
              .detach();
            let landing = std::sync::Arc::new(std::sync::Mutex::new(landing));
            let mut fresh = Vec::new();
            loop {
              let receiver = landing.clone();
              let next = cx.background_executor().spawn(async move { receiver.lock().ok().and_then(|found| found.recv().ok()) }).await;
              let Some((polled, found)) = next else { break };
              for ((project, _), _) in &polled {
                inputs.retain(|(owner, _), _| owner != project);
                inputs.extend(found.iter().filter(|((owner, _), _)| owner == project).map(|(key, paths)| (key.clone(), paths.clone())));
              }
              for (project_poll, heard) in polled.clone() {
                cache.insert(project_poll.0.clone(), (project_poll, heard));
              }
              let results = tabs::replayed(&mut cache, &open);
              let open = open.clone();
              let landed = move |window: &mut SagaWindow, cx: &mut Context<SagaWindow>| {
                window.polled(results, open, started, cx);
              };
              if this.update(cx, landed).is_err() {
                return;
              }
              fresh.extend(polled);
            }
            first = false;
            let (read_issues, read_features, read_auto) = cx
              .background_executor()
              .spawn(async move {
                let read_issues: Vec<(PathBuf, parse::Run)> = backlog_reads.iter().map(|project| (project.clone(), parse::run(&sagas, project, &[String::from("issues")]))).collect();
                let features = [String::from("status"), String::from("--features")];
                let read_features: Vec<(PathBuf, parse::Run)> = reading.iter().map(|project| (project.clone(), parse::run(&sagas, project, &features))).collect();
                let auto = [String::from("status"), String::from("--auto-accept")];
                let read_auto: Vec<(PathBuf, parse::Run)> = reading.iter().map(|project| (project.clone(), parse::run(&sagas, project, &auto))).collect();
                (read_issues, read_features, read_auto)
              })
              .await;
            if let Some(home) = socket::state_home() {
              for ((project, _), _) in &fresh {
                let listed: Vec<PathBuf> = inputs.iter().filter(|((owner, _), _)| owner == project).flat_map(|(_, paths)| paths.clone()).collect();
                let _ = watch_sets.send((project.clone(), watch::project_watches(&home, project, &listed)));
              }
            }
            let results = tabs::replayed(&mut cache, &open);
            let everything = open.clone();
            let settled = |window: &mut SagaWindow, cx: &mut Context<SagaWindow>| {
              for (project, run) in read_issues {
                let backlog = issues::backlog_after(window.backlogs.get(&project), run);
                window.backlogs.insert(project, backlog);
              }
              window.backlogs.retain(|project, _| open.contains(project));
              for (project, run) in read_features {
                if notices::muted_after(window.muted.contains(&project), &run) {
                  window.muted.insert(project);
                } else {
                  window.muted.remove(&project);
                }
              }
              window.muted.retain(|project| open.contains(project));
              for (project, run) in read_auto {
                window.auto_accept.insert(project, socket::auto_accepted(&run));
              }
              window.auto_accept.retain(|project, _| open.contains(project));
              window.others = open.iter().map(|project| (project.clone(), socket::project_requests(project))).collect();
              window.auto_press(cx);
              window.others_failure = window.others_failure.take().filter(|_| window.others_pressing.is_some());
              window.first_read = window.first_read.settle();
              window.polled(results, open, started, cx);
              window.close_stale_dialog(cx);
              let (late, senders): (Vec<Vec<PathBuf>>, Vec<UnixStream>) = received.try_iter().unzip();
              window.projects = socket::with_requested(&window.projects, late.into_iter().flatten().collect());
              socket::answer(senders);
              window.check_build();
            };
            if this.update(cx, settled).is_err() {
              break;
            }
            let batch = next_batch(&batches, cx).await;
            woken = batch.as_ref().is_none_or(|found| !found.projects.is_empty());
            if let Some(found) = &batch {
              let logs = found.agent_logs.clone();
              let _ = this.update(cx, |window, cx| window.reread_agent_logs(&logs, cx));
            }
            changed.extend(batch.map_or(everything, |found| found.projects));
          }
        })
        .detach();
        cx.spawn(async move |this, cx| {
          loop {
            cx.background_executor().timer(ANIMATION_STEP).await;
            let stepped = |window: &mut SagaWindow, cx: &mut Context<SagaWindow>| {
              if window.animates() {
                animation::tick(std::time::Instant::now());
                cx.notify();
              }
            };
            if this.update(cx, stepped).is_err() {
              break;
            }
          }
        })
        .detach();
        SagaWindow {
          launching,
          opening,
          projects,
          watching: Vec::new(),
          layout_file: layout_file.clone(),
          layout: layout.clone(),
          player: player.clone(),
          runs: HashMap::new(),
          tabs: SagaTabs {
            tabs: Vec::new(),
            closed: Vec::new(),
            shown: 0,
          },
          states: HashMap::new(),
          empty: View::NoSaga,
          first_read: tabs::FirstRead { read: 0, total: 0, settled: false },
          lazy: std::cell::RefCell::new(LazyList::new(false)),
          agent_pane: std::cell::RefCell::new(AgentPane::new()),
          selected: HashMap::new(),
          past_runs: HashMap::new(),
          revealing: false,
          band: Scroll::new(rgb(LINE)),
          place: None,
          height: 0.,
          focus,
          showing_shortcuts: false,
          dialog_shown: None,
          listing: Vec::new(),
          switcher: None,
          signing: None,
          signing_request: None,
          chapter_facts: None,
          openings: 0,
          ring: None,
          ring_bound: None,
          pill: None,
          placing_item: None,
          gliding_held: false,
          busy: Busy::new(),
          polls_started: 0,
          notices: Notices::default(),
          dings: HashMap::new(),
          pulses: HashMap::new(),
          sagas: sagas.clone(),
          executable: executable.clone(),
          started_build,
          failed_build: None,
          others: HashMap::new(),
          others_pressing: None,
          others_batch: None,
          signing_shown: Vec::new(),
          waited: None,
          sidebar_open: true,
          raw: false,
          raw_scroll: gpui::ScrollHandle::new(),
          issues_open: true,
          backlogs: HashMap::new(),
          muted: HashSet::new(),
          auto_accept: HashMap::new(),
          auto_tried: HashSet::new(),
          others_failure: None,
          toasts: Toasts::default(),
          toast_wake: None,
        }
      })
    });
    if let Err(error) = opened {
      eprintln!("cannot open a window: {}", error);
      exit(2);
    }
  });
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::components::message::printed_lines;

  #[test]
  fn a_refusal_keeps_every_printed_line_with_its_leading_spaces() {
    let reason = "saga: bad saga: TOML parse error\n    |\n342 | [[chapter]]\n    | ^\n";

    assert_eq!(printed_lines(reason), vec!["saga: bad saga: TOML parse error", "    |", "342 | [[chapter]]", "    | ^"]);
  }

  #[test]
  fn a_held_step_waiting_on_the_user_is_centered_over_an_active_step_beside_it() {
    let status = parse::parse_status("Crush\n  passed  22. Write the contract\n  held    23. Show the user the design\n  active  60. Review the tests\n");

    assert_eq!(centered_index(&status.chapters), Some(1));
  }

  #[test]
  fn the_shortcuts_dialog_lists_ctrl_enter() {
    assert!(keybindings::shortcuts().iter().any(|shortcut| shortcut.keys == "Ctrl+Enter"));
  }
}

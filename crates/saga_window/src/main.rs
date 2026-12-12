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
  CloseShortcuts, CloseTab, FirstTab, GoToActive, JumpToLatest, LastTab, MoveTabLeft, MoveTabRight, NextTab, OpenSignOff, PageDown, PageUp, PreviousTab, ShowShortcuts, SignOffFocus, SignOffFocusBack, SwitcherDown, SwitcherPick, SwitcherUp,
  ToggleIssues, ToggleSidebar, ToggleSwitcher,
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
use gpui::{AnyElement, App, Bounds, Context, FocusHandle, Hsla, IntoElement, Render, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size};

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

const USAGE: &str = "usage: saga-window [--tab <saga> [--show <step|chapter:k|milestone:k>]] [<project>...]";

// A step not yet reached draws in the one muted color every dimmed text uses.
pub(crate) fn locked() -> Hsla {
  rgb(MUTED).into()
}

fn legend() -> Vec<(AnyElement, String)> {
  vec![
    (chapter_row::mark_glyph(Some(Mark::Check), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::Check))),
    (chapter_row::mark_glyph(Some(Mark::Review), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::Review))),
    (chapter_row::mark_glyph(Some(Mark::Build), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::Build))),
    (chapter_row::mark_glyph(Some(Mark::User), MARK_SIZE), String::from(chapter_row::mark_meaning(Mark::User))),
  ]
}

// The agent sidebar's log for the shown tab, kept across frames so its lines are parsed and laid out only once they change.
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
  // The tab `--tab` opens on and the row `--show` places, and that tab until the first poll shows it.
  launching: Option<tabs::Launching>,
  opening: Option<SagaTab>,
  // The projects given on the command line or sent over the socket, which the window watches for as long as it runs.
  projects: Vec<PathBuf>,
  // Every project the last poll watched, the given ones and each registered one holding a started saga.
  watching: Vec<PathBuf>,
  // Where the tab order and closed tabs are saved, none with no config folder, and what was saved there.
  layout_file: Option<PathBuf>,
  layout: Layout,
  // The sound player window.toml named as the window opened.
  player: Vec<String>,
  // Each listed saga's run, so a tab closed now is saved with the run it closed.
  runs: HashMap<SagaTab, u64>,
  tabs: SagaTabs,
  states: HashMap<SagaTab, Project>,
  // What to show with no tab: no saga started, or a project whose `saga list` failed.
  empty: View,
  // The first read since the window opened: the projects read so far and the projects it reads.
  first_read: tabs::FirstRead,
  lazy: std::cell::RefCell<LazyList>,
  agent_pane: std::cell::RefCell<AgentPane>,
  // The earlier step each tab's sidebar shows the kept runs of, in place of the run in progress.
  selected: HashMap<SagaTab, usize>,
  // Each tab's earlier steps' runs as read, for the run they were read in, empty while a read is under way or found none.
  past_runs: HashMap<SagaTab, (u64, HashMap<usize, Option<agent_sidebar::Prepared>>)>,
  // Whether placement has revealed its target and waits a frame for the list to measure it.
  revealing: bool,
  band: Scroll,
  place: Option<bool>,
  height: f32,
  focus: FocusHandle,
  showing_shortcuts: bool,
  // When the dialog showing now first showed, for its fade in.
  dialog_shown: Option<std::time::Instant>,
  // Each polled saga and where it stands, which the switcher lists from.
  listing: Vec<(SagaTab, Lifecycle)>,
  // The switcher's selected row while it is open.
  switcher: Option<usize>,
  // The sign-off dialog's target and focused button while it is open.
  signing: Option<(DialogTarget, Focus, Option<Opened>)>,
  // The request the open dialog showed as it opened, kept so a dismissal records it even once its files are gone.
  signing_request: Option<(PathBuf, socket::Filed)>,
  // The open dialog's chapter facts when it signs off a labeled chapter's held step, read once as it opened.
  chapter_facts: Option<ChapterFacts>,
  // Counts dialog openings, so a facts read started for an earlier opening fills no later one.
  openings: u64,
  // The button Tab ringed while no dialog is open, cleared by a click, and the saga, run and sign-off it was ringed on,
  // as the dialog binds them, none for a request.
  ring: Option<Ringed>,
  ring_bound: Option<Opened>,
  // Which way the pill points, as the last laid-out frame showed it, none while the centered row shows.
  pill: Option<Toward>,
  // The list item a placement centers in place of the active step, set by Tab and cleared once placed.
  placing_item: Option<usize>,
  // Set by a click on a waiting toast, so the next frame glides the list to the shown saga's first held step.
  gliding_held: bool,
  busy: Busy,
  polls_started: u64,
  // The saga executables to try, which the sign-off buttons run as the poll does.
  sagas: Vec<PathBuf>,
  notices: Notices,
  // When each saga's tab last dinged, while it was not shown.
  dings: HashMap<SagaTab, std::time::Instant>,
  // When each step of a tab was heard passing while the tab was shown, for its row's pulse.
  pulses: HashMap<(SagaTab, usize), std::time::Instant>,
  // The path the window started from and that file's inode, none when it could not be read, so it never restarts.
  executable: PathBuf,
  started_build: Option<u64>,
  // The inode of a build that failed to start, tried again only once another file stands at the path.
  failed_build: Option<u64>,
  // Each watched project's requests from tools other than saga, read each poll, and the first line a press of one
  // printed when it failed, kept until the next poll.
  others: HashMap<PathBuf, Vec<Filed>>,
  others_pressing: Option<String>,
  // The folded line a batch runs on, by its project, tool and kind, which outlive each request it answers, with its
  // answer, how many presses passed so far and how many it holds, so the line reads its progress.
  others_batch: Option<(socket::Line, bool, Arc<AtomicUsize>, usize)>,
  // The requests the open dialog listed when it opened, so a batch presses none filed after the user looked.
  signing_shown: Vec<String>,
  // The sign-offs the last read showed, none before the first read, so a new one opens its dialog once.
  waited: Option<HashSet<Waited>>,
  // Whether the user has the agent output sidebar shown, on at every start.
  sidebar_open: bool,
  // Whether raw mode swaps the list and band for the text the agent reads, off at every start, and that text's scroll.
  raw: bool,
  raw_scroll: gpui::ScrollHandle,
  // Whether the user has the issues sidebar shown, on at every start, and each watched project's backlog.
  issues_open: bool,
  backlogs: HashMap<PathBuf, issues::Backlog>,
  // Each project whose `saga status --features` read last said its sound is off.
  muted: HashSet<PathBuf>,
  // Each project's request kinds its last `saga status --auto-accept` read marked always.
  auto_accept: HashMap<PathBuf, HashSet<String>>,
  // The requests the window has pressed for the user, so a failed press is left to the user, never tried again.
  auto_tried: HashSet<String>,
  others_failure: Option<String>,
  toasts: Toasts,
  // The fade the window has a timer set for, so each render sets at most one.
  toast_wake: Option<std::time::Instant>,
}

// A sign-off dialog's title, lines, two labels and whether it can be refused.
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

  // Shows the saga a waiting toast names, opening its tab again if it was closed, closes the toast, and glides the list to
  // that saga's first held step once its rows are drawn.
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
    // The held step's glide is the only placement this click asks for, so an active-step placement never takes its place.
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
    // A sign-off that arrived behind the closed dialog opens now rather than at the next poll.
    self.open_new_sign_off(cx);
    cx.notify();
  }

  // The request a sign-off dialog shows, read as it opens.
  fn shown_request(&self, target: &DialogTarget) -> Option<(PathBuf, socket::Filed)> {
    if let DialogTarget::Request { .. } = target {
      return sign_off::requested(&self.others, target).map(|(project, filed)| (project.clone(), filed.clone()));
    }
    let (tab, sign_off) = self.dialog_sign_off(target)?;
    let run = self.runs.get(&tab).copied().unwrap_or_default();
    let (_, command) = sign_off::press(&self.busy, &tab, run, &sign_off, true)?;
    socket::pressed_request(&tab.project, &command).map(|filed| (tab.project, filed))
  }

  // Records the dialog's request as dismissed off the window's thread.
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

  // Opens the dialog for its target, focused on its affirmative button.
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

  // What a dialog target shows: its title, its lines, its two labels and whether it can be refused.
  fn dialog_view(&self, target: &DialogTarget) -> Option<DialogView> {
    match target {
      DialogTarget::Request { .. } => {
        let (_, filed) = sign_off::requested(&self.others, target)?;
        let fold = self.fold_of(target);
        if fold.len() > 1 {
          // The first line is the line's summary and the rest its requests, which the dialog lists muted under it.
          let mut lines = vec![format!("{} {}", fold.len(), filed.title)];
          lines.extend(fold.iter().map(|filed| filed.title.clone()));
          return Some((format!("{} REQUESTS FROM {}", fold.len(), filed.tool.to_uppercase()), lines, ("Reject all", "Accept all"), true));
        }
        let labels = match filed.kind.as_str() {
          "drop" => ("Keep", "Drop"),
          "restore" => ("Leave", "Restore"),
          _ => ("Reject", "Accept"),
        };
        // The strip shows a request on one line, so its dialog carries the detail beneath its title.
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

  // A held user step's chapter facts from the polled status, none outside a labeled chapter; the rows read from git and
  // `.saga` fill in off the main thread, so opening the dialog never waits on a process.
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

  // The screenshots a held row's dialog shows, none for any other target or a step with none.
  fn dialog_screens(&self, target: &DialogTarget) -> Option<AnyElement> {
    let DialogTarget::Row(number) = target else { return None };
    let state = self.shown_state()?;
    let (_, paths) = state.screens.iter().find(|(held, paths)| held == number && !paths.is_empty())?;
    Some(screens::screens_shown(paths))
  }

  // The shown saga's sign-off a header or row target names.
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

  // Every sign-off pair the window draws, top to bottom: the header's, then the requests strip's, then each held row's.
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
    // With no step held by the time the tab shows, the list takes the placement the toast's glide stood in for.
    let Some(index) = go_to::first_held(&status.chapters) else { return self.place_list(false, window, cx) };
    self.reveal_step(status.chapters[index].number, window, cx);
  }

  // Centers step `number`'s buttons, the item the ring sits in, through the placement the active step takes, unless
  // they already sit wholly below the top fade and above the view's foot.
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

  // The pill leading back to the row the list centers, while that row is out of a laid-out view; a saga waiting to
  // begin reads from the top and centers nothing, so it shows none.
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

  // Where the centered row lies, read once a frame is laid out, since a row's bounds are known only after its paint;
  // a change draws the window again.
  fn read_pill(&mut self, cx: &mut Context<Self>) {
    let Some(Project { view: Some(View::Saga { status, .. }), .. }) = self.shown_state() else { return };
    let lazy = self.lazy.borrow();
    let view = lazy.scroll.view();
    let height = f32::from(view.size.height);
    // A bottom-aligned list resting at its end reports no row's bounds, so a list taller than its view is anchored at the
    // same offset, one view height back from its end, and the pill reads its rows next frame.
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

  // Which button of `target`'s pair the ring is on, if either.
  fn ring_on(&self, target: &DialogTarget) -> Option<bool> {
    self.ring.as_ref().filter(|(ringed, _)| ringed == target).map(|(_, accept)| *accept)
  }

  // The saga, run and sign-off a header or row target stands for now, none for a request, whose id already names it.
  fn bound(&self, target: &DialogTarget) -> Option<Opened> {
    self.dialog_sign_off(target).map(|(tab, sign_off)| Opened {
      run: self.runs.get(&tab).copied().unwrap_or_default(),
      tab,
      sign_off,
    })
  }

  // Whether the ring still stands on the sign-off it was placed on, so a tab switch or a new decision at its place
  // takes it away rather than handing Enter a press the user never ringed.
  fn ring_stands(&self) -> bool {
    let Some((target, _)) = &self.ring else { return false };
    match (target, &self.ring_bound, self.dialog_sign_off(target)) {
      (DialogTarget::Request { .. }, _, _) => true,
      (_, Some(opened), Some((tab, sign_off))) => sign_off::still_bound(opened, &tab, self.runs.get(&tab).copied().unwrap_or_default(), &sign_off),
      _ => false,
    }
  }

  // Enter on the ringed button presses it, as its click does.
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

  // Enter runs the focused sign-off button while that dialog is open, and picks the switcher's row otherwise.
  fn confirm(&mut self, cx: &mut Context<Self>) {
    match self.signing.clone() {
      Some((_, focus, _)) => {
        self.press_dialog(focus == Focus::Accept, cx);
      }
      None if self.switcher.is_none() && self.ring.is_some() => self.press_ringed(cx),
      None => self.pick_switched(cx),
    }
  }

  // A dialog whose target is gone, or no longer the run it was opened on, closes on the read that shows it.
  fn close_stale_dialog(&mut self, cx: &mut Context<Self>) {
    let Some((target, _, opened)) = self.signing.clone() else { return };
    let stands = match (&target, self.dialog_sign_off(&target), opened) {
      (DialogTarget::Request { .. }, _, _) => self.dialog_view(&target).is_some(),
      (_, Some((tab, sign_off)), Some(opened)) => sign_off::still_bound(&opened, &tab, self.runs.get(&tab).copied().unwrap_or_default(), &sign_off),
      _ => false,
    };
    // A request answered elsewhere closes its dialog, recorded as dismissed so an agent waiting on the project wakes.
    if !stands {
      self.signing = None;
      self.record_dismissal(cx);
    }
  }

  // A click on one of the dialog's own buttons presses that button, whichever is focused.
  // A header or row button's click is the sign-off itself, so it runs at once, but only on the saga, run and sign-off
  // the button was drawn with, so a request replaced since then is never pressed by a button showing the old one.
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
    // A folded line's buttons open its dialog, which names every request the batch would answer before it runs.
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

  // The command runs off the window's thread, bound to the saga and run it was pressed on whatever is shown meanwhile.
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
    // A dialog whose saga, run or request changed since it opened closes without pressing the replacement.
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

  // The toasts over the saga's top right, under its header, each closed by its own button.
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

  // Saves the tabs in their order, keeping each saved tab not shown now in its place, and writes the file whole; a failed
  // save keeps the window as it is.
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

  // Replaces the window with a newer build standing at its executable's path, once no button command is pending.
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

  // Shows `step`'s kept runs in the shown tab's sidebar, or the run in progress for none, read at once off the window's
  // thread so the sidebar changes on the click rather than on the next file change.
  fn select_step(&mut self, step: Option<usize>, cx: &mut Context<Self>) {
    let Some(tab) = self.tabs.tabs.get(self.tabs.shown).cloned() else { return };
    match step {
      Some(step) => self.selected.insert(tab.clone(), step),
      None => self.selected.remove(&tab),
    };
    self.read_agent(tab, step, cx);
  }

  // Reads the run output again of each open tab whose saga's agent log changed, keeping its selected step.
  fn reread_agent_logs(&mut self, logs: &[(PathBuf, String)], cx: &mut Context<Self>) {
    for tab in self.tabs.tabs.clone() {
      if logs.iter().any(|(project, saga)| *project == tab.project && *saga == tab.saga) {
        let step = self.selected.get(&tab).copied();
        self.read_agent(tab, step, cx);
      }
    }
  }

  // Reads `tab`'s sidebar for `step`, or the run in progress for none, off the window's thread, keeping the result only
  // while the tab still selects the same step.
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

  // Reads each earlier step of every tab's active chapter not yet read, once, off the window's thread, so a tab switched to
  // already holds its past runs.
  fn read_past(&mut self, cx: &mut Context<Self>) {
    for tab in self.tabs.tabs.clone() {
      self.read_tab_past(tab, cx);
    }
  }

  fn read_tab_past(&mut self, tab: SagaTab, cx: &mut Context<Self>) {
    // A project with its sidebar off reads no agent output at all.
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

  // The shown tab's earlier steps' runs the sidebar draws above the run in progress, oldest first, none while a step is
  // selected.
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

  // Queues the glide a poll queues when the active step moves, so Ctrl+G and the pill run the automatic scroll's own path.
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
    // A ringed button's item, while one waits to be revealed, takes the active step's place for this placement.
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
      // A row still unmeasured after one reveal, as in a view with no height, is left where it is.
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
          // Rows above the shown one take their measured heights only once drawn, so it is placed again until it stays.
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

  // Whether a spinner turns, a tab, row or dialog fades or a bell rings, the only times the shared timer needs a frame.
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
      reading: tabs::reading_more(self.first_read.read, self.first_read.total),
    })
  }

  // The shown tab's project's backlog, none while it prints `issues off`.
  fn shown_backlog(&self) -> Option<&issues::Backlog> {
    let tab = self.tabs.tabs.get(self.tabs.shown)?;
    self.backlogs.get(&tab.project).filter(|backlog| backlog.issues.is_some())
  }

  fn toggle_issues(&mut self, cx: &mut Context<Self>) {
    self.issues_open = !self.issues_open;
    cx.notify();
  }

  fn issues_sidebar(&self) -> Option<AnyElement> {
    if !self.issues_open {
      return None;
    }
    // The pane stays open on a project with no backlog, so switching tabs never moves the list beside it.
    let backlog = self.shown_backlog();
    let project = &self.tabs.tabs.get(self.tabs.shown)?.project;
    let input = issues_sidebar::IssuesInput {
      issues: backlog.and_then(|backlog| backlog.issues.as_deref()).unwrap_or_default(),
      project,
      failure: backlog.and_then(|backlog| backlog.failure.as_deref()),
    };
    Some(issues_sidebar::issues_sidebar(input))
  }

  // Glides the run log to its newest line, from where it follows new lines again.
  fn glide_to_latest(&self, window: &mut Window) {
    let pane = self.agent_pane.borrow();
    pane.log.scroll.glide(pane.log.latest(), window);
  }

  // The one switch point for the agent output sidebar: the shown saga's project has it on.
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

  // A held step's own row carries its buttons, so `unheld_only` leaves it out, while the dialog takes any sign-off.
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
      // Begin takes the waiting color, as a held step's own Accept does.
      accent: if matches!(sign_off.waiting, Waiting::Begin | Waiting::Drop(_) | Waiting::DropChapter { .. }) { AMBER } else { BLUE },
    })
  }

  // Presses, for the user, each request the approved auto-accept map marks always, one at a time, as press_other does.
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
        // The map is read again just before the press, so one changed or refused since the poll presses nothing.
        let approved = socket::auto_accepted(&parse::run(&sagas, &project, &[String::from("status"), String::from("--auto-accept")]));
        if !approved.contains(&format!("{}:{}", filed.tool, filed.kind)) {
          return parse::Run::Exited {
            code: 0,
            stdout: String::new(),
            stderr: String::new(),
          };
        }
        let result = parse::run_with_input(&tool, &project, &command, None);
        // The stream names the answer `auto-accept`, so the record shows which presses no one made.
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

  // Runs the pressed tool's own `decide` from the project's root, as the request contract says, never saga's.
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

  // Every request of the strip line a target names, one for a line that folds nothing and none for a target off the strip.
  fn fold_of(&self, target: &DialogTarget) -> Vec<Filed> {
    let DialogTarget::Request { project, tool, id } = target else { return Vec::new() };
    let line = self.shown_strip().into_iter().find(|row| &row.project == project && &row.filed.tool == tool && &row.filed.id == id);
    line.map(|row| row.requests).unwrap_or_default()
  }

  // Answers every request of a folded line, one press after another off the window's thread, stopping at the first that
  // fails with its failed toast, and redraws while it runs so the line reads its progress.
  fn press_batch(&mut self, project: PathBuf, batch: Vec<Filed>, accept: bool, cx: &mut Context<Self>) {
    let label = if accept { "Accept all" } else { "Reject all" };
    let Some(first) = batch.first() else { return };
    let presses = socket::state_home().and_then(|home| socket::batch_presses(&home, &project, &batch, accept));
    // A key gone since the read presses nothing, so the user hears why rather than seeing the press do nothing.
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
      // A pass is counted off the window's thread, so the line redraws on the animation step until the batch ends.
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
      // Dropping the ticking task stops it.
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

  // The project the strip serves: the shown tab's, else the first watched.
  fn strip_project(&self) -> Option<PathBuf> {
    self.tabs.tabs.get(self.tabs.shown).map(|tab| tab.project.clone()).or_else(|| self.watching.first().cloned())
  }

  fn shown_strip(&self) -> Vec<StripRow> {
    let mut requests: Vec<(PathBuf, Vec<Filed>)> = self.others.iter().map(|(folder, filed)| (folder.clone(), filed.clone())).collect();
    // A map iterates in no fixed order, so the rows are sorted by project or they reshuffle on every poll.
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
          // A row number past any step's keeps each request's buttons apart from the list's own.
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

  // A saga view takes the requests strip under its header; any other view leaves it for the column above.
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
        if let Some(text) = tabs::reading_projects(self.first_read.read, self.first_read.total) {
          return message::loading(text);
        }
        return message::centered(SEARCH_PATH, MUTED, String::from("no saga is started"));
      }
      // Changed work that refuses every read shows its Accept under the refusal rather than in a band.
      View::Refused(reason) => {
        let Some(buttons) = buttons else { return message::refused(&reason) };
        return message::refused_with_buttons(&reason, &buttons, failure);
      }
      View::Saga { status, current, complete, held } => (status, current, complete, held),
    };
    // Changed work and a complete saga concern the whole saga, so their buttons sit on its header under a line naming it.
    let line = waiting.as_ref().and_then(sign_off::header_line);
    let lined = line.is_some();
    let signing = match (line, buttons.take_if(|_| reason.is_none() && lined)) {
      (Some(line), Some(taken)) => Some((line, components::sign_off::band_buttons(&taken))),
      _ => None,
    };
    let mut rows = self.row_buttons(cx);
    // A drop request sits inline on the active step's row, naming the saga it drops and why, never in the band.
    if let (Some(reason), Some(mut taken)) = (&reason, buttons.take_if(|_| reason.is_some())) {
      taken.title = Some(format!("drop {} asked: {}", status.name, reason));
      taken.row = Some(parse::active_number(&status, complete));
      rows.push((parse::active_number(&status, complete), taken));
    }
    // A chapter's drop sits inline on the chapter's first step, naming the chapter and why.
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
    // Each column is as wide as the widest text it holds, so the numbers and gates sit against the list's insets.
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
    // Begin sits beside the WAITING state itself, with no line above the bar.
    let beside = buttons.take_if(|_| begins && reason.is_none()).map(|taken| components::sign_off::band_buttons(&taken));
    let key = |text: &str| columns::measure(cx, text, 14., gpui::FontWeight::NORMAL);
    let band = band::band_view(band, &self.band, columns, &key);
    // Raw mode keeps the header and swaps the list and band for what the agent reads.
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

  // The shown saga's agent sidebar, following the newest line while it sat at the bottom; a saga showing a refusal or
  // waiting to begin shows none, nor does a window too narrow for one.
  fn agent_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
    if !self.sidebar_open || !self.sidebar_available() {
      return None;
    }
    // The run log shares what the issues sidebar leaves of the window, so the list keeps its share with both open.
    let issues_width = if self.issues_open { issues_sidebar::ISSUES_SIDEBAR_WIDTH } else { 0. };
    let (_, width) = agent_output::columns(f32::from(window.viewport_size().width) - issues_width);
    if width <= 0. {
      return None;
    }
    let tab = self.tabs.tabs.get(self.tabs.shown)?;
    let state = self.states.get(tab)?;
    // A tab with no run to show, waiting to begin or refused, keeps the pane open and empty, so switching tabs never
    // moves the list beside it.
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
    // New lines glide into view while the view followed the newest line, as the list glides to its active step.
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
    // However a tab came to be shown, showing it acknowledges its bell.
    if let Some(shown) = self.tabs.tabs.get(self.tabs.shown) {
      self.notices = notices::acknowledged(&self.notices, shown);
    }
    // A resized list places the active row again at once, as the view it was placed in is gone.
    let height = f32::from(self.list().view().size.height);
    if height != self.height {
      self.height = height;
      self.place = Some(false);
    }
    // A read that took the ringed button away takes the ring with it.
    self.ring = focus::ring_kept(&focus::focus_order(&self.focus_pairs()), self.ring.as_ref()).filter(|_| self.ring_stands());
    cx.on_next_frame(window, |this, _, cx| this.read_pill(cx));
    // A waiting toast's glide to its held step outranks any placement queued with it, a resize's included, so only one runs.
    let place = self.place.take();
    if std::mem::take(&mut self.gliding_held) {
      cx.on_next_frame(window, |this, window, cx| this.glide_to_held(window, cx));
    } else if let Some(smooth) = place {
      cx.on_next_frame(window, move |this, window, cx| this.place_list(smooth, window, cx));
    }
    // The window is two columns: the left holds the tab bar, the saga, the toasts and the status bar, and the agent
    // sidebar runs the whole height beside it.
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
      .on_action(cx.listener(|this, _: &SwitcherUp, _, cx| this.move_selection(-1, cx)))
      .on_action(cx.listener(|this, _: &SwitcherDown, _, cx| this.move_selection(1, cx)))
      .on_action(cx.listener(|this, _: &SwitcherPick, _, cx| this.confirm(cx)))
      .on_action(cx.listener(|this, _: &SignOffFocus, window, cx| this.move_sign_off_focus(false, window, cx)))
      .on_action(cx.listener(|this, _: &SignOffFocusBack, window, cx| this.move_sign_off_focus(true, window, cx)))
      .on_action(cx.listener(|this, _: &CloseShortcuts, _, cx| this.close_dialogs(cx)));
    // While the switcher or the sign-off dialog is open its own keys are the only ones that act.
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
    left = left.children(strip);
    let fade = self.toasts.next_fade();
    if let Some(at) = fade.filter(|at| self.toast_wake != Some(*at)) {
      cx.spawn(async move |this, cx| {
        cx.background_executor().timer(at.saturating_duration_since(std::time::Instant::now())).await;
        let _ = this.update(cx, |_, cx| cx.notify());
      })
      .detach();
    }
    self.toast_wake = fade;
    let mut body = div().relative().flex_1().min_h_0().flex().flex_col().child(shown_body);
    body = body.children(toasts);
    // The toasts sit in the left column's body, so they pin to its right edge, just left of the sidebar.
    left = left.child(body).child(self.status_bar(cx));
    shown = shown.relative().children(self.issues_sidebar()).child(left).children(self.agent_sidebar(window, cx));
    // A dialog fades in from when any dialog first shows, so one dialog replacing another does not flash clear.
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
        // The dialog's affirmative button is blue whatever the site's color, as the design draws every card.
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

// The project's uncommitted change and newest screenshot and design written since its last commit.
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

// Its lines as git counts them, a last line without a newline included.
fn line_count(bytes: &[u8]) -> usize {
  let breaks = bytes.iter().filter(|byte| **byte == b'\n').count();
  breaks + usize::from(bytes.last().is_some_and(|byte| *byte != b'\n'))
}

fn git(project: &Path, arguments: &[&str]) -> String {
  let output = Command::new("git").arg("-C").arg(project).args(arguments).output();
  output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
}

// The image kinds a screenshot or design row may open, each with the bytes its file starts with, since a click hands the
// file to the desktop's opener and a project could otherwise leave a script or launcher there under an image's name.
const VIEWABLE: [(&str, &[u8]); 3] = [("png", b"\x89PNG\r\n\x1a\n"), ("jpg", b"\xff\xd8\xff"), ("jpeg", b"\xff\xd8\xff")];

// The largest image a row opens, so a huge file never fills the window's memory.
const SNAPSHOT_LIMIT: u64 = 64 * 1024 * 1024;

// A private copy of `path` in the temporary folder, made only when the file opened without following a link is regular
// and its bytes start as its image kind says, so the opener reads the bytes checked here and never a file swapped in
// after; each copy gets a fresh name and stays until the system clears its temporary folder.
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

// Each image in `folder`, symlinks left out, with the epoch millisecond it was last written, none when the
// folder cannot be read.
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

// A chapter's fact rows in the design's order, each left out when it has nothing to say.
fn fact_rows(changed: Option<String>, reviews: Option<String>, screenshot: Option<PathBuf>, design: Option<PathBuf>, on_accept: String) -> Vec<Fact> {
  let plain = |key, value, color| Fact { key, value, color, open: None };
  let mut rows: Vec<Fact> = changed.map(|value| plain("Changed", value, TEXT)).into_iter().collect();
  rows.extend(reviews.map(|value| plain("Reviews", value, GREEN)));
  rows.extend(file_fact("Screenshot", screenshot));
  rows.extend(file_fact("Design", design));
  rows.push(plain("On accept", on_accept, TEXT));
  rows
}

// The request a strip row's pair decides.
fn strip_target(row: &StripRow) -> DialogTarget {
  DialogTarget::Request {
    project: row.project.clone(),
    tool: row.filed.tool.clone(),
    id: row.filed.id.clone(),
  }
}

// The list item holding the row to center: the active step's own row, else the first held one's, else the last step's,
// read from the items the list draws, so buttons and a request's title count as drawn.
fn centered_line(chapters: &[ChapterLine], buttons: &[(usize, Option<String>)]) -> usize {
  let Some(index) = centered_index(chapters) else { return 0 };
  row_of(&list_rows::list_rows(chapters, buttons), index)
}

// Where among the steps the row to center sits: the first held one, since its Accept is the press the user owes, else the
// active step, else the first not yet reached, as in a saga waiting to begin, else the last step of a complete saga.
fn centered_index(chapters: &[ChapterLine]) -> Option<usize> {
  let active = chapters.iter().position(|chapter| chapter.label == Label::Active);
  let held = chapters.iter().position(|chapter| chapter.label == Label::Held);
  let unreached = chapters.iter().position(|chapter| chapter.label == Label::Locked);
  held.or(active).or(unreached).or(chapters.len().checked_sub(1))
}

// The item holding the `index`th step's own row.
fn row_of(rows: &[ListRow], index: usize) -> usize {
  let mut steps = rows.iter().enumerate().filter(|(_, row)| matches!(row, ListRow::Step(_)));
  steps.nth(index).map_or(0, |(item, _)| item)
}

// Whether a poll moves the list: at once for a first draw, a restart or a saga back from an error,
// and smoothly when the active chapter, the chapter count or the row to center changed.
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

// The next batch of changed projects, or `None` once the watcher is gone, after a second, so the loop reads every project
// as it did before the window watched files.
async fn next_batch(batches: &std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<watch::Batch>>>, cx: &mut gpui::AsyncApp) -> Option<watch::Batch> {
  let receiver = batches.clone();
  let batch = cx.background_executor().spawn(async move { receiver.lock().ok().and_then(|found| watch::next_batches(&found)) }).await;
  if batch.is_none() {
    cx.background_executor().timer(Duration::from_secs(1)).await;
  }
  batch
}

impl SagaWindow {
  // Raises what a press whose command failed raises.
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
    // A closed tab opens again once its run is gone, dropped or started over, whether the window saw it happen or not.
    let mut still = layout::still_closed(&self.layout.closed, &found);
    still.retain(|(tab, _)| Some(tab) != self.opening.as_ref());
    let reopened = still != self.layout.closed;
    self.layout.closed = still;
    self.tabs.closed = self.layout.closed.iter().map(|(tab, _)| tab.clone()).collect();
    let was_shown = self.tabs.tabs.get(self.tabs.shown).cloned();
    self.tabs = tabs::reconciled(&self.tabs, found);
    self.tabs.tabs = layout::ordered(&self.layout.order, self.tabs.tabs.clone());
    // A tab found since the last save takes its place now, so the first move of it is saved against it.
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
      // A selected step gone from the refreshed list clears its selection, so the sidebar follows the run in progress.
      if let View::Saga { status, .. } = &view {
        let steps: Vec<usize> = status.chapters.iter().map(|chapter| chapter.number).collect();
        if sidebar::kept_selection(self.selected.get(&tab).copied(), &steps).is_none() && self.selected.remove(&tab).is_some() {
          cleared.push(tab.clone());
        }
      }
      // A read made for another selection than the tab's own now, as one a click overtook, is left unread.
      let agent = waiting.agent.filter(|_| sidebar::read_applies(waiting.agent_step, self.selected.get(&tab).copied()));
      // A failed read keeps the lines last read, showing why above them.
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
      // Only a saga read whole speaks for its history, so a refusal or a missing saga keeps the last event.
      if matches!(view, View::Saga { .. }) {
        let history = tab.project.join(".saga/history").join(format!("{}.log", tab.saga));
        let read = fs::read_to_string(history);
        state.event = layout::next_event(state.event.take(), read);
      }
      state.view = Some(view);
    }
    // This poll read a cleared selection's step, so the run in progress is read at once rather than at the next change.
    for tab in cleared {
      self.read_agent(tab, None, cx);
    }
    self.read_past(cx);
    self.open_new_sign_off(cx);
    cx.notify();
  }

  // Every sign-off this read shows, each tab's header and held rows and each strip request, for the dialog that opens
  // by itself on a new one.
  // The requests the window is about to press, or is pressing, for the user, which open no dialog; one whose press
  // failed is the user's again.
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
    for tab in &self.tabs.tabs {
      let Some(state) = self.states.get(tab) else { continue };
      let run = self.runs.get(tab).copied().unwrap_or_default();
      let mut waited = |target: DialogTarget, sign_off: &SignOff| {
        now.push(Waited {
          tab: Some(tab.clone()),
          run,
          target,
          waiting: Some(sign_off.waiting.clone()),
          request: String::new(),
        })
      };
      if let Some(sign_off) = state.sign_off.as_ref().filter(|sign_off| sign_off::header_own(&sign_off.waiting) && !pressed_by_window(sign_off)) {
        waited(DialogTarget::Header, sign_off);
      }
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

  // A sign-off new since the last read shows its tab and opens its dialog, unless a dialog is already open.
  fn open_new_sign_off(&mut self, cx: &mut Context<Self>) {
    // Every sign-off the first read finds waits from before the window opened, so none opens until that read ends.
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

// The tab `--tab` names and a check that it holds the `--show` row, each read through the CLI before the window opens.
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
  let launching = launch.tab.map(|saga| tabs::Launching::new(saga, launch.show));
  // A window resolves no relative path against another's directory, so every project travels absolute.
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
  // A window opened on a tab shares no other window's socket, which would drop the tab and row it was asked for.
  let socket = socket::socket_path(env::var_os("XDG_RUNTIME_DIR").as_deref()).filter(|_| opening.is_none());
  let listener = match &socket {
    Some(path) if socket::send(path, &projects) => exit(0),
    Some(path) => match socket::listen(path) {
      Ok(listener) => Some(listener),
      // Another window began listening since the send found none, so it takes the projects.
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
  // Read once as the window opens, so a changed sound_command plays from the next start.
  let (player, warning) = sound::configured_player(env::var_os("XDG_CONFIG_HOME").as_deref(), env::var_os("HOME").as_deref());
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
  // Read once at start, since a replaced file reads back as deleted afterward.
  let executable = env::current_exe().unwrap_or_default();
  let started_build = sign_off::standing_at(&executable).map(|standing| standing.inode);

  let application = gpui_platform::application().with_assets(Assets);
  application.run(move |cx: &mut App| {
    // Inter ships inside the window under its OFL license, so it draws the same whatever fonts the machine has.
    let inter = vec![Cow::Borrowed(INTER_REGULAR), Cow::Borrowed(INTER_SEMIBOLD)];
    if let Err(error) = cx.text_system().add_fonts(inter) {
      eprintln!("cannot load Inter: {}", error);
    }
    // JetBrains Mono ships the same way, for the agent output, diffs and refusals.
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
        // The commands run off the window's thread, so a slow saga never freezes it.
        // The watcher thread reports which projects changed, so the loop runs saga commands only for those.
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
            let registered = registry.and_then(|path| fs::read(path).ok()).map(|bytes| projects::listed_projects(&bytes)).unwrap_or_default();
            // A registered project with no started saga is not read, but its folders are watched for a saga starting there.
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
            // A wake that changed no project still reads the registry and the build, which the loop has just done.
            if reading.is_empty() && !woken {
              let batch = next_batch(&batches, cx).await;
              woken = batch.as_ref().is_none_or(|found| !found.projects.is_empty());
              // A change to an agent log alone reads that saga's run output, never its whole project.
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
            // Each project is read on its own thread and lands here as its read ends, so its tabs draw at once rather
            // than after the slowest project.
            let (sent, landing) = std::sync::mpsc::channel();
            let (each_sagas, each_reading, known) = (sagas.clone(), reading.clone(), inputs.clone());
            cx.background_executor()
              .spawn(async move {
                let read = |project: &Path| tabs::poll_with_inputs(&each_sagas, &[project.to_path_buf()], known.clone(), &selected);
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
                if first {
                  window.first_read = window.first_read.landed();
                }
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
              // Projects sent during the poll join before any restart, so the new build is given them too; a request
              // arriving after this stays unanswered, and its sender sends it again to the new build.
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

#![cfg_attr(windows, windows_subsystem = "windows")]

use crate::columns::Widths;
use crate::components::agent_sidebar::SidebarInput;
use crate::components::band::BandInput;
use crate::components::dialog::Close;
use crate::components::long_text::{self, TextAt};
use crate::components::pill::Clicked;
use crate::components::requests::RequestRow;
use crate::components::scroll::Scroll;
use crate::components::sign_off::{Fact, Open, Pressed, SignOffButtons, SignOffDialog};
use crate::components::switcher::SwitcherRow;
use crate::components::tabs::{Picked, SidebarToggle, Tab, TabBarInput, TabState};
use crate::components::toasts::{Dismissed, ToastCard};
use crate::components::viewer::Viewer;
use crate::components::{agent_output, agent_sidebar, band, chapter_row, day_grid, header, issues_sidebar, log_view, message, moving, pill, raw_view, requests, saga_view, scroll_fade, shortcuts, status_bar, switcher, viewer};
use crate::focus::Ringed;
use crate::go_to::{Toward, centered_index, placement, row_of};
use crate::icons::{Assets, INTER_REGULAR, INTER_SEMIBOLD, JETBRAINS_MONO_REGULAR, SEARCH_PATH};
use crate::keybindings::{
  CloseShortcuts, CloseTab, FirstTab, GoToActive, JumpToLatest, LastTab, MoveTabLeft, MoveTabRight, NextScreen, NextTab, OpenSignOff, PageDown, PageUp, PreviousScreen, PreviousTab, ShowShortcuts, SignOffFocus, SignOffFocusBack, StepDown,
  StepUp, SwitcherDown, SwitcherPick, SwitcherUp, ToggleIssues, ToggleSidebar, ToggleSwitcher,
};
use crate::layout::Layout;
use crate::list_rows::{LazyList, Placing};
use crate::notices::{HeardPoll, Notices, Polled};
use crate::parse::{ChapterLine, Mark, View};
use crate::sign_off::{Answer, Busy, DialogTarget, Focus, Opened, SignOff, SignOffs};
use crate::sign_off_facts::ChapterFacts;
use crate::socket::{Filed, StripRow};
use crate::style::{AMBER, BACKGROUND, BLUE, GREEN, LINE, LINE_RATIO, MUTED, TEXT};
use crate::tabs::{Inputs, Lifecycle, Listed, Project, SagaTab, SagaTabs};
use crate::toasts::{TOAST_TOP, Toasts};
use gpui::{AnyElement, App, Bounds, Context, FocusHandle, IntoElement, Render, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size};

mod animation;
mod columns;
mod days;
#[cfg(test)]
mod fixtures;
mod focus;
mod glance;
mod go_to;
#[cfg(test)]
mod grid_window;
mod hold;
mod icons;
mod issues;
mod keybindings;
#[cfg(target_os = "linux")]
mod keymap;
mod layout;
mod list_rows;
mod log;
#[cfg(test)]
mod log_window;
mod notices;
mod parse;
mod picture;
#[cfg(test)]
mod preview;
use saga_format::projects;
mod questions;
mod screens;
mod sidebar;
mod sign_off;
mod sign_off_facts;
#[cfg(test)]
mod small_window;
mod smoothing;
mod socket;
mod sound;
mod start_shortcuts;
mod style;
#[cfg_attr(unix, path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod system;
mod tabs;
mod toasts;
mod unstarted;
use saga_format::version;
mod watch;
#[cfg(any(windows, test))]
mod wsl;

mod components {
  pub mod agent_output;
  pub mod agent_sidebar;
  pub mod band;
  pub mod chapter_row;
  pub mod close_button;
  pub mod day_grid;
  pub mod dialog;
  pub mod diff;
  pub mod diff_block;
  pub mod fade;
  pub mod file_name;
  pub mod header;
  pub mod highlight;
  pub mod hold_button;
  pub mod issues_sidebar;
  pub mod log_pane;
  pub mod log_view;
  pub mod long_text;
  pub mod message;
  pub mod moving;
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
  pub mod viewer;
}

use saga_format::heard::Wanted;
use saga_format::launch;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::exit;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

fn opening_text(cx: &Context<SagaWindow>) -> long_text::Open {
  let entity = cx.entity().downgrade();
  Rc::new(move |at, _, cx| {
    let _ = entity.update(cx, |this, cx| {
      this.lazy.borrow_mut().open_text(at);
      cx.notify();
    });
  })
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

enum Going {
  Waiting,
  Step(usize),
}

struct SagaWindow {
  launching: Option<tabs::Launching>,
  opening: Option<SagaTab>,
  adding: Vec<PathBuf>,
  socket: Option<PathBuf>,
  all: bool,
  projects: Vec<PathBuf>,
  watching: Vec<PathBuf>,
  layout_file: Option<PathBuf>,
  layout: Layout,
  player: Vec<String>,
  runs: HashMap<SagaTab, u64>,
  tabs: SagaTabs,
  states: HashMap<SagaTab, Project>,
  empty: View,
  trouble: Option<String>,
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
  signing: Option<Signing>,
  viewing: Option<Viewer>,
  signing_request: Option<(PathBuf, socket::Filed)>,
  chapter_facts: Option<ChapterFacts>,
  openings: u64,
  ring: Option<Ringed>,
  ring_bound: Option<Opened>,
  pill: Option<Toward>,
  placing_item: Option<usize>,
  going: Option<Going>,
  unopened: Vec<questions::Asked>,
  on_log: bool,
  log: log::Log,
  log_list: std::cell::RefCell<log::LogList>,
  days: days::Days,
  grid: days::Shown,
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
  met: questions::Met,
  press_home: Option<PathBuf>,
  sidebar_open: bool,
  raw: bool,
  raw_pane: std::cell::RefCell<raw_view::RawPane>,
  shown_pane: std::cell::RefCell<raw_view::ShownPane>,
  issues_pane: std::cell::RefCell<issues_sidebar::IssuesPane>,
  issues_open: bool,
  backlogs: HashMap<PathBuf, issues::Backlog>,
  muted: HashSet<PathBuf>,
  others_failure: Option<String>,
  toasts: Toasts,
  toast_wake: Option<std::time::Instant>,
  previews: Vec<(SagaTab, String)>,
  preview_reads: HashMap<SagaTab, unstarted::Read>,
  tab_scroll: components::tabs::TabScroll,
  parts: Option<Parts>,
  clock: std::time::Instant,
  workers: glance::Workers,
  at_agents: HashSet<SagaTab>,
  worked_read: std::time::Instant,
  glances: Vec<Option<String>>,
}

const CLOCK_STEP: Duration = Duration::from_secs(1);

type DrawPart = fn(&mut SagaWindow, &mut Window, &mut Context<SagaWindow>) -> Option<AnyElement>;

struct Part {
  window: gpui::WeakEntity<SagaWindow>,
  marks: moving::Marks,
  draw: DrawPart,
  settling: bool,
}

impl Part {
  fn of(draw: DrawPart, cx: &mut Context<SagaWindow>) -> gpui::Entity<Part> {
    let window = cx.entity();
    cx.new(|cx| {
      cx.observe(&window, |_, _, cx| cx.notify()).detach();
      Part {
        window: window.downgrade(),
        marks: moving::Marks::default(),
        draw,
        settling: false,
      }
    })
  }
}

impl Render for Part {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let drawn = self.window.update(cx, |this, cx| (self.draw)(this, window, cx)).ok().flatten();
    self.settling = !self.settling;
    if self.settling {
      cx.on_next_frame(window, |_, _, cx| cx.notify());
    }
    div().size_full().flex().flex_col().child(moving::opened(self.marks.clone())).children(drawn).child(moving::closed())
  }
}

#[derive(Clone)]
struct Parts {
  issues: gpui::Entity<Part>,
  tabs: gpui::Entity<Part>,
  body: gpui::Entity<Part>,
  log: gpui::Entity<Part>,
  foot: gpui::Entity<Part>,
  under: gpui::Entity<moving::Moving>,
  moving: gpui::Entity<moving::Moving>,
}

impl Parts {
  fn new(cx: &mut Context<SagaWindow>) -> Parts {
    let issues = Part::of(|this, _, _| this.issues_sidebar(), cx);
    let tabs = Part::of(|this, window, cx| Some(this.tabs_part(window, cx)), cx);
    let body = Part::of(|this, window, cx| Some(this.body_part(window, cx)), cx);
    let log = Part::of(SagaWindow::agent_sidebar, cx);
    let foot = Part::of(|this, window, cx| (!this.on_log).then(|| this.status_bar(window, cx)), cx);
    let marks = [&issues, &tabs, &body, &log, &foot].map(|part| part.read(cx).marks.clone());
    let [under, moving] = [moving::Layer::Under, moving::Layer::Over].map(|layer| cx.new(|_| moving::Moving::new(layer, marks.to_vec())));
    Parts {
      issues,
      tabs,
      body,
      log,
      foot,
      under,
      moving,
    }
  }
}

fn cached(part: &gpui::Entity<Part>, sized: impl FnOnce(gpui::StyleRefinement) -> gpui::StyleRefinement) -> AnyElement {
  part.clone().cached(sized(gpui::StyleRefinement::default())).into_any_element()
}

#[derive(Clone)]
struct Signing {
  target: DialogTarget,
  focus: Focus,
  opened: Option<Opened>,
}

type DialogView = (String, Vec<String>, (&'static str, &'static str));

impl SagaWindow {
  fn blank(focus: FocusHandle) -> SagaWindow {
    SagaWindow {
      launching: None,
      opening: None,
      adding: Vec::new(),
      socket: None,
      all: false,
      projects: Vec::new(),
      watching: Vec::new(),
      layout_file: None,
      layout: Layout::default(),
      player: Vec::new(),
      runs: HashMap::new(),
      tabs: SagaTabs {
        tabs: Vec::new(),
        closed: Vec::new(),
        shown: 0,
      },
      states: HashMap::new(),
      empty: View::NoSaga,
      trouble: None,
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
      viewing: None,
      signing_request: None,
      chapter_facts: None,
      openings: 0,
      ring: None,
      ring_bound: None,
      pill: None,
      placing_item: None,
      going: None,
      unopened: Vec::new(),
      on_log: true,
      log: log::Log::default(),
      log_list: std::cell::RefCell::new(log::LogList::new()),
      days: days::Days::default(),
      grid: days::Shown::default(),
      busy: Busy::new(),
      polls_started: 0,
      notices: Notices::default(),
      dings: HashMap::new(),
      pulses: HashMap::new(),
      sagas: Vec::new(),
      executable: PathBuf::new(),
      started_build: None,
      failed_build: None,
      others: HashMap::new(),
      others_pressing: None,
      others_batch: None,
      signing_shown: Vec::new(),
      met: questions::Met::default(),
      press_home: None,
      sidebar_open: true,
      raw: false,
      raw_pane: std::cell::RefCell::new(raw_view::RawPane::new()),
      shown_pane: std::cell::RefCell::new(raw_view::ShownPane::new()),
      issues_pane: std::cell::RefCell::new(issues_sidebar::IssuesPane::new()),
      issues_open: true,
      backlogs: HashMap::new(),
      muted: HashSet::new(),
      others_failure: None,
      toasts: Toasts::default(),
      toast_wake: None,
      previews: Vec::new(),
      preview_reads: HashMap::new(),
      tab_scroll: components::tabs::TabScroll::default(),
      parts: None,
      clock: std::time::Instant::now(),
      workers: glance::Workers::new(),
      at_agents: HashSet::new(),
      worked_read: std::time::Instant::now(),
      glances: Vec::new(),
    }
  }

  fn shown_tab(&self) -> Option<&SagaTab> {
    self.tabs.tabs.get(self.tabs.shown).filter(|_| !self.on_log)
  }

  fn toggle_log(&mut self, cx: &mut Context<Self>) {
    if self.on_log {
      self.leave_log();
      self.open_missed(cx);
    } else {
      self.on_log = true;
      self.ring = None;
    }
    cx.notify();
  }

  fn leave_log(&mut self) {
    if !self.on_log || self.tabs.tabs.is_empty() {
      return;
    }
    self.on_log = false;
    self.ring = None;
    self.place = Some(false);
    if self.first_read.holds_sign_offs() {
      return;
    }
    let missed = self.met.missed(&self.asked_now());
    self.unopened.extend(missed);
  }

  fn open_missed(&mut self, cx: &mut Context<Self>) {
    let asked = self.asked_now();
    self.unopened.retain(|missed| asked.contains(missed));
    let Some(shown) = self.shown_tab() else { return };
    let Some(index) = self.unopened.iter().position(|missed| missed.tab() == Some(shown)) else { return };
    self.unopened.remove(index);
    self.open_dialog(DialogTarget::Saga, sign_off::OPENING_FOCUS, cx);
  }

  fn show_tab(&mut self, tab: &SagaTab, cx: &mut Context<Self>) {
    self.tabs = tabs::switched(&self.tabs, tab);
    self.layout.closed.retain(|(closed, _)| closed != tab);
    self.placing_item = None;
    self.place = Some(false);
    self.save_layout();
    self.leave_log();
    self.open_missed(cx);
  }

  fn started(&self, key: &notices::RunKey) -> bool {
    self.listing.iter().any(|(tab, _)| *tab == key.tab) && self.runs.get(&key.tab) == Some(&key.run)
  }

  fn open_entry(&mut self, entry: &log::Entry, cx: &mut Context<Self>) {
    if !self.started(&entry.key) {
      return;
    }
    self.show_tab(&entry.key.tab, cx);
    let Some(Project { view: Some(View::Saga { status, .. }), .. }) = self.shown_state() else { return };
    self.going = log::step_of(&status.chapters, entry.said.about).map(Going::Step);
    cx.notify();
  }

  fn toggle_switcher(&mut self, cx: &mut Context<Self>) {
    let first = tabs::first_selected(&tabs::switcher_rows(&self.listing), self.shown_tab());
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
      self.show_tab(tab, cx);
    }
    cx.notify();
  }

  fn jump_to_waiting(&mut self, id: u64, cx: &mut Context<Self>) {
    let Some(tab) = self.toasts.showing.iter().find(|(shown, _, _)| *shown == id).and_then(|(_, toast, _)| toasts::jump_target(toast)).cloned() else {
      return;
    };
    self.toasts.dismiss(id);
    if self.shown_tab() != Some(&tab) {
      self.show_tab(&tab, cx);
    }
    self.going = Some(Going::Waiting);
    cx.notify();
  }

  fn open_screen(&mut self, number: usize, place: usize, cx: &mut Context<Self>) {
    let listed = self.shown_state().map(|state| state.screens.clone()).unwrap_or_default();
    self.viewing = listed.into_iter().find(|(held, _)| *held == number).map(|(_, screens)| Viewer::new(screens, place));
    self.load_screen(cx);
    cx.notify();
  }

  fn load_screen(&mut self, cx: &mut Context<Self>) {
    let Some(path) = self.viewing.as_mut().and_then(Viewer::wanted) else { return };
    cx.spawn(async move |this, cx| {
      let read = path.clone();
      let image = cx.background_executor().spawn(async move { screens::decode(&read) }).await;
      let _ = this.update(cx, |this, cx| {
        if let Some(viewing) = this.viewing.as_mut() {
          viewing.load(&path, image);
          cx.notify();
        }
      });
    })
    .detach();
  }

  fn act_on_screen(&mut self, act: viewer::Act, cx: &mut Context<Self>) {
    if self.viewing.as_mut().is_some_and(|viewing| viewing.act(act)) {
      self.viewing = None;
    }
    self.load_screen(cx);
    cx.notify();
  }

  fn close_dialogs(&mut self, cx: &mut Context<Self>) {
    if self.viewing.is_some() {
      return self.act_on_screen(viewer::Act::Close, cx);
    }
    self.switcher = None;
    self.showing_shortcuts = false;
    let open = self.signing.take().map(|signing| signing.target);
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
    let filed = socket::project_requests(&tab.project).into_iter().find(|filed| filed.id == sign_off.id)?;
    Some((tab.project, filed))
  }

  fn record_dismissal(&mut self, cx: &mut Context<Self>) {
    let Some((project, filed)) = self.signing_request.take() else { return };
    cx.background_executor().spawn(async move { socket::record_dismissal(&project, &filed) }).detach();
  }

  fn shown_sign_off(&self) -> Option<(SagaTab, SignOff)> {
    let tab = self.shown_tab()?.clone();
    let sign_off = self.states.get(&tab)?.sign_off.clone()?;
    Some((tab, sign_off))
  }

  fn open_sign_off(&mut self, cx: &mut Context<Self>) {
    let Some(tab) = self.waiting_tab() else { return };
    if self.shown_tab() != Some(&tab) {
      self.show_tab(&tab, cx);
    }
    self.open_dialog(DialogTarget::Saga, sign_off::OPENING_FOCUS, cx);
  }

  fn waiting_tab(&self) -> Option<SagaTab> {
    let asks = |tab: &&SagaTab| !self.busy.contains_key(tab) && self.states.get(tab).is_some_and(|state| state.sign_off.is_some());
    self.tabs.tabs.iter().filter(asks).min_by_key(|tab| self.shown_tab() != Some(tab)).cloned()
  }

  fn open_dialog(&mut self, target: DialogTarget, focus: Focus, cx: &mut Context<Self>) {
    let busy = match &target {
      DialogTarget::Request { .. } => self.others_pressing.is_some(),
      DialogTarget::Saga => self.shown_sign_off().is_some_and(|(tab, _)| self.busy.contains_key(&tab)),
    };
    if !sign_off::dialog_opens(self.dialog_view(&target).is_some(), busy) {
      return;
    }
    let opened = self.bound(&target);
    self.openings += 1;
    self.chapter_facts = self.read_chapter_facts(&target, cx);
    self.signing_shown = self.fold_of(&target).into_iter().map(|filed| filed.id).collect();
    self.signing_request = self.shown_request(&target);
    self.signing = Some(Signing { target, focus, opened });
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
          return Some((format!("{} REQUESTS FROM {}", fold.len(), filed.tool.to_uppercase()), lines, ("Reject all", "Accept all")));
        }
        let mut lines = vec![filed.title.clone()];
        lines.extend(filed.detail.lines().filter(|line| !line.trim().is_empty()).map(String::from));
        Some((sign_off::request_title(&filed.tool), lines, sign_off::LABELS))
      }
      DialogTarget::Saga => {
        let (tab, sign_off) = self.shown_sign_off()?;
        let mut lines = vec![sign_off.title];
        if let Some(View::Saga { current: Some(current), .. }) = self.states.get(&tab).and_then(|shown| shown.view.as_ref()) {
          lines.extend(current.detail.iter().cloned());
        }
        Some((sign_off::sign_off_title(sign_off.number), lines, sign_off::LABELS))
      }
    }
  }

  fn read_chapter_facts(&self, target: &DialogTarget, cx: &mut Context<Self>) -> Option<ChapterFacts> {
    let (tab, SignOff { number, title, .. }) = self.dialog_sign_off(target)?;
    let Some(View::Saga { status, .. }) = &self.states.get(&tab)?.view else { return None };
    let waiting = status.chapters.iter().find(|line| line.number == number)?;
    if waiting.mark != Some(Mark::User) {
      return None;
    }
    let (chapter, label) = sign_off_facts::chapter_of(&status.chapters, number)?;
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
      step: format!("Step {}: {}", number, title),
      changed: None,
      reviews: sign_off_facts::reviews(&status.chapters, chapter),
      screenshot: None,
      design: None,
      on_accept: sign_off_facts::on_accept(&status.chapters, number),
    })
  }

  fn dialog_screens(&self, target: &DialogTarget, cx: &mut Context<Self>) -> Option<AnyElement> {
    let (_, SignOff { number, .. }) = self.dialog_sign_off(target)?;
    let (_, paths) = self.shown_state()?.screens.iter().find(|(shown, paths)| *shown == number && !paths.is_empty())?;
    Some(screens::screens_strip(number, paths, screen_opener(number, cx)))
  }

  fn dialog_sign_off(&self, target: &DialogTarget) -> Option<(SagaTab, SignOff)> {
    self.shown_sign_off().filter(|_| *target == DialogTarget::Saga)
  }

  fn move_sign_off_focus(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.showing_shortcuts {
      return;
    }
    let Some(signing) = self.signing.as_mut() else {
      if self.switcher.is_none() {
        self.ring = focus::ring_moved(&focus::focus_order(&self.focus_pairs()), self.ring.as_ref(), back);
        self.ring_bound = self.ring.as_ref().and_then(|(target, _)| self.bound(target));
        let ringed = self.ring.as_ref().and_then(|(target, _)| self.dialog_sign_off(target));
        if let Some((_, sign_off)) = ringed {
          self.reveal_step(sign_off.number, window, cx);
        }
        cx.notify();
      }
      return;
    };
    signing.focus = sign_off::focus_moved(signing.focus);
    cx.notify();
  }

  fn focus_pairs(&self) -> Vec<DialogTarget> {
    let saga = self.shown_sign_off().map(|_| DialogTarget::Saga);
    saga.into_iter().chain(self.shown_strip().iter().map(strip_target)).collect()
  }

  fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let number = match self.going.take() {
      Some(Going::Step(number)) => number,
      Some(Going::Waiting) => return self.glide_to_waiting(window, cx),
      None => return,
    };
    self.height = f32::from(self.list().view().size.height);
    self.placing_item = list_rows::shown_item(&self.lazy.borrow().rows, tabs::Row::Step(number)).ok();
    self.revealing = false;
    self.place = None;
    self.place_list(false, window, cx);
  }

  fn glide_to_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(Project { view: Some(View::Saga { status, .. }), .. }) = self.shown_state() else { return };
    let status = status.clone();
    self.revealing = false;
    let Some(index) = go_to::first_waiting(&status.chapters) else { return self.place_list(false, window, cx) };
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
    let status = status.clone();
    let lazy = self.lazy.borrow();
    let resting = lazy.state.logical_scroll_top().item_ix >= lazy.rows.len();
    if resting && lazy.state.max_offset_for_scrollbar().y > px(0.) {
      lazy.state.scroll_by(-lazy.state.viewport_bounds().size.height);
      cx.notify();
    }
    let toward = go_to::list_pill(&lazy, &status.chapters);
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
      (_, Some(seen)) => self.press_seen(seen, accept, cx),
      (_, None) => {}
    }
  }

  fn confirm(&mut self, cx: &mut Context<Self>) {
    if self.showing_shortcuts {
      return;
    }
    match self.signing.as_ref().map(|signing| signing.focus) {
      Some(focus) => self.press_dialog(focus == Focus::Accept, cx),
      None if self.switcher.is_none() && self.ring.is_some() => self.press_ringed(cx),
      None => self.pick_switched(cx),
    }
  }

  fn close_stale_dialog(&mut self, cx: &mut Context<Self>) {
    let Some(Signing { target, opened, .. }) = &self.signing else { return };
    let stands = match (target, self.dialog_sign_off(target), opened) {
      (DialogTarget::Request { .. }, _, _) => self.dialog_view(target).is_some(),
      (_, Some((tab, sign_off)), Some(opened)) => sign_off::still_bound(opened, &tab, self.runs.get(&tab).copied().unwrap_or_default(), &sign_off),
      _ => false,
    };
    if !stands {
      self.signing = None;
      self.record_dismissal(cx);
    }
  }

  fn press_seen(&mut self, seen: Opened, accept: bool, cx: &mut Context<Self>) {
    let Some((tab, sign_off)) = self.shown_sign_off() else { return };
    let run = self.runs.get(&tab).copied().unwrap_or_default();
    let stands = !self.busy.contains_key(&tab) && sign_off::still_bound(&seen, &tab, run, &sign_off);
    if stands {
      self.press_with(tab, sign_off, Answer::pressed(accept), cx);
    }
    cx.notify();
  }

  fn press_request(&mut self, target: &DialogTarget, accept: bool, cx: &mut Context<Self>) {
    if self.others_pressing.is_some() {
      return;
    }
    if sign_off::strip_click_opens_dialog(&self.fold_of(target)) {
      self.open_dialog(target.clone(), Focus::on(accept), cx);
      return;
    }
    if let Some((project, filed)) = sign_off::requested(&self.others, target).map(|(project, filed)| (project.clone(), filed.clone())) {
      self.press_other(project, filed, Answer::pressed(accept), cx);
    }
    cx.notify();
  }

  fn press_dialog(&mut self, accept: bool, cx: &mut Context<Self>) {
    let answer = Answer::pressed(accept);
    let Some(Signing { target, opened, .. }) = self.signing.take() else { return };
    self.signing_request = None;
    if let DialogTarget::Request { .. } = &target {
      let fold = self.fold_of(&target);
      if let Some((project, filed)) = sign_off::requested(&self.others, &target).map(|(project, filed)| (project.clone(), filed.clone())) {
        if fold.len() > 1 {
          let seen = socket::seen_only(&fold, &self.signing_shown);
          self.press_batch(project, seen, answer, cx);
        } else {
          self.press_other(project, filed, answer, cx);
        }
      }
      cx.notify();
      return;
    }
    if let (Some((tab, sign_off)), Some(opened)) = (self.dialog_sign_off(&target), opened) {
      let run = self.runs.get(&tab).copied().unwrap_or_default();
      if sign_off::still_bound(&opened, &tab, run, &sign_off) {
        self.press_with(tab, sign_off, answer, cx);
      }
    }
    cx.notify();
  }

  fn hold_button(&self, cx: &Context<Self>) -> Option<AnyElement> {
    let tab = self.shown_tab()?.clone();
    let hold = hold::offered(self.states.get(&tab)?.view.as_ref())?;
    let window = cx.entity();
    let (label, busy) = (hold.label(), self.busy.contains_key(&tab));
    Some(components::hold_button::hold_button(label, busy, move |_, cx| window.update(cx, |this, cx| this.press_hold(tab.clone(), hold.clone(), cx))))
  }

  fn press_hold(&mut self, tab: SagaTab, hold: hold::Hold, cx: &mut Context<Self>) {
    let run_id = self.runs.get(&tab).copied().unwrap_or_default();
    if self.busy.contains_key(&tab) {
      return;
    }
    self.busy.insert(tab.clone(), sign_off::Pressing { run: run_id, exited_at: None });
    let (sagas, project, saga) = (self.sagas.clone(), tab.project.clone(), tab.saga.clone());
    let carries_on = hold.carries_on();
    let command = hold.command(&saga);
    cx.spawn(async move |this, cx| {
      let run = async move {
        let result = parse::run_with_input(&sagas, &project, &command, None);
        if carries_on && sign_off::button_failure(&result).is_none() {
          parse::start(&sagas, &project, &sign_off::carry_on(&saga));
        }
        result
      };
      let result = cx.background_executor().spawn(run).await;
      let _ = this.update(cx, |window: &mut SagaWindow, cx| {
        let (busy, failure) = sign_off::completed(&window.busy, &tab, window.runs.get(&tab).copied(), window.polls_started, &result);
        window.busy = busy;
        if let Some(failure) = &failure {
          window.failed(&hold.label(), "saga", &tab.project, failure);
        }
        if hold::nobody_listens(&result) {
          window.toasts.push(toasts::resumed_toast(&tab, hold::NOBODY_LISTENS), std::time::Instant::now());
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  fn press_with(&mut self, tab: SagaTab, sign_off: SignOff, answer: Answer, cx: &mut Context<Self>) {
    let run_id = self.runs.get(&tab).copied().unwrap_or_default();
    let Some((busy, command)) = sign_off::press(&self.busy, &tab, run_id, &sign_off, &answer) else { return };
    self.busy = busy;
    if let Some((id, _)) = socket::pressed(&command) {
      self.met.add(questions::Asker::Run { tab: tab.clone(), run: run_id }, id);
      self.unopened.retain(|missed| missed.id != id);
    }
    let sagas = self.sagas.clone();
    let project = tab.project.clone();
    let saga = tab.saga.clone();
    let press_home = self.press_home.clone();
    cx.spawn(async move |this, cx| {
      let run = async move {
        let filed = socket::pressed_request(socket::project_requests(&project), &command);
        let result = parse::run_with_input(&sagas, &project, &command, None);
        socket::record_press(press_home.as_deref(), &project, filed.as_ref(), &command, &result);
        if let Some(next) = sign_off::carrying_on(&saga, &command, &result) {
          parse::start(&sagas, &project, &next);
        }
        result
      };
      let result = cx.background_executor().spawn(run).await;
      let _ = this.update(cx, |window: &mut SagaWindow, cx| {
        let (busy, failure) = sign_off::completed(&window.busy, &tab, window.runs.get(&tab).copied(), window.polls_started, &result);
        window.busy = busy;
        if let Some(failure) = &failure {
          window.failed(sign_off::pressed_label(answer.accepts()), "saga", &tab.project, failure);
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
        let (icon, color) = toasts::face(toast.kind);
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
    let on_jump: Dismissed = Rc::new(move |id, _, cx| window.update(cx, |this, cx| this.jump_to_waiting(id, cx)));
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
    self.leave_log();
    self.open_missed(cx);
    cx.notify();
  }

  fn list(&self) -> Scroll {
    self.lazy.borrow().scroll.clone()
  }

  fn page(&mut self, direction: f32, window: &mut Window, cx: &gpui::App) {
    let list = if self.on_log { self.log_list.borrow().scroll.clone() } else { self.list() };
    let height = f32::from(list.view().size.height);
    list.glide(layout::paged(list.scrolled(), height, list.overflow(), direction), window, cx);
  }

  fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
    let was = self.tabs.clone();
    self.tabs = tabs::closed(&self.tabs, index);
    let previewed: Vec<SagaTab> = self.tabs.closed.iter().filter(|tab| unstarted::previewed(&tab.saga).is_some()).cloned().collect();
    self.tabs.closed.retain(|tab| !previewed.contains(tab));
    self.previews.retain(|(tab, _)| !previewed.contains(tab));
    self.preview_reads.retain(|tab, _| !previewed.contains(tab));
    for tab in self.tabs.closed.iter().filter(|tab| !was.closed.contains(tab)) {
      if let Some(run) = self.runs.get(tab) {
        self.layout.closed.push((tab.clone(), *run));
      }
    }
    self.place = Some(false);
    self.save_layout();
    cx.notify();
  }

  fn close_shown(&mut self, cx: &mut Context<Self>) {
    if !self.on_log {
      self.close_tab(self.tabs.shown, cx);
    }
  }

  fn move_tabs(&mut self, tabs: SagaTabs, cx: &mut Context<Self>) {
    if self.on_log {
      return;
    }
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

  fn follow_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
    cx.observe_window_activation(window, |shown, window, _| {
      if window.is_window_active() {
        system::dated(&shown.socket);
      }
    })
    .detach();
  }

  fn check_build(&mut self) {
    let standing = sign_off::standing_at(&self.executable);
    let Some(inode) = sign_off::replacement(self.started_build, standing, !self.busy.is_empty(), self.failed_build) else {
      return;
    };
    let projects = self.projects.clone();
    let executable = self.executable.clone();
    let socket = self.socket.clone();
    let reason = sign_off::restart(&executable, self.all, socket.as_deref(), &projects, &mut || self.save_layout());
    eprintln!("warning: {}", reason);
    self.failed_build = Some(inode);
  }

  fn select_step(&mut self, step: Option<usize>, cx: &mut Context<Self>) {
    let Some(tab) = self.shown_tab().cloned() else { return };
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
    let Some(View::Saga { status, state, .. }) = shown else { return };
    let past = sidebar::past_steps(&status.chapters, parse::active_number(status, state.complete()));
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

  fn shown_state(&self) -> Option<&Project> {
    self.states.get(self.shown_tab()?)
  }

  fn arrow(&mut self, up: bool, arrow: bool, window: &mut Window, cx: &mut Context<Self>) {
    let open = sidebar::Open {
      switcher: self.switcher.is_some(),
      dialog: self.showing_shortcuts || self.signing.is_some() || self.viewing.is_some(),
      raw: self.raw,
    };
    match sidebar::key_route(open, arrow) {
      sidebar::KeyRoute::Switcher => self.move_selection(if up { -1 } else { 1 }, cx),
      sidebar::KeyRoute::Step => self.step_key(up, window, cx),
      sidebar::KeyRoute::Nothing => {}
    }
  }

  fn step_key(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(tab) = self.shown_tab().cloned() else { return };
    let Some(Project {
      view: Some(View::Saga { status, state, .. }),
      ..
    }) = self.shown_state()
    else {
      return;
    };
    let active = (!state.complete()).then(|| parse::active_number(status, false));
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

  fn need_glide(&self, cx: &mut Context<Self>) -> chapter_row::Glide {
    let entity = cx.entity().downgrade();
    std::rc::Rc::new(move |target, window, cx| {
      let _ = entity.update(cx, |this, cx| {
        let Ok(item) = list_rows::shown_item(&this.lazy.borrow().rows, target) else { return };
        this.placing_item = Some(item);
        this.place_list(true, window, cx);
      });
    })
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
    let status = status.clone();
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
    if smooth && !matches!(showing, Some((_, false))) {
      self.revealing = false;
      self.placing_item = None;
      list.glide_to_row(&self.lazy.borrow().state, target, window, cx);
      return;
    }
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
        list.jump(distance);
        window.refresh();
      }
    }
  }

  fn animates(&self) -> bool {
    let switching = self.switcher.is_some() && !tabs::switcher_rows(&self.listing).is_empty();
    switching || self.dialog_shown.is_some_and(|at| at.elapsed() < animation::DIALOG_FADE)
  }

  fn tabs_part(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    if self.dings.values().any(|at| at.elapsed() < animation::DING_FADE) {
      animation::keep_moving(window.current_view(), window);
    }
    self.tab_bar(cx)
  }

  fn body_part(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    let pulsing = self.pulses.values().any(|at| at.elapsed() < animation::DING_FADE);
    if pulsing || self.first_read.reading() {
      animation::keep_moving(window.current_view(), window);
    }
    cx.on_next_frame(window, |this, _, cx| this.read_pill(cx));
    let mut strip = self.other_requests(cx);
    self.toasts.expire(std::time::Instant::now());
    let mut toasts = (!self.toasts.showing.is_empty()).then(|| self.toast_stack(TOAST_TOP, cx));
    let window_width = f32::from(window.viewport_size().width);
    let shown = if self.on_log { self.log_body(window_width, cx) } else { self.body(window_width, &mut strip, &mut toasts, cx) };
    let shown = saga_view::plain_view(shown, strip.take(), toasts.take());
    let fade = self.toasts.next_fade();
    if let Some(at) = fade.filter(|at| self.toast_wake != Some(*at)) {
      cx.spawn(async move |this, cx| {
        cx.background_executor().timer(at.saturating_duration_since(std::time::Instant::now())).await;
        let _ = this.update(cx, |_, cx| cx.notify());
      })
      .detach();
    }
    self.toast_wake = fade;
    div().size_full().flex().flex_col().child(shown).into_any_element()
  }

  fn glance(&self, tab: &SagaTab) -> Option<glance::Glance> {
    let project = self.states.get(tab).filter(|_| unstarted::previewed(&tab.saga).is_none())?;
    glance::glance(project.view.as_ref(), tabs::waits_on_user(project), self.workers.get(tab).copied(), epoch_millis())
  }

  fn going(&self, tab: &SagaTab) -> TabState {
    self.glance(tab).map_or(TabState::Quiet, |glance| glance.tab_state())
  }

  fn glance_line(&self, tab: &SagaTab) -> Option<String> {
    self.glance(tab).map(|glance| glance.text)
  }

  fn read_worked(&mut self, projects: HashSet<PathBuf>, cx: &mut Context<Self>) {
    for project in projects {
      let (sagas, asked) = (self.sagas.clone(), project.clone());
      cx.spawn(async move |this, cx| {
        let read = cx.background_executor().spawn(async move { parse::run(&sagas, &asked, &glance::WORKED_COMMAND.map(String::from)) }).await;
        let parse::Run::Exited { code: 0, stdout, .. } = read else { return };
        let _ = this.update(cx, |this, cx| {
          glance::landed(&mut this.workers, &project, &stdout);
          this.tick_tabs(cx);
        });
      })
      .detach();
    }
  }

  fn read_days(&mut self, news: &HashSet<PathBuf>, cx: &mut Context<Self>) {
    self.days.keep(&self.watching);
    for project in self.watching.clone() {
      let Some(turn) = self.days.ask(&project, news.contains(&project)) else { continue };
      let (sagas, asked) = (self.sagas.clone(), project.clone());
      cx.spawn(async move |this, cx| {
        let read = cx.background_executor().spawn(async move {
          match parse::run(&sagas, &asked, &days::DAYS_COMMAND.map(String::from)) {
            parse::Run::Exited { code: 0, stdout, .. } => Some(days::parsed(&stdout)),
            _ => None,
          }
        });
        let Some(done) = read.await else { return };
        let _ = this.update(cx, |this, cx| {
          if this.days.landed(project, turn, done) && this.on_log {
            cx.notify();
          }
        });
      })
      .detach();
    }
  }

  fn press_grid(&mut self, press: days::Press, cx: &mut Context<Self>) {
    if let days::Press::Hour(day, hour) = press {
      self.log_list.borrow().go_to(day, hour);
    }
    self.grid = self.grid.after(press);
    cx.notify();
  }

  fn tick_tabs(&self, cx: &mut Context<Self>) {
    let glances: Vec<Option<String>> = self.tabs.tabs.iter().map(|tab| self.glance(tab).map(|glance| glance.text)).collect();
    if let Some(parts) = self.parts.as_ref().filter(|_| glances != self.glances) {
      parts.tabs.update(cx, |_, cx| cx.notify());
    }
  }

  fn meet_agents(&mut self, cx: &mut Context<Self>) {
    let agents: HashSet<SagaTab> = self.listing.iter().filter(|(_, lifecycle)| matches!(lifecycle, Lifecycle::Agent | Lifecycle::Held)).map(|(tab, _)| tab.clone()).collect();
    let met = agents.difference(&self.at_agents).map(|tab| tab.project.clone()).collect();
    self.at_agents = agents;
    self.read_worked(met, cx);
  }

  fn tab_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let mut tabs = Vec::new();
    let mut glances = Vec::new();
    for tab in self.tabs.tabs.clone() {
      let state = match self.states.get(&tab) {
        _ if notices::rings(&self.notices, &tab) => TabState::Bell,
        Some(project) if unstarted::previewed(&tab.saga).is_some() => tabs::preview_tab_state(project.view.as_ref()),
        Some(project) => tabs::tab_state(project.view.as_ref()),
        None => TabState::Running,
      };
      let glance = self.glance(&tab);
      let state = match (&glance, state) {
        (Some(glance), TabState::Running) => glance.tab_state(),
        (_, state) => state,
      };
      let glance = glance.map(|glance| glance.text);
      glances.push(glance.clone());
      let (name, detail) = tabs::saga_tab(&tab, self.states.get(&tab).and_then(|project| project.view.as_ref()), self.watching.len());
      let since_ding = self.dings.get(&tab).map(|at| at.elapsed());
      let waiting = self.states.get(&tab).is_some_and(tabs::waits_on_user);
      tabs.push(Tab {
        name,
        detail,
        glance,
        state,
        since_ding,
        waiting,
      });
    }
    self.glances = glances;
    let window = cx.entity();
    let shown_window = window.clone();
    let on_show: Picked = Rc::new(move |index, _, cx| {
      shown_window.update(cx, |this, cx| {
        this.show_tabs(SagaTabs { shown: index, ..this.tabs.clone() }, cx);
      })
    });
    let toggled_log = window.clone();
    let on_close: Picked = Rc::new(move |index, _, cx| window.update(cx, |this, cx| this.close_tab(index, cx)));
    let log = SidebarToggle {
      open: self.on_log,
      on_toggle: Rc::new(move |_, cx| toggled_log.update(cx, |this, cx| this.toggle_log(cx))),
    };
    let shown = (!self.on_log).then_some(self.tabs.shown);
    components::tabs::tab_bar(TabBarInput {
      log,
      tabs,
      shown,
      scroll: self.tab_scroll.following(shown),
      on_show,
      on_close,
    })
  }

  fn shown_backlog(&self) -> Option<&issues::Backlog> {
    let tab = self.shown_tab()?;
    self.backlogs.get(&tab.project).filter(|backlog| backlog.issues.is_some())
  }

  fn toggle_issues(&mut self, window: &Window, cx: &mut Context<Self>) {
    if self.on_log {
      return;
    }
    self.issues_open = !self.issues_shown(f32::from(window.viewport_size().width));
    cx.notify();
  }

  fn issues_shown(&self, window_width: f32) -> bool {
    agent_output::issues_fit(window_width, issues_sidebar::ISSUES_SIDEBAR_WIDTH, (self.issues_open, self.sidebar_open && self.sidebar_available()))
  }

  fn issues_sidebar(&mut self) -> Option<AnyElement> {
    let backlog = self.shown_backlog();
    let project = &self.shown_tab()?.project;
    let issues = backlog.and_then(|backlog| backlog.issues.clone()).unwrap_or_default();
    let input = issues_sidebar::IssuesInput {
      issues: &issues,
      project,
      failure: backlog.and_then(|backlog| backlog.failure.as_deref()),
    };
    Some(issues_sidebar::issues_sidebar(input, &mut self.issues_pane.borrow_mut()))
  }

  fn glide_to_latest(&self, window: &mut Window, cx: &gpui::App) {
    self.agent_pane.borrow().log.glide_to_latest(window, cx);
  }

  fn sidebar_available(&self) -> bool {
    self.shown_preview().is_none() && self.shown_tab().and_then(|tab| self.states.get(tab)).is_some_and(|state| !state.sidebar_off)
  }

  fn shown_preview(&self) -> Option<&unstarted::Read> {
    self.shown_tab().and_then(|tab| self.preview_reads.get(tab))
  }

  fn open_preview(&mut self, project: PathBuf, argument: String) {
    let tab = SagaTab {
      project: project.clone(),
      saga: unstarted::tab_saga(&unstarted::saga_name(Path::new(&argument))),
    };
    if !self.previews.iter().any(|(open, _)| *open == tab) {
      self.previews.push((tab.clone(), argument));
    }
    self.projects = socket::with_requested(&self.projects, vec![project]);
    self.tabs.closed.retain(|closed| *closed != tab);
    self.tabs = unstarted::opened(&self.tabs, tab.clone());
    self.opening = Some(tab);
    if std::mem::take(&mut self.on_log) && !self.first_read.holds_sign_offs() {
      let missed = self.met.missed(&self.asked_now());
      self.unopened.extend(missed);
    }
    self.place = Some(false);
  }

  fn take_asked(&mut self, asked: Vec<launch::Asked>) -> Vec<PathBuf> {
    let mut reread = Vec::new();
    for asked in asked {
      self.all |= asked.all;
      if asked.add {
        self.adding.clone_from(&asked.projects);
        reread.extend(asked.projects.iter().cloned());
      }
      self.projects = socket::with_requested(&self.projects, asked.projects);
      if let Some((project, argument)) = asked.preview {
        reread.push(project.clone());
        self.open_preview(project, argument);
      }
    }
    reread
  }

  fn begin_poll(&mut self, asked: Vec<launch::Asked>, trouble: Option<String>, cx: &mut Context<Self>) -> Vec<PathBuf> {
    if !asked.is_empty() || trouble != self.trouble {
      cx.notify();
    }
    if let Some(parts) = self.parts.as_ref().filter(|_| self.clock.elapsed() >= CLOCK_STEP) {
      self.clock = std::time::Instant::now();
      for part in [&parts.body, &parts.log, &parts.foot] {
        part.update(cx, |_, cx| cx.notify());
      }
      self.tick_tabs(cx);
    }
    if self.worked_read.elapsed() >= glance::WORKED_STEP {
      self.worked_read = std::time::Instant::now();
      self.read_worked(self.at_agents.iter().map(|tab| tab.project.clone()).collect(), cx);
    }
    self.polls_started += 1;
    self.trouble = trouble;
    self.take_asked(asked)
  }

  fn toggle_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
    if self.on_log {
      return;
    }
    if self.sidebar_available() {
      self.sidebar_open = self.log_width(f32::from(window.viewport_size().width)).is_none();
      cx.notify();
    }
  }

  fn status_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    let shown = self.shown_state();
    let event = match shown {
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
    let note = self.shown_preview().map(|read| read.note.as_str());
    let window_width = f32::from(window.viewport_size().width);
    let window = cx.entity();
    let toggled = window.clone();
    let issues = SidebarToggle {
      open: self.issues_shown(window_width),
      on_toggle: Rc::new(move |shown, cx| window.update(cx, |this, cx| this.toggle_issues(shown, cx))),
    };
    let run_log = self.sidebar_available().then(|| SidebarToggle {
      open: self.log_width(window_width).is_some(),
      on_toggle: Rc::new(move |shown, cx| toggled.update(cx, |this, cx| this.toggle_sidebar(shown, cx))),
    });
    let input = status_bar::StatusBarInput {
      glance: self.shown_tab().and_then(|tab| self.glance_line(tab)),
      event,
      note,
      raw: self.raw,
      issues: Some(issues),
      run_log,
    };
    status_bar::status_bar(input, toggle)
  }

  fn sign_off_buttons(&self, cx: &mut Context<Self>) -> Option<(usize, SignOffButtons)> {
    let (tab, sign_off) = self.shown_sign_off()?;
    let window = cx.entity();
    let seen = self.bound(&DialogTarget::Saga)?;
    let on_press: Pressed = Rc::new(move |accept, _, cx| window.update(cx, |this, cx| this.press_seen(seen.clone(), accept, cx)));
    let buttons = SignOffButtons {
      busy: self.busy.contains_key(&tab),
      on_press,
      labels: sign_off::LABELS,
      row: None,
      ringed: self.ring_on(&DialogTarget::Saga),
      accent: AMBER,
    };
    Some((sign_off.number, buttons))
  }

  fn press_other(&mut self, project: PathBuf, filed: Filed, answer: Answer, cx: &mut Context<Self>) {
    if self.others_pressing.is_some() {
      return;
    }
    if !socket::plain_tool(&filed.tool) {
      return;
    }
    let command = sign_off::answer_command(&filed.id, &answer);
    self.meet_requests(&project, std::slice::from_ref(&filed));
    self.others_pressing = Some(filed.id.clone());
    let tool = vec![PathBuf::from(&filed.tool)];
    let label = sign_off::pressed_label(answer.accepts());
    let (tool_name, failed_in) = (filed.tool.clone(), project.clone());
    let press_home = self.press_home.clone();
    cx.spawn(async move |this, cx| {
      let run = async move {
        let filed = socket::pressed_request(socket::project_requests(&project), &command);
        let result = parse::run_with_input(&tool, &project, &command, None);
        socket::record_press(press_home.as_deref(), &project, filed.as_ref(), &command, &result);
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

  fn meet_requests(&mut self, project: &Path, requests: &[Filed]) {
    for filed in requests {
      let asker = questions::Asker::Tool {
        project: project.to_path_buf(),
        tool: filed.tool.clone(),
      };
      self.met.add(asker, &filed.id);
      let tab = SagaTab {
        project: project.to_path_buf(),
        saga: filed.saga.clone(),
      };
      if let Some(run) = self.runs.get(&tab).copied().filter(|_| filed.tool == "saga") {
        self.met.add(questions::Asker::Run { tab, run }, &filed.id);
      }
    }
  }

  fn fold_of(&self, target: &DialogTarget) -> Vec<Filed> {
    let DialogTarget::Request { project, tool, id } = target else { return Vec::new() };
    let line = self.shown_strip().into_iter().find(|row| &row.project == project && &row.filed.tool == tool && &row.filed.id == id);
    line.map(|row| row.requests).unwrap_or_default()
  }

  fn press_batch(&mut self, project: PathBuf, batch: Vec<Filed>, answer: Answer, cx: &mut Context<Self>) {
    let accept = answer.accepts();
    let label = if accept { "Accept all" } else { "Reject all" };
    let Some(first) = batch.first() else { return };
    let presses = socket::batch_presses(&batch, &answer);
    self.meet_requests(&project, &batch);
    let passed = Arc::new(AtomicUsize::new(0));
    self.others_pressing = Some(first.id.clone());
    self.others_batch = Some((socket::Line::of(&project, first), accept, passed.clone(), presses.len()));
    let counted = passed.clone();
    let press_home = self.press_home.clone();
    let run_in = project.clone();
    let run = async move {
      let mut failure = None;
      socket::run_batch(&presses, |(filed, command)| {
        let result = parse::run_with_input(&[PathBuf::from(&filed.tool)], &run_in, command, None);
        socket::record_press(press_home.as_deref(), &run_in, Some(filed), command, &result);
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
          cx.background_executor().timer(PRESS_REDRAW).await;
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
    self.shown_tab().map(|tab| tab.project.clone()).or_else(|| self.watching.first().filter(|_| self.watching.len() == 1).cloned())
  }

  fn shown_strip(&self) -> Vec<StripRow> {
    let mut requests: Vec<(PathBuf, Vec<Filed>)> = self.others.iter().map(|(folder, filed)| (folder.clone(), filed.clone())).collect();
    requests.sort_by(|a, b| a.0.cmp(&b.0));
    socket::strip_rows(&requests)
  }

  fn other_requests(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let project = self.strip_project();
    let strip = self.shown_strip();
    if strip.is_empty() {
      return None;
    }
    let rows = strip.into_iter().enumerate().map(|(index, row)| {
      let window = cx.entity();
      let names_folder = Some(&row.project) != project.as_ref();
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
          busy: self.others_pressing.is_some(),
          on_press,
          labels: row.labels,
          row: Some(usize::MAX / 4 + index),
          accent: BLUE,
          ringed,
        },
      }
    });
    Some(requests::requests_strip(rows.collect(), self.others_failure.clone()))
  }

  fn log_body(&mut self, window_width: f32, cx: &mut Context<Self>) -> AnyElement {
    if self.log.is_empty() || self.trouble.is_some() {
      return self.nothing_drawn();
    }
    let now = lib::local_time::Moment::now();
    self.log_list.borrow_mut().sync(&mut self.log, now.day);
    let started: HashSet<notices::RunKey> = self.listing.iter().filter_map(|(tab, _)| Some(notices::RunKey { tab: tab.clone(), run: *self.runs.get(tab)? })).collect();
    let glances: HashMap<(notices::RunKey, u64), String> = started.iter().filter_map(|key| Some(((key.clone(), self.log.newest(key)?), self.glance_line(&key.tab)?))).collect();
    let window = cx.entity();
    let narrow = window_width < columns::NARROW_WINDOW;
    let (hours, pressing) = (self.log_list.borrow().hours(), window.clone());
    let grid = day_grid::GridInput {
      tally: self.days.tally(),
      shown: self.grid,
      now,
      width: window_width - 2. * log_view::margin(narrow),
      in_log: Rc::new(move |day, hour| hours.contains(&(day, hour))),
      on_press: Rc::new(move |press, _, cx| pressing.update(cx, |this, cx| this.press_grid(press, cx))),
    };
    let input = log_view::LogInput {
      narrow,
      grid,
      live: Rc::new(move |entry| started.contains(&entry.key)),
      glanced: Rc::new(move |entry| glances.get(&(entry.key.clone(), entry.seq)).cloned()),
      on_pick: Rc::new(move |entry, _, cx| window.update(cx, |this, cx| this.open_entry(entry, cx))),
    };
    log_view::log_view(&self.log_list.borrow(), input)
  }

  fn nothing_drawn(&self) -> AnyElement {
    match self.trouble.clone().map_or_else(|| self.empty.clone(), View::Refused) {
      View::Refused(reason) => message::refused(&reason),
      _ if self.first_read.loading().is_some() => {
        let text = self.first_read.loading().unwrap_or_default();
        message::loading(text, tabs::bar_share(self.first_read.read, self.first_read.total))
      }
      View::NotFound => message::centered(SEARCH_PATH, MUTED, String::from("Saga not found")),
      View::NoSaga | View::Saga { .. } => message::centered(SEARCH_PATH, MUTED, String::from("nothing has happened yet")),
    }
  }

  fn body(&self, window_width: f32, strip: &mut Option<AnyElement>, toasts: &mut Option<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
    let (view, failure) = match self.shown_state() {
      Some(Project { view: Some(view), failure, .. }) => (view.clone(), failure.clone()),
      Some(_) => return div().flex_1().into_any_element(),
      None => return self.nothing_drawn(),
    };
    let view = self.trouble.clone().map_or(view, View::Refused);
    let asked = self.sign_off_buttons(cx);
    let (status, current, state) = match view {
      View::NotFound | View::NoSaga => return message::centered(SEARCH_PATH, MUTED, String::from("Saga not found")),
      View::Refused(_) if self.raw && self.shown_preview().is_some() => {
        return self.shown_preview().map(|read| raw_view::raw_shown(&read.raw, &mut self.shown_pane.borrow_mut())).unwrap_or_else(|| div().into_any_element());
      }
      View::Refused(reason) if self.shown_preview().is_some() => return message::refused_under(icons::TRIANGLE_PATH, &reason, true),
      View::Refused(reason) => {
        let Some((_, buttons)) = asked else {
          let close = (self.tabs.tabs.len() > 1).then(|| Rc::new(cx.listener(|this, _, _, cx| this.close_shown(cx))) as Clicked);
          return message::unreadable(&reason, close);
        };
        return message::refused_with_buttons(&reason, &buttons, failure);
      }
      View::Saga { status, current, state } => (status, current, state),
    };
    let complete = state.complete();
    let asking = asked.as_ref().map(|(number, _)| *number);
    let mut lazy = self.lazy.borrow_mut();
    let screens = self.shown_state().map_or(&[][..], |state| state.screens.as_slice());
    let list = self.list_width(window_width);
    let widths = Widths { window: window_width, list };
    let columns = lazy.sync_saga(&status, asking, screens, self.shown_preview().is_some(), widths, cx);
    let row_buttons: HashMap<usize, SignOffButtons> = asked.into_iter().map(|(number, buttons)| (number, SignOffButtons { row: Some(number), ..buttons })).collect();
    let chaptered = lazy.rows.iter().any(|row| matches!(row, list_rows::ListRow::Header(_)));
    let selected = self.shown_tab().and_then(|tab| self.selected.get(tab).copied());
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
    let glide = self.need_glide(cx);
    let entity = cx.entity().downgrade();
    let fold: chapter_row::Fold = std::rc::Rc::new(move |round, _, cx| {
      let _ = entity.update(cx, |this, cx| {
        this.lazy.borrow_mut().fold(round);
        cx.notify();
      });
    });
    let open = opening_text(cx);
    let active_number = parse::active_number(&status, complete);
    let band_opened = lazy.texts.contains(&TextAt::Band(active_number));
    let shown_tab = self.shown_tab();
    let going = shown_tab.map_or(TabState::Quiet, |tab| self.going(tab));
    let pulses: HashMap<usize, gpui::Rgba> = self
      .pulses
      .iter()
      .filter(|((tab, _), _)| Some(tab) == shown_tab)
      .filter_map(|((_, number), at)| Some((*number, animation::pass_pulse(at.elapsed())?)))
      .collect();
    let opens = screens.iter().map(|(number, _)| (*number, screen_opener(*number, cx))).collect();
    let drawn = chapter_row::Drawn {
      buttons: row_buttons,
      opens,
      pulses,
      chaptered,
      selected,
      columns,
      going,
      glide,
      fold,
      opened: lazy.texts.clone(),
      open: open.clone(),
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
      active: active_number,
      mark: parse::active_mark(&status, complete),
      going,
      failure,
      opened: band_opened,
      open,
    };
    let key = |text: &str| columns::measure(cx, text, 14., gpui::FontWeight::NORMAL);
    let band = band::band_view(band, &self.band, columns, &key);
    if let Some(read) = self.shown_preview() {
      let header = header::preview_header(&status, read.header.clone()).into_any_element();
      let body = if self.raw { raw_view::raw_shown(&read.raw, &mut self.shown_pane.borrow_mut()) } else { area.into_any_element() };
      return saga_view::saga_view(header, strip.take(), body, div(), toasts.take());
    }
    if self.raw {
      let run = self.shown_state().and_then(|shown| shown.agent.as_ref()).map(|agent| &agent.run);
      let said = current.as_ref().map_or("complete", |current| current.printed.as_str());
      let kept = self.shown_tab().map(|tab| self.past_shown(tab, &status.chapters, parse::active_number(&status, complete))).unwrap_or_default();
      let past: Vec<std::sync::Arc<agent_output::AgentRun>> = kept.iter().map(|kept| kept.run.clone()).collect();
      let raw = raw_view::raw_view(said, &past, run, &mut self.raw_pane.borrow_mut());
      let header = header::header(&status, state, going, self.hold_button(cx));
      return saga_view::saga_view(header, strip.take(), raw, div(), toasts.take());
    }
    saga_view::saga_view(header::header(&status, state, going, self.hold_button(cx)), strip.take(), area, band, toasts.take())
  }

  fn list_width(&self, window_width: f32) -> f32 {
    let issues = if self.issues_shown(window_width) { issues_sidebar::ISSUES_SIDEBAR_WIDTH } else { 0. };
    window_width - issues - self.log_width(window_width).unwrap_or_default()
  }

  fn log_width(&self, window_width: f32) -> Option<f32> {
    let issues_width = if self.issues_shown(window_width) { issues_sidebar::ISSUES_SIDEBAR_WIDTH } else { 0. };
    let (_, width) = agent_output::columns(window_width - issues_width);
    Some(width).filter(|width| self.sidebar_open && self.sidebar_available() && *width > 0.)
  }

  fn agent_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
    let width = self.log_width(f32::from(window.viewport_size().width))?;
    let tab = self.shown_tab()?;
    let state = self.states.get(tab)?;
    let past = match state.view.as_ref() {
      Some(View::Saga { status, state: lifecycle, .. }) => self.past_shown(tab, &status.chapters, parse::active_number(status, lifecycle.complete())),
      _ => Vec::new(),
    };
    let now = epoch_millis();
    let time = state.agent.as_ref().map(|agent| &agent.run).map(|run| {
      let seconds = agent_output::seconds_since(run, now);
      agent_output::top_bar_time(run, seconds, &parse::ago(seconds))
    });
    let mut pane = self.agent_pane.borrow_mut();
    if pane.tab.as_ref() != Some(tab) {
      *pane = AgentPane { tab: Some(tab.clone()), ..AgentPane::new() };
    }
    pane.log.sync(&past, state.agent.as_ref());
    pane.log.follow(window, cx);
    let chosen = self.selected.get(tab).copied();
    let none_kept = chosen.filter(|_| state.agent.is_none()).map(sidebar::no_kept_run);
    let entity = cx.entity();
    let clicked: Clicked = Rc::new(move |_, shown, cx| entity.update(cx, |this, cx| this.glide_to_latest(shown, cx)));
    let latest = (state.agent.is_some() && !pane.log.at_latest()).then(|| pill::latest_pill(clicked));
    let input = SidebarInput {
      run: state.agent.as_ref().map(|agent| &*agent.run),
      failure: state.agent_failure.as_deref(),
      width,
      time,
      none_kept,
      latest,
      fade: scroll_fade::fade_height(f32::from(self.lazy.borrow().scroll.view().size.height)),
      opened: state.agent.as_ref().is_some_and(|agent| self.lazy.borrow().texts.contains(&TextAt::Run(agent.run.step))),
      open: opening_text(cx),
    };
    Some(agent_sidebar::agent_sidebar(input, &pane.log, &|text| columns::measure(cx, text, 14., gpui::FontWeight::NORMAL)))
  }
}

impl Render for SagaWindow {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    animation::tick(std::time::Instant::now());
    if self.animates() {
      animation::keep_moving(cx.entity_id(), window);
    }
    if let Some(launching) = self.launching.as_mut() {
      if let Some(line) = launching.frame() {
        println!("{}", line);
      }
      if launching.waiting() {
        window.refresh();
      }
    }
    if let Some(shown) = self.shown_tab() {
      self.notices = notices::acknowledged(&self.notices, shown);
    }
    let height = f32::from(self.list().view().size.height);
    if height != self.height {
      self.height = height;
      self.place = Some(false);
    }
    self.ring = focus::ring_kept(&focus::focus_order(&self.focus_pairs()), self.ring.as_ref()).filter(|_| self.ring_stands());
    let place = self.place.take().filter(|_| !self.on_log);
    if self.going.is_some() {
      cx.on_next_frame(window, |this, window, cx| this.arrive(window, cx));
    } else if let Some(smooth) = place {
      cx.on_next_frame(window, move |this, window, cx| this.place_list(smooth, window, cx));
    }
    let mut shown = div()
      .size_full()
      .flex()
      .flex_col()
      .bg(rgb(BACKGROUND))
      .font_family(style::SANS_FAMILY)
      .font_features(style::tabular_figures())
      .text_color(rgb(TEXT))
      .text_size(px(14.))
      .line_height(px(14. * LINE_RATIO));
    let parts = self.parts.get_or_insert_with(|| Parts::new(cx)).clone();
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
      .on_action(cx.listener(|this, _: &CloseShortcuts, _, cx| this.close_dialogs(cx)));
    if self.viewing.is_some() {
      shown = shown
        .on_action(cx.listener(|this, _: &PreviousScreen, _, cx| this.act_on_screen(viewer::Act::Step(-1), cx)))
        .on_action(cx.listener(|this, _: &NextScreen, _, cx| this.act_on_screen(viewer::Act::Step(1), cx)));
    } else {
      shown = shown
        .on_action(cx.listener(|this, _: &ToggleSwitcher, _, cx| this.toggle_switcher(cx)))
        .on_action(cx.listener(|this, _: &SwitcherUp, window, cx| this.arrow(true, true, window, cx)))
        .on_action(cx.listener(|this, _: &SwitcherDown, window, cx| this.arrow(false, true, window, cx)))
        .on_action(cx.listener(|this, _: &SwitcherPick, _, cx| this.confirm(cx)))
        .on_action(cx.listener(|this, _: &SignOffFocus, window, cx| this.move_sign_off_focus(false, window, cx)))
        .on_action(cx.listener(|this, _: &SignOffFocusBack, window, cx| this.move_sign_off_focus(true, window, cx)));
    }
    let keys = focus::window_keys(self.viewing.is_some() || self.switcher.is_some() || self.signing.is_some(), self.showing_shortcuts);
    if keys.sign_off {
      shown = shown.on_action(cx.listener(|this, _: &OpenSignOff, _, cx| this.open_sign_off(cx)));
    }
    if keys.window {
      shown = shown
        .on_action(cx.listener(|this, _: &StepUp, window, cx| this.arrow(true, false, window, cx)))
        .on_action(cx.listener(|this, _: &StepDown, window, cx| this.arrow(false, false, window, cx)))
        .on_action(cx.listener(|this, _: &PreviousTab, _, cx| this.show_tabs(tabs::stepped(&this.tabs, -1), cx)))
        .on_action(cx.listener(|this, _: &NextTab, _, cx| this.show_tabs(tabs::stepped(&this.tabs, 1), cx)))
        .on_action(cx.listener(|this, _: &MoveTabLeft, _, cx| this.move_tabs(tabs::moved(&this.tabs, -1), cx)))
        .on_action(cx.listener(|this, _: &MoveTabRight, _, cx| this.move_tabs(tabs::moved(&this.tabs, 1), cx)))
        .on_action(cx.listener(|this, _: &FirstTab, _, cx| this.show_tabs(tabs::ended(&this.tabs, false), cx)))
        .on_action(cx.listener(|this, _: &LastTab, _, cx| this.show_tabs(tabs::ended(&this.tabs, true), cx)))
        .on_action(cx.listener(|this, _: &CloseTab, _, cx| this.close_shown(cx)))
        .on_action(cx.listener(|this, _: &PageDown, window, cx| this.page(1., window, cx)))
        .on_action(cx.listener(|this, _: &PageUp, window, cx| this.page(-1., window, cx)))
        .on_action(cx.listener(|this, _: &ShowShortcuts, _, cx| this.show_shortcuts(true, cx)))
        .on_action(cx.listener(|this, _: &GoToActive, _, cx| this.go_to_active(cx)))
        .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)))
        .on_action(cx.listener(|this, _: &ToggleIssues, window, cx| this.toggle_issues(window, cx)))
        .on_action(cx.listener(|this, _: &JumpToLatest, window, cx| this.glide_to_latest(window, cx)));
    }
    let tabs = cached(&parts.tabs, |style| style.flex_none().w_full().h(px(style::TOP_BAR_HEIGHT)));
    let body = cached(&parts.body, |style| style.flex_1().min_w(px(0.)).h_full());
    let window_width = f32::from(window.viewport_size().width);
    let issues = (self.issues_shown(window_width) && self.shown_tab().is_some()).then(|| cached(&parts.issues, |style| style.flex_none().h_full().w(px(issues_sidebar::ISSUES_SIDEBAR_WIDTH))));
    let log = self.log_width(window_width).map(|width| cached(&parts.log, |style| style.flex_none().h_full().w(px(width))));
    let foot = (!self.on_log).then(|| cached(&parts.foot, |style| style.flex_none().w_full().h(px(style::FOOT_HEIGHT))));
    for (part, showing) in [(&parts.issues, issues.is_some()), (&parts.log, log.is_some()), (&parts.foot, foot.is_some())] {
      if !showing {
        moving::forget(&part.read(cx).marks);
      }
    }
    let columns = div().flex_1().w_full().min_h(px(0.)).flex().children(issues).child(body).children(log);
    shown = shown.relative().child(parts.under.clone()).child(tabs).child(columns).children(foot).child(parts.moving.clone());
    let open = self.showing_shortcuts || self.switcher.is_some() || self.signing.is_some() || self.viewing.is_some();
    self.dialog_shown = self.dialog_shown.filter(|_| open).or_else(|| open.then(std::time::Instant::now));
    let opacity = self.dialog_shown.map_or(1., |at| animation::dialog_opacity(animation::dialog_fade_share(at.elapsed())));
    let window_entity = cx.entity();
    let on_close: Close = Rc::new(move |_, cx| window_entity.update(cx, |this, cx| this.close_dialogs(cx)));
    if self.showing_shortcuts {
      shown = shown.child(shortcuts::shortcuts_dialog(keybindings::shortcuts(), shortcuts::legend(), opacity, on_close.clone()));
    }
    if let Some(selected) = self.switcher {
      let rows = tabs::switcher_rows(&self.listing)
        .into_iter()
        .map(|tab| SwitcherRow {
          folder: tabs::tab_name(&tab.project),
          going: self.going(&tab),
          name: tab.saga,
        })
        .collect();
      shown = shown.child(switcher::switcher_dialog(rows, selected, opacity, on_close.clone()));
    }
    if let Some(Signing { target, focus, .. }) = self.signing.clone()
      && let Some((mut title, mut lines, labels)) = self.dialog_view(&target)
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
      let on_press: Pressed = Rc::new(move |accept, _, cx| window.update(cx, |this, cx| this.press_dialog(accept, cx)));
      let buttons = SignOffButtons {
        busy: false,
        on_press,
        labels,
        row: None,
        accent: BLUE,
        ringed: None,
      };
      let source = sign_off::dialog_source(&target, self.dialog_sign_off(&target).map(|(tab, _)| tab).as_ref());
      let dialog = SignOffDialog {
        title,
        source,
        lines,
        listed,
        note,
        facts,
        screens: self.dialog_screens(&target, cx),
        focus,
        buttons,
        hint: sign_off::dialog_hint(labels, focus),
      };
      shown = shown.child(components::sign_off::sign_off_dialog(dialog, opacity, on_close));
    }
    if let Some(viewing) = &self.viewing {
      let window = cx.entity();
      let on_act: viewer::OnAct = Rc::new(move |act, _, cx| window.update(cx, |this, cx| this.act_on_screen(act, cx)));
      shown = shown.child(viewer::viewer(viewing, opacity, on_act));
    }
    shown
  }
}

fn screen_opener(number: usize, cx: &mut Context<SagaWindow>) -> screens::Open {
  let window = cx.entity();
  Rc::new(move |place, _, cx| window.update(cx, |this, cx| this.open_screen(number, place, cx)))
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
  let output = system::command(Path::new("git"), project).and_then(|mut git| git.args(arguments).output().ok());
  output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default()
}

const VIEWABLE: [(&str, &[u8]); 3] = [("png", b"\x89PNG\r\n\x1a\n"), ("jpg", b"\xff\xd8\xff"), ("jpeg", b"\xff\xd8\xff")];

const SNAPSHOT_LIMIT: u64 = 64 * 1024 * 1024;

const PRESS_REDRAW: std::time::Duration = std::time::Duration::from_millis(80);

fn image_snapshot(path: &Path) -> Option<PathBuf> {
  use std::io::{Read, Write};
  let kind = path.extension()?.to_string_lossy().to_lowercase();
  let (_, magic) = VIEWABLE.iter().find(|(name, _)| *name == kind)?;
  let mut source = system::opened_itself(path).ok()?;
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
  let mut copy = system::created_private(&snapshot).ok()?;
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
        system::open(snapshot.as_os_str());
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

fn epoch_millis() -> u64 {
  std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default()
}

async fn land_issues(window: gpui::WeakEntity<SagaWindow>, landing: std::sync::mpsc::Receiver<(PathBuf, parse::Run)>, cx: &mut gpui::AsyncApp) {
  let landing = std::sync::Arc::new(std::sync::Mutex::new(landing));
  loop {
    let receiver = landing.clone();
    let next = cx.background_executor().spawn(async move { receiver.lock().ok().and_then(|found| found.recv().ok()) }).await;
    let Some((project, run)) = next else { break };
    let landed = |window: &mut SagaWindow, cx: &mut Context<SagaWindow>| {
      let backlog = issues::backlog_after(window.backlogs.get(&project), run);
      window.backlogs.insert(project, backlog);
      cx.notify();
    };
    if window.update(cx, landed).is_err() {
      break;
    }
  }
}

async fn next_batch(batches: &watch::Batches, cx: &mut gpui::AsyncApp) -> Option<watch::Batch> {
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

  /// The projects whose sagas did something new.
  fn hear(&mut self, results: &[Polled], heard: &[HeardPoll]) -> HashSet<PathBuf> {
    let names: HashMap<(&Path, &str), &str> = results
      .iter()
      .flat_map(|(project, listed)| listed.iter().flatten().map(move |(saga, view, _)| (project, saga, view)))
      .filter_map(|(project, saga, view)| match view {
        View::Saga { status, .. } => Some(((project.as_path(), saga.name.as_str()), status.name.as_str())),
        _ => None,
      })
      .collect();
    let mut news = HashSet::new();
    for (key, events) in heard.iter().filter_map(|(_, reads)| reads.as_ref()).flatten() {
      let name = names.get(&(key.tab.project.as_path(), key.tab.saga.as_str())).copied().filter(|name| !name.is_empty());
      if self.log.hear(key, name.unwrap_or(&key.tab.saga), events.as_deref().unwrap_or_default()) {
        news.insert(key.tab.project.clone());
      }
    }
    news
  }

  fn polled(&mut self, (results, heard): (Vec<Polled>, Vec<HeardPoll>), open: Vec<PathBuf>, started: u64, cx: &mut Context<Self>) {
    let mut found = tabs::unwatched(&self.tabs, &open);
    let added_read = self.adding.iter().all(|added| results.iter().any(|(project, _)| project == added));
    self.watching = open;
    let notice_polls = notices::notice_polls(&results);
    let news = self.hear(&results, &heard);
    self.read_days(&news, cx);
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
    for (tab, _) in &self.previews {
      let listed = Listed {
        name: tab.saga.clone(),
        lifecycle: Lifecycle::User,
        run: 0,
      };
      match found.iter_mut().find(|(project, _)| *project == tab.project) {
        Some((_, names)) => names.push(listed),
        None => found.push((tab.project.clone(), vec![listed])),
      }
      if let Some(read) = self.preview_reads.get(tab) {
        views.push((tab.clone(), read.view.clone(), SignOffs::default()));
      }
    }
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
    still.retain(|(tab, _)| Some(tab) != self.opening.as_ref() && !self.adding.contains(&tab.project));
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
      self.on_log = false;
    }
    if added_read && let Some(index) = tabs::added_tab(&self.tabs.tabs, &std::mem::take(&mut self.adding)) {
      self.tabs.shown = index;
      self.on_log = false;
    }
    if self.tabs.tabs.get(self.tabs.shown) != was_shown.as_ref() {
      self.place = Some(false);
    }
    self.on_log |= self.tabs.tabs.is_empty() && self.opening.is_none();
    let shown = self.shown_tab().cloned();
    let event = notices::Event::Poll {
      polls: &notice_polls,
      heard: &heard,
      muted: &self.muted,
      shown: shown.as_ref(),
    };
    let (seen, noticed) = notices::notice(&self.notices, &event);
    self.notices = seen;
    let now = std::time::Instant::now();
    for toast in noticed.toasts.into_iter().filter(|_| !self.on_log) {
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
        failure: None,
        agent: None,
        agent_failure: None,
        sidebar_off: false,
        screens: Vec::new(),
      });
      state.sign_off = waiting.sign_off;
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
    self.meet_agents(cx);
    self.open_new_sign_off(cx);
    cx.notify();
  }

  fn asked_now(&self) -> Vec<questions::Asked> {
    let run_of = |tab: &SagaTab| self.runs.get(tab).copied().unwrap_or_default();
    let mut now = Vec::new();
    for tab in &self.tabs.tabs {
      let sign_off = self.states.get(tab).and_then(|state| state.sign_off.as_ref());
      now.extend(sign_off.map(|sign_off| questions::asked_by_run(tab, run_of(tab), sign_off)));
    }
    let others: Vec<(PathBuf, Vec<Filed>)> = self.others.iter().map(|(project, filed)| (project.clone(), filed.clone())).collect();
    now.extend(questions::asked_by_requests(&others));
    now
  }

  fn open_new_sign_off(&mut self, cx: &mut Context<Self>) {
    if self.on_log || self.first_read.holds_sign_offs() {
      return;
    }
    self.met.keep(&self.runs, &tabs::known(&self.tabs), |project| self.others.contains_key(project));
    let Some(opened) = self.met.next(&self.asked_now()) else { return };
    if self.signing.is_some() {
      return;
    }
    if let Some(index) = opened.tab().and_then(|tab| self.tabs.tabs.iter().position(|shown| shown == tab)) {
      self.tabs.shown = index;
    }
    self.open_dialog(opened.target.clone(), sign_off::OPENING_FOCUS, cx);
    if self.signing.is_some() {
      self.met.add(opened.asker, &opened.id);
      if let DialogTarget::Request { project, .. } = &opened.target {
        self.meet_requests(project, &self.fold_of(&opened.target));
      }
    }
  }
}

fn read_preview(sagas: &[PathBuf], project: &Path, argument: &str) -> unstarted::Read {
  let [show, inputs, marks] = unstarted::commands(argument).map(|words| parse::run(sagas, project, &words));
  let global = unstarted::global_folder(env::var_os("XDG_CONFIG_HOME").as_deref(), env::var_os("HOME").as_deref());
  unstarted::read(project, argument, global.as_deref(), unstarted::Printed { show, inputs, marks })
}

fn opened_tab(sagas: &[PathBuf], projects: &[PathBuf], launching: &tabs::Launching) -> Result<SagaTab, String> {
  let list = |project: &PathBuf| (project.clone(), parse::output(parse::run(sagas, project, &parse::list_command())).map(|(_, text)| tabs::listed(&text)).unwrap_or_default());
  let tab = tabs::launched_tab(&projects.iter().map(list).collect::<Vec<_>>(), &launching.saga)?;
  let Some(row) = launching.show else { return Ok(tab) };
  let asked = ["status", "--steps", "--saga", &tab.saga].map(String::from);
  let refusal = |view| if let View::Refused(reason) = view { reason } else { String::from("Saga not found") };
  let (_, status) = parse::output(parse::run(sagas, &tab.project, &asked)).map_err(refusal)?;
  tabs::listed_row(&status, row).map_err(|refused| format!("{} {}", tab.saga, refused))?;
  Ok(tab)
}

fn main() {
  #[cfg(windows)]
  system::attach_console();
  let args: Vec<String> = env::args().skip(1).collect();
  if matches!(args.iter().map(String::as_str).collect::<Vec<_>>().as_slice(), ["--version"] | ["-v"]) {
    println!("saga-window {}", saga_format::version::build_version(option_env!("SAGA_VERSION")));
    return;
  }
  let launch = match tabs::launch(&system::entered(args)) {
    Ok(launch) => launch,
    Err(refused) => {
      eprintln!("{}", refused);
      exit(2);
    }
  };
  let all = launch.all;
  let launching = launch.tab.map(|saga| tabs::Launching::new(saga, launch.show));
  let projects: Vec<PathBuf> = launch.projects.iter().map(|project| system::resolved(project)).collect();
  let previewing = launch.preview.clone().map(|argument| (projects[0].clone(), argument));
  let sagas = system::sagas();
  let opening = match launching.as_ref().map(|launching| opened_tab(&sagas, &projects, launching)).transpose() {
    Ok(opening) => opening,
    Err(refused) => {
      eprintln!("{}", refused);
      exit(2);
    }
  };
  if launch.add && system::added(&projects) {
    return;
  }
  let system::Shared { received, link, socket } = system::shared(launch.socket, all, &projects, previewing.as_ref().map(|(project, argument)| (project.as_path(), argument.as_str())), opening.is_some());
  let (player, warning) = sound::configured_player(env::var_os("XDG_CONFIG_HOME").as_deref(), env::var_os("HOME").as_deref());
  if let Some(line) = warning {
    eprintln!("{}", line);
  }
  let (smoothing, warning) = smoothing::configured_smoothing(env::var_os("XDG_CONFIG_HOME").as_deref(), env::var_os("HOME").as_deref());
  if let Some(line) = warning {
    eprintln!("{}", line);
  }
  let (shortcuts_on_start, warning) = start_shortcuts::configured_shortcuts(env::var_os("XDG_CONFIG_HOME").as_deref(), env::var_os("HOME").as_deref());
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

  system::before_window();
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
      inactive_frame_interval: None,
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
        let batches = system::start_watcher(link, set_receiver);
        cx.spawn(async move |this, cx| {
          let mut cache: HashMap<PathBuf, (Polled, HeardPoll)> = HashMap::new();
          let mut inputs: Inputs = HashMap::new();
          let mut changed: HashSet<PathBuf> = HashSet::new();
          let mut woken = true;
          let mut issues_read: HashMap<PathBuf, u64> = HashMap::new();
          let mut discovering: HashSet<PathBuf> = HashSet::new();
          let mut first = true;
          loop {
            let (asked, senders): (Vec<launch::Asked>, Vec<system::Reply>) = received.try_iter().unzip();
            let added = |window: &mut SagaWindow, cx: &mut Context<SagaWindow>| {
              let reread = window.begin_poll(asked, system::trouble(), cx);
              (
                window.all,
                window.projects.clone(),
                window.polls_started,
                window.selected.clone(),
                window.previews.clone(),
                window.preview_reads.keys().cloned().collect::<HashSet<SagaTab>>(),
                reread,
              )
            };
            let Ok((all, given, started, selected, previews, previews_read, reread)) = this.update(cx, added) else { break };
            changed.extend(reread);
            system::answer(senders);
            let registry = projects::registry_under(env::var_os("XDG_STATE_HOME").as_deref(), env::var_os("HOME").as_deref());
            let registered = registry.filter(|_| all).and_then(|path| Some(projects::shown_projects(&path, &fs::read(&path).ok()?, &env::temp_dir()))).unwrap_or_default();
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
            let now = epoch_millis();
            let backlog_reads = tabs::issue_reads(&reading, &mut issues_read, now);
            let sagas = polled_sagas.clone();
            let issue_sagas = sagas.clone();
            let issues_landing = tabs::read_apart(backlog_reads, move |project| parse::run(&issue_sagas, project, &[String::from("issues")]));
            let issues_window = this.clone();
            cx.spawn(async move |cx| land_issues(issues_window, issues_landing, cx).await).detach();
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
            let preview_reading: Vec<(SagaTab, String)> = previews.into_iter().filter(|(tab, _)| reading.contains(&tab.project) || !previews_read.contains(tab)).collect();
            let preview_sagas = sagas.clone();
            let read_previews: Vec<(SagaTab, unstarted::Read)> = cx
              .background_executor()
              .spawn(async move {
                preview_reading
                  .into_iter()
                  .map(|(tab, argument)| {
                    let read = read_preview(&preview_sagas, &tab.project, &argument);
                    (tab, read)
                  })
                  .collect()
              })
              .await;
            let read_features: Vec<(PathBuf, parse::Run)> = cx
              .background_executor()
              .spawn(async move {
                let features = [String::from("status"), String::from("--features")];
                reading.iter().map(|project| (project.clone(), parse::run(&sagas, project, &features))).collect()
              })
              .await;
            let preview_watches: Vec<(PathBuf, Vec<PathBuf>, Vec<PathBuf>)> = read_previews.iter().map(|(tab, read)| (tab.project.clone(), read.files.clone(), read.folders.clone())).collect();
            if let Some(home) = socket::state_home() {
              for ((project, _), _) in &fresh {
                let listed: Vec<PathBuf> = inputs.iter().filter(|((owner, _), _)| owner == project).flat_map(|(_, paths)| paths.clone()).collect();
                let previewed = || preview_watches.iter().filter(|(owner, _, _)| owner == project);
                let files = previewed().flat_map(|(_, files, _)| files.clone());
                let folders: Vec<PathBuf> = previewed().flat_map(|(_, _, folders)| folders.clone()).collect();
                let listed: Vec<PathBuf> = listed.into_iter().chain(files).collect();
                let mut wanted = watch::project_watches(&home, project, &listed);
                wanted.extend(folders.into_iter().map(|folder| Wanted { folder, name: None }));
                let _ = watch_sets.send((project.clone(), wanted));
              }
            }
            let results = tabs::replayed(&mut cache, &open);
            let everything = open.clone();
            let settled = |window: &mut SagaWindow, cx: &mut Context<SagaWindow>| {
              for (tab, read) in read_previews {
                if window.previews.iter().any(|(open, _)| *open == tab) {
                  window.preview_reads.insert(tab, read);
                }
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
              window.others = open.iter().map(|project| (project.clone(), socket::project_requests(project))).collect();
              window.others_failure = window.others_failure.take().filter(|_| window.others_pressing.is_some());
              window.first_read = window.first_read.settle();
              window.polled(results, open, started, cx);
              window.close_stale_dialog(cx);
              let (late, senders): (Vec<launch::Asked>, Vec<system::Reply>) = received.try_iter().unzip();
              let reread = window.take_asked(late);
              system::answer(senders);
              window.check_build();
              reread
            };
            let Ok(reread) = this.update(cx, settled) else { break };
            changed.extend(reread);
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
        let mut shown = SagaWindow {
          launching,
          on_log: opening.is_none(),
          opening,
          all,
          socket,
          projects,
          layout_file: layout_file.clone(),
          layout: layout.clone(),
          player: player.clone(),
          showing_shortcuts: shortcuts_on_start && system::trouble().is_none(),
          sagas: sagas.clone(),
          executable: executable.clone(),
          started_build,
          press_home: socket::state_home(),
          ..SagaWindow::blank(focus)
        };
        if let Some((project, argument)) = previewing.clone() {
          shown.open_preview(project, argument);
        }
        shown.follow_focus(window, cx);
        shown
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
  fn a_step_waiting_on_the_user_is_the_one_centered() {
    let status = parse::parse_status("Crush\n  passed  22. Write the contract\n  active  23. Show the user the design\n    asks     sign-off 91b7\n  locked  24. Review the tests\n");

    assert_eq!(centered_index(&status.chapters), Some(1));
  }

  #[test]
  fn the_shortcuts_dialog_lists_ctrl_enter() {
    assert!(keybindings::shortcuts().iter().any(|shortcut| shortcut.keys == "Ctrl+Enter"));
  }

  fn asking(cx: &mut gpui::TestAppContext, sagas: PathBuf) -> gpui::Entity<SagaWindow> {
    use gpui::AppContext;
    cx.new(|cx| {
      let tab = fixtures::tab("/p", "plan");
      let mut window = SagaWindow {
        sagas: vec![sagas],
        ..SagaWindow::blank(cx.focus_handle())
      };
      window.runs.insert(tab.clone(), 7);
      window.tabs.tabs.push(tab.clone());
      window.show_tabs(window.tabs.clone(), cx);
      window.first_read = tabs::FirstRead { read: 1, total: 1, settled: true };
      window.open_new_sign_off(cx);
      let state = Project {
        view: None,
        event: None,
        sign_off: Some(fixtures::review_sign_off()),
        failure: None,
        agent: None,
        agent_failure: None,
        sidebar_off: false,
        screens: Vec::new(),
      };
      window.states.insert(tab, state);
      window
    })
  }

  fn filed(tool: &str) -> Filed {
    Filed {
      id: String::from("r1"),
      tool: String::from(tool),
      kind: String::from("changed"),
      title: String::from("a change"),
      detail: String::new(),
      saga: String::new(),
    }
  }

  fn opens_one_dialog(window: &gpui::Entity<SagaWindow>, cx: &mut gpui::TestAppContext) -> [bool; 2] {
    window.update(cx, |window, cx| {
      window.busy = Busy::new();
      window.open_new_sign_off(cx);
      let first = window.signing.is_some();
      window.signing = None;
      window.open_new_sign_off(cx);
      [first, window.signing.is_some()]
    })
  }

  #[gpui::test]
  fn a_window_asked_for_every_project_watches_every_project_from_then_on(cx: &mut gpui::TestAppContext) {
    let window = asking(cx, PathBuf::from("/no/such/saga"));
    let asked = |all: bool| launch::Asked { all, ..launch::Asked::default() };

    let watches = window.update(cx, |window, _| {
      [false, true, false].map(|all| {
        window.take_asked(vec![asked(all)]);
        window.all
      })
    });

    assert_eq!(watches, [false, true, true]);
  }

  #[gpui::test]
  fn a_failed_press_on_a_row_opens_no_dialog_when_an_older_read_still_shows_the_question(cx: &mut gpui::TestAppContext) {
    let window = asking(cx, PathBuf::from("/no/such/saga"));

    window.update(cx, |window, cx| {
      let seen = Opened {
        tab: fixtures::tab("/p", "plan"),
        run: 7,
        sign_off: fixtures::review_sign_off(),
      };
      window.press_seen(seen, true, cx);
    });
    cx.run_until_parked();

    let failed = window.read_with(cx, |window, _| window.states[&fixtures::tab("/p", "plan")].failure.is_some());
    assert_eq!((failed, opens_one_dialog(&window, cx)), (true, [false, false]));
  }

  #[gpui::test]
  fn a_question_no_one_pressed_opens_its_dialog_once(cx: &mut gpui::TestAppContext) {
    let window = asking(cx, PathBuf::from("/no/such/saga"));

    assert_eq!(opens_one_dialog(&window, cx), [true, false]);
  }

  #[gpui::test]
  fn a_failed_press_on_a_strip_row_opens_no_dialog_for_that_request(cx: &mut gpui::TestAppContext) {
    let window = asking(cx, PathBuf::from("/no/such/saga"));

    window.update(cx, |window, cx| {
      window.states.clear();
      window.others.insert(PathBuf::from("/p"), vec![filed("no-such-tool")]);
      let target = DialogTarget::Request {
        project: PathBuf::from("/p"),
        tool: String::from("no-such-tool"),
        id: String::from("r1"),
      };
      window.press_request(&target, true, cx);
    });
    cx.run_until_parked();

    let failed = window.read_with(cx, |window, _| window.others_failure.is_some());
    assert_eq!((failed, opens_one_dialog(&window, cx)), (true, [false, false]));
  }

  fn pressed_on_a_row(cx: &mut gpui::TestAppContext, folder: &Path, script: &str, accept: bool) -> bool {
    let window = asking(cx, fixtures::program(folder, script));
    let tab = SagaTab {
      project: folder.to_path_buf(),
      ..fixtures::tab("/p", "plan")
    };

    let opened = window.update(cx, |window, cx| {
      let state = window.states.remove(&fixtures::tab("/p", "plan")).unwrap();
      window.states.insert(tab.clone(), state);
      window.runs.insert(tab.clone(), 7);
      window.tabs.tabs = vec![tab.clone()];
      let sign_off = fixtures::review_sign_off();
      window.press_seen(Opened { tab, run: 7, sign_off }, accept, cx);
      window.signing.is_some()
    });
    cx.run_until_parked();
    opened
  }

  fn opened_on(folder: &Path, steps: &str) -> Result<SagaTab, String> {
    let sagas = fixtures::program(folder, &format!("#!/bin/sh\ncase \"$2\" in --list) echo 'plan running run 7' ;; *) {} ;; esac\n", steps));
    let launching = tabs::Launching::new(String::from("plan"), Some(tabs::Row::Step(9)));
    opened_tab(&[sagas], &[folder.to_path_buf()], &launching)
  }

  #[test]
  fn a_saga_that_can_not_be_read_opens_with_the_reason_and_not_as_a_missing_row() {
    let folder = fixtures::socket_folder("opened-on");

    let refused = opened_on(&folder, "echo 'no chapter or saga tdd' >&2; exit 2");
    let missing = opened_on(&folder, "printf 'Plan\\n  active  1. Write it\\n'");

    assert_eq!(refused, Err(String::from("no chapter or saga tdd")));
    assert_eq!(missing, Err(String::from("plan holds no step 9")));
  }

  fn said(folder: &Path, last: &str) -> String {
    let read = || fs::read_to_string(folder.join("said")).unwrap_or_default();
    for _ in 0..200 {
      if read().ends_with(last) {
        break;
      }
      std::thread::sleep(Duration::from_millis(25));
    }
    read()
  }

  #[gpui::test]
  fn a_reject_on_a_row_runs_at_once_with_no_dialog(cx: &mut gpui::TestAppContext) {
    let folder = fixtures::socket_folder("row-reject");

    let opened = pressed_on_a_row(cx, &folder, "#!/bin/sh\nprintf '%s\\n' \"$@\" >> said\n", false);
    std::thread::sleep(Duration::from_millis(200));
    let said = said(&folder, "\n");
    let _ = fs::remove_dir_all(&folder);

    assert_eq!((opened, said.as_str()), (false, "reject\n--id\n91b7\nask the user in the chat what to change\n"));
  }

  #[gpui::test]
  fn an_accept_makes_the_saga_go_on_without_holding_up_the_press(cx: &mut gpui::TestAppContext) {
    let folder = fixtures::socket_folder("row-accept");
    let script = "#!/bin/sh
echo \"$*\" >> said
[ \"$1\" = go ] || exit 0
tries=0
while [ ! -f returned ] && [ $tries -lt 60 ]; do sleep 0.05; tries=$((tries + 1)); done
if [ -f returned ]; then echo free >> said; else echo held >> said; fi
";

    pressed_on_a_row(cx, &folder, script, true);
    fs::write(folder.join("returned"), "").unwrap();
    let said = said(&folder, "free\n");
    let _ = fs::remove_dir_all(&folder);

    assert_eq!(said, "accept --id 91b7\ngo --saga plan --carry-on\nfree\n");
  }

  fn held_by_a_press(cx: &mut gpui::TestAppContext, name: &str, hold: hold::Hold, answer: &str, last: &str) -> (String, usize) {
    let folder = fixtures::socket_folder(name);
    let window = asking(cx, fixtures::program(&folder, &format!("#!/bin/sh\necho \"$*\" >> said\n{answer}\n")));
    let tab = SagaTab {
      project: folder.clone(),
      ..fixtures::tab("/p", "plan")
    };
    window.update(cx, |window, cx| {
      window.runs.insert(tab.clone(), 7);
      window.press_hold(tab.clone(), hold.clone(), cx);
      window.press_hold(tab, hold, cx);
    });
    cx.run_until_parked();
    let said = said(&folder, last);
    let _ = fs::remove_dir_all(&folder);
    (said, window.read_with(cx, |window, _| window.toasts.showing.len()))
  }

  #[gpui::test]
  fn a_stop_from_the_window_holds_the_saga_once(cx: &mut gpui::TestAppContext) {
    let pressed = held_by_a_press(cx, "hold-stop", hold::Hold::Stop(None), "", "plan\n");

    assert_eq!(pressed, (String::from("stop --hold --saga plan\n"), 0));
  }

  #[gpui::test]
  fn a_resume_lets_the_saga_go_on_and_says_when_no_agent_hears_it(cx: &mut gpui::TestAppContext) {
    let went_on = String::from("resume --saga plan\ngo --saga plan --carry-on\n");

    let heard = held_by_a_press(cx, "resume", hold::Hold::Resume, "", "--carry-on\n");
    let unheard = held_by_a_press(cx, "resume-unheard", hold::Hold::Resume, "echo 'no agent is waiting to go on: tell yours to run saga go'", "--carry-on\n");

    assert_eq!([heard, unheard], [(went_on.clone(), 0), (went_on, 1)]);
  }

  #[gpui::test]
  fn a_resume_that_fails_is_told_and_starts_nothing(cx: &mut gpui::TestAppContext) {
    let pressed = held_by_a_press(cx, "resume-fails", hold::Hold::Resume, "echo 'plan is not stopped' >&2; exit 2", "plan\n");

    assert_eq!(pressed, (String::from("resume --saga plan\n"), 1));
  }

  #[test]
  fn a_run_starts_with_the_first_saga_found() {
    let folder = fixtures::socket_folder("first-found");

    parse::start(&[folder.join("missing"), PathBuf::from("sh")], &folder, &fixtures::args(&["-c", "echo ran > said"]));
    let said = said(&folder, "ran\n");
    let _ = fs::remove_dir_all(&folder);

    assert_eq!(said, "ran\n");
  }

  #[gpui::test]
  fn a_refused_accept_starts_nothing(cx: &mut gpui::TestAppContext) {
    let folder = fixtures::socket_folder("row-refused");

    pressed_on_a_row(cx, &folder, "#!/bin/sh\necho \"$*\" >> said\nexit 2\n", true);
    std::thread::sleep(Duration::from_millis(200));
    let said = said(&folder, "\n");
    let _ = fs::remove_dir_all(&folder);

    assert_eq!(said, "accept --id 91b7\n");
  }

  #[gpui::test]
  fn a_reject_on_a_lone_strip_request_runs_at_once_with_no_dialog(cx: &mut gpui::TestAppContext) {
    let window = asking(cx, PathBuf::from("/no/such/saga"));

    let opened = window.update(cx, |window, cx| {
      window.states.clear();
      window.others.insert(PathBuf::from("/p"), vec![filed("no-such-tool")]);
      let target = DialogTarget::Request {
        project: PathBuf::from("/p"),
        tool: String::from("no-such-tool"),
        id: String::from("r1"),
      };
      window.press_request(&target, false, cx);
      window.signing.is_some()
    });
    cx.run_until_parked();

    let pressed: Vec<String> = window.read_with(cx, |window, _| window.toasts.showing.iter().map(|(_, toast, _)| toast.title.clone()).collect());
    assert_eq!((opened, pressed), (false, vec![String::from("Reject failed")]));
  }

  #[gpui::test]
  fn tab_rings_no_button_behind_the_open_shortcuts(cx: &mut gpui::TestAppContext) {
    let window = asking(cx, PathBuf::from("/no/such/saga"));
    let cx = cx.add_empty_window();

    let ringed = [true, false].map(|showing| {
      cx.update(|drawn, cx| {
        window.update(cx, |window, cx| {
          window.showing_shortcuts = showing;
          window.move_sign_off_focus(false, drawn, cx);
          window.ring.is_some()
        })
      })
    });

    assert_eq!(ringed, [false, true]);
  }

  #[gpui::test]
  fn enter_presses_no_ringed_button_behind_the_open_shortcuts(cx: &mut gpui::TestAppContext) {
    let window = asking(cx, PathBuf::from("/no/such/saga"));

    let pressed = [true, false].map(|showing| {
      window.update(cx, |window, cx| {
        window.showing_shortcuts = showing;
        window.ring = Some((DialogTarget::Saga, true));
        window.ring_bound = window.bound(&DialogTarget::Saga);
        window.confirm(cx);
        !window.busy.is_empty()
      })
    });

    assert_eq!(pressed, [false, true]);
  }

  #[gpui::test]
  fn a_failed_batch_opens_no_dialog_for_any_request_it_held(cx: &mut gpui::TestAppContext) {
    let window = asking(cx, PathBuf::from("/no/such/saga"));
    let second = Filed {
      id: String::from("r2"),
      ..filed("no-such-tool")
    };

    window.update(cx, |window, cx| {
      window.states.clear();
      window.others.insert(PathBuf::from("/p"), vec![filed("no-such-tool"), second.clone()]);
      window.press_batch(PathBuf::from("/p"), vec![filed("no-such-tool"), second], Answer::Accept, cx);
    });
    cx.run_until_parked();

    assert_eq!(opens_one_dialog(&window, cx), [false, false]);
  }

  #[gpui::test]
  fn a_pressed_request_of_a_saga_with_a_tab_opens_no_dialog_for_that_sagas_question(cx: &mut gpui::TestAppContext) {
    let window = asking(cx, PathBuf::from("/no/such/saga"));

    window.update(cx, |window, _| {
      let pressed = Filed {
        id: String::from("91b7"),
        saga: String::from("plan"),
        ..filed("saga")
      };
      window.meet_requests(Path::new("/p"), &[pressed]);
    });

    assert_eq!(opens_one_dialog(&window, cx), [false, false]);
  }
}

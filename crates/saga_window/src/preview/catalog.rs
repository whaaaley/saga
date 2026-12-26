use super::samples;
use super::samples::Saga;
use super::{Component, Draw, State};
use crate::columns::{Columns, Widths};
use crate::components::agent_output::AgentRun;
use crate::components::agent_sidebar::{Entry, Prepared, SidebarInput, SidebarLog};
use crate::components::band::BandInput;
use crate::components::chapter_row::{Drawn, Pick};
use crate::components::day_grid::GridInput;
use crate::components::dialog::Close;
use crate::components::diff;
use crate::components::diff::Kind;
use crate::components::fade::Fill;
use crate::components::issues_sidebar::{IssuesInput, IssuesPane};
use crate::components::log_view::LogInput;
use crate::components::raw_view::RawPane;
use crate::components::requests::RequestRow;
use crate::components::scroll::Scroll;
use crate::components::section_heading::Aside;
use crate::components::sign_off::{Fact, SignOffButtons, SignOffDialog};
use crate::components::status_bar::StatusBarInput;
use crate::components::switcher::SwitcherRow;
use crate::components::tabs::{SidebarToggle, Tab, TabBarInput, TabState};
use crate::components::toasts::ToastCard;
use crate::components::viewer;
use crate::components::viewer::Viewer;
use crate::components::{
  agent_output, agent_sidebar, band, chapter_row, close_button, dialog, fade, file_name, header, hold_button, issues_sidebar, log_view, long_text, message, pill, raw_view, requests, saga_view, scroll_fade, section_heading, shine,
  shortcuts, sign_off, status_bar, switcher, tabs, toasts,
};
use crate::days;
use crate::go_to;
use crate::go_to::Toward;
use crate::icons::SEARCH_PATH;
use crate::issues::{Issue, Listing};
use crate::list_rows::{LazyList, ListRow};
use crate::log::{Log, LogList};
use crate::notices::{Heard, RunKey};
use crate::parse::Mark;
use crate::preview::stress;
use crate::preview::stress::{Arriving, Sweep};
use crate::preview::text_field::{TextField, text_field};
use crate::sign_off::Focus;
use crate::style::{AMBER, BACKGROUND, BLUE, EDGE, GREEN, LINE, MARK_SIZE, MONO_FAMILY, MUTED, PANEL, SURFACE, TEXT};
use crate::tabs::{FirstRead, SagaTab, bar_share};
use crate::toasts::{TOAST_TOP, ToastKind};
use crate::{animation, columns, issues, keybindings, list_rows, parse, screens, style};
use gpui::{AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Rgba, StatefulInteractiveElement, Styled, div, point, px, rgb};
use lib::local_time::Moment;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const COLUMN: f32 = 720.;
const WIDE_WINDOW: f32 = 1600.;
const BOTH_WINDOW: f32 = 1000.;
const SIDEBAR_HEIGHT: f32 = 640.;
const BAND_WINDOW: f32 = 480.;
const DIALOG_FRAME: f32 = 900.;

fn state(name: &'static str, width: f32, height: Option<f32>, draw: impl Fn(&mut gpui::Window, &mut App) -> AnyElement + 'static) -> State {
  let draw: Draw = Box::new(draw);
  State { name, width, height, draw }
}

fn component(group: &'static str, name: &'static str, files: &'static [&'static str], states: Vec<State>) -> Component {
  Component { name, group, files, states }
}

pub(super) fn components() -> Vec<Component> {
  vec![
    component("Window", "Saga view", &["components/saga_view"], saga_views()),
    component("Window", "Tab bar", &["components/tabs"], tab_bars()),
    component("Window", "Log", &["components/log_view", "components/day_grid"], log_views()),
    component("Window", "Header", &["components/header", "components/hold_button"], headers()),
    component("Window", "Requests", &["components/requests"], requests_strips()),
    component("Window", "Band", &["components/band"], bands()),
    component("Window", "Status bar", &["components/status_bar"], status_bars()),
    component("Window", "Messages", &["components/message"], messages()),
    component("Window", "Raw view", &["components/raw_view"], raw_views()),
    component("Step list", "List", &["list_rows", "components/scroll", "components/scroll_fade"], lists()),
    component("Step list", "Headings", &["components/chapter_row", "components/section_heading"], headings()),
    component("Step list", "Step row", &["components/chapter_row"], step_rows()),
    component("Step list", "Long text", &["components/long_text"], long_texts()),
    component("Step list", "Step details", &["components/chapter_row"], step_details()),
    component("Step list", "Stopped step", &["components/chapter_row", "components/sign_off"], stopped_steps()),
    component("Step list", "Screens", &["screens"], screen_strips()),
    component("Sidebars", "Run log", &["components/agent_sidebar"], run_logs()),
    component("Sidebars", "Run log entries", &["components/agent_sidebar", "components/diff_block"], run_log_entries()),
    component("Sidebars", "Issues", &["components/issues_sidebar"], issue_lists()),
    component("Over the window", "Sign off dialog", &["components/sign_off", "components/dialog"], sign_off_dialogs()),
    component("Over the window", "Screenshot viewer", &["components/viewer", "picture"], viewers()),
    component("Over the window", "Switcher", &["components/switcher"], switchers()),
    component("Over the window", "Shortcuts", &["components/shortcuts"], shortcut_lists()),
    component("Over the window", "Toasts", &["components/toasts"], toast_stacks()),
    component("Over the window", "Pills", &["components/pill"], pills()),
    component("Parts", "Sign off buttons", &["components/sign_off"], button_rows()),
    component("Parts", "Text field", &["preview/text_field"], text_fields()),
    component("Parts", "Close button", &["components/close_button"], close_buttons()),
    component("Parts", "Marks and icons", &["components/chapter_row", "components/tabs", "components/moving"], marks()),
    component("Parts", "Text effects", &["components/shine", "components/fade", "components/file_name"], text_effects()),
    component("Parts", "Palette", &["style"], palette()),
    component("Stress", "Long saga", &["list_rows", "components/scroll"], vec![stress_page("2,000 steps in 200 chapters", true, false, WIDE_WINDOW)]),
    component("Stress", "Long run log", &["components/agent_sidebar"], vec![stress_page("200 rounds of 10 commands", false, true, WIDE_WINDOW)]),
    component("Stress", "Long raw view", &["components/raw_view", "components/raw_text"], vec![long_raw_page()]),
    component("Stress", "Long backlog", &["components/issues_sidebar", "issues"], vec![long_backlog_page()]),
    component(
      "Stress",
      "Both at once",
      &["components/saga_view"],
      vec![stress_page("The long saga beside the long run log in a window 1,000 wide", true, true, BOTH_WINDOW)],
    ),
  ]
}

fn words(lines: &[&str]) -> Vec<String> {
  lines.iter().map(|line| String::from(*line)).collect()
}

fn unclosed() -> Close {
  Rc::new(|_, _| {})
}

fn padded() -> Div {
  div().p(px(EDGE)).flex().items_center().gap_3()
}

fn buttons(labels: (&'static str, &'static str), accent: u32) -> SignOffButtons {
  SignOffButtons {
    busy: false,
    on_press: Rc::new(|_, _, _| {}),
    labels,
    row: None,
    accent,
    ringed: None,
  }
}

fn accepting(accent: u32) -> SignOffButtons {
  buttons(("Reject", "Accept"), accent)
}

fn saga_header(saga: &Saga) -> AnyElement {
  held_header(saga, None)
}

fn held_header(saga: &Saga, label: Option<&str>) -> AnyElement {
  let hold = label.map(|label| hold_button::hold_button(String::from(label), false, |_, _| {}));
  header::header(&saga.status, saga.state, TabState::Running, hold).into_any_element()
}

fn columns_in(width: f32, saga: &Saga, cx: &App) -> Columns {
  columns::list_columns(cx, &saga.status.chapters, Widths { window: width, list: width })
}

fn saga_band(width: f32, saga: &Saga, scroll: &Scroll, input: BandInput, cx: &App) -> AnyElement {
  let key = |text: &str| columns::measure(cx, text, 14., FontWeight::NORMAL);
  band::band_view(input, scroll, columns_in(width, saga, cx), &key).into_any_element()
}

fn band_input(saga: &Saga) -> BandInput<'_> {
  BandInput {
    current: saga.current.as_ref(),
    chapters: &saga.status.chapters,
    active: parse::active_number(&saga.status, saga.state.complete()),
    mark: parse::active_mark(&saga.status, saga.state.complete()),
    going: TabState::Running,
    failure: None,
    opened: false,
    open: unopened(),
  }
}

fn unopened() -> long_text::Open {
  Rc::new(|_, _, _| {})
}

fn listed(saga: &Saga, asking: Option<usize>) -> Vec<ListRow> {
  list_rows::folded(list_rows::saga_rows(&saga.status, asking), &HashSet::new())
}

fn drawn(rows: &[ListRow], columns: Columns) -> Drawn {
  Drawn {
    buttons: HashMap::new(),
    opens: HashMap::new(),
    pulses: HashMap::new(),
    chaptered: rows.iter().any(|row| matches!(row, ListRow::Header(_))),
    selected: None,
    columns,
    going: TabState::Running,
    glide: Rc::new(|_: crate::tabs::Row, _: &mut gpui::Window, _: &mut gpui::App| {}),
    fold: Rc::new(|_: (usize, usize), _: &mut gpui::Window, _: &mut gpui::App| {}),
    opened: HashSet::new(),
    open: unopened(),
  }
}

fn long_texts() -> Vec<State> {
  let shown = |name, opened| {
    state(name, 420., None, move |_, _| {
      let text = "Read the whole export before changing it, write down what each part is for, and keep the order of the columns as it is. ".repeat(4);
      padded().child(long_text::long_text(text, 420. - EDGE * 2., opened)).into_any_element()
    })
  };
  vec![shown("Its first lines", false), shown("Opened", true)]
}

fn no_pick() -> Pick {
  Rc::new(|_, _, _, _| {})
}

fn column_of(rows: &[ListRow], drawing: &Drawn) -> AnyElement {
  let pick = no_pick();
  div().flex().flex_col().children(rows.iter().map(|row| chapter_row::list_row(row, drawing, &pick))).into_any_element()
}

fn rows_state(name: &'static str, status: &'static str, current: &'static str, adjust: impl Fn(&mut Drawn) + 'static) -> State {
  let saga = samples::saga(1, status, current);
  state(name, COLUMN, None, move |_, cx| {
    let rows = listed(&saga, None);
    let mut drawing = drawn(&rows, columns_in(COLUMN, &saga, cx));
    adjust(&mut drawing);
    column_of(&rows, &drawing)
  })
}

fn skipped_state(name: &'static str, status: &'static str) -> State {
  let saga = samples::saga(1, status, "");
  state(name, COLUMN, None, move |_, cx| {
    let rows = list_rows::folded(list_rows::saga_rows(&saga.status, None), &HashSet::from([(6, 1)]));
    column_of(&rows, &drawn(&rows, columns_in(COLUMN, &saga, cx)))
  })
}

fn list_area(saga: &Saga, lazy: &LazyList, columns: Columns) -> Div {
  let mut drawing = drawn(&lazy.rows, columns);
  for number in waiting_numbers(saga) {
    let pair = SignOffButtons { row: Some(number), ..accepting(AMBER) };
    drawing.buttons.insert(number, pair);
  }
  let pick = no_pick();
  let list = list_rows::rows_list(&lazy.state, lazy.rows.clone(), move |row| chapter_row::list_row(row, &drawing, &pick)).pb_2();
  let fade = scroll_fade::fade_height(f32::from(lazy.scroll.view().size.height));
  scroll_fade::scroll_fade(lazy.scroll.list_area(list), lazy.scroll.scrolled(), rgb(BACKGROUND), fade).flex_1()
}

fn waiting_numbers(saga: &Saga) -> impl Iterator<Item = usize> {
  saga.status.chapters.iter().filter(|chapter| chapter.label == parse::Label::Waiting).map(|chapter| chapter.number)
}

fn synced(saga: &Saga, from_top: bool) -> LazyList {
  let mut lazy = LazyList::new(from_top);
  lazy.sync(listed(saga, waiting_numbers(saga).next()), from_top);
  lazy
}

fn status_line(event: Option<(&str, u64)>, raw: bool) -> AnyElement {
  let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or_default();
  let event = event.map(|(said, ago)| (now.saturating_sub(ago * 1000), String::from(said)));
  status_line_of(event.as_ref(), raw, CLOSED)
}

fn status_line_of(event: Option<&(u64, String)>, raw: bool, (issues, run_log): (bool, Option<bool>)) -> AnyElement {
  let toggle = |open| SidebarToggle { open, on_toggle: Rc::new(|_, _| {}) };
  let input = StatusBarInput {
    glance: event.map(|_| String::from("Working on step 12, 2m ago")),
    event,
    note: None,
    raw,
    issues: Some(toggle(issues)),
    run_log: run_log.map(toggle),
  };
  status_bar::status_bar(input, |_, _, _| {})
}

fn request_row(tool: &str, title: &str, labels: (&'static str, &'static str), busy: bool) -> RequestRow {
  RequestRow {
    tool: String::from(tool),
    title: String::from(title),
    buttons: SignOffButtons { busy, ..buttons(labels, BLUE) },
  }
}

fn saga_views() -> Vec<State> {
  let view_in = |width, name, code, status, current, requested: bool, event: &'static str| {
    let saga = samples::saga(code, status, current);
    let lazy = synced(&saga, true);
    let scroll = Scroll::new(rgb(LINE));
    state(name, width, Some(760.), move |_, cx| {
      let band = saga_band(width, &saga, &scroll, band_input(&saga), cx);
      let header = saga_header(&saga);
      let strip = requested.then(|| requests::requests_strip(vec![request_row("canon", "new rule: quote every value", ("Reject", "Accept"), false)], None));
      let view = saga_view::saga_view(header, strip, list_area(&saga, &lazy, columns_in(width, &saga, cx)), band, None);
      div().size_full().flex().flex_col().child(view).child(status_line(Some((event, 240)), false)).into_any_element()
    })
  };
  let view = |name, code, status, current, requested, event| view_in(COLUMN, name, code, status, current, requested, event);
  vec![
    view(
      "In progress",
      1,
      samples::RUNNING,
      samples::RUNNING_CURRENT,
      false,
      "Review rejected on step 6: 1. tests/export.rs:77: No test covers a value holding a comma and a quote.",
    ),
    view(
      "With another tool's request",
      1,
      samples::RUNNING,
      samples::RUNNING_CURRENT,
      true,
      "Review rejected on step 6: 1. tests/export.rs:77: No test covers a value holding a comma and a quote.",
    ),
    view("Waiting on you", 3, samples::ASKED, samples::ASKED_CURRENT, false, "Step 1 waits for the user: sign-off"),
    view("Complete", 0, samples::COMPLETE, "complete\n", false, "Saga complete"),
    view_in(420., "Waiting on you in a small window", 3, samples::ASKED, samples::ASKED_CURRENT, false, "Step 1 waits for the user: sign-off"),
    view_in(420., "A rejected review in a small window", 1, samples::RUNNING, samples::RUNNING_CURRENT, false, "Review rejected on step 6"),
    raw_saga_view(),
    covered_saga_view(),
  ]
}

fn tab(name: &str, detail: &str, state: TabState) -> Tab {
  let glance = match state {
    TabState::Running => Some("Reviewing step 7"),
    TabState::Working => Some("Working on step 12, 2m ago"),
    TabState::Quiet => Some("Quiet for 3h"),
    TabState::Waits => Some("Waits for you"),
    TabState::Paused => Some("Paused"),
    TabState::Unstarted | TabState::Complete | TabState::Bell | TabState::Problem => None,
  };
  Tab {
    glance: glance.map(String::from),
    name: String::from(name),
    detail: String::from(detail),
    state,
    since_ding: None,
    waiting: false,
  }
}

const LOGGED: [(&str, u64, &str); 12] = [
  ("Player Settings", 8_100, "Step 14 waits for the user: sign-off: Check that the export opens in a spreadsheet."),
  ("Player Settings", 7_900, "Findings answered on step 13"),
  ("Tolls", 7_600, "Review rejected on step 4: 1. src/rates.rs:12: The night rate is never read. 2. src/rates.rs:40: Two names for one price."),
  ("Starkeep: a base under the stars", 7_000, "Chapter 3 passed: Save the camera with the base"),
  ("Starkeep: a base under the stars", 7_000, "Step 11 passed: Commit the work"),
  (
    "Tolls",
    6_100,
    "Step 3 passed: Write failing tests for the night rate, one for each hour where the price changes, so that nobody has to guess it again.",
  ),
  ("CSV export", 3_400, "Saga complete"),
  ("CSV export", 3_400, "Milestone 1 passed: The first release"),
  ("CSV export", 3_400, "Step 9 passed: Commit the work"),
  ("Billing", 2_000, "Step 5 is stuck: the check failed 7 times"),
  ("Tolls", 1_200, "Step 2 passed: Read the plan"),
  ("Billing", 600, "Step 4 passed: Draw the receipt"),
];

/// Four weeks of made-up work in six projects, most of it in the afternoon.
fn done_lately(until: u64) -> Rc<days::Tally> {
  const HOUR: u64 = 3_600_000;
  let names = ["billing", "csv-export", "docs", "importer", "receipts", "search"];
  let printed = |place: u64| {
    let step = move |hour: u64| {
      let (at, busy) = (until - hour * HOUR, (hour * (7 + place) + hour / 24 * 5) % 13);
      let done = if hour % 24 < 11 { busy } else { busy / 6 };
      let commit = format!("{at} commit a@example.com fix: {place} {hour}\n");
      let chapter = format!("{at} chapter\n").repeat((done > 7).into());
      format!("{}{}{}", format!("{at} step\n").repeat(done as usize), chapter, commit.repeat((done > 5).into()))
    };
    let days = (0..28 * 24).filter(move |hour| !(hour / 24 + place).is_multiple_of(5));
    days.map(step).chain([format!("{until} saga\n")]).collect::<String>()
  };
  let projects = names.into_iter().zip(0..).map(|(name, place)| (PathBuf::from("/work").join(name), days::parsed(&printed(place))));
  Rc::new(days::Tally::from(&projects.collect()))
}

fn log_views() -> Vec<State> {
  let drawn = |name, width: f32, week: bool| {
    let kept = RefCell::new((Log::default(), LogList::new()));
    for (saga, after, event) in LOGGED {
      let key = RunKey {
        tab: SagaTab {
          project: PathBuf::from("/work"),
          saga: String::from(saga),
        },
        run: after,
      };
      let heard = Heard {
        seq: 1,
        at: 1_766_500_000_000 + after * 1000,
        text: String::from(event),
      };
      kept.borrow_mut().0.hear(&key, saga, &[heard]);
    }
    let until = 1_766_500_000_000 + LOGGED[0].1 * 1000;
    let last = Moment::at(until);
    let tally = done_lately(until);
    let shown = Rc::new(Cell::new(days::Shown {
      week: week.then(|| last.day.week()),
      ..days::Shown::default()
    }));
    state(name, width, Some(760.), move |_, _| {
      let (log, list) = &mut *kept.borrow_mut();
      list.sync(log, last.day);
      let narrow = width < columns::NARROW_WINDOW;
      let (hours, pressed) = (list.hours(), shown.clone());
      let grid = GridInput {
        tally: tally.clone(),
        shown: shown.get(),
        now: last,
        width: width - 2. * log_view::margin(narrow),
        in_log: Rc::new(move |day, hour| hours.contains(&(day, hour))),
        on_press: Rc::new(move |press, window, _| {
          pressed.set(pressed.get().after(press));
          window.refresh();
        }),
      };
      let input = LogInput {
        narrow,
        grid,
        live: Rc::new(|entry| entry.name != "CSV export"),
        glanced: Rc::new(|entry| {
          let glance = match entry.key.run {
            8_100 => "Waits for you",
            7_600 => "Working on step 4, 2m ago",
            7_000 => "Quiet for 3h",
            _ => return None,
          };
          Some(String::from(glance))
        }),
        on_pick: Rc::new(|_, _, _| {}),
      };
      div().size_full().flex().flex_col().child(log_view::log_view(list, input)).into_any_element()
    })
  };
  vec![
    drawn("Every kind of line, under a year of days", COLUMN, false),
    drawn("Under a week of hours", COLUMN, true),
    drawn("In a small window", 420., false),
    drawn("A week in a small window", 420., true),
  ]
}

const CLOSED: (bool, Option<bool>) = (false, Some(false));

fn bar(tabs: Vec<Tab>, shown: impl Into<Option<usize>>) -> AnyElement {
  let toggle = |open| SidebarToggle { open, on_toggle: Rc::new(|_, _| {}) };
  let shown = shown.into();
  tabs::tab_bar(TabBarInput {
    log: toggle(shown.is_none()),
    tabs,
    shown,
    scroll: gpui::ScrollHandle::new(),
    on_show: Rc::new(|_, _, _| {}),
    on_close: Rc::new(|_, _, _| {}),
  })
}

fn tab_bars() -> Vec<State> {
  let states = || {
    vec![
      tab("csv-export", "6/10", TabState::Running),
      tab("parser", "saga", TabState::Working),
      tab("themes", "saga", TabState::Quiet),
      tab("signing", "saga", TabState::Waits),
      tab("import", "saga", TabState::Paused),
      tab("release", "12/12", TabState::Complete),
      tab("crush", "3/9", TabState::Bell),
      tab("tweaks", "refused", TabState::Problem),
    ]
  };
  let many = || (1..=9).map(|number| tab(&format!("saga-window-chapter-{}", number), "4/9", TabState::Running)).collect();
  vec![
    state("Running shown, complete, bell and problem", COLUMN, None, move |_, _| bar(states(), 0)),
    state("The log shown", COLUMN, None, move |_, _| bar(states(), None)),
    state("A tab waiting on you, pulsing", COLUMN, None, move |_, _| {
      let mut tabs = states();
      tabs[3].waiting = true;
      bar(tabs, 0)
    }),
    state("A tab that just dinged", COLUMN, None, move |_, _| {
      let mut tabs = states();
      tabs[1].since_ding = Some(Duration::ZERO);
      bar(tabs, 0)
    }),
    state("More tabs than fit", COLUMN, None, move |_, _| bar(many(), 2)),
  ]
}

fn covered_saga_view() -> State {
  let saga = samples::saga(1, samples::RUNNING, samples::RUNNING_CURRENT);
  let lazy = synced(&saga, false);
  let (scroll, tries) = (Scroll::new(rgb(LINE)), Cell::new(0));
  state("A toast over it, the active step below the view", COLUMN, Some(760.), move |window, cx| {
    let at_top = lazy.scroll.overflow() > 0. && lazy.scroll.scrolled() < 0.5;
    if !at_top && tries.get() < 10 {
      tries.set(tries.get() + 1);
      lazy.scroll.jump(0.);
      window.on_next_frame(|window, _| window.refresh());
    }
    let band = saga_band(COLUMN, &saga, &scroll, band_input(&saga), cx);
    let chapters = &saga.status.chapters;
    let pill = go_to::list_pill(&lazy, chapters).zip(go_to::pill_label(chapters)).map(|(toward, label)| pill::go_to_pill(label, toward, Rc::new(|_, _, _| {})));
    let area = list_area(&saga, &lazy, columns_in(COLUMN, &saga, cx)).children(pill);
    let nothing: toasts::Dismissed = Rc::new(|_, _, _| {});
    let toast = toasts::toast_stack(vec![toast_card(1, ToastKind::Waiting, "Step waiting for you", "saga: release", true)], TOAST_TOP, nothing.clone(), nothing);
    let view = saga_view::saga_view(saga_header(&saga), None, area, band, Some(toast));
    div()
      .size_full()
      .flex()
      .flex_col()
      .child(view)
      .child(status_line(Some(("Review rejected on step 6: 1. tests/export.rs:77: No test covers a value holding a comma and a quote.", 240)), false))
      .into_any_element()
  })
}

fn raw_saga_view() -> State {
  let saga = samples::saga(1, samples::RUNNING, samples::RUNNING_CURRENT);
  let (pane, run) = (RefCell::new(RawPane::new()), raw_run(samples::REVIEW_LOG));
  state("Raw on", COLUMN, Some(760.), move |_, _| {
    let raw = raw_view::raw_view(samples::RUNNING_CURRENT, &[], run.as_ref(), &mut pane.borrow_mut());
    let view = saga_view::saga_view(saga_header(&saga), None, raw, div(), None);
    div()
      .size_full()
      .flex()
      .flex_col()
      .child(view)
      .child(status_line(Some(("Review rejected on step 6: 1. tests/export.rs:77: No test covers a value holding a comma and a quote.", 240)), true))
      .into_any_element()
  })
}

fn headers() -> Vec<State> {
  let held = |name, code, status, current, label| {
    let saga = samples::saga(code, status, current);
    state(name, COLUMN, None, move |_, _| held_header(&saga, label))
  };
  let plain = |name, code, status, current| held(name, code, status, current, None);
  vec![
    plain("In progress", 1, samples::RUNNING, samples::RUNNING_CURRENT),
    plain("Waiting on you", 3, samples::ASKED, samples::ASKED_CURRENT),
    held("Paused", 1, samples::RUNNING, samples::PAUSED_CURRENT, Some("Resume")),
    held("A stop", 1, samples::RUNNING, samples::RUNNING_CURRENT, Some("Stop after this review")),
    held("Stopping", 1, samples::RUNNING, samples::RUNNING_CURRENT, Some("Stopping after this review")),
    held("Stopped by the user", 1, samples::RUNNING, samples::HELD_CURRENT, Some("Resume")),
    plain("Complete", 0, samples::COMPLETE, "complete\n"),
  ]
}

fn requests_strips() -> Vec<State> {
  const RULE: &str = "new rule: quote every value holding a comma";
  let rules = |title: String, busy| request_row("canon", &title, ("Reject all", "Accept all"), busy);
  let other = |busy| request_row("parity, crush", "an answer to record for .hooks/pre-commit", ("Reject", "Accept"), busy);
  let one = |title: &str| vec![request_row("canon", title, ("Reject", "Accept"), false)];
  vec![
    state("One request", COLUMN, None, move |_, _| requests::requests_strip(one(RULE), None)),
    state("A title too long for the strip", COLUMN, None, move |_, _| {
      requests::requests_strip(one("new rule: quote every value holding a comma, a quote or a line break, and leave every other value bare as it was"), None)
    }),
    state("Three rules as one line, and another project's request", COLUMN, None, move |_, _| {
      requests::requests_strip([rules(format!("3 {}", RULE), false)].into_iter().chain([other(false)]).collect(), None)
    }),
    state("Accepting all three rules, the second under way", COLUMN, None, move |_, _| {
      requests::requests_strip([rules(format!("3 {}, accepting 2 of 3", RULE), true)].into_iter().chain([other(true)]).collect(), None)
    }),
    state("A press that failed", COLUMN, None, move |_, _| {
      requests::requests_strip(one(RULE), Some(String::from("canon: request 7 is stale: the window shows the current one")))
    }),
  ]
}

fn bands() -> Vec<State> {
  let shown = |name, code, status, current, adjust: fn(&mut BandInput)| {
    let saga = samples::saga(code, status, current);
    let scroll = Scroll::new(rgb(LINE));
    state(name, COLUMN, Some(BAND_WINDOW), move |_, cx| {
      let mut input = band_input(&saga);
      adjust(&mut input);
      div().size_full().flex().flex_col().justify_end().child(saga_band(COLUMN, &saga, &scroll, input, cx)).into_any_element()
    })
  };
  vec![
    shown("Findings open", 1, samples::RUNNING, samples::RUNNING_CURRENT, |_| {}),
    shown("A review too long for the band", 1, samples::RUNNING, samples::LONG_REVIEW_CURRENT, |_| {}),
    shown("Reviewer at work", 1, samples::RUNNING, samples::REVIEWING_CURRENT, |_| {}),
    shown("Check running", 1, samples::CHECKING, samples::CHECKING_CURRENT, |_| {}),
    shown("Waiting on you", 3, samples::ASKED, samples::ASKED_CURRENT, |_| {}),
    shown("Paused", 1, samples::RUNNING, samples::PAUSED_CURRENT, |_| {}),
    shown("Stuck", 1, samples::RUNNING, samples::STUCK_CURRENT, |_| {}),
    shown("A press that failed", 1, samples::CHECKING, samples::CHECKING_CURRENT, |input| {
      input.failure = Some(String::from("saga: a check of step 5 is running; wait for it to finish"))
    }),
    shown("Complete", 0, samples::COMPLETE, "complete\n", |_| {}),
  ]
}

fn status_bars() -> Vec<State> {
  let shown = |name, event: Option<(&'static str, u64)>, raw| state(name, COLUMN, None, move |_, _| status_line(event, raw));
  let beside = |name, width, sidebars| state(name, width, None, move |_, _| status_line_of(Some(&(0, String::from("Step 5 passed: Make every test compile"))), false, sidebars));
  vec![
    shown("No events yet", None, false),
    shown("Latest event", Some(("Step 5 passed: Make every test compile", 240)), false),
    shown(
      "An event too long for the bar",
      Some((
        "Review rejected on step 6: 1. tests/export.rs:77: No test covers a value holding a comma and a quote, and the empty table case asserts nothing",
        7200,
      )),
      false,
    ),
    shown("Raw on", Some(("Step 5 passed: Make every test compile", 12)), true),
    beside("Both sidebars open", COLUMN, (true, Some(true))),
    beside("Only the issues open", COLUMN, (true, Some(false))),
    beside("Only the run log open", COLUMN, (false, Some(true))),
    beside("A project with its run log off", COLUMN, (false, None)),
    beside("In a small window", 420., (true, Some(false))),
  ]
}

const PROJECTS: usize = 12;
const PROJECTS_A_SECOND: f64 = 3.;

fn projects_read(step: f64) -> usize {
  let read = (step / animation::STEPS_A_SECOND * PROJECTS_A_SECOND) as usize;
  ((3 + read) % (PROJECTS + 4)).min(PROJECTS)
}

fn messages() -> Vec<State> {
  const REFUSAL: &str = "saga: bad saga: TOML parse error at line 342, column 3\n    |\n342 | [[chapter]]\n    | ^\nunknown field `chapter`, expected `step`";
  vec![
    state("Reading projects, one after another", COLUMN, Some(260.), |_, _| {
      let read = projects_read(animation::animation_step());
      let shown = FirstRead { read, total: PROJECTS, settled: false };
      message::loading(shown.loading().unwrap_or_default(), bar_share(read, PROJECTS))
    }),
    state("Saga not found", COLUMN, Some(260.), |_, _| message::centered(SEARCH_PATH, MUTED, String::from("Saga not found"))),
    state("Nothing in the log yet", COLUMN, Some(260.), |_, _| message::centered(SEARCH_PATH, MUTED, String::from("nothing has happened yet"))),
    state("Refused", COLUMN, Some(300.), |_, _| message::refused(REFUSAL)),
    state("Refused, with a change to accept", COLUMN, Some(340.), |_, _| message::refused_with_buttons(REFUSAL, &accepting(BLUE), None)),
    state("Refused, after a press that failed", COLUMN, Some(360.), |_, _| {
      message::refused_with_buttons(REFUSAL, &accepting(BLUE), Some(String::from("saga: request 7 is stale: the window shows the current one")))
    }),
  ]
}

fn raw_run(printed: &str) -> Option<Arc<AgentRun>> {
  agent_sidebar::prepare(printed, false, Path::new("")).map(|prepared| prepared.run)
}

fn stacked(shown: AnyElement) -> AnyElement {
  div().size_full().flex().flex_col().child(shown).into_any_element()
}

fn raw_views() -> Vec<State> {
  let shown = |name, said: &'static str, past: &'static [&'static str], output: &'static str| {
    let (pane, run) = (RefCell::new(RawPane::new()), raw_run(output));
    let past: Vec<Arc<AgentRun>> = past.iter().filter_map(|printed| raw_run(printed)).collect();
    state(name, COLUMN, Some(480.), move |_, _| stacked(raw_view::raw_view(said, &past, run.as_ref(), &mut pane.borrow_mut())))
  };
  vec![
    shown("The step and its agent's run", samples::RUNNING_CURRENT, &[], samples::REVIEW_LOG),
    shown("Earlier steps above the live run", "complete", &[samples::CHECK_LOG], samples::SHORT_REVIEW_LOG),
    shown("No run yet", samples::RUNNING_CURRENT, &[], ""),
    shown("A complete saga", "complete", &[], samples::CHECK_LOG),
  ]
}

fn lists() -> Vec<State> {
  let shown = |name, code, status, current, from_top| {
    let saga = samples::saga(code, status, current);
    let lazy = synced(&saga, from_top);
    state(name, COLUMN, Some(480.), move |_, cx| {
      div().size_full().flex().flex_col().child(list_area(&saga, &lazy, columns_in(COLUMN, &saga, cx))).into_any_element()
    })
  };
  vec![
    shown("From the top", 1, samples::RUNNING, samples::RUNNING_CURRENT, true),
    shown("Scrolled to its foot, its top faded", 1, samples::RUNNING, samples::RUNNING_CURRENT, false),
    shown("Without chapters", 1, samples::CHECKING, samples::CHECKING_CURRENT, true),
  ]
}

fn headings() -> Vec<State> {
  let shown = |name, status| {
    let saga = samples::saga(1, status, "");
    state(name, COLUMN, None, move |_, cx| {
      let rows: Vec<ListRow> = listed(&saga, None).into_iter().filter(|row| matches!(row, ListRow::Milestone(_) | ListRow::Header(_))).collect();
      column_of(&rows, &drawn(&rows, columns_in(COLUMN, &saga, cx)))
    })
  };
  let kinds = state("Kind colors", COLUMN, None, |_, _| {
    let rows = ["blue", "green", "red", "amber", "muted"].map(|color| {
      let kind = (format!("{} kind", color), String::from(color));
      section_heading::section_heading("Chapter 4", Some(Aside::Kind(&kind)), None, Some(1797738023289), rgb(TEXT), rgb(MUTED))
    });
    div().p(px(EDGE)).flex().flex_col().gap_3().children(rows).into_any_element()
  });
  vec![
    shown("Milestones and chapters: passed, active, locked", samples::RUNNING),
    shown("Needs still open, one waiting on you", samples::NEEDS_OPEN),
    shown("Needs met", samples::NEEDS_MET),
    kinds,
  ]
}

fn step_rows() -> Vec<State> {
  vec![
    rows_state("Passed", samples::ROW_PASSED, "", |_| {}),
    rows_state("Active", samples::ROW_ACTIVE, "", |_| {}),
    rows_state("Active, its check running", samples::ROW_ACTIVE, samples::ROW_RUNNING_CURRENT, |_| {}),
    rows_state("Active, a title of several lines", samples::ROW_LONG, "", |_| {}),
    rows_state("Locked", samples::ROW_LOCKED, "", |_| {}),
    rows_state("Skipped", samples::ROW_SKIPPED, "", |_| {}),
    rows_state("Selected", samples::ROW_PASSED, "", |drawing| drawing.selected = Some(5)),
    rows_state("Just passed, its pulse at full", samples::ROW_PASSED, "", |drawing| {
      drawing.pulses.extend(animation::pass_pulse(Duration::ZERO).map(|fill| (5, fill)));
    }),
    rows_state("Each gate", samples::ROW_MARKS, "", |_| {}),
  ]
}

fn step_details() -> Vec<State> {
  vec![
    rows_state("Rounds: answered, clean and open findings", samples::FINDINGS, "", |_| {}),
    skipped_state("A round's skipped findings, opened", samples::FINDINGS),
    rows_state("Fixes: done, active, locked and stopped", samples::FIXES, "", |_| {}),
    rows_state("Inside a chapter", samples::RUNNING, samples::RUNNING_CURRENT, |_| {}),
  ]
}

fn stopped_steps() -> Vec<State> {
  let shown = |name, number: usize, status, adjust: fn(&mut SignOffButtons)| {
    let saga = samples::saga(3, status, "");
    state(name, COLUMN, None, move |_, cx| {
      let rows = listed(&saga, Some(number));
      let mut drawing = drawn(&rows, columns_in(COLUMN, &saga, cx));
      let mut pair = SignOffButtons {
        row: Some(number),
        ..buttons(crate::sign_off::LABELS, AMBER)
      };
      adjust(&mut pair);
      drawing.buttons.insert(number, pair);
      column_of(&rows, &drawing)
    })
  };
  vec![
    shown("Waiting on your sign-off", 9, samples::ROW_SIGN_OFF, |_| {}),
    shown("Accept ringed by Tab", 9, samples::ROW_SIGN_OFF, |buttons| buttons.ringed = Some(true)),
    shown("Pressed, waiting on its answer", 9, samples::ROW_SIGN_OFF, |buttons| buttons.busy = true),
    rows_state("Stuck, its review not settled", samples::ROW_UNSETTLED, "", |_| {}),
    rows_state("Rejected, the agent's again", samples::ROW_REJECTED, "", |_| {}),
    rows_state("Stuck, failed too often", samples::ROW_STUCK, "", |_| {}),
  ]
}

fn sample_screens() -> Vec<screens::Screen> {
  static DECODED: LazyLock<Vec<screens::Screen>> = LazyLock::new(|| {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let paths = vec![assets.join("window.png"), assets.join("missing.png")];
    paths.into_iter().map(|path| screens::Screen { image: screens::decode(&path), path }).collect()
  });
  DECODED.clone()
}

fn screen_strips() -> Vec<State> {
  let strip = sample_screens();
  let shown = strip.clone();
  vec![
    state("Thumbnails under a step waiting on you, one unreadable", COLUMN, None, move |_, _| {
      div().p(px(EDGE)).child(screens::screens_strip(1, &strip, Rc::new(|_, _, _| {}))).into_any_element()
    }),
    state("Inside the sign-off dialog", dialog::SIGN_OFF_WIDTH, None, move |_, _| {
      div().p_6().child(screens::screens_strip(1, &shown, Rc::new(|_, _, _| {}))).into_any_element()
    }),
  ]
}

fn run_log(name: &'static str, printed: &'static str, past: Option<&'static str>, failure: Option<&'static str>, from_top: bool) -> State {
  let width = agent_output::sidebar_width(WIDE_WINDOW);
  let at_top = Cell::new(!from_top);
  let live = agent_sidebar::prepare(printed, false, Path::new(""));
  let past = past.and_then(|printed| agent_sidebar::prepare(printed, true, Path::new("")));
  let log = Rc::new(RefCell::new(SidebarLog::new()));
  state(name, width, Some(SIDEBAR_HEIGHT), move |window, cx| {
    let mut shown = log.borrow_mut();
    shown.sync(&past.iter().collect::<Vec<_>>(), live.as_ref());
    if !at_top.get() {
      let laid_out = shown.pane.scroll.view().size.height > px(0.);
      shown.pane.scroll.jump(0.);
      at_top.set(laid_out);
    } else if !from_top {
      shown.follow(window, cx);
    }
    let clicked = log.clone();
    let latest = (live.is_some() && !shown.at_latest()).then(|| pill::latest_pill(Rc::new(move |_, window, cx| clicked.borrow().glide_to_latest(window, cx))));
    let input = SidebarInput {
      run: live.as_ref().map(|live| &*live.run),
      failure,
      width,
      time: live.as_ref().map(|live| agent_output::top_bar_time(&live.run, 94, &parse::ago(240))),
      none_kept: None,
      latest,
      fade: scroll_fade::fade_height(SIDEBAR_HEIGHT),
      opened: false,
      open: unopened(),
    };
    agent_sidebar::agent_sidebar(input, &shown, &|text| columns::measure(cx, text, 14., FontWeight::NORMAL))
  })
}

struct LongSaga {
  saga: Saga,
  lazy: LazyList,
  sweep: Sweep,
}

impl LongSaga {
  fn new(sweep: Sweep, steps: usize) -> LongSaga {
    let (status, current, marks) = stress::long_saga(steps);
    let saga = samples::saga_marked(1, &status, &current, &marks);
    LongSaga { lazy: synced(&saga, true), saga, sweep }
  }

  fn draw(&mut self, cx: &App) -> AnyElement {
    let shown = Saga {
      status: self.saga.status.clone(),
      current: self.saga.current.clone(),
      state: self.saga.state,
    };
    let columns = self.lazy.sync_saga(&shown.status, None, &[], true, Widths { window: COLUMN, list: COLUMN }, cx);
    if let Some(to) = self.sweep.step(self.lazy.scroll.scrolled(), self.lazy.scroll.overflow(), Instant::now()) {
      self.lazy.scroll.jump(to);
    }
    div().flex_1().min_w(px(0.)).flex().flex_col().child(list_area(&shown, &self.lazy, columns)).into_any_element()
  }
}

struct LongLog {
  fewer: Prepared,
  more: Prepared,
  past: Vec<Prepared>,
  log: Rc<RefCell<SidebarLog>>,
  sweep: Sweep,
  arriving: Rc<Arriving>,
  width: f32,
}

impl LongLog {
  fn new(sweep: Sweep, rounds: usize, width: f32) -> Option<LongLog> {
    let prepared = |arrived| agent_sidebar::prepare(&stress::long_log(rounds, arrived), false, Path::new(""));
    Some(LongLog {
      fewer: prepared(0)?,
      more: prepared(stress::ARRIVING_LINES)?,
      past: stress::past_logs().iter().filter_map(|printed| agent_sidebar::prepare(printed, true, Path::new(""))).collect(),
      log: Rc::new(RefCell::new(SidebarLog::new())),
      sweep,
      arriving: Rc::new(Arriving::new()),
      width,
    })
  }

  fn draw(&self, window: &mut gpui::Window, cx: &App) -> AnyElement {
    let now = Instant::now();
    let live = if self.arriving.more(now) { &self.more } else { &self.fewer };
    let mut log = self.log.borrow_mut();
    log.sync(&self.past.iter().collect::<Vec<_>>(), Some(live));
    match self.sweep.step(log.pane.scroll.scrolled(), log.pane.scroll.overflow(), now) {
      Some(to) => log.pane.scroll.jump(to),
      None => log.follow(window, cx),
    }
    let clicked = self.log.clone();
    let latest = (!log.at_latest()).then(|| pill::latest_pill(Rc::new(move |_, window, cx| clicked.borrow().glide_to_latest(window, cx))));
    let input = SidebarInput {
      run: Some(&live.run),
      failure: None,
      width: self.width,
      time: Some(agent_output::top_bar_time(&live.run, 94, &parse::ago(240))),
      none_kept: None,
      latest,
      fade: scroll_fade::fade_height(SIDEBAR_HEIGHT),
      opened: false,
      open: unopened(),
    };
    agent_sidebar::agent_sidebar(input, &log, &|text| columns::measure(cx, text, 14., FontWeight::NORMAL))
  }
}

type Stressed = (Sweep, Option<LongSaga>, Option<LongLog>);

struct LongRaw {
  run: Option<Arc<AgentRun>>,
  pane: RefCell<RawPane>,
  sweep: Sweep,
}

impl LongRaw {
  fn new(sweep: Sweep, rounds: usize) -> LongRaw {
    LongRaw {
      run: raw_run(&stress::long_log(rounds, 0)),
      pane: RefCell::new(RawPane::new()),
      sweep,
    }
  }

  fn draw(&self) -> AnyElement {
    let mut pane = self.pane.borrow_mut();
    if let Some(to) = self.sweep.step(pane.log.scroll.scrolled(), pane.log.scroll.overflow(), Instant::now()) {
      pane.log.scroll.jump(to);
    }
    raw_view::raw_view(samples::RUNNING_CURRENT, &[], self.run.as_ref(), &mut pane)
  }
}

struct LongBacklog {
  issues: Arc<Listing>,
  pane: RefCell<IssuesPane>,
  sweep: Sweep,
}

impl LongBacklog {
  fn new(sweep: Sweep, count: usize) -> LongBacklog {
    LongBacklog {
      issues: Arc::new(Listing::new(stress::long_backlog(count))),
      pane: RefCell::new(IssuesPane::new()),
      sweep,
    }
  }

  fn draw(&self) -> AnyElement {
    let mut pane = self.pane.borrow_mut();
    if let Some(to) = self.sweep.step(pane.scroll.scrolled(), pane.scroll.overflow(), Instant::now()) {
      pane.scroll.jump(to);
    }
    let input = IssuesInput {
      issues: &self.issues,
      project: Path::new("/"),
      failure: None,
    };
    issues_sidebar::issues_sidebar(input, &mut pane)
  }
}

fn stressed(controls: AnyElement, shown: AnyElement) -> AnyElement {
  let pane = div().flex_1().min_h(px(0.)).flex().flex_col().child(shown);
  div().size_full().relative().flex().flex_col().child(controls).child(pane).child(stress::end_of_frame()).into_any_element()
}

fn long_raw_page() -> State {
  let held: OnceCell<LongRaw> = OnceCell::new();
  state("The long run log as printed", COLUMN, Some(SIDEBAR_HEIGHT), move |_, _| {
    let long = held.get_or_init(|| LongRaw::new(Sweep::new(), stress::ROUNDS));
    stressed(stress::controls(&long.sweep, None), long.draw())
  })
}

fn long_backlog_page() -> State {
  let held: OnceCell<LongBacklog> = OnceCell::new();
  state("2,000 issues in chains of ten", issues_sidebar::ISSUES_SIDEBAR_WIDTH, Some(SIDEBAR_HEIGHT), move |_, _| {
    let long = held.get_or_init(|| LongBacklog::new(Sweep::new(), stress::ISSUES));
    stressed(stress::controls(&long.sweep, None), long.draw())
  })
}

fn stress_widths(saga: bool, log: bool, window: f32) -> (f32, f32) {
  let (list, side) = agent_output::columns(window);
  let width = if saga { if log { list } else { COLUMN } } else { 0. } + if log { side } else { 0. };
  (width, side)
}

fn stress_page(name: &'static str, saga: bool, log: bool, window: f32) -> State {
  let (width, side) = stress_widths(saga, log, window);
  let held: RefCell<Option<Stressed>> = RefCell::new(None);
  state(name, width, Some(SIDEBAR_HEIGHT), move |window, cx| {
    let mut held = held.borrow_mut();
    let (sweep, long_saga, long_log) = held.get_or_insert_with(|| {
      let sweep = Sweep::new();
      let saga = saga.then(|| LongSaga::new(sweep.beside(), stress::STEPS));
      let log = log.then(|| LongLog::new(sweep.beside(), stress::ROUNDS, side)).flatten();
      (sweep, saga, log)
    });
    let controls = stress::controls(sweep, long_log.as_ref().map(|long| &long.arriving));
    let list = long_saga.as_mut().map(|long| long.draw(cx));
    let sidebar = long_log.as_ref().map(|long| long.draw(window, cx));
    let panes = div().flex_1().min_h(px(0.)).flex().children(list).children(sidebar);
    div().size_full().relative().flex().flex_col().child(controls).child(panes).child(stress::end_of_frame()).into_any_element()
  })
}

fn run_logs() -> Vec<State> {
  let width = agent_output::sidebar_width(WIDE_WINDOW);
  let none_kept = state("No run kept for the chosen step", width, Some(300.), move |_, cx| {
    let said = crate::sidebar::no_kept_run(3);
    let input = SidebarInput {
      run: None,
      failure: None,
      width,
      time: None,
      none_kept: Some(said),
      latest: None,
      fade: 0.,
      opened: false,
      open: unopened(),
    };
    agent_sidebar::agent_sidebar(input, &SidebarLog::new(), &|text| columns::measure(cx, text, 14., FontWeight::NORMAL))
  });
  vec![
    run_log("A builder at work", samples::BUILD_LOG, None, None, false),
    run_log("A list review, two rounds", samples::REVIEW_LOG, None, None, false),
    run_log("The same review, scrolled to its first round", samples::REVIEW_LOG, None, None, true),
    run_log("Under an earlier step's run", samples::REVIEW_LOG, Some(samples::CHECK_LOG), None, false),
    run_log("A log that could not be read", samples::CHECK_LOG, None, Some("saga: cannot read .saga/agents/csv-export.log: permission denied"), false),
    run_log("No agent yet", "", None, None, false),
    none_kept,
  ]
}

fn run_log_entries() -> Vec<State> {
  let width = agent_output::sidebar_width(WIDE_WINDOW);
  let shown = |name, printed, past, keep: fn(&Entry) -> bool| {
    let prepared = agent_sidebar::prepare(printed, past, Path::new(""));
    let count = prepared.iter().map(|prepared| prepared.entries.entries.len()).sum();
    let scrolls: Vec<gpui::ScrollHandle> = (0..count).map(|_| gpui::ScrollHandle::new()).collect();
    state(name, width, None, move |_, _| {
      let entries = prepared.iter().flat_map(|prepared| prepared.entries.entries.iter()).filter(|entry| keep(entry));
      let entries = entries.zip(&scrolls).enumerate().map(|(index, (entry, scroll))| agent_sidebar::draw_at(entry, index, scroll));
      div().bg(rgb(PANEL)).flex().flex_col().children(entries).into_any_element()
    })
  };
  vec![
    shown("Round headings", samples::REVIEW_LOG, false, |entry| matches!(entry, Entry::Round(..))),
    shown("Commands, one failed", samples::REVIEW_LOG, false, |entry| matches!(entry, Entry::Commands(_))),
    shown("A diff", samples::BUILD_LOG, false, |entry| matches!(entry, Entry::Diff(_))),
    shown("The agent's text", samples::BUILD_LOG, false, |entry| matches!(entry, Entry::Text { .. })),
    shown("Results: rejected with findings, approved", samples::REVIEW_LOG, false, |entry| matches!(entry, Entry::Result(_))),
    shown("Results: no answer, escalated, approved", samples::ENDINGS_LOG, false, |entry| matches!(entry, Entry::Result(_))),
    shown("A check's rounds and output", samples::CHECK_LOG, false, |_| true),
    shown("An earlier step's run, dimmed", samples::CHECK_LOG, true, |_| true),
  ]
}

const UNREAD: Option<&str> = Some("saga: hooks.issues exited 1: bd: no database found");

fn issue_lists() -> Vec<State> {
  let shown = |name, found: Vec<Issue>, failure: Option<&'static str>, height| {
    let (found, pane) = (Arc::new(Listing::new(found)), RefCell::new(IssuesPane::new()));
    state(name, issues_sidebar::ISSUES_SIDEBAR_WIDTH, Some(height), move |_, _| {
      let input = IssuesInput {
        issues: &found,
        project: Path::new(""),
        failure,
      };
      issues_sidebar::issues_sidebar(input, &mut pane.borrow_mut())
    })
  };
  let found = || issues::parse(samples::ISSUES).unwrap_or_default();
  vec![
    shown("Active, next, locked and their dependencies", found(), None, 780.),
    shown("A later read failed, the last backlog kept", found(), UNREAD, 780.),
    shown("The first read failed", Vec::new(), UNREAD, 160.),
    shown("Empty", Vec::new(), None, 160.),
  ]
}

fn fact(key: &'static str, value: &str, color: u32, opens: bool) -> Fact {
  let open: sign_off::Open = Rc::new(|_, _| {});
  Fact {
    key,
    value: String::from(value),
    color,
    open: opens.then_some(open),
  }
}

fn facts() -> Vec<Fact> {
  vec![
    fact("Changed", "6 files, +214 -38", TEXT, false),
    fact("Reviews", "2 passed, 3 findings resolved", GREEN, false),
    fact("Screenshot", "/home/you/work/csv/.saga/screens/export-button-beside-the-table-title-at-720-wide-dark.png", BLUE, true),
    fact("On accept", "Draw the button beside the table's title", TEXT, false),
  ]
}

fn sign_off_dialog(lines: &[&str], focus: Focus) -> SignOffDialog {
  let labels = crate::sign_off::LABELS;
  SignOffDialog {
    title: crate::sign_off::sign_off_title(9),
    source: Some(String::from("saga / work")),
    lines: words(lines),
    listed: Vec::new(),
    note: None,
    facts: Vec::new(),
    screens: None,
    focus,
    hint: crate::sign_off::dialog_hint(labels, focus),
    buttons: buttons(labels, BLUE),
  }
}

fn text_fields() -> Vec<State> {
  let shown = |name: &'static str, before: &'static str, after: &'static str, focused: bool| state(name, dialog::SIGN_OFF_WIDTH, None, move |_, _| text_field(TextField { before, after, focused }));
  vec![
    shown("Empty", "", "", false),
    shown("Empty and focused", "", "", true),
    shown("Written, its caret inside", "The button overlaps ", "the title", true),
    shown("Written and left", "The button overlaps the title", "", false),
  ]
}

type Pose = fn(Point<Pixels>) -> Vec<viewer::Act>;

fn zoomed(center: Point<Pixels>) -> Vec<viewer::Act> {
  let at = center + point(px(-120.), px(-150.));
  vec![viewer::Act::Zoom { notches: 5., at }]
}

fn dragged(center: Point<Pixels>) -> Vec<viewer::Act> {
  let to = center + point(px(-200.), px(-250.));
  let mut acts = zoomed(center);
  acts.extend([viewer::Act::Grab(center), viewer::Act::Drag(to), viewer::Act::Release(to)]);
  acts
}

struct PosedViewer {
  viewing: Viewer,
  pose: Option<Pose>,
  closed: bool,
  first: (Vec<screens::Screen>, usize, Option<Pose>),
  visit: u64,
}

impl PosedViewer {
  fn new(screens: Vec<screens::Screen>, at: usize, pose: Option<Pose>) -> PosedViewer {
    PosedViewer {
      viewing: Viewer::new(screens.clone(), at),
      pose,
      closed: false,
      first: (screens, at, pose),
      visit: super::visit(),
    }
  }

  fn as_first_on_each_visit(&mut self) {
    if self.visit != super::visit() {
      let (screens, at, pose) = self.first.clone();
      *self = PosedViewer::new(screens, at, pose);
    }
  }

  fn act(&mut self, act: viewer::Act) {
    self.closed |= self.viewing.act(act);
  }

  fn settled(&mut self) -> bool {
    let Some(pose) = self.pose else { return true };
    let area = self.viewing.area.get();
    if area.is_empty() {
      return false;
    }
    self.pose = None;
    for act in pose(area.center()) {
      self.viewing.act(act);
    }
    true
  }
}

fn posed_viewer(posed: &Rc<RefCell<PosedViewer>>, window: &gpui::Window) -> AnyElement {
  posed.borrow_mut().as_first_on_each_visit();
  if !posed.borrow_mut().settled() {
    window.on_next_frame(|window, _| window.refresh());
  }
  let state = posed.clone();
  if posed.borrow().closed {
    let reopen = move |_: &gpui::ClickEvent, window: &mut gpui::Window, _: &mut App| {
      state.borrow_mut().closed = false;
      window.refresh();
    };
    let button = div().id("viewer-reopen").debug_selector(|| String::from("viewer-reopen")).px_3().py_1().rounded_full().border_1().border_color(rgb(LINE));
    let button = button.bg(rgb(SURFACE)).text_color(rgb(TEXT)).cursor_pointer().on_click(reopen).child("Open the viewer again");
    return div().size_full().flex().items_center().justify_center().child(button).into_any_element();
  }
  let on_act: viewer::OnAct = Rc::new(move |act, window, _| {
    state.borrow_mut().act(act);
    window.refresh();
  });
  viewer::viewer(&posed.borrow().viewing, 1., on_act)
}

fn viewers() -> Vec<State> {
  let screens = sample_screens();
  let shown = |name, screens: Vec<screens::Screen>, at, pose: Option<Pose>| {
    let posed = Rc::new(RefCell::new(PosedViewer::new(screens, at, pose)));
    state(name, DIALOG_FRAME, Some(600.), move |window, _| posed_viewer(&posed, window))
  };
  let mut three = screens.clone();
  let mut middle = three[0].clone();
  middle.path = middle.path.with_file_name("window-again.png");
  three.insert(1, middle);
  vec![
    shown("Just opened, the first of two", screens.clone(), 0, None),
    shown("The middle of three, an arrow on each side", three.clone(), 1, None),
    shown("Zoomed in at the pointer", screens.clone(), 0, Some(zoomed)),
    shown("Zoomed in, then dragged", screens.clone(), 0, Some(dragged)),
    shown("The last of two, both readable", three[..2].to_vec(), 1, None),
    shown("One that cannot be read, the last of two", screens.clone(), 1, None),
    shown("A step's only screenshot", screens[..1].to_vec(), 0, None),
  ]
}

fn sign_off_dialogs() -> Vec<State> {
  let shown = |name, height, made: Box<dyn Fn() -> SignOffDialog>| state(name, DIALOG_FRAME, Some(height), move |_, _| sign_off::sign_off_dialog(made(), 1., unclosed()));
  let pictures = sample_screens();
  vec![
    shown(
      "A chapter's sign-off, with its facts",
      520.,
      Box::new(move || SignOffDialog {
        title: String::from("SIGN OFF ON CHAPTER 2"),
        source: Some(String::from("saga / work")),
        note: Some(String::from("Step 9: Show the user the running window")),
        facts: facts(),
        ..sign_off_dialog(&["Write the rows"], Focus::Accept)
      }),
    ),
    shown(
      "With screenshots",
      680.,
      Box::new(move || SignOffDialog {
        screens: Some(screens::screens_strip(1, &pictures, Rc::new(|_, _, _| {}))),
        ..sign_off_dialog(&["Show the user the running window"], Focus::Accept)
      }),
    ),
    shown("Reject chosen", 320., Box::new(|| sign_off_dialog(&["Show the user the running window"], Focus::Reject))),
    shown(
      "Several requests at once",
      420.,
      Box::new(move || {
        let labels = ("Reject all", "Accept all");
        SignOffDialog {
          title: String::from("3 REQUESTS FROM CANON"),
          source: Some(String::from("saga / canon")),
          listed: words(&["new rule: quote every value", "new rule: header row first", "new rule: one column per file"]),
          hint: crate::sign_off::dialog_hint(labels, Focus::Accept),
          buttons: buttons(labels, BLUE),
          ..sign_off_dialog(&["3 new rule: quote every value"], Focus::Accept)
        }
      }),
    ),
  ]
}

fn switchers() -> Vec<State> {
  let rows = || {
    [("csv-export", "csv", TabState::Running), ("release", "saga", TabState::Working), ("crush-0-2", "crush", TabState::Quiet)]
      .map(|(name, folder, going)| SwitcherRow {
        name: String::from(name),
        folder: String::from(folder),
        going,
      })
      .into_iter()
      .collect()
  };
  vec![
    state("Three sagas, the second chosen", DIALOG_FRAME, Some(340.), move |_, _| switcher::switcher_dialog(rows(), 1, 1., unclosed())),
    state("None in progress", DIALOG_FRAME, Some(260.), |_, _| switcher::switcher_dialog(Vec::new(), 0, 1., unclosed())),
  ]
}

fn shortcut_lists() -> Vec<State> {
  vec![state("Every shortcut and mark", DIALOG_FRAME, Some(900.), |_, _| {
    shortcuts::shortcuts_dialog(keybindings::shortcuts(), shortcuts::legend(), 1., unclosed())
  })]
}

fn toast_card(id: u64, kind: ToastKind, title: &str, body: &str, jumps: bool) -> ToastCard {
  let (icon, color) = crate::toasts::face(kind);
  ToastCard {
    id,
    icon,
    color,
    title: String::from(title),
    body: String::from(body),
    jumps,
  }
}

fn toast_stacks() -> Vec<State> {
  let cards = move || {
    vec![
      toast_card(1, ToastKind::Waiting, "Step waiting for you", "csv: csv-export", true),
      toast_card(2, ToastKind::ChapterDone, "Chapter done", "csv: csv-export: chapter 2", false),
      toast_card(3, ToastKind::SagaComplete, "Saga complete", "saga: release", false),
      toast_card(4, ToastKind::Failed, "Accept failed", "csv: request 7 is stale: the window shows the current one", false),
    ]
  };
  let stack = |cards| toasts::toast_stack(cards, TOAST_TOP, Rc::new(|_, _, _| {}), Rc::new(|_, _, _| {}));
  vec![
    state("Each kind", COLUMN, Some(400.), move |_, _| stack(cards())),
    state("A waiting step's, under the pointer", COLUMN, None, move |_, _| {
      let nothing: toasts::Dismissed = Rc::new(|_, _, _| {});
      let shown = cards().into_iter().take(1).map(|card| toasts::lit(toasts::toast(card, &nothing, &nothing)).w(px(328.)));
      padded().children(shown).into_any_element()
    }),
    state("One alone", COLUMN, Some(120.), move |_, _| stack(cards().into_iter().take(1).collect())),
  ]
}

fn pills() -> Vec<State> {
  let go_to = |name, label: &'static str, toward| state(name, COLUMN, Some(80.), move |_, _| pill::go_to_pill(String::from(label), toward, Rc::new(|_, _, _| {})));
  vec![
    go_to("The active step is above", "Active step 6", Toward::Up),
    go_to("The active step is below", "Active step 6", Toward::Down),
    state("The run log's newest line is below", agent_output::sidebar_width(WIDE_WINDOW), Some(80.), |_, _| pill::latest_pill(Rc::new(|_, _, _| {}))),
  ]
}

fn button_rows() -> Vec<State> {
  let shown = |name, made: fn() -> SignOffButtons| state(name, COLUMN, None, move |_, _| padded().child(sign_off::band_buttons(&made())).into_any_element());
  vec![
    shown("On a request", || accepting(BLUE)),
    shown("On a waiting step", || accepting(AMBER)),
    shown("Accept ringed", || SignOffButtons { ringed: Some(true), ..accepting(AMBER) }),
    shown("Reject ringed", || SignOffButtons { ringed: Some(false), ..accepting(AMBER) }),
    shown("Pressed", || SignOffButtons { busy: true, ..accepting(AMBER) }),
  ]
}

fn close_buttons() -> Vec<State> {
  vec![
    state("At rest", COLUMN, None, |_, _| padded().child(close_button::close_button("close", |_, _| {})).into_any_element()),
    state("Under the pointer", COLUMN, None, |_, _| {
      padded().child(close_button::lit(close_button::close_button("close-lit", |_, _| {}))).into_any_element()
    }),
  ]
}

fn marks() -> Vec<State> {
  let named = |glyph: AnyElement, name: &str| div().flex().items_center().gap_2().child(glyph).child(div().text_color(rgb(MUTED)).child(String::from(name)));
  let gates = state("Gates", COLUMN, None, move |_, _| {
    let shown = [Mark::Check, Mark::Review, Mark::Build, Mark::User].map(|mark| named(chapter_row::mark_glyph(Some(mark), MARK_SIZE), parse::mark_word(mark)));
    padded().children(shown).into_any_element()
  });
  let tabs = state("Tab states", COLUMN, None, move |_, _| {
    let shown = [(TabState::Running, "running"), (TabState::Complete, "complete"), (TabState::Bell, "bell"), (TabState::Problem, "problem")];
    padded().children(shown.map(|(state, name)| named(tabs::state_icon(&state, tabs::TAB_ICON), name))).into_any_element()
  });
  let active = state("Active step", COLUMN, None, move |_, _| {
    let shown = [
      (TabState::Running, "saga runs its gate"),
      (TabState::Working, "its agent works"),
      (TabState::Quiet, "quiet"),
      (TabState::Waits, "waits for you"),
      (TabState::Paused, "paused"),
    ];
    padded().children(shown.map(|(state, name)| named(tabs::state_icon(&state, style::GLYPH_SIZE), name))).into_any_element()
  });
  vec![gates, tabs, active]
}

fn text_effects() -> Vec<State> {
  const LONG: &str = "A line wider than its box fades out over its last 48 pixels instead of ending in dots";
  let shine = |name, running| state(name, COLUMN, None, move |_, _| padded().child(shine::shine(String::from("agent review gate"), rgb(MUTED), running)).into_any_element());
  let fade = |name, text: &'static str| {
    state(name, 320., None, move |_, _| {
      let fill = Fill { background: rgb(BACKGROUND), hovered: None };
      div().p(px(EDGE)).child(fade::trailing(text, fill)).into_any_element()
    })
  };
  vec![
    shine("Shine, running", true),
    shine("Shine, at rest", false),
    fade("Trailing fade, cut off", LONG),
    fade("Trailing fade, text that fits", "A short line"),
    state("A file name cut in its middle", 320., None, |_, _| {
      let name = file_name::cut("export-button-beside-the-table-title-at-720-wide-dark.png");
      div().p(px(EDGE)).child(name).into_any_element()
    }),
  ]
}

pub(crate) const COLORS: [(&str, u32, &str); 19] = [
  ("BACKGROUND", style::BACKGROUND, "the window and its dialogs"),
  ("PANEL", style::PANEL, "sidebars, band and status bar"),
  ("LINE", style::LINE, "borders, thumbs and a quiet button"),
  ("LIT", style::LIT, "a selected step, a toast under the pointer"),
  ("MUTED", style::MUTED, "labels and locked steps"),
  ("TEXT", style::TEXT, "text"),
  ("BLUE", style::BLUE, "active, running, a request's Accept, a diff's line numbers"),
  ("DAY_MOST", style::DAY_MOST, "a day or hour with over three quarters of the most ever done in one"),
  ("GREEN", style::GREEN, "passed, a diff's added lines"),
  ("AMBER", style::AMBER, "waiting on you"),
  ("RED", style::RED, "failed, a diff's removed lines"),
  ("CODE_KEYWORD", style::CODE_KEYWORD, "a keyword in code"),
  ("CODE_STRING", style::CODE_STRING, "a string in code"),
  ("CODE_COMMENT", style::CODE_COMMENT, "a comment in code"),
  ("CODE_NUMBER", style::CODE_NUMBER, "a number or constant in code"),
  ("CODE_FUNCTION", style::CODE_FUNCTION, "a function in code"),
  ("CODE_TYPE", style::CODE_TYPE, "a type in code"),
  ("SHINE", style::SHINE, "the light crossing a running label"),
  ("SCRIM", style::SCRIM, "the dark behind a dialog, half clear"),
];

pub(crate) const MIXES: [(&str, u32, &str, u32, &str); 11] = [
  ("HOVERED", style::HOVERED, "LINE", 30, "a tab under the pointer"),
  ("BAND", style::BAND, "LINE", 50, "the active step's row, commands and results in the run log"),
  ("SURFACE", style::SURFACE, "LINE", 65, "the shown tab, pills and toasts"),
  ("RULE", style::RULE, "MUTED", 45, "the rule beside a heading, an unpassed milestone's tick"),
  ("FAINT", style::FAINT, "MUTED", 70, "token counts"),
  ("DING", style::DING, "BLUE", 40, "a step or tab that just changed, the active segment at its dimmest"),
  ("DAY_FEW", style::DAY_FEW, "BLUE", 30, "a day or hour with up to a quarter of the most"),
  ("DAY_SOME", style::DAY_SOME, "BLUE", 55, "a day or hour with up to half of the most"),
  ("DAY_MANY", style::DAY_MANY, "BLUE", 85, "a day or hour with up to three quarters of the most"),
  ("WAITING", style::WAITING, "AMBER", 40, "a waiting tab at its brightest"),
  ("ATTENTION", style::ATTENTION, "RED", 40, "a tab with a bell at its brightest"),
];

fn swatch(fill: Rgba) -> Div {
  div().flex_none().w(px(56.)).h(px(24.)).rounded(px(4.)).border_1().border_color(rgb(LINE)).bg(fill)
}

fn palette() -> Vec<State> {
  let colors = state("Colors", COLUMN, None, |_, _| {
    let rows = COLORS.map(|(name, color, used)| {
      let code = div().flex_none().w(px(80.)).font_family(MONO_FAMILY).text_size(px(12.)).text_color(rgb(MUTED)).child(format!("#{:06x}", color));
      let named = div().flex_none().w(px(190.)).child(name);
      div()
        .flex()
        .items_center()
        .gap_3()
        .child(swatch(rgb(color)))
        .child(named)
        .child(code)
        .child(div().flex_1().min_w(px(0.)).text_color(rgb(MUTED)).child(used))
    });
    div().p(px(EDGE)).flex().flex_col().gap_2().children(rows).into_any_element()
  });
  let tint = |kind| diff::tint(kind).map_or(style::band_shade(), gpui::rgba);
  let see_through = |name: &str, color: gpui::Rgba| format!("{:.0}% {}, see-through", color.a * 100., name);
  let mixed = state("Mixed from them", COLUMN, None, move |_, _| {
    let solid = MIXES.map(|(name, color, from, percent, used)| (name, rgb(color), format!("{}% {}, {}% BACKGROUND", percent, from, 100 - percent), used));
    let clear = [
      ("Added line", "GREEN", tint(Kind::Added), "behind a diff's added lines"),
      ("Removed line", "RED", tint(Kind::Removed), "behind a diff's removed lines"),
      ("Dialog", "SCRIM", style::scrim(style::SCRIM_ALPHA), "over the window behind a dialog"),
      ("Screenshot", "SCRIM", style::scrim(style::VIEWER_SCRIM_ALPHA), "over the window behind a screenshot"),
    ];
    let clear = clear.map(|(name, from, color, used)| (name, color, see_through(from, color), used));
    let rows = solid.into_iter().chain(clear).map(|(name, color, recipe, used)| {
      let named = div().flex_none().w(px(110.)).child(name);
      let recipe = div().flex_none().w(px(230.)).child(recipe);
      let used = div().flex_1().min_w(px(0.)).text_color(rgb(MUTED)).child(used);
      div().flex().items_center().gap_3().child(swatch(color)).child(named).child(recipe).child(used)
    });
    div().p(px(EDGE)).flex().flex_col().gap_2().children(rows).into_any_element()
  });
  vec![colors, mixed]
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{AppContext, Context, Render, TestAppContext, Window, size};
  use std::alloc::{GlobalAlloc, Layout, System};

  struct Counted;

  thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
  }

  unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
      let _ = ALLOCATED.try_with(|allocated| allocated.set(allocated.get() + 1));
      unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, held: *mut u8, layout: Layout) {
      unsafe { System.dealloc(held, layout) }
    }
  }

  #[global_allocator]
  static COUNTED: Counted = Counted;

  type Drawn = Rc<RefCell<dyn FnMut(&mut Window, &App) -> AnyElement>>;

  fn allocated_by_a_redraw(cx: &mut TestAppContext, drawn: Drawn) -> usize {
    struct Shown(Drawn);
    impl Render for Shown {
      fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = (self.0.borrow_mut())(window, cx);
        div().size_full().flex().child(shown)
      }
    }
    let (view, cx) = cx.add_window_view(|_, _| Shown(drawn));
    cx.simulate_resize(size(px(1280.), px(800.)));
    let mut redraw = || {
      let before = ALLOCATED.get();
      view.update(cx, |_, cx| cx.notify());
      cx.run_until_parked();
      ALLOCATED.get() - before
    };
    for _ in 0..3 {
      redraw();
    }
    redraw()
  }

  fn assert_a_redraw_stays_level(cx: &mut TestAppContext, name: &str, drawn: impl Fn(usize) -> Drawn) {
    let (small, large) = (allocated_by_a_redraw(cx, drawn(1)), allocated_by_a_redraw(cx, drawn(10)));

    assert!(large * 2 <= small * 3, "{}: {} allocations small, {} ten times larger", name, small, large);
  }

  fn posed(cx: &mut TestAppContext, pose: Option<Pose>) -> (f32, Point<Pixels>) {
    let posed = Rc::new(RefCell::new(PosedViewer::new(sample_screens(), 0, pose)));
    let drawn = posed.clone();
    allocated_by_a_redraw(cx, Rc::new(RefCell::new(move |window: &mut Window, _: &App| posed_viewer(&drawn, window))));
    let viewing = &posed.borrow().viewing;
    (viewing.zoom, viewing.offset)
  }

  #[gpui::test]
  fn a_posed_viewer_zooms_at_its_pointer_and_then_drags_the_picture_from_there(cx: &mut TestAppContext) {
    let (still, zoomed_at, dragged_to) = (posed(cx, None), posed(cx, Some(zoomed)), posed(cx, Some(dragged)));

    assert_eq!(still, (1., Point::default()));
    assert!(zoomed_at.0 > 3. && zoomed_at.1.x > px(0.) && zoomed_at.1.y > px(0.), "{:?}", zoomed_at);
    let by = dragged_to.1 - zoomed_at.1;
    assert!((by.x + px(200.)).abs() < px(0.5) && (by.y + px(250.)).abs() < px(0.5), "{:?}", by);
  }

  #[gpui::test]
  fn a_closed_viewer_offers_to_open_again_and_opens_on_that_click(cx: &mut TestAppContext) {
    let posed = Rc::new(RefCell::new(PosedViewer::new(sample_screens(), 0, None)));
    posed.borrow_mut().act(viewer::Act::Close);
    let drawn = posed.clone();
    let (_, cx) = cx.add_window_view(move |_, _| ShownPosed(drawn));
    cx.simulate_resize(size(px(900.), px(600.)));
    cx.run_until_parked();
    let reopen = cx.debug_bounds("viewer-reopen").expect("the reopen button");

    cx.simulate_click(reopen.center(), gpui::Modifiers::none());

    assert!(!posed.borrow().closed);
    assert!(cx.debug_bounds("viewer-close").is_some());
  }

  struct ShownPosed(Rc<RefCell<PosedViewer>>);

  impl Render for ShownPosed {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      div().size_full().flex().child(posed_viewer(&self.0, window))
    }
  }

  #[test]
  fn the_stress_pages_split_their_width_as_the_window_does() {
    let (list, side) = agent_output::columns(BOTH_WINDOW);

    assert_eq!(
      [stress_widths(true, false, WIDE_WINDOW), stress_widths(false, true, WIDE_WINDOW), stress_widths(true, true, BOTH_WINDOW)],
      [
        (COLUMN, agent_output::sidebar_width(WIDE_WINDOW)),
        (agent_output::sidebar_width(WIDE_WINDOW), agent_output::sidebar_width(WIDE_WINDOW)),
        (list + side, side)
      ]
    );
    assert_eq!(list + side, BOTH_WINDOW);
  }

  #[test]
  fn a_viewer_changed_on_one_visit_opens_as_first_shown_on_the_next() {
    let mut posed = PosedViewer::new(sample_screens(), 0, Some(zoomed));
    posed.act(viewer::Act::Step(1));
    posed.act(viewer::Act::Close);
    posed.as_first_on_each_visit();
    let kept = (posed.viewing.at, posed.closed);

    super::super::next_visit();
    posed.as_first_on_each_visit();

    assert_eq!((kept, posed.viewing.at, posed.closed, posed.pose.is_some()), ((1, true), 0, false, true));
  }

  #[gpui::test]
  fn the_covered_saga_view_opens_at_its_top_and_points_down_to_its_active_step(cx: &mut TestAppContext) {
    struct Page(State);
    impl Render for Page {
      fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().child((self.0.draw)(window, cx))
      }
    }
    let page = covered_saga_view();
    let width = page.width;
    let (view, cx) = cx.add_window_view(move |_, _| Page(page));
    cx.simulate_resize(size(px(width), px(300.)));
    for _ in 0..4 {
      view.update(cx, |_, cx| cx.notify());
      cx.run_until_parked();
    }

    let pill = cx.debug_bounds("go-to-pill").expect("the pill");
    assert!(pill.top() > px(0.), "{:?}", pill);
  }

  #[test]
  fn only_a_viewer_with_a_pose_waits_to_be_measured() {
    let waits = |at, pose| !PosedViewer::new(sample_screens(), at, pose).settled();

    assert_eq!((waits(0, None), waits(1, None), waits(0, Some(zoomed))), (false, false, true));
  }

  #[gpui::test]
  fn a_redraw_of_a_saga_ten_times_longer_allocates_no_more(cx: &mut TestAppContext) {
    assert_a_redraw_stays_level(cx, "step list", |times| {
      let mut long = LongSaga::new(Sweep::new(), 200 * times);
      Rc::new(RefCell::new(move |_: &mut Window, cx: &App| long.draw(cx)))
    });
  }

  #[gpui::test]
  fn a_redraw_of_a_run_log_ten_times_longer_allocates_no_more(cx: &mut TestAppContext) {
    assert_a_redraw_stays_level(cx, "run log", |times| {
      let long = LongLog::new(Sweep::new(), times, agent_output::sidebar_width(WIDE_WINDOW)).expect("a log");
      Rc::new(RefCell::new(move |window: &mut Window, cx: &App| long.draw(window, cx)))
    });
  }

  #[gpui::test]
  fn a_redraw_of_a_raw_view_ten_times_longer_allocates_no_more(cx: &mut TestAppContext) {
    assert_a_redraw_stays_level(cx, "raw view", |times| {
      let long = LongRaw::new(Sweep::new(), times);
      Rc::new(RefCell::new(move |_: &mut Window, _: &App| long.draw()))
    });
  }

  #[gpui::test]
  fn a_redraw_of_a_backlog_ten_times_longer_allocates_no_more(cx: &mut TestAppContext) {
    assert_a_redraw_stays_level(cx, "backlog", |times| {
      let long = LongBacklog::new(Sweep::new(), 100 * times);
      Rc::new(RefCell::new(move |_: &mut Window, _: &App| long.draw()))
    });
  }

  #[gpui::test]
  fn a_sweep_scrolls_the_long_saga_down_and_the_long_log_up_from_its_foot(cx: &mut TestAppContext) {
    struct Shown(Rc<RefCell<(LongSaga, LongLog)>>);
    impl Render for Shown {
      fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (saga, log) = &mut *self.0.borrow_mut();
        div().size_full().flex().child(saga.draw(cx)).child(log.draw(window, cx))
      }
    }
    let cx = cx.add_empty_window();
    let sweep = Sweep::new();
    sweep.on.set(true);
    let held = Rc::new(RefCell::new((
      LongSaga::new(sweep.beside(), stress::STEPS),
      LongLog::new(sweep.beside(), stress::ROUNDS, agent_output::sidebar_width(WIDE_WINDOW)).expect("a long log"),
    )));
    for _ in 0..6 {
      let shown = held.clone();
      cx.draw(point(px(0.), px(0.)), size(px(1_600.), px(600.)), move |_, cx| cx.new(|_| Shown(shown)).into_any_element());
    }

    let held = held.borrow();
    let log = &held.1.log.borrow().pane.scroll;
    assert!(held.0.lazy.scroll.scrolled() > 0.);
    assert!(log.scrolled() < log.overflow(), "{} of {}", log.scrolled(), log.overflow());
  }

  #[gpui::test]
  fn a_sweep_scrolls_the_long_backlog_down_and_the_long_raw_view_up_from_its_foot(cx: &mut TestAppContext) {
    let sweep = Sweep::new();
    sweep.on.set(true);
    let held = Rc::new((LongBacklog::new(sweep.beside(), 200), LongRaw::new(sweep.beside(), 1)));
    let shown = held.clone();

    allocated_by_a_redraw(
      cx,
      Rc::new(RefCell::new(move |_: &mut Window, _: &App| div().size_full().flex().child(shown.0.draw()).child(shown.1.draw()).into_any_element())),
    );

    let (backlog, raw) = (&held.0.pane.borrow().scroll, &held.1.pane.borrow().log.scroll);
    assert!(backlog.scrolled() > 0.);
    assert!(raw.scrolled() < raw.overflow(), "{} of {}", raw.scrolled(), raw.overflow());
  }
}

use crate::days;
use crate::days::{Measure, Press, Shown, Spot, Tally};
use crate::style;
use crate::style::{DAY_FEW, DAY_MANY, DAY_MOST, DAY_SOME, LINE, LIT, MUTED, PANEL, SURFACE, TEXT};
use gpui::{AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Point, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, anchored, canvas, deferred, div, px, rgb};
use lib::local_time::{Day, Moment};
use std::cell::Cell;
use std::rc::Rc;

const YEAR: i32 = 53;
const GAP: f32 = 3.;
const LARGEST: f32 = 16.;
const SMALL: f32 = 12.;
const DAY_NAMES: f32 = 48.;
const LABEL_SIZE: f32 = 11.;
const LABELS: f32 = 18.;
const BUTTON_SIZE: f32 = 13.;
const BUTTON_HEIGHT: f32 = 28.;
const SWITCH_HEIGHT: f32 = 32.;
const PART_WIDTH: f32 = 60.;
const POPUP_WIDTH: f32 = 200.;
const HOURS_OF_A_DAY: i32 = 24;

const SHADES: [u32; 5] = [LINE, DAY_FEW, DAY_SOME, DAY_MANY, DAY_MOST];

pub(crate) type OnPress = Rc<dyn Fn(Press, &mut Window, &mut App)>;

pub(crate) struct GridInput {
  pub(crate) tally: Rc<Tally>,
  pub(crate) shown: Shown,
  pub(crate) now: Moment,
  pub(crate) width: f32,
  pub(crate) in_log: Rc<dyn Fn(i32, i32) -> bool>,
  pub(crate) on_press: OnPress,
}

/// A square's side: a year of them fills the width, never so small that a week of hours would not fit.
fn side(width: f32) -> f32 {
  let hours = ((width - DAY_NAMES) / HOURS_OF_A_DAY as f32).floor() - GAP;
  ((width / YEAR as f32).floor() - GAP).clamp(SMALL.min(hours).max(1.), LARGEST)
}

/// Where each square stands: a column for each week of the year, or for each hour of a week.
#[derive(Clone, Copy)]
struct Squares {
  side: f32,
  first: i32,
  columns: i32,
  hours: bool,
  now: Moment,
}

impl Squares {
  fn of(input: &GridInput) -> Squares {
    let side = side(input.width);
    let weeks = (((input.width + GAP) / (side + GAP)) as i32).min(YEAR);
    let (first, columns) = input.shown.week.map_or((input.now.day.week() - 7 * (weeks - 1), weeks), |sunday| (sunday, HOURS_OF_A_DAY));
    Squares {
      side,
      first,
      columns,
      hours: input.shown.week.is_some(),
      now: input.now,
    }
  }

  fn step(self) -> f32 {
    self.side + GAP
  }

  fn left(self) -> f32 {
    if self.hours { DAY_NAMES } else { 0. }
  }

  /// What stands in a column and a row, unless it is still to come.
  fn at(self, column: i32, row: i32) -> Option<Spot> {
    let inside = (0..self.columns).contains(&column) && (0..7).contains(&row);
    let spot = if self.hours { (self.first + row, Some(column)) } else { (self.first + 7 * column + row, None) };
    let come = (spot.0, spot.1.unwrap_or(0)) <= (self.now.day.number(), self.now.hour);
    (inside && come).then_some(spot)
  }

  fn under(self, x: f32, y: f32) -> Option<Spot> {
    self.at(((x - self.left()) / self.step()).floor() as i32, (y / self.step()).floor() as i32)
  }

  fn all(self) -> impl Iterator<Item = (i32, i32, Spot)> {
    (0..self.columns).flat_map(move |column| (0..7).filter_map(move |row| Some((column, row, self.at(column, row)?))))
  }

  fn place(self, square: Div, column: i32, row: i32) -> Div {
    let (left, top) = (self.left() + column as f32 * self.step(), row as f32 * self.step());
    square.absolute().left(px(left)).top(px(top)).size(px(self.side)).rounded(px(2.5))
  }
}

fn popup(input: &GridInput, (day, hour): Spot) -> Div {
  let measure = input.shown.measure;
  let count = input.tally.of(measure).count(day, hour);
  let title = days::place_named(day, hour);
  let words = measure.words(count.map_or(0, |count| count.total));
  let shares = count.map(days::Count::shares).unwrap_or_default();
  let drawn = format!("day-popup {} | {} | {:?}", title, words, shares);
  let share = |(name, count): (String, usize)| {
    let name = div().min_w(px(0.)).flex_1().truncate().child(name);
    div().flex().gap_3().text_color(rgb(MUTED)).child(name).child(days::grouped(count))
  };
  let note = (measure == Measure::Commit).then(|| div().text_color(rgb(MUTED)).child("Commits made by hand count too"));
  div()
    .debug_selector(move || drawn)
    .w(px(POPUP_WIDTH))
    .flex()
    .flex_col()
    .py_2()
    .px_3()
    .rounded(px(6.))
    .bg(rgb(LIT))
    .shadow_lg()
    .text_size(px(12.))
    .line_height(px(18.))
    .text_color(rgb(TEXT))
    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
    .child(words)
    .children(shares.into_iter().map(share))
    .children(note)
}

fn press_on(in_log: &dyn Fn(i32, i32) -> bool, (day, hour): Spot) -> Option<Press> {
  match hour {
    None => Some(Press::Week(day)),
    Some(hour) => in_log(day, hour).then_some(Press::Hour(day, hour)),
  }
}

/// The squares are plain, and the pointer is told by where it stands over them all: one that took the pointer by itself would cost as much as a line of the log.
fn squares(input: &GridInput, squares: Squares) -> Stateful<Div> {
  let counted = input.tally.of(input.shown.measure);
  let square = |(column, row, (day, hour)): (i32, i32, Spot)| {
    let shade = counted.shade(day, hour);
    let square = div().debug_selector(move || format!("square {}: {}", days::place_named(day, hour), shade)).bg(rgb(SHADES[shade]));
    squares.place(square, column, row)
  };
  let pointed = squares.all().find(|(.., spot)| Some(*spot) == input.shown.pointed).map(|(column, row, spot)| {
    let ring = div().border_1().border_color(rgb(TEXT));
    let ring = if press_on(&*input.in_log, spot).is_some() { ring.cursor_pointer() } else { ring };
    let popup = anchored().snap_to_window_with_margin(px(style::EDGE)).child(div().pt(px(squares.side + GAP)).child(popup(input, spot)));
    squares.place(ring, column, row).child(deferred(popup).with_priority(1))
  });
  let origin = Rc::new(Cell::new(Point::default()));
  let (placed, pointing) = (origin.clone(), origin.clone());
  let under = move |origin: Point<Pixels>, at: Point<Pixels>| squares.under(f32::from(at.x - origin.x), f32::from(at.y - origin.y));
  let (was, on_point, on_leave) = (input.shown.pointed, input.on_press.clone(), input.on_press.clone());
  let (on_press, in_log) = (input.on_press.clone(), input.in_log.clone());
  div()
    .id("squares")
    .relative()
    .w(px(squares.left() + squares.columns as f32 * squares.step() - GAP))
    .h(px(7. * squares.step() - GAP))
    .child(canvas(move |bounds, _, _| placed.set(bounds.origin), |_, (), _, _| {}).absolute().size_full())
    .children(squares.all().map(square))
    .children(pointed)
    .on_mouse_move(move |event, window, cx| {
      let now = under(pointing.get(), event.position);
      if now != was {
        on_point(Press::Point(now), window, cx);
      }
    })
    .on_hover(move |over, window, cx| {
      if !over {
        on_leave(Press::Point(None), window, cx);
      }
    })
    .on_click(move |event, window, cx| {
      let press = under(origin.get(), event.position()).and_then(|spot| press_on(&*in_log, spot));
      if let Some(press) = press {
        on_press(press, window, cx);
      }
    })
}

fn label(left: f32, text: String) -> Div {
  let drawn = format!("grid-label {text}");
  div().debug_selector(move || drawn).absolute().left(px(left)).child(text)
}

fn labels(shown: Vec<Div>) -> Div {
  div().relative().h(px(LABELS)).text_size(px(LABEL_SIZE)).line_height(px(14.)).text_color(rgb(MUTED)).children(shown)
}

fn months(squares: Squares) -> Vec<Div> {
  let named = |column: i32| {
    let month = |sunday: i32| Day::numbered(sunday).month();
    let sunday = squares.first + 7 * column;
    let begins = if column == 0 { month(sunday + 14) == month(sunday) } else { month(sunday - 7) != month(sunday) };
    begins.then(|| label(column as f32 * squares.step(), String::from(&month(sunday)[..3])))
  };
  (0..squares.columns).filter_map(named).collect()
}

fn hours(squares: Squares) -> Vec<Div> {
  (0..squares.columns).step_by(3).map(|hour| label(squares.left() + hour as f32 * squares.step(), format!("{:02}:00", hour))).collect()
}

fn day_names(squares: Squares) -> Vec<Div> {
  let name = |row: i32| {
    let day = Day::numbered(squares.first + row);
    let place = div().absolute().left(px(0.)).top(px(row as f32 * squares.step())).h(px(squares.side)).flex().items_center();
    place.text_size(px(LABEL_SIZE)).text_color(rgb(MUTED)).child(format!("{} {}", day.weekday(), day.of_month()))
  };
  (0..7).map(name).collect()
}

fn pressed(part: Stateful<Div>, press: Press, on_press: &OnPress) -> Stateful<Div> {
  let on_press = on_press.clone();
  part.cursor_pointer().on_click(move |_, window, cx| on_press(press, window, cx))
}

fn measure_button(input: &GridInput, measure: Measure) -> Stateful<Div> {
  let chosen = input.shown.measure == measure;
  let text = format!("{} {}", measure.title(), days::grouped(input.tally.of(measure).total));
  let drawn = format!("measure {}{}", text, if chosen { ", chosen" } else { "" });
  let button = div()
    .id(SharedString::from(measure.title()))
    .debug_selector(move || drawn)
    .flex_none()
    .h(px(BUTTON_HEIGHT))
    .px(px(10.))
    .flex()
    .items_center()
    .rounded(px(6.))
    .text_size(px(BUTTON_SIZE))
    .text_color(rgb(if chosen { TEXT } else { MUTED }))
    .child(text);
  let button = if chosen { button.bg(rgb(SURFACE)) } else { button.hover(|style| style.text_color(rgb(TEXT))) };
  pressed(button, Press::Measure(measure), &input.on_press)
}

fn switch(input: &GridInput) -> Div {
  let part = |name: &'static str, chosen: bool, press: Press| {
    let drawn = format!("view {}{}", name, if chosen { ", chosen" } else { "" });
    let part = div()
      .id(name)
      .debug_selector(move || drawn)
      .w(px(PART_WIDTH))
      .h_full()
      .flex()
      .items_center()
      .justify_center()
      .rounded(px(4.))
      .font_weight(FontWeight::MEDIUM)
      .text_color(rgb(if chosen { TEXT } else { MUTED }))
      .child(name);
    let part = if chosen { part.bg(rgb(PANEL)) } else { part.hover(|style| style.text_color(rgb(TEXT))) };
    pressed(part, press, &input.on_press)
  };
  let week = input.shown.week;
  div()
    .flex_none()
    .h(px(SWITCH_HEIGHT))
    .p(px(4.))
    .flex()
    .rounded(px(8.))
    .bg(rgb(LIT))
    .text_size(px(12.))
    .child(part("Year", week.is_none(), Press::Year))
    .child(part("Week", week.is_some(), Press::Week(input.now.day.number())))
}

pub(crate) fn day_grid(input: &GridInput) -> AnyElement {
  let named = input.shown.week.map(|sunday| {
    let named = days::week_named(sunday);
    let drawn = format!("week {named}");
    div().debug_selector(move || drawn).text_size(px(BUTTON_SIZE)).text_color(rgb(MUTED)).child(named)
  });
  let buttons = div().flex().flex_wrap().gap(px(4.)).children(Measure::ALL.map(|measure| measure_button(input, measure)));
  let view = div().flex_none().flex().items_center().gap_2().children(named).child(switch(input));
  let head = div().flex().flex_wrap().items_center().justify_between().gap_x(px(24.)).gap_y(px(8.)).child(buttons).child(view);
  let placed = Squares::of(input);
  let (above, beside) = if placed.hours { (hours(placed), day_names(placed)) } else { (months(placed), Vec::new()) };
  let grid = div().child(labels(above)).child(div().relative().children(beside).child(squares(input, placed)));
  div().debug_selector(|| String::from("day-grid")).flex().flex_col().gap(px(style::EDGE)).child(head).child(grid).into_any_element()
}

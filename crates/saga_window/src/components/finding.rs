use crate::style::{AMBER, LINE_RATIO, MUTED, RED};
use gpui::{Div, InteractiveElement, ParentElement, Styled, div, px, rgb};

const MARKS_SIZE: f32 = 12.;
const HARMS: [&str; 3] = ["high", "medium", "low"];
const LEVELS: [&str; 3] = ["certain", "likely", "doubtful"];

#[derive(Debug, Clone, PartialEq)]
pub struct Marks {
  pub harm: String,
  pub level: String,
}

/// The number or the word saga puts before a finding, and the finding.
fn numbered(line: &str) -> (&str, &str) {
  let start = match line.split_once(". ") {
    Some((number, _)) if number.parse::<usize>().is_ok() => number.len() + 2,
    _ if line.starts_with("skipped: ") => "skipped: ".len(),
    _ => 0,
  };
  line.split_at(start)
}

/// A finding without the harm and level saga opens it with, and those two. Only saga's own words there count.
pub(crate) fn split(line: &str) -> (String, Option<Marks>) {
  let (number, rest) = numbered(line);
  let opened = HARMS.iter().flat_map(|harm| LEVELS.map(|level| (*harm, level))).find_map(|(harm, level)| {
    let words = rest.strip_prefix(&format!("{} harm, {}: ", harm, level))?;
    let marks = Marks {
      harm: String::from(harm),
      level: String::from(level),
    };
    Some((format!("{}{}", number, words), Some(marks)))
  });
  opened.unwrap_or_else(|| (String::from(line), None))
}

fn harm_color(harm: &str) -> u32 {
  match harm {
    "high" => RED,
    "medium" => AMBER,
    _ => MUTED,
  }
}

pub(crate) fn marks_line(marks: &Marks) -> Div {
  let harm = div().debug_selector(|| String::from("finding-harm")).text_color(rgb(harm_color(&marks.harm))).child(format!("{} harm", marks.harm));
  let level = div().debug_selector(|| String::from("finding-level")).child(marks.level.clone());
  let line = div().flex().flex_wrap().gap_x_3().text_size(px(MARKS_SIZE)).line_height(px(MARKS_SIZE * LINE_RATIO)).text_color(rgb(MUTED));
  line.child(harm).child(level)
}

pub(crate) fn finding(line: &str) -> Div {
  let (words, marks) = split(line);
  div().flex().flex_col().child(div().child(words)).children(marks.as_ref().map(marks_line))
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{IntoElement, point, size};

  #[test]
  fn a_finding_s_marks_leave_its_words_as_the_reviewer_wrote_them() {
    let words = "a (b).rs:3: prints high harm, likely: x (rule: Show (harm: low, level: likely)): asked again: no";
    for number in ["1. ", "12. ", "skipped: ", ""] {
      let read = split(&format!("{}medium harm, certain: {}", number, words));

      let marks = Marks {
        harm: String::from("medium"),
        level: String::from("certain"),
      };
      assert_eq!(read, (format!("{}{}", number, words), Some(marks)));
    }
  }

  #[test]
  fn a_line_saga_opened_with_no_marks_stays_whole() {
    for line in ["1. a.rs:3: old (harm: high, rule: it works)", "2. the user's words", "some harm, certain: x", "high harm, sure: x"] {
      assert_eq!(split(line), (String::from(line), None));
    }
  }

  #[test]
  fn each_harm_has_its_own_color() {
    assert_eq!(HARMS.map(harm_color), [RED, AMBER, MUTED]);
  }

  #[gpui::test]
  fn the_marks_stand_side_by_side_under_the_words_and_stay_inside_a_small_window(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let line = format!("1. medium harm, certain: a.rs:3: {}", "wrong ".repeat(20));
    for width in [180., 900.] {
      let line = line.clone();
      cx.draw(point(px(0.), px(0.)), size(px(width), px(900.)), move |_, _| {
        div().w(px(width)).child(finding(&line).debug_selector(|| String::from("finding"))).into_any_element()
      });
      let [whole, harm, level] = ["finding", "finding-harm", "finding-level"].map(|name| cx.debug_bounds(name).unwrap());

      assert!(whole.right() <= px(width) && level.right() <= px(width), "{:?} {:?}", whole, level);
      assert!(harm.top() > whole.top() && harm.top() == level.top() && level.left() > harm.right(), "{:?} {:?}", harm, level);
    }
  }
}

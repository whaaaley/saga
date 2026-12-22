use gpui::Keystroke;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Reason {
  text: String,
  caret: usize,
}

impl Reason {
  pub(crate) fn split(&self) -> (&str, &str) {
    self.text.split_at(self.caret)
  }

  pub(crate) fn sent(&self) -> Option<String> {
    let text = self.text.trim();
    (!text.is_empty()).then(|| String::from(text))
  }

  pub(crate) fn insert(&mut self, text: &str) {
    let line: String = text.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).collect();
    self.text.insert_str(self.caret, &line);
    self.caret += line.len();
  }

  pub(crate) fn typed(&mut self, key: &Keystroke) -> bool {
    let held = key.modifiers;
    let word = held.control;
    match key.key.as_str() {
      _ if held.alt || held.platform => return false,
      "backspace" => self.remove(self.before(word)..self.caret),
      "delete" => self.remove(self.caret..self.after(word)),
      "left" => self.caret = self.before(word),
      "right" => self.caret = self.after(word),
      "home" => self.caret = 0,
      "end" => self.caret = self.text.len(),
      _ if held.control => return false,
      _ => match key.key_char.as_deref().filter(|typed| !typed.chars().any(char::is_control)) {
        Some(typed) => self.insert(typed),
        None => return false,
      },
    }
    true
  }

  fn remove(&mut self, range: std::ops::Range<usize>) {
    self.caret = range.start;
    self.text.replace_range(range, "");
  }

  fn before(&self, word: bool) -> usize {
    let (left, _) = self.split();
    if word {
      return left.trim_end().rfind(' ').map_or(0, |space| space + 1);
    }
    left.char_indices().next_back().map_or(0, |(at, _)| at)
  }

  fn after(&self, word: bool) -> usize {
    let (left, right) = self.split();
    let length = if word {
      let skipped = right.len() - right.trim_start().len();
      right[skipped..].find(' ').map_or(right.len(), |space| skipped + space)
    } else {
      right.chars().next().map_or(0, char::len_utf8)
    };
    left.len() + length
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::Modifiers;

  fn key(name: &str, typed: Option<&str>, modifiers: Modifiers) -> Keystroke {
    Keystroke {
      modifiers,
      key: String::from(name),
      key_char: typed.map(String::from),
    }
  }

  fn plain(name: &str) -> Keystroke {
    key(name, None, Modifiers::none())
  }

  fn control(name: &str) -> Keystroke {
    key(name, None, Modifiers::control())
  }

  fn holding(text: &str) -> Reason {
    let mut reason = Reason::default();
    reason.insert(text);
    reason
  }

  fn after(text: &str, keys: &[Keystroke]) -> (String, String) {
    let mut reason = holding(text);
    for key in keys {
      reason.typed(key);
    }
    let (left, right) = reason.split();
    (String::from(left), String::from(right))
  }

  fn split(left: &str, right: &str) -> (String, String) {
    (String::from(left), String::from(right))
  }

  #[test]
  fn letters_the_window_binds_elsewhere_type_themselves() {
    let keys = [key("k", Some("k"), Modifiers::none()), key("space", Some(" "), Modifiers::none()), key("j", Some("J"), Modifiers::shift())];

    assert_eq!(after("", &keys), split("k J", ""));
  }

  #[test]
  fn the_caret_moves_by_letter_word_and_end_and_typing_lands_at_it() {
    assert_eq!(after("too é", &[plain("left")]), split("too ", "é"));
    assert_eq!(after("too wide", &[control("left")]), split("too ", "wide"));
    assert_eq!(after("too wide", &[plain("home"), plain("right")]), split("t", "oo wide"));
    assert_eq!(after("too wide", &[plain("home"), control("right"), control("right")]), split("too wide", ""));
    assert_eq!(after("too wide", &[plain("home"), plain("end")]), split("too wide", ""));
    assert_eq!(after("ab", &[plain("left"), key("x", Some("x"), Modifiers::none())]), split("ax", "b"));
  }

  #[test]
  fn backspace_and_delete_take_a_letter_or_a_word_and_nothing_past_an_end() {
    assert_eq!(after("aé", &[plain("backspace")]), split("a", ""));
    assert_eq!(after("too wide", &[control("backspace")]), split("too ", ""));
    assert_eq!(after("aé", &[plain("home"), plain("delete")]), split("", "é"));
    assert_eq!(after("too wide", &[plain("home"), control("delete")]), split("", " wide"));
    assert_eq!(after("", &[plain("backspace"), plain("delete")]), split("", ""));
  }

  #[test]
  fn a_shortcut_or_a_key_that_types_nothing_leaves_the_field_alone() {
    let mut reason = holding("a");
    let keys = [control("c"), key("x", Some("x"), Modifiers::alt()), plain("f1"), key("tab", Some("\t"), Modifiers::none())];

    assert_eq!(keys.map(|key| reason.typed(&key)), [false; 4]);
    assert_eq!(reason, holding("a"));
  }

  #[test]
  fn pasted_lines_join_into_one() {
    assert_eq!(holding("one\ntwo\tthree").sent(), Some(String::from("one two three")));
  }

  #[test]
  fn a_blank_reason_sends_nothing_and_a_written_one_goes_without_its_outer_spaces() {
    assert_eq!([Reason::default().sent(), holding("  ").sent()], [None, None]);
    assert_eq!(holding(" too wide ").sent(), Some(String::from("too wide")));
  }
}

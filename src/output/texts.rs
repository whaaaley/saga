use crate::*;

pub(crate) const NO_SAGA: &str = "no saga is started; run `saga start <saga>`";

pub(crate) const HELD_NEXT: &str = "next: tell the user these steps wait on them, then stop";

pub(crate) const EDITED: &str = "saga status shows the new order and numbers";

pub(crate) const NO_DODGE: &str = "add or move an entry to get past a failing step";

pub(crate) const ACCEPT_HINT: &str = "accept is the user's sign-off: run saga accept --yes only once the user approves the change in chat";

pub(crate) const SKILL_LINE: &str = "skill: read saga's SKILL.md before acting on this output";

pub(crate) const HAND_OFF: &str = "saga review hands the work to your reviewer, asking it to number each finding and open it with the path:line it concerns; the reviewer answers with its own key, and the step waits until it does";

pub(crate) const IN_CHECK: &str = "a check cannot change a saga";

// Names the chapter in every `saga advance`, `saga review` and `saga resolve` a text gives that names none yet.
pub(crate) fn with_chapter(text: &str, number: usize) -> String {
  let flag = format!(" --step {}", number);
  let mut named = String::from(text);
  for command in ["saga advance", "saga review", "saga resolve"] {
    let pieces: Vec<&str> = named.split(command).collect();
    let mut joined = String::from(pieces[0]);
    for piece in &pieces[1..] {
      joined.push_str(command);
      // A written `--saga <name>` keeps its place first, so the flag goes after it.
      let (named_saga, rest) = match piece.strip_prefix(" --saga ") {
        Some(after) => {
          let end = after.find(' ').unwrap_or(after.len());
          piece.split_at(" --saga ".len() + end)
        }
        None => ("", *piece),
      };
      joined.push_str(named_saga);
      if !rest.starts_with(" --step ") {
        joined.push_str(&flag);
      }
      joined.push_str(rest);
    }
    named = joined;
  }
  named
}

// Names the saga in every `saga advance`, `saga review`, `saga resolve` and `saga accept` a text gives that names none yet.
pub(crate) fn with_saga(text: &str, name: &str) -> String {
  let flag = format!(" --saga {}", shell_quoted(name));
  let mut named = String::from(text);
  for command in ["saga advance", "saga review", "saga resolve", "saga accept"] {
    let pieces: Vec<&str> = named.split(command).collect();
    let mut joined = String::from(pieces[0]);
    for piece in &pieces[1..] {
      joined.push_str(command);
      if !piece.starts_with(" --saga ") {
        joined.push_str(&flag);
      }
      joined.push_str(piece);
    }
    named = joined;
  }
  named
}

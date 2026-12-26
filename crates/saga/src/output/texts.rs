use crate::output::print;

pub(crate) const NO_SAGA: &str = "no saga is started; run `saga start <saga>`";

pub(crate) const RULE_LINE: &str = "rule: never loosen a check, and leave saga accept and saga reject to the user";

pub(crate) const REFUSED_HINT: &str = "run saga status to see every started saga";

pub(crate) const COMPLETE_HINT: &str = "the saga is complete; add the next chapter at its end, then run saga go";

pub(crate) const ENDED_HINT: &str = "saga status shows what else is started";

pub(crate) const ASKED_HINT: &str = "the user answers this in the window";

pub(crate) const IN_CHECK: &str = "a check cannot change a saga";

const GO: &str = "saga go";

pub(crate) fn with_saga(text: &str, name: &str) -> String {
  let flag = format!(" --saga {}", print::shell_quoted(name));
  let mut pieces = text.split(GO);
  let mut named = String::from(pieces.next().unwrap_or_default());
  for piece in pieces {
    let word = piece.starts_with(|next: char| next.is_ascii_alphanumeric());
    named.push_str(GO);
    if !word && !piece.starts_with(" --saga ") {
      named.push_str(&flag);
    }
    named.push_str(piece);
  }
  named
}

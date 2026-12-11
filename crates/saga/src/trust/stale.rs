use std::fmt;

// How a press whose request moved on is answered: by the generic stale line naming the request, or by its own message,
// as an accept's says what changed again.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Stale {
  Replaced,
  Shown,
}

// A command's failure: its message, and whether it means the request pressed has moved on, so decide branches on the
// kind the refusal was made with rather than on its wording.
#[derive(Debug)]
pub(crate) struct Failure {
  pub(crate) message: String,
  pub(crate) stale: Option<Stale>,
}

pub(crate) fn stale(kind: Stale, message: String) -> Failure {
  Failure { message, stale: Some(kind) }
}

impl From<String> for Failure {
  fn from(message: String) -> Self {
    Failure { message, stale: None }
  }
}

impl From<&str> for Failure {
  fn from(message: &str) -> Self {
    Failure { message: String::from(message), stale: None }
  }
}

impl From<anyhow::Error> for Failure {
  fn from(error: anyhow::Error) -> Self {
    Failure {
      message: format!("{:#}", error),
      stale: None,
    }
  }
}

impl std::error::Error for Failure {}

impl From<Failure> for String {
  fn from(failure: Failure) -> Self {
    failure.message
  }
}

impl fmt::Display for Failure {
  fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
    formatter.write_str(&self.message)
  }
}

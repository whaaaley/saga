use crate::format::saga::{Chapter, Check};

// The gate a step names in its saga file, the one name `--marks` prints and the window reads.
pub(crate) fn gate_name(chapter: &Chapter) -> &'static str {
  match &chapter.check {
    Check::Verdict {} if chapter.by_user => "user_review",
    Check::Verdict {} => "agent_review",
    Check::Command { .. } => "command_succeed",
    Check::Exists { .. } => "file_exists",
    Check::Updated { .. } => "file_updated",
    Check::Build { .. } => "agent_build",
  }
}

// The check as the `check:` line words it.
pub(crate) fn describe(check: &Check) -> String {
  match check {
    Check::Command { run, output: None } | Check::Build { run, output: None } => format!("command `{}` must pass", run),
    Check::Command { run, output: Some(output) } | Check::Build { run, output: Some(output) } => format!("command `{}` must pass and print {}", run, output),
    Check::Exists { path } => format!("file {} must exist", path),
    Check::Updated { path } if path.ends_with('/') => format!("a file in {} must be written this step and not be empty", path),
    Check::Updated { path } => format!("file {} must be written this step and not be empty", path),
    Check::Verdict {} => String::from("an approving unlock from its opener"),
  }
}

// The fields a step's fingerprint hashes, a renamed gate keeping the fields of the name it replaced, so moving a saga to
// the gate names is no change to its work.
pub(crate) fn fingerprint_fields(check: &Check) -> Vec<String> {
  let expected = |output: &Option<String>| match output {
    Some(output) => format!("pass\0output\0{}", output),
    None => String::from("pass"),
  };
  match check {
    Check::Command { run, output } => vec![String::from("command"), run.clone(), expected(output)],
    Check::Build { run, output } => vec![String::from("agent_build"), run.clone(), expected(output)],
    Check::Exists { path } => vec![String::from("file"), path.clone()],
    Check::Updated { path } => vec![String::from("file_updated"), path.clone()],
    Check::Verdict {} => vec![String::from("verdict")],
  }
}

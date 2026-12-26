use crate::format::include::folder_of;
use crate::format::saga::{Chapter, Check};
use lib::counts::counted;

pub(crate) fn gate_name(chapter: &Chapter, builder: bool) -> &'static str {
  match &chapter.check {
    Check::Verdict {} if chapter.by_user => "user_review",
    Check::Verdict {} => "agent_review",
    Check::Exists { .. } => "file_exists",
    Check::Updated { .. } => "file_updated",
    Check::Sections { .. } => "file_sections",
    Check::Build { .. } if builder => "agent_build",
    Check::Command { .. } | Check::Build { .. } => "command_succeed",
  }
}

pub(crate) fn describe(check: &Check, by_user: bool) -> String {
  let what = match check {
    Check::Command { run, output: None, .. } | Check::Build { run, output: None, .. } => format!("command `{}` must pass", run),
    Check::Command { run, output: Some(output), .. } | Check::Build { run, output: Some(output), .. } => format!("command `{}` must pass and print {}", run, output),
    Check::Exists { path, .. } => format!("file {} must exist", path),
    Check::Updated { path, .. } if path.ends_with('/') => format!("a file in {} must be written this step and not be empty", path),
    Check::Updated { path, .. } => format!("file {} must be written this step and not be empty", path),
    Check::Sections { path, sections, .. } => format!("`{}` must hold {}", path, counted(sections.len(), "section", "sections")),
    Check::Verdict {} if by_user => String::from("the user signs off"),
    Check::Verdict {} => String::from("the reviewer approves"),
  };
  match folder_of(check) {
    Some(cwd) => format!("{} in {}", what, cwd),
    None => what,
  }
}

pub(crate) fn fingerprint_fields(check: &Check) -> Vec<String> {
  let expected = |output: &Option<String>| match output {
    Some(output) => format!("pass\0output\0{}", output),
    None => String::from("pass"),
  };
  let mut fields = match check {
    Check::Command { run, output, .. } => vec![String::from("command"), run.clone(), expected(output)],
    Check::Build { run, output, .. } => vec![String::from("agent_build"), run.clone(), expected(output)],
    Check::Exists { path, .. } => vec![String::from("file"), path.clone()],
    Check::Updated { path, .. } => vec![String::from("file_updated"), path.clone()],
    Check::Sections { path, sections, .. } => [vec![String::from("file_sections"), path.clone(), format!("sections {}", sections.len())], sections.clone()].concat(),
    Check::Verdict {} => vec![String::from("verdict")],
  };
  if let Some(cwd) = folder_of(check) {
    fields.push(format!("cwd {}", cwd));
  }
  fields
}

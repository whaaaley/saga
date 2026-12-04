// Problems that cost only a side record, printed as one `warning: ` line each after the command's own output.
pub(crate) static WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn warn(problem: String) {
  if let Ok(mut warnings) = WARNINGS.lock() {
    warnings.push(problem);
  }
}

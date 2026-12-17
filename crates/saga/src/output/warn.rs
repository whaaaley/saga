pub(crate) static WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn warn(problem: String) {
  if let Ok(mut warnings) = WARNINGS.lock()
    && !warnings.contains(&problem)
  {
    warnings.push(problem);
  }
}

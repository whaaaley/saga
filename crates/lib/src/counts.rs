pub fn compact(count: impl Into<u128>) -> String {
  let count: u128 = count.into();
  if count >= 1_000_000_000 {
    return format!("{:.1}B", count as f64 / 1_000_000_000.0);
  }
  if count >= 1_000_000 {
    return format!("{:.1}M", count as f64 / 1_000_000.0);
  }
  if count >= 1_000 {
    return format!("{}k", count / 1_000);
  }
  count.to_string()
}

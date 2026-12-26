#[must_use]
pub fn counted<N: std::fmt::Display + PartialEq + From<u8>>(count: N, one: &str, many: &str) -> String {
  format!("{} {}", count, if count == N::from(1) { one } else { many })
}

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

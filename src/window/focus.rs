use crate::sign_off::DialogTarget;

// A button the Tab ring can land on: the target its pair signs off, and whether it is the pair's accept.
pub(crate) type Ringed = (DialogTarget, bool);

// The window's sign-off pairs top to bottom, each with whether it can be refused: the requests strip's above the list,
// then the header's, then each held row's in list order.
pub(crate) fn drawn_pairs(strip: &[DialogTarget], header: Option<bool>, rows: &[(usize, bool)]) -> Vec<(DialogTarget, bool)> {
  let mut pairs: Vec<(DialogTarget, bool)> = strip.iter().map(|target| (target.clone(), true)).collect();
  if let Some(rejectable) = header {
    pairs.push((DialogTarget::Header, rejectable));
  }
  pairs.extend(rows.iter().map(|(number, rejectable)| (DialogTarget::Row(*number), *rejectable)));
  pairs
}

// Every button the ring visits, top to bottom, from each sign-off pair in the order the window draws them and whether
// that pair can be refused.
pub(crate) fn focus_order(pairs: &[(DialogTarget, bool)]) -> Vec<Ringed> {
  let mut order = Vec::new();
  for (target, rejectable) in pairs {
    order.push((target.clone(), true));
    if *rejectable {
      order.push((target.clone(), false));
    }
  }
  order
}

// Where Tab, or Shift+Tab with `back`, moves the ring: on from the ringed button, wrapping at either end, and to the
// first or last button when none is ringed or the ringed one is gone.
pub(crate) fn ring_moved(order: &[Ringed], ringed: Option<&Ringed>, back: bool) -> Option<Ringed> {
  let count = order.len();
  if count == 0 {
    return None;
  }
  let at = ringed.and_then(|ringed| order.iter().position(|button| button == ringed));
  let next = match (at, back) {
    (None, false) => 0,
    (None, true) => count - 1,
    (Some(at), false) => (at + 1) % count,
    (Some(at), true) => (at + count - 1) % count,
  };
  Some(order[next].clone())
}

// The ring a read leaves: the ringed button while the window still draws it, and none once it is gone.
pub(crate) fn ring_kept(order: &[Ringed], ringed: Option<&Ringed>) -> Option<Ringed> {
  ringed.filter(|ringed| order.contains(ringed)).cloned()
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  fn pairs() -> Vec<(DialogTarget, bool)> {
    vec![(DialogTarget::Header, false), (DialogTarget::Row(4), true), (DialogTarget::Row(9), true)]
  }

  #[test]
  fn the_ring_visits_each_pair_top_to_bottom_accept_before_reject_and_skips_a_missing_reject() {
    let expected = vec![
      (DialogTarget::Header, true),
      (DialogTarget::Row(4), true),
      (DialogTarget::Row(4), false),
      (DialogTarget::Row(9), true),
      (DialogTarget::Row(9), false),
    ];

    assert_eq!(focus_order(&pairs()), expected);
  }

  #[test]
  fn the_pairs_run_from_the_requests_strip_through_the_header_to_the_held_rows() {
    let request = DialogTarget::Request {
      project: PathBuf::from("/p"),
      tool: String::from("parity"),
      id: String::from("a1"),
    };
    let expected = vec![(request.clone(), true), (DialogTarget::Header, false), (DialogTarget::Row(4), true), (DialogTarget::Row(9), false)];

    assert_eq!(drawn_pairs(&[request], Some(false), &[(4, true), (9, false)]), expected);
  }

  #[test]
  fn a_header_with_no_sign_off_leaves_only_the_strip_and_rows() {
    assert_eq!(drawn_pairs(&[], None, &[(4, true)]), vec![(DialogTarget::Row(4), true)]);
  }

  #[test]
  fn tab_with_no_ring_lands_on_the_first_button_and_shift_tab_on_the_last() {
    let order = focus_order(&pairs());

    assert_eq!(ring_moved(&order, None, false), Some((DialogTarget::Header, true)));
    assert_eq!(ring_moved(&order, None, true), Some((DialogTarget::Row(9), false)));
  }

  #[test]
  fn tab_moves_on_one_button_and_shift_tab_back_one() {
    let order = focus_order(&pairs());
    let ringed = (DialogTarget::Row(4), true);

    assert_eq!(ring_moved(&order, Some(&ringed), false), Some((DialogTarget::Row(4), false)));
    assert_eq!(ring_moved(&order, Some(&ringed), true), Some((DialogTarget::Header, true)));
  }

  #[test]
  fn tab_wraps_from_the_last_button_to_the_first_and_shift_tab_from_the_first_to_the_last() {
    let order = focus_order(&pairs());

    assert_eq!(ring_moved(&order, Some(&(DialogTarget::Row(9), false)), false), Some((DialogTarget::Header, true)));
    assert_eq!(ring_moved(&order, Some(&(DialogTarget::Header, true)), true), Some((DialogTarget::Row(9), false)));
  }

  #[test]
  fn tab_from_a_ringed_button_now_gone_lands_on_the_first_button() {
    let order = focus_order(&pairs());

    assert_eq!(ring_moved(&order, Some(&(DialogTarget::Row(2), true)), false), Some((DialogTarget::Header, true)));
  }

  #[test]
  fn no_buttons_leave_no_ring() {
    assert_eq!(ring_moved(&[], None, false), None);
  }

  #[test]
  fn a_read_keeps_a_ringed_button_still_drawn_and_clears_one_gone() {
    let order = focus_order(&pairs());
    let drawn = (DialogTarget::Row(4), true);
    let gone = (DialogTarget::Row(2), true);

    assert_eq!(ring_kept(&order, Some(&drawn)), Some(drawn));
    assert_eq!(ring_kept(&order, Some(&gone)), None);
  }
}

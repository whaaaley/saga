use crate::sign_off::DialogTarget;

pub(crate) type Ringed = (DialogTarget, bool);

pub(crate) fn drawn_pairs(strip: &[DialogTarget], saga: Option<bool>) -> Vec<(DialogTarget, bool)> {
  let mut pairs: Vec<(DialogTarget, bool)> = saga.map(|rejectable| (DialogTarget::Saga, rejectable)).into_iter().collect();
  pairs.extend(strip.iter().map(|target| (target.clone(), true)));
  pairs
}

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

pub(crate) fn ring_kept(order: &[Ringed], ringed: Option<&Ringed>) -> Option<Ringed> {
  ringed.filter(|ringed| order.contains(ringed)).cloned()
}

#[derive(Debug, PartialEq)]
pub(crate) struct WindowKeys {
  pub(crate) sign_off: bool,
  pub(crate) window: bool,
}

pub(crate) fn window_keys(dialog: bool, shortcuts: bool) -> WindowKeys {
  WindowKeys {
    sign_off: !dialog,
    window: !dialog && !shortcuts,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_open_shortcuts_leave_only_the_sign_off_key_and_a_dialog_leaves_none() {
    let acting = |dialog, shortcuts| {
      let keys = window_keys(dialog, shortcuts);
      (keys.sign_off, keys.window)
    };

    assert_eq!([acting(false, false), acting(false, true)], [(true, true), (true, false)]);
    assert_eq!([acting(true, false), acting(true, true)], [(false, false), (false, false)]);
  }
  use std::path::PathBuf;

  fn request(id: &str) -> DialogTarget {
    DialogTarget::Request {
      project: PathBuf::from("/p"),
      tool: String::from("other"),
      id: String::from(id),
    }
  }

  fn order() -> Vec<Ringed> {
    focus_order(&drawn_pairs(&[request("a1")], Some(true)))
  }

  #[test]
  fn the_ring_visits_the_saga_s_pair_then_the_strip_s_accept_before_reject() {
    let expected = vec![(DialogTarget::Saga, true), (DialogTarget::Saga, false), (request("a1"), true), (request("a1"), false)];

    assert_eq!(order(), expected);
  }

  #[test]
  fn the_ring_skips_a_missing_reject_and_a_saga_that_asks_nothing() {
    assert_eq!(focus_order(&drawn_pairs(&[], Some(false))), vec![(DialogTarget::Saga, true)]);
    assert_eq!(drawn_pairs(&[request("a1")], None), vec![(request("a1"), true)]);
  }

  #[test]
  fn tab_with_no_ring_lands_on_the_first_button_and_shift_tab_on_the_last() {
    assert_eq!(ring_moved(&order(), None, false), Some((DialogTarget::Saga, true)));
    assert_eq!(ring_moved(&order(), None, true), Some((request("a1"), false)));
  }

  #[test]
  fn tab_moves_on_one_button_and_shift_tab_back_one() {
    let ringed = (DialogTarget::Saga, false);

    assert_eq!(ring_moved(&order(), Some(&ringed), false), Some((request("a1"), true)));
    assert_eq!(ring_moved(&order(), Some(&ringed), true), Some((DialogTarget::Saga, true)));
  }

  #[test]
  fn tab_wraps_from_the_last_button_to_the_first_and_shift_tab_from_the_first_to_the_last() {
    let (first, last) = ((DialogTarget::Saga, true), (request("a1"), false));

    assert_eq!(ring_moved(&order(), Some(&last), false), Some(first.clone()));
    assert_eq!(ring_moved(&order(), Some(&first), true), Some(last));
  }

  #[test]
  fn tab_from_a_ringed_button_now_gone_lands_on_the_first_button() {
    assert_eq!(ring_moved(&order(), Some(&(request("b2"), true)), false), Some((DialogTarget::Saga, true)));
  }

  #[test]
  fn no_buttons_leave_no_ring() {
    assert_eq!(ring_moved(&[], None, false), None);
  }

  #[test]
  fn a_read_keeps_a_ringed_button_still_drawn_and_clears_one_gone() {
    let drawn = (request("a1"), true);

    assert_eq!(ring_kept(&order(), Some(&drawn)), Some(drawn));
    assert_eq!(ring_kept(&order(), Some(&(request("b2"), true))), None);
  }
}

use crate::components::scroll::Scroll;
use crate::list_rows::{Estimate, OVERDRAW, splice_in_place};
use crate::style::LINE;
use gpui::{ListAlignment, ListOffset, ListState, px, rgb};
use std::ops::Range;

pub(crate) const AT_FOOT: f32 = 1.;
const ROUNDING: f32 = 0.002;

pub(crate) fn at_foot(below: f32) -> bool {
  below <= AT_FOOT + ROUNDING
}

pub(crate) fn below_view(state: &ListState) -> Option<f32> {
  let (top, view) = (state.logical_scroll_top(), state.viewport_bounds().size.height);
  if top.item_ix >= state.item_count() {
    return Some(0.);
  }
  let mut below = -view - top.offset_in_item;
  for at in top.item_ix..state.item_count() {
    below += state.bounds_for_item(at)?.size.height;
    if below > view {
      return None;
    }
  }
  Some(f32::from(below))
}

pub(crate) struct LogPane {
  pub(crate) state: ListState,
  pub(crate) scroll: Scroll,
  pub(crate) following: bool,
  estimate: Estimate,
}

impl LogPane {
  pub(crate) fn new(row: f32) -> LogPane {
    let state = ListState::new(0, ListAlignment::Bottom, px(OVERDRAW));
    LogPane {
      scroll: Scroll::over_list(state.clone(), rgb(LINE)),
      state,
      following: true,
      estimate: Estimate::new(row),
    }
  }

  pub(crate) fn settle(&mut self) {
    let lands_at_foot = at_foot(self.scroll.overflow() - self.scroll.landing());
    let turned = self.scroll.take_turned();
    self.following = lands_at_foot || (self.following && !turned);
  }

  pub(crate) fn at_foot_now(&self) -> bool {
    let stays = self.scroll.overflow() - self.scroll.landing() < AT_FOOT + 1.;
    stays && below_view(&self.state).is_some_and(at_foot)
  }

  pub(crate) fn unchanged(&mut self) {
    self.estimate.keep(&self.state, false);
  }

  pub(crate) fn splice(&mut self, range: Range<usize>, count: usize, place_after: impl Fn(usize) -> usize) {
    splice_in_place(&self.state, range, count, place_after);
    self.estimate.keep(&self.state, true);
  }

  pub(crate) fn splice_keeping(&mut self, range: Range<usize>, count: usize, top: Option<ListOffset>) {
    self.state.splice(range, count);
    if let Some(top) = top {
      self.state.scroll_to(top);
    }
    self.estimate.keep(&self.state, true);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_log_up_to_a_pixel_above_its_foot_one_pixel_included_is_at_its_foot() {
    assert!(at_foot(0.));
    assert!(at_foot(0.5));
    assert!(at_foot(1.));
  }

  #[test]
  fn a_log_just_over_a_pixel_above_its_foot_is_not_at_its_foot() {
    assert!(!at_foot(1.01));
    assert!(!at_foot(300.));
  }
}

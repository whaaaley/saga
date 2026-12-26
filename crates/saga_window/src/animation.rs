pub(crate) const STEPS_A_SECOND: f64 = 12.;

pub(crate) const PULSE_STEPS: f64 = STEPS_A_SECOND * 1.5;

pub(crate) fn step_at(started: std::time::Instant, now: std::time::Instant) -> f64 {
  now.duration_since(started).as_secs_f64() * STEPS_A_SECOND
}

static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

static SHOWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn tick(now: std::time::Instant) {
  SHOWN.store(step_at(*STARTED.get_or_init(|| now), now).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn animation_step() -> f64 {
  f64::from_bits(SHOWN.load(std::sync::atomic::Ordering::Relaxed))
}

pub(crate) fn keep_moving(view: gpui::EntityId, window: &gpui::Window) {
  window.on_next_frame(move |_, cx| cx.notify(view));
}

/// A mark's turn costs a drawing of the whole window, so marks turn at 60 frames a second at most, however fast the display is.
pub(crate) const MARK_EVERY: std::time::Duration = std::time::Duration::from_micros(16_667);

const EARLY: std::time::Duration = std::time::Duration::from_millis(1);

/// Whether a view already waits for its marks' next turn. A frame drawn for something else in between must not start a second wait.
pub(crate) type Waiting = std::rc::Rc<std::cell::Cell<bool>>;

pub(crate) fn keep_turning(view: gpui::EntityId, waiting: &Waiting, window: &gpui::Window, cx: &gpui::App) {
  if !waiting.replace(true) {
    turn_after(cx.background_executor().now(), view, waiting.clone(), window);
  }
}

fn turn_after(drawn: std::time::Instant, view: gpui::EntityId, waiting: Waiting, window: &gpui::Window) {
  window.on_next_frame(move |window, cx| {
    if cx.background_executor().now() + EARLY < drawn + MARK_EVERY {
      turn_after(drawn, view, waiting, window);
    } else {
      waiting.set(false);
      cx.notify(view);
    }
  });
}

pub(crate) const DING_FADE: std::time::Duration = std::time::Duration::from_secs(1);

pub(crate) fn pass_pulse(since: std::time::Duration) -> Option<gpui::Rgba> {
  let faded = since.as_secs_f32() / DING_FADE.as_secs_f32();
  (faded < 1.).then(|| crate::style::blend(gpui::rgb(crate::style::DING), gpui::rgb(crate::style::BACKGROUND), faded))
}

pub(crate) fn spinner_turn(step: f64) -> f32 {
  (step / STEPS_A_SECOND).fract() as f32
}

pub(crate) fn pulse_turn(step: f64) -> f32 {
  (step / PULSE_STEPS).fract() as f32
}

pub(crate) fn shine_level(step: f64, index: usize, length: usize) -> f32 {
  let center = (step % (length as f64 + 4.)) as f32 - 2.;
  ((3. - (index as f32 - center).abs()) / 3.).max(0.)
}

pub(crate) fn pulse_level(step: f64) -> f32 {
  let turn = pulse_turn(step);
  let rise = if turn < 0.5 { turn * 2. } else { 2. - turn * 2. };
  gpui::ease_in_out(rise)
}

pub(crate) const DIALOG_FADE: std::time::Duration = std::time::Duration::from_millis(250);

pub(crate) fn dialog_fade_share(since: std::time::Duration) -> f32 {
  (since.as_secs_f32() / DIALOG_FADE.as_secs_f32()).min(1.)
}

pub(crate) fn dialog_opacity(delta: f32) -> f32 {
  gpui::ease_out_quint()(delta)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_passed_row_starts_at_the_ding_s_full_blue_with_no_fade_in() {
    assert_eq!(pass_pulse(std::time::Duration::ZERO), Some(gpui::rgb(crate::style::DING)));
  }

  #[test]
  fn a_passed_row_s_pulse_fades_toward_the_background_and_ends_at_ding_fade() {
    let midway = pass_pulse(DING_FADE / 2);
    let halfway = crate::style::blend(gpui::rgb(crate::style::DING), gpui::rgb(crate::style::BACKGROUND), 0.5);

    assert_eq!((midway, pass_pulse(DING_FADE)), (Some(halfway), None));
  }

  #[test]
  fn a_dialog_s_fade_share_runs_to_whole_at_its_fade_and_holds_there() {
    let shares = [dialog_fade_share(std::time::Duration::ZERO), dialog_fade_share(DIALOG_FADE / 2), dialog_fade_share(DIALOG_FADE * 3)];

    assert_eq!(shares, [0., 0.5, 1.]);
  }

  #[test]
  fn a_dialog_fades_in_from_clear_to_whole_over_its_fade() {
    let levels = [dialog_opacity(0.), dialog_opacity(0.5), dialog_opacity(1.)];

    assert_eq!((levels[0], levels[1] > 0. && levels[1] < 1., levels[2]), (0., true, 1.));
  }

  #[test]
  fn the_shine_is_white_at_its_center_and_fades_over_two_characters_each_side() {
    let levels: Vec<f32> = (3..=11).map(|index| shine_level(9., index, 17)).collect();

    assert_eq!(levels, vec![0., 0., 1. / 3., 2. / 3., 1., 2. / 3., 1. / 3., 0., 0.]);
  }

  #[test]
  fn the_shine_walks_one_character_a_step_and_starts_again_past_the_label() {
    assert_eq!(shine_level(10., 8, 17), 1.);
    assert_eq!(shine_level(10. + 21., 8, 17), 1.);
  }

  #[test]
  fn the_shine_moves_between_characters_within_a_step() {
    assert_eq!((shine_level(10.5, 8, 17), shine_level(10.5, 9, 17)), (2.5 / 3., 2.5 / 3.));
  }

  #[test]
  fn a_spinner_makes_a_whole_turn_a_second_moving_on_every_frame() {
    let started = std::time::Instant::now();
    let turn = |thousandths| spinner_turn(step_at(started, started + std::time::Duration::from_millis(thousandths)));

    let turns = [turn(0), turn(6), turn(250), turn(1_250)];

    let expected = [0., 0.006, 0.25, 0.25];
    assert!(turns.iter().zip(expected).all(|(turn, expected)| (turn - expected).abs() < 1e-4), "{:?}", turns);
  }

  #[test]
  fn a_pulse_rises_and_falls_once_each_cycle_and_starts_again() {
    let turns = [0., PULSE_STEPS / 4., PULSE_STEPS / 2., PULSE_STEPS].map(pulse_turn);
    let levels = [0., PULSE_STEPS / 2., PULSE_STEPS].map(pulse_level);

    assert_eq!((turns, levels), ([0., 0.25, 0.5, 0.], [0., 1., 0.]));
  }

  #[test]
  fn a_read_between_ticks_sees_the_step_the_last_tick_stored() {
    let now = std::time::Instant::now();
    tick(now);
    tick(now + std::time::Duration::from_secs(1));

    assert!(animation_step() >= STEPS_A_SECOND / 2., "{}", animation_step());
  }
}

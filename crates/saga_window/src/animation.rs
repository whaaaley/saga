// How far each looping animation has come at one step of the window's shared timer.

// How many steps a second the spinners and the pulse move on the window's shared timer.
pub(crate) const ANIMATION_STEPS: u64 = 12;

pub(crate) const ANIMATION_STEP: std::time::Duration = std::time::Duration::from_nanos(1_000_000_000 / ANIMATION_STEPS);

// One pulse of the active chapter's segment, a second and a half of steps.
pub(crate) const PULSE_STEPS: u64 = ANIMATION_STEPS * 3 / 2;

// The timer step a moment falls on, counted from when the window started, so a redraw between ticks keeps the phase.
pub(crate) fn step_at(started: std::time::Instant, now: std::time::Instant) -> u64 {
  (now.duration_since(started).as_nanos() / ANIMATION_STEP.as_nanos()) as u64
}

static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

static SHOWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

// Moves the shared step to the moment `now`, run only by the window's timer, so a redraw between ticks keeps the phase.
pub(crate) fn tick(now: std::time::Instant) {
  SHOWN.store(step_at(*STARTED.get_or_init(|| now), now), std::sync::atomic::Ordering::Relaxed);
}

// The step the last tick stored, so every spinner and the pulse drawn in one frame agree.
pub(crate) fn animation_step() -> u64 {
  SHOWN.load(std::sync::atomic::Ordering::Relaxed)
}

// How long a dinging tab's blue takes to fade back to its surface.
pub(crate) const DING_FADE: std::time::Duration = std::time::Duration::from_secs(1);

// A passed step's row fill `since` its pass was heard, the ding's blue at once fading to the list's background over
// `DING_FADE`, then none.
pub(crate) fn pass_pulse(since: std::time::Duration) -> Option<gpui::Rgba> {
  let faded = since.as_secs_f32() / DING_FADE.as_secs_f32();
  (faded < 1.).then(|| crate::style::blend(gpui::rgb(crate::style::DING), gpui::rgb(crate::style::BACKGROUND), faded))
}

// A spinner's share of a full turn at timer step `step`, a twelfth more each step.
pub(crate) fn spinner_turn(step: u64) -> f32 {
  (step % 12) as f32 / 12.
}

// The active chapter's pulse's share of its cycle at timer step `step`, one cycle every `PULSE_STEPS` steps.
pub(crate) fn pulse_turn(step: u64) -> f32 {
  (step % PULSE_STEPS) as f32 / PULSE_STEPS as f32
}

// How bright character `index` of a label `length` characters long is at timer step `step`, from 0 for its gray to 1
// for white: a shine five characters wide walks one character a step, entering before the first and leaving past
// the last.
pub(crate) fn shine_level(step: u64, index: usize, length: usize) -> f32 {
  let center = (step % (length as u64 + 4)) as f32 - 2.;
  ((3. - (index as f32 - center).abs()) / 3.).max(0.)
}

// How far a pulse has risen at timer step `step`, from 0 at its low to 1 at its top, easing in and out each way.
pub(crate) fn pulse_level(step: u64) -> f32 {
  let turn = pulse_turn(step);
  let rise = if turn < 0.5 { turn * 2. } else { 2. - turn * 2. };
  gpui::ease_in_out(rise)
}

// How long a dialog and its overlay take to fade in once it opens.
pub(crate) const DIALOG_FADE: std::time::Duration = std::time::Duration::from_millis(250);

// The share of its fade a dialog shown `since` ago has passed, held at 1 once it is over.
pub(crate) fn dialog_fade_share(since: std::time::Duration) -> f32 {
  (since.as_secs_f32() / DIALOG_FADE.as_secs_f32()).min(1.)
}

// A dialog's opacity once `delta` of its fade has passed, from 0 to 1.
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
    let levels: Vec<f32> = (3..=11).map(|index| shine_level(9, index, 17)).collect();

    assert_eq!(levels, vec![0., 0., 1. / 3., 2. / 3., 1., 2. / 3., 1. / 3., 0., 0.]);
  }

  #[test]
  fn the_shine_walks_one_character_a_step_and_starts_again_past_the_label() {
    assert_eq!(shine_level(10, 8, 17), 1.);
    assert_eq!(shine_level(10 + 21, 8, 17), 1.);
  }

  #[test]
  fn a_spinner_turns_a_twelfth_each_step_and_starts_again_after_a_full_turn() {
    let turns: Vec<f32> = (0..25).map(spinner_turn).collect();

    let expected: Vec<f32> = (0..25).map(|step| (step % 12) as f32 / 12.).collect();
    assert_eq!(turns, expected);
  }

  #[test]
  fn a_pulse_moves_evenly_through_its_cycle_and_starts_again() {
    let turns: Vec<f32> = (0..PULSE_STEPS * 2 + 1).map(pulse_turn).collect();

    let expected: Vec<f32> = (0..PULSE_STEPS * 2 + 1).map(|step| (step % PULSE_STEPS) as f32 / PULSE_STEPS as f32).collect();
    assert_eq!(turns, expected);
  }

  #[test]
  fn twelve_steps_take_a_second_to_within_a_microsecond() {
    let second = ANIMATION_STEP * ANIMATION_STEPS as u32;

    assert!(second.abs_diff(std::time::Duration::from_secs(1)) < std::time::Duration::from_micros(1), "{:?}", second);
  }

  #[test]
  fn a_redraw_before_the_next_tick_keeps_the_step() {
    let started = std::time::Instant::now();

    let step = step_at(started, started + ANIMATION_STEP * 3 - std::time::Duration::from_millis(1));

    assert_eq!(step, 2);
  }

  #[test]
  fn the_step_advances_once_at_each_tick() {
    let started = std::time::Instant::now();

    let step = step_at(started, started + ANIMATION_STEP * 3);

    assert_eq!(step, 3);
  }

  #[test]
  fn a_read_between_ticks_keeps_the_step_the_last_tick_stored() {
    let now = std::time::Instant::now();
    tick(now);
    tick(now + ANIMATION_STEP * 5);

    let step = animation_step();

    assert_eq!(step, animation_step());
    assert!(step >= 5, "{}", step);
  }

  #[test]
  fn no_window_component_animates_on_every_frame() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    let mut folders = vec![folder];
    while let Some(next) = folders.pop() {
      for entry in std::fs::read_dir(next).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
          folders.push(path);
        } else if std::fs::read_to_string(&path).unwrap_or_default().contains(&["with_", "animation("].concat()) {
          found.push(path);
        }
      }
    }

    assert!(found.is_empty(), "{:?}", found);
  }
}

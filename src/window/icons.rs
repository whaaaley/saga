use crate::*;

pub(crate) const SPINNER_LINE: f32 = 3.;

pub(crate) const SPINNER_PATH: &str = "spinner.svg";

pub(crate) const CHECKED_PATH: &str = "checked.svg";

pub(crate) const UNCHECKED_PATH: &str = "unchecked.svg";

pub(crate) const WARNING_PATH: &str = "warning.svg";

pub(crate) const SEARCH_PATH: &str = "search.svg";

pub(crate) const HELD_PATH: &str = "held.svg";

pub(crate) const LOCK_PATH: &str = "lock.svg";

pub(crate) const GATE_PATH: &str = "gate.svg";

pub(crate) const ROBOT_PATH: &str = "robot.svg";

pub(crate) const PERSON_PATH: &str = "person.svg";

pub(crate) const BELL_PATH: &str = "bell.svg";

// A comet from components' Spinner: a head at the right with a tail fading to clear over two half
// circles. GPUI draws an SVG as a mask in the text color, so the strokes are white.
pub(crate) fn spinner_svg() -> String {
  let center = ICON_SIZE / 2.;
  let radius = (ICON_SIZE - SPINNER_LINE) / 2.;
  let (left, right) = (center - radius, center + radius);
  let head = SPINNER_LINE / 2.;
  format!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 {ICON_SIZE} {ICON_SIZE}" width="{ICON_SIZE}" height="{ICON_SIZE}"><defs><linearGradient gradientUnits="userSpaceOnUse" id="lower" x1="{right}" x2="{left}" y1="{center}" y2="{center}"><stop offset="0" stop-color="white" stop-opacity="0"/><stop offset="1" stop-color="white" stop-opacity="0.5"/></linearGradient><linearGradient gradientUnits="userSpaceOnUse" id="upper" x1="{left}" x2="{right}" y1="{center}" y2="{center}"><stop offset="0" stop-color="white" stop-opacity="0.5"/><stop offset="1" stop-color="white" stop-opacity="1"/></linearGradient></defs><path d="M {right} {center} A {radius} {radius} 0 0 1 {left} {center}" stroke="url(#lower)" stroke-width="{SPINNER_LINE}"/><path d="M {left} {center} A {radius} {radius} 0 0 1 {right} {center}" stroke="url(#upper)" stroke-width="{SPINNER_LINE}"/><circle cx="{right}" cy="{center}" fill="white" r="{head}"/></svg>"#
  )
}

// The check from components' CheckboxIndicator on its 18-unit grid, in a circle at the icon size: a
// passed chapter's circle is filled with the check cut out, and a locked one's is an outline.
pub(crate) fn checkbox_svg(checked: bool) -> String {
  let body = if checked {
    r#"<mask id="check"><rect fill="white" height="18" width="18"/><path d="M5 9 L8 12 L13 6" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.75"/></mask><circle cx="9" cy="9" fill="white" mask="url(#check)" r="8.25"/>"#
  } else {
    r#"<circle cx="9" cy="9" r="8.25" stroke="white" stroke-width="1.5"/>"#
  };
  format!(r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="{ICON_SIZE}" height="{ICON_SIZE}">{body}</svg>"#)
}

pub(crate) const WARNING_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 32 32" width="32" height="32"><circle cx="16" cy="16" r="14" stroke="white" stroke-width="2"/><path d="M16 9 V18" stroke="white" stroke-linecap="round" stroke-width="2.5"/><circle cx="16" cy="23" fill="white" r="1.6"/></svg>"#;

// An X in a circle at the icon size, for a chapter held for the user.
pub(crate) const HELD_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><circle cx="9" cy="9" r="8.25" stroke="white" stroke-width="1.5"/><path d="M6.5 6.5 L11.5 11.5 M11.5 6.5 L6.5 11.5" stroke="white" stroke-linecap="round" stroke-width="1.75"/></svg>"#;

// A padlock, for a chapter of an entry blocked on held chapters it needs.
pub(crate) const LOCK_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><rect height="7.5" rx="1.5" stroke="white" stroke-width="1.5" width="10.5" x="3.75" y="8"/><path d="M6 8 V5.75 C6 4.1 7.35 2.75 9 2.75 C10.65 2.75 12 4.1 12 5.75 V8" stroke="white" stroke-linecap="round" stroke-width="1.5"/></svg>"#;

// A shield, for a chapter whose check saga runs itself.
pub(crate) const BELL_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><path d="M4.5 12.5 V8 C4.5 5.5 6.5 3.5 9 3.5 C11.5 3.5 13.5 5.5 13.5 8 V12.5 L15 14 H3 Z M7.5 15.5 C7.8 16.3 8.4 16.75 9 16.75 C9.6 16.75 10.2 16.3 10.5 15.5" stroke="white" stroke-linejoin="round" stroke-linecap="round" stroke-width="1.5"/></svg>"#;

pub(crate) const GATE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><path d="M9 1.75 L15 4 V8.5 C15 12.25 12.5 15 9 16.25 C5.5 15 3 12.25 3 8.5 V4 Z" stroke="white" stroke-linejoin="round" stroke-width="1.5"/></svg>"#;

// An outlined robot head, for an agent review gate its reviewer opens.
pub(crate) const ROBOT_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><rect height="9.5" rx="2.25" stroke="white" stroke-width="1.5" width="12.5" x="2.75" y="5.5"/><path d="M9 5.5 V3" stroke="white" stroke-linecap="round" stroke-width="1.5"/><circle cx="9" cy="2.25" fill="white" r="1"/><circle cx="6.5" cy="10" fill="white" r="1.25"/><circle cx="11.5" cy="10" fill="white" r="1.25"/></svg>"#;

// An outlined person, for a user gate only the user opens.
pub(crate) const PERSON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 18 18" width="18" height="18"><circle cx="9" cy="5.75" r="3" stroke="white" stroke-width="1.5"/><path d="M3.25 16 C3.5 12.5 6 10.75 9 10.75 C12 10.75 14.5 12.5 14.75 16" stroke="white" stroke-linecap="round" stroke-width="1.5"/></svg>"#;

pub(crate) const SEARCH_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 32 32" width="32" height="32"><circle cx="14" cy="14" r="9" stroke="white" stroke-width="2"/><path d="M21 21 L28 28" stroke="white" stroke-linecap="round" stroke-width="2.5"/></svg>"#;

pub(crate) const INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.otf");

pub(crate) const INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.otf");

// The OFL requires its full text to travel with every copy of the fonts, and an installed binary travels alone.
pub(crate) const INTER_LICENSE: &str = include_str!("../../assets/fonts/OFL.txt");

pub(crate) struct Assets;

impl AssetSource for Assets {
  fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
    let drawn = match path {
      SPINNER_PATH => spinner_svg(),
      CHECKED_PATH => checkbox_svg(true),
      UNCHECKED_PATH => checkbox_svg(false),
      WARNING_PATH => WARNING_SVG.into(),
      SEARCH_PATH => SEARCH_SVG.into(),
      HELD_PATH => HELD_SVG.into(),
      LOCK_PATH => LOCK_SVG.into(),
      GATE_PATH => GATE_SVG.into(),
      BELL_PATH => BELL_SVG.into(),
      ROBOT_PATH => ROBOT_SVG.into(),
      PERSON_PATH => PERSON_SVG.into(),
      _ => return Ok(None),
    };
    Ok(Some(Cow::Owned(drawn.into_bytes())))
  }

  fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
    Ok(vec![
      SPINNER_PATH.into(),
      CHECKED_PATH.into(),
      UNCHECKED_PATH.into(),
      WARNING_PATH.into(),
      SEARCH_PATH.into(),
      HELD_PATH.into(),
      LOCK_PATH.into(),
    ])
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_spinner_svg_fades_its_tail_into_a_head() {
    let drawn = spinner_svg();

    assert!(drawn.contains(r#"stop-opacity="0""#));
    assert!(drawn.contains(r#"<circle cx="22.5" cy="12" fill="white" r="1.5"/>"#));
  }

  #[test]
  fn a_checked_box_cuts_the_check_out_of_its_fill() {
    let drawn = checkbox_svg(true);

    assert!(drawn.contains(r#"mask="url(#check)""#));
    assert!(drawn.contains(r#"width="24" height="24""#));
  }

  #[test]
  fn an_unchecked_box_is_an_outline() {
    let drawn = checkbox_svg(false);

    assert!(drawn.contains(r#"stroke="white""#));
    assert!(!drawn.contains("mask"));
  }
}

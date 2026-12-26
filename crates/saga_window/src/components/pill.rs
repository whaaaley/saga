use crate::components::moving;
use crate::components::tabs;
use crate::go_to::Toward;
use crate::icons;
use crate::icons::{ARROW_DOWN_PATH, ARROW_UP_PATH, CLOSE_PATH, SMALL_ICON};
use crate::style::{BLUE, MUTED, SURFACE, TEXT};
use gpui::{AnyElement, App, ClickEvent, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px, rgb};
use std::rc::Rc;

pub type Clicked = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub struct GoToFace {
  pub icon: &'static str,
  pub name: String,
  pub detail: String,
}

pub fn go_to_face(label: String, toward: Toward) -> GoToFace {
  let icon = match toward {
    Toward::Up => ARROW_UP_PATH,
    Toward::Down => ARROW_DOWN_PATH,
  };
  GoToFace {
    icon,
    name: label,
    detail: String::from("Ctrl+G"),
  }
}

pub fn latest_face() -> GoToFace {
  GoToFace {
    icon: ARROW_DOWN_PATH,
    name: String::from("Latest"),
    detail: String::from("Ctrl+J"),
  }
}

pub fn go_to_pill(label: String, toward: Toward, clicked: Clicked) -> AnyElement {
  pill("go-to-pill", go_to_face(label, toward), clicked)
}

pub fn latest_pill(clicked: Clicked) -> AnyElement {
  pill("latest-pill", latest_face(), clicked)
}

pub fn close_pill(clicked: Clicked) -> AnyElement {
  let face = GoToFace {
    icon: CLOSE_PATH,
    name: String::from("Close the tab"),
    detail: String::from("Ctrl+W"),
  };
  pill("close-pill", face, clicked)
}

fn pill(id: &'static str, face: GoToFace, clicked: Clicked) -> AnyElement {
  let pill = tabs::tab_frame(id)
    .debug_selector(move || String::from(id))
    .px_2()
    .bg(rgb(SURFACE))
    .cursor_pointer()
    .on_click(move |event, window, cx| clicked(event, window, cx))
    .child(icons::icon(face.icon, SMALL_ICON).text_color(rgb(BLUE)))
    .child(div().text_size(px(13.)).text_color(rgb(TEXT)).child(face.name))
    .child(div().text_size(px(12.)).text_color(rgb(MUTED)).child(face.detail))
    .child(moving::cover());
  div().absolute().left_0().right_0().bottom(px(20.)).flex().justify_center().child(pill).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_pill_fills_a_tabs_icon_name_and_detail_with_its_arrow_label_and_shortcut() {
    let face = go_to_face(String::from("Active step 11"), Toward::Down);

    assert_eq!((face.icon, face.name.as_str(), face.detail.as_str()), (ARROW_DOWN_PATH, "Active step 11", "Ctrl+G"));
  }

  #[test]
  fn the_run_logs_pill_points_down_to_the_latest_line_with_its_shortcut() {
    let face = latest_face();

    assert_eq!((face.icon, face.name.as_str(), face.detail.as_str()), (ARROW_DOWN_PATH, "Latest", "Ctrl+J"));
  }
}

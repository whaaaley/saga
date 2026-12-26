#![allow(dead_code, reason = "the preview is a program of its own and uses only a part of the window's modules")]

use crate::icons::{Assets, INTER_REGULAR, INTER_SEMIBOLD, JETBRAINS_MONO_REGULAR};
use crate::preview::Preview;
use gpui::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use saga_format::{projects, version};
use std::borrow::Cow;
use std::process::exit;

mod animation;
mod columns;
mod days;
#[cfg(test)]
mod fixtures;
mod focus;
mod go_to;
mod icons;
mod issues;
mod keybindings;
#[cfg(target_os = "linux")]
mod keymap;
mod layout;
mod list_rows;
mod log;
mod notices;
mod parse;
mod picture;
mod preview;
mod screens;
mod sidebar;
mod sign_off;
mod sign_off_facts;
mod socket;
mod sound;
mod style;
#[cfg_attr(unix, path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod system;
mod tabs;
mod toasts;
mod unstarted;
mod watch;
#[cfg(windows)]
mod wsl;

mod components {
  pub mod agent_output;
  pub mod agent_sidebar;
  pub mod band;
  pub mod chapter_row;
  pub mod close_button;
  pub mod day_grid;
  pub mod dialog;
  pub mod diff;
  pub mod diff_block;
  pub mod fade;
  pub mod file_name;
  pub mod header;
  pub mod highlight;
  pub mod hold_button;
  pub mod issues_sidebar;
  pub mod log_pane;
  pub mod log_view;
  pub mod long_text;
  pub mod message;
  pub mod moving;
  pub mod pill;
  pub mod raw_text;
  pub mod raw_view;
  pub mod requests;
  pub mod saga_view;
  pub mod scroll;
  pub mod scroll_fade;
  pub mod section_heading;
  pub mod shine;
  pub mod shortcuts;
  pub mod sign_off;
  pub mod status_bar;
  pub mod switcher;
  pub mod tabs;
  pub mod toasts;
  pub mod viewer;
}

const WINDOW_WIDTH: f32 = 1280.;
const WINDOW_HEIGHT: f32 = 900.;
const BUILD_POLL: std::time::Duration = std::time::Duration::from_millis(250);

fn main() {
  let args: Vec<String> = std::env::args().skip(1).collect();
  if args == ["--list"] {
    println!("{}", preview::names().join("\n"));
    return;
  }
  let measured = match preview::stress::measured(&args).transpose() {
    Ok(measured) => measured,
    Err(refused) => {
      eprintln!("{}", refused);
      exit(2);
    }
  };
  let args = measured.as_ref().map_or(args, |(name, _)| vec![name.clone()]);
  let chosen = match preview::chosen(&args) {
    Ok(chosen) => chosen,
    Err(refused) => {
      eprintln!("{}", refused);
      exit(2);
    }
  };
  system::before_window();
  gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
    let fonts = [INTER_REGULAR, INTER_SEMIBOLD, JETBRAINS_MONO_REGULAR].map(Cow::Borrowed);
    if let Err(error) = cx.text_system().add_fonts(fonts.to_vec()) {
      eprintln!("cannot load the window's fonts: {}", error);
    }
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    if let Some((_, seconds)) = measured {
      preview::stress::measure(std::time::Duration::from_secs_f32(seconds), cx, |report, cx| {
        println!("{}", report);
        cx.quit();
      });
    }
    let options = WindowOptions {
      window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)), cx))),
      app_id: Some(String::from("saga-window-preview")),
      inactive_frame_interval: None,
      ..WindowOptions::default()
    };
    let opened = cx.open_window(options, |window, cx| {
      cx.new(|cx| {
        let shown = Preview::new(chosen, cx);
        window.focus(&shown.focus, cx);
        let name = shown.shown_name();
        window.on_next_frame(move |window, _| window.on_next_frame(move |_, _| println!("shown {}", name)));
        cx.spawn(async move |this, cx| {
          loop {
            cx.background_executor().timer(BUILD_POLL).await;
            let stepped = this.update(cx, |preview: &mut Preview, _| {
              if let Some((inode, executable, shown)) = preview.newer_build() {
                eprintln!("{}", sign_off::restart(&executable, false, None, &[shown], &mut || {}));
                preview.keep_running(inode);
              }
            });
            if stepped.is_err() {
              break;
            }
          }
        })
        .detach();
        shown
      })
    });
    if let Err(error) = opened {
      eprintln!("cannot open the preview: {}", error);
      exit(2);
    }
  });
}

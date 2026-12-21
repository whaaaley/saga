use gpui::{Bounds, Corners, IntoElement, Pixels, RenderImage, Size, Styled, canvas, px, size};
use image::imageops::{FilterType, resize};
use image::{Frame, RgbaImage};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const SMALLEST_LEVEL: u32 = 64;

#[derive(Debug)]
pub(crate) struct Picture {
  levels: Vec<Arc<RenderImage>>,
  fitted: Mutex<HashMap<u32, Arc<RenderImage>>>,
}

impl PartialEq for Picture {
  fn eq(&self, other: &Self) -> bool {
    self.levels[0] == other.levels[0]
  }
}

fn pixels(image: &RenderImage) -> (u32, u32) {
  let size = image.size(0);
  (size.width.0.unsigned_abs(), size.height.0.unsigned_abs())
}

fn shrunk(image: &RenderImage, width: u32, height: u32) -> Option<Arc<RenderImage>> {
  let (from_width, from_height) = pixels(image);
  let whole = RgbaImage::from_raw(from_width, from_height, image.as_bytes(0)?.to_vec())?;
  let small = resize(&whole, width.max(1), height.max(1), FilterType::CatmullRom);
  Some(Arc::new(RenderImage::new(vec![Frame::new(small)])))
}

impl Picture {
  pub(crate) fn new(full: Arc<RenderImage>) -> Picture {
    let halved = |image: &Arc<RenderImage>| {
      let (width, height) = pixels(image);
      (width.min(height) >= SMALLEST_LEVEL * 2).then(|| shrunk(image, width / 2, height / 2)).flatten()
    };
    Picture {
      levels: std::iter::successors(Some(full), halved).collect(),
      fitted: Mutex::new(HashMap::new()),
    }
  }

  pub(crate) fn at_most(full: Arc<RenderImage>, width: u32) -> Picture {
    let (from_width, from_height) = pixels(&full);
    if from_width <= width {
      return Picture::new(full);
    }
    let height = (from_height as f32 * width as f32 / from_width as f32).round() as u32;
    let small = shrunk(&full, width, height).unwrap_or(full);
    Picture::new(small)
  }

  pub(crate) fn size(&self) -> Size<Pixels> {
    let (width, height) = pixels(&self.levels[0]);
    size(px(width as f32), px(height as f32))
  }

  pub(crate) fn level(&self, width: u32) -> Arc<RenderImage> {
    self.levels.iter().rev().find(|level| pixels(level).0 >= width).unwrap_or(&self.levels[0]).clone()
  }

  pub(crate) fn fitted(&self, width: u32) -> Arc<RenderImage> {
    let level = self.level(width);
    let (from_width, from_height) = pixels(&level);
    if width >= from_width {
      return level;
    }
    let height = (from_height as f32 * width as f32 / from_width as f32).round() as u32;
    let Ok(mut fitted) = self.fitted.lock() else { return level };
    if let Some(found) = fitted.get(&width) {
      return found.clone();
    }
    let made = shrunk(&level, width, height).unwrap_or(level);
    fitted.insert(width, made.clone());
    made
  }
}

pub(crate) fn across(picture: Size<Pixels>, area: Bounds<Pixels>) -> Bounds<Pixels> {
  Bounds::new(area.origin, size(area.size.width, picture.height * (area.size.width / picture.width)))
}

pub(crate) fn device_width(width: Pixels, window: &gpui::Window) -> u32 {
  (f32::from(width) * window.scale_factor()).round() as u32
}

pub(crate) fn shown(picture: Arc<Picture>) -> impl IntoElement {
  let paint = move |area: Bounds<Pixels>, _: (), window: &mut gpui::Window, _: &mut gpui::App| {
    let placed = across(picture.size(), area);
    let width = device_width(placed.size.width, window);
    let _ = window.paint_image(area, placed, Corners::default(), picture.fitted(width), 0, false);
  };
  canvas(|_, _, _| {}, paint).size_full()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::point;

  fn striped(width: u32, height: u32) -> Picture {
    let stripes = RgbaImage::from_fn(width, height, |x, _| image::Rgba(if x % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }));
    Picture::new(Arc::new(RenderImage::new(vec![Frame::new(stripes)])))
  }

  #[test]
  fn a_picture_shrunk_past_half_blends_the_pixels_it_drops_rather_than_skipping_them() {
    let picture = striped(1_000, 200);

    let small = picture.fitted(230);
    let bytes = small.as_bytes(0).unwrap();
    let inner: Vec<u8> = bytes.as_chunks::<4>().0.iter().skip(1).take(228).map(|pixel| pixel[0]).collect();

    assert_eq!(pixels(&small), (230, 46));
    assert!(inner.iter().all(|value| value.abs_diff(128) <= 12), "{:?}", inner);
  }

  #[test]
  fn a_picture_equals_one_of_the_same_pixels_after_it_is_fitted_and_no_other() {
    let full = striped(300, 200).levels[0].clone();
    let (one, same, other) = (Picture::new(full.clone()), Picture::new(full), striped(300, 200));

    one.fitted(90);

    assert_eq!((one == same, one == other), (true, false));
  }

  #[test]
  fn a_picture_is_fitted_to_one_width_once() {
    let picture = striped(1_000, 200);

    assert!(Arc::ptr_eq(&picture.fitted(230), &picture.fitted(230)));
  }

  #[test]
  fn a_picture_at_its_own_size_or_larger_draws_its_own_pixels() {
    let picture = striped(300, 200);

    let drawn = [picture.fitted(300), picture.fitted(900)].map(|image| Arc::ptr_eq(&image, &picture.levels[0]));

    assert_eq!(drawn, [true, true]);
  }

  #[test]
  fn a_level_is_never_narrower_than_asked_nor_twice_as_wide_while_a_smaller_one_exists() {
    let picture = striped(1_024, 1_024);

    let widths = [1_024, 600, 512, 300, 100].map(|width| pixels(&picture.level(width)).0);

    assert_eq!(widths, [1_024, 1_024, 512, 512, 128]);
  }

  #[test]
  fn a_picture_fills_its_area_s_width_from_the_top_keeping_its_shape() {
    let area = Bounds::new(point(px(10.), px(20.)), size(px(160.), px(90.)));

    let placed = across(size(px(80.), px(200.)), area);

    assert_eq!(placed, Bounds::new(point(px(10.), px(20.)), size(px(160.), px(400.))));
  }
}

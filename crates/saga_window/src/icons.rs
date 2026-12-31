use gpui::{AssetSource, SharedString, Styled, Svg, px, svg};
use std::borrow::Cow;

/// How wide an icon, a spinner or a mark is as seen. Only this file can make one, so there are no others than the four below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct IconSize(f32);

impl IconSize {
  pub(crate) const fn pixels(self) -> f32 {
    self.0
  }
}

pub(crate) const BIG_ICON: IconSize = IconSize(16.);

/// The gate at the end of a step's line: in the middle of a box as wide as a big icon, it lies on whole pixels.
pub(crate) const LINE_ICON: IconSize = IconSize(14.);

pub(crate) const SMALL_ICON: IconSize = IconSize(12.);

/// The pause button of a chapter, no taller than the heading beside it.
pub(crate) const TINY_ICON: IconSize = IconSize(8.);

pub(crate) fn icon(path: impl Into<SharedString>, size: IconSize) -> Svg {
  svg().path(path).size(px(size.pixels()))
}

pub(crate) const SPINNER_PATH: &str = "spinner.svg";

pub(crate) const CHECKED_PATH: &str = "checked.svg";

pub(crate) const UNCHECKED_PATH: &str = "unchecked.svg";

pub(crate) const WARNING_PATH: &str = "warning.svg";

pub(crate) const TRIANGLE_PATH: &str = "warning-triangle.svg";

pub(crate) const SEARCH_PATH: &str = "search.svg";

pub(crate) const LOCK_PATH: &str = "lock.svg";

pub(crate) const GATE_PATH: &str = "gate.svg";

pub(crate) const ROBOT_PATH: &str = "robot.svg";

pub(crate) const PERSON_PATH: &str = "person.svg";

pub(crate) const BELL_PATH: &str = "bell.svg";

pub(crate) const SIDEBAR_PATH: &str = "sidebar.svg";

pub(crate) const SIDEBAR_OPEN_PATH: &str = "sidebar-open.svg";

pub(crate) const TOAST_FAILED_PATH: &str = "toast-failed.svg";

pub(crate) const TOAST_WAITING_PATH: &str = "toast-waiting.svg";

pub(crate) const TOAST_CHAPTER_PATH: &str = "toast-chapter.svg";

pub(crate) const TOAST_SAGA_PATH: &str = "toast-saga.svg";

pub(crate) const CLOSE_PATH: &str = "close.svg";

pub(crate) const ARROW_UP_PATH: &str = "arrow-up.svg";

pub(crate) const ARROW_DOWN_PATH: &str = "arrow-down.svg";

pub(crate) const ISSUES_PATH: &str = "issues.svg";

pub(crate) const ISSUES_OPEN_PATH: &str = "issues-open.svg";

pub(crate) const LOG_PATH: &str = "log.svg";

pub(crate) const CHECK_PATH: &str = "check.svg";

pub(crate) const RETURNED_PATH: &str = "returned.svg";

pub(crate) const FIXED_PATH: &str = "fixed.svg";

pub(crate) const CLOCK_PATH: &str = "clock.svg";

pub(crate) const SKIPPED_PATH: &str = "skipped.svg";

pub(crate) const PAUSE_PATH: &str = "pause.svg";

pub(crate) const PAUSE_FILL_PATH: &str = "pause-fill.svg";

pub(crate) const MINIMIZE_PATH: &str = "minimize-window.svg";

pub(crate) const MAXIMIZE_PATH: &str = "maximize-window.svg";

pub(crate) const RESTORE_PATH: &str = "restore-window.svg";

pub(crate) const ICONS: [(&str, &[u8]); 33] = [
  (SPINNER_PATH, include_bytes!("../../../assets/icons/spinner.svg")),
  (CHECKED_PATH, include_bytes!("../../../assets/icons/check-circle-fill.svg")),
  (UNCHECKED_PATH, include_bytes!("../../../assets/icons/circle.svg")),
  (WARNING_PATH, include_bytes!("../../../assets/icons/warning-circle.svg")),
  (TRIANGLE_PATH, include_bytes!("../../../assets/icons/warning.svg")),
  (SEARCH_PATH, include_bytes!("../../../assets/icons/magnifying-glass.svg")),
  (LOCK_PATH, include_bytes!("../../../assets/icons/lock.svg")),
  (GATE_PATH, include_bytes!("../../../assets/icons/terminal-window.svg")),
  (ROBOT_PATH, include_bytes!("../../../assets/icons/robot.svg")),
  (PERSON_PATH, include_bytes!("../../../assets/icons/user.svg")),
  (BELL_PATH, include_bytes!("../../../assets/icons/bell.svg")),
  (SIDEBAR_PATH, include_bytes!("../../../assets/icons/sidebar-simple.svg")),
  (SIDEBAR_OPEN_PATH, include_bytes!("../../../assets/icons/sidebar-simple-fill.svg")),
  (TOAST_FAILED_PATH, include_bytes!("../../../assets/icons/x-circle.svg")),
  (TOAST_WAITING_PATH, include_bytes!("../../../assets/icons/hand.svg")),
  (TOAST_CHAPTER_PATH, include_bytes!("../../../assets/icons/check-circle.svg")),
  (TOAST_SAGA_PATH, include_bytes!("../../../assets/icons/flag-checkered.svg")),
  (CLOSE_PATH, include_bytes!("../../../assets/icons/x.svg")),
  (ARROW_UP_PATH, include_bytes!("../../../assets/icons/arrow-up.svg")),
  (ARROW_DOWN_PATH, include_bytes!("../../../assets/icons/arrow-down.svg")),
  (ISSUES_PATH, include_bytes!("../../../assets/icons/sidebar.svg")),
  (ISSUES_OPEN_PATH, include_bytes!("../../../assets/icons/sidebar-fill.svg")),
  (LOG_PATH, include_bytes!("../../../assets/icons/list-bullets-bold.svg")),
  (CHECK_PATH, include_bytes!("../../../assets/icons/check-bold.svg")),
  (RETURNED_PATH, include_bytes!("../../../assets/icons/arrow-u-up-left-bold.svg")),
  (FIXED_PATH, include_bytes!("../../../assets/icons/arrow-u-up-right-bold.svg")),
  (CLOCK_PATH, include_bytes!("../../../assets/icons/clock-bold.svg")),
  (SKIPPED_PATH, include_bytes!("../../../assets/icons/skip-forward-bold.svg")),
  (PAUSE_PATH, include_bytes!("../../../assets/icons/pause.svg")),
  (PAUSE_FILL_PATH, include_bytes!("../../../assets/icons/pause-fill.svg")),
  (MINIMIZE_PATH, include_bytes!("../../../assets/icons/minimize-window.svg")),
  (MAXIMIZE_PATH, include_bytes!("../../../assets/icons/maximize-window.svg")),
  (RESTORE_PATH, include_bytes!("../../../assets/icons/restore-window.svg")),
];

pub(crate) const INTER_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.otf");

pub(crate) const INTER_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.otf");

pub(crate) const JETBRAINS_MONO_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");

pub(crate) struct Assets;

impl AssetSource for Assets {
  fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
    Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
  }

  fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
    Ok(ICONS.iter().map(|(name, _)| SharedString::from(*name)).collect())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_icon_path_loads_its_file() {
    for (path, _) in ICONS {
      let loaded = Assets.load(path).unwrap();

      assert!(loaded.is_some_and(|bytes| bytes.starts_with(b"<svg")), "{}", path);
    }
  }

  #[test]
  fn what_is_seen_of_every_icon_begins_at_its_left_edge_and_ends_at_its_right_one() {
    let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(Assets));
    let side = 160;
    let size = gpui::size(gpui::DevicePixels(side), gpui::DevicePixels(side));
    let ends = |bytes: &[u8]| {
      let drawn = renderer.render_parsed(&renderer.parse_svg(bytes).unwrap(), gpui::SvgSize::Size(size)).unwrap();
      let width = drawn.size(0).width.0 as usize;
      let seen = |column: usize| drawn.as_bytes(0).unwrap().chunks_exact(4 * width).any(|row| row[4 * column + 3] > 127);
      [(0..width).find(|at| seen(*at)), (0..width).rfind(|at| seen(*at)).map(|at| width - 1 - at)]
    };
    let drawn = ICONS.iter().map(|(path, bytes)| (path, ends(bytes)));
    let off: Vec<_> = drawn.filter(|(_, ends)| ends.iter().any(|end| end.is_none_or(|end| end > 2))).collect();

    assert!(off.is_empty(), "off by tenths of a pixel: {off:?}");
  }

  /// How strongly each pixel is painted, row by row, of an icon drawn as wide and as high as this.
  fn painted(path: &str, side: usize) -> Vec<Vec<u8>> {
    let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(Assets));
    let size = gpui::size(gpui::DevicePixels(side as i32), gpui::DevicePixels(side as i32));
    let bytes = Assets.load(path).unwrap().unwrap_or_else(|| panic!("there is no {path}"));
    let drawn = renderer.render_parsed(&renderer.parse_svg(&bytes).unwrap(), gpui::SvgSize::Size(size)).unwrap();
    let width = drawn.size(0).width.0 as usize;
    drawn.as_bytes(0).unwrap().chunks_exact(4 * width).map(|row| row.as_chunks::<4>().0.iter().map(|pixel| pixel[3]).collect()).collect()
  }

  #[test]
  fn the_pause_icon_of_a_chapter_is_two_filled_bars_on_whole_pixels() {
    let rows = painted("pause-fill.svg", 8);
    let (inside, ends) = (&rows[1..7], [&rows[0], &rows[7]]);

    assert_eq!(rows.len(), 8);
    assert!(inside.iter().all(|row| row[..] == [255, 255, 255, 0, 0, 255, 255, 255]), "{rows:?}");
    assert!(ends.iter().all(|row| [1, 6].iter().all(|bar| row[*bar] == 255)), "the bars stop short of the ends: {rows:?}");
  }

  #[test]
  fn an_unknown_path_loads_nothing() {
    assert!(Assets.load("missing.svg").unwrap().is_none());
  }
}

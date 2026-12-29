use gpui::{Div, Styled, div, px};

/// Every distance and height of a view is a multiple of it.
pub(crate) const STEP: f32 = 4.;

/// Where a view's words begin, and how far before its right edge they end.
pub(crate) const EDGE: f32 = STEP * 3.;

/// From the left edge of an icon to the left edge of the text behind it.
pub(crate) const ICON_COLUMN: f32 = STEP * 8.;

/// The text behind an icon at the edge.
pub(crate) const BEHIND_ICON: f32 = EDGE + ICON_COLUMN;

/// The icon of a step, behind its number.
pub(crate) const STEP_ICON: f32 = STEP * 14.;

/// The title of a step, and the icon of what stands under one or behind a time.
pub(crate) const STEP_TEXT: f32 = STEP_ICON + ICON_COLUMN;

/// The text of what stands under a step, and a name behind a time and an icon.
pub(crate) const UNDER_TEXT: f32 = STEP_TEXT + ICON_COLUMN;

/// The text behind a name.
pub(crate) const ROW_TEXT: f32 = STEP * 58.;

/// The icon and the number in the band of a wide window, before the text on the line of a row's text.
pub(crate) const BAND_ICON: f32 = ROW_TEXT - ICON_COLUMN;

pub(crate) const BAND_NUMBER: f32 = BAND_ICON - (STEP_ICON - EDGE);

pub(crate) const BAR: f32 = STEP * 12.;

pub(crate) const SLIM_BAR: f32 = STEP * 9.;

pub(crate) const ROW: f32 = STEP * 8.;

pub(crate) const SLIM_ROW: f32 = STEP * 7.;

/// What begins on one line and has the room up to the next.
pub(crate) fn column(from: f32, to: f32) -> Div {
  div().flex_none().w(px(to - from))
}

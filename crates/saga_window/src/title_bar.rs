use gpui::{App, Bounds, Corners, Decorations, Edges, IntoElement, Pixels, Point, ResizeEdge, Rgba, Size, Styled, Tiling, Window, WindowButton, canvas, point, px};
use std::rc::Rc;

pub(crate) const BUTTON: f32 = 46.;
pub(crate) const GRIP: f32 = 64.;
pub(crate) const MARGIN: f32 = 16.;
pub(crate) const CORNER: f32 = 10.;
pub(crate) const SMALLEST: (f32, f32) = (320., 240.);

/// What saga draws of the window's frame. Without a tiling the system draws the edges itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Frame {
  pub(crate) left: Vec<WindowButton>,
  pub(crate) right: Vec<WindowButton>,
  pub(crate) maximized: bool,
  pub(crate) active: bool,
  /// The system acts on the buttons and the grip itself.
  pub(crate) native: bool,
  pub(crate) tiling: Option<Tiling>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Act {
  Press(WindowButton),
  Move,
  Resize(ResizeEdge),
}

type Read = Rc<dyn Fn(&Window, &App) -> Option<Frame>>;
type Asked = Rc<dyn Fn(Act, &mut Window)>;

/// How the window learns who draws its frame, and how it asks for a change of itself.
#[derive(Clone)]
pub(crate) struct Desk {
  pub(crate) frame: Read,
  pub(crate) act: Asked,
}

/// What the row of the tabs shows of itself in the room it has.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub(crate) enum Fit {
  Switcher,
  ShortTabs,
  LogIcon,
  Whole,
}

impl Frame {
  pub(crate) fn buttons(&self) -> impl Iterator<Item = WindowButton> {
    self.left.iter().chain(&self.right).copied()
  }

  pub(crate) fn fit(&self, width: f32) -> Fit {
    let room = width - GRIP - BUTTON * self.buttons().count() as f32;
    let steps = [(254., Fit::Whole), (197., Fit::LogIcon), (158., Fit::ShortTabs)];
    steps.into_iter().find(|(least, _)| room >= *least).map_or(Fit::Switcher, |(_, fit)| fit)
  }

  pub(crate) fn margins(&self) -> Edges<Pixels> {
    margins(self.tiling)
  }

  /// The corners of the bar at the window's foot.
  pub(crate) fn foot(&self) -> [Pixels; 2] {
    let margins = self.margins();
    [margins.left, margins.right].map(|side| px(if margins.bottom > px(0.) && side > px(0.) { CORNER } else { 0. }))
  }
}

pub(crate) fn margins(tiling: Option<Tiling>) -> Edges<Pixels> {
  let side = |joined: bool| px(if joined { 0. } else { MARGIN });
  tiling.map_or_else(Edges::default, |tiling| Edges {
    top: side(tiling.top),
    right: side(tiling.right),
    bottom: side(tiling.bottom),
    left: side(tiling.left),
  })
}

/// Which edges of a window touch another edge, where the desktop leaves the frame to the program. Those of a maximized one all do.
fn joined(decorations: Decorations, maximized: bool) -> Option<Tiling> {
  match decorations {
    Decorations::Server => None,
    Decorations::Client { .. } if maximized => Some(Tiling::tiled()),
    Decorations::Client { tiling } => Some(tiling),
  }
}

/// The frame of a window on a desktop that may leave it to the program.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn left_to_us(decorations: Decorations, layout: gpui::WindowButtonLayout, controls: gpui::WindowControls, maximized: bool, active: bool) -> Option<Frame> {
  let tiling = joined(decorations, maximized)?;
  let able = |button: &WindowButton| match button {
    WindowButton::Minimize => controls.minimize,
    WindowButton::Maximize => controls.maximize,
    WindowButton::Close => true,
  };
  let side = |buttons: [Option<WindowButton>; 3]| buttons.into_iter().flatten().filter(able).collect();
  Some(Frame {
    left: side(layout.left),
    right: side(layout.right),
    maximized,
    active,
    native: false,
    tiling: Some(tiling),
  })
}

pub(crate) fn label(button: WindowButton, maximized: bool) -> &'static str {
  match button {
    WindowButton::Minimize => "Minimize",
    WindowButton::Maximize if maximized => "Restore",
    WindowButton::Maximize => "Maximize",
    WindowButton::Close => "Close window",
  }
}

/// Where a press in the margin takes hold of which edge.
pub(crate) fn edges(window: Size<Pixels>, margins: Edges<Pixels>) -> Vec<(ResizeEdge, Bounds<Pixels>)> {
  let (across, down) = ([px(0.), margins.left, window.width - margins.right, window.width], [px(0.), margins.top, window.height - margins.bottom, window.height]);
  let places = [
    (ResizeEdge::TopLeft, 0, 0),
    (ResizeEdge::Top, 1, 0),
    (ResizeEdge::TopRight, 2, 0),
    (ResizeEdge::Left, 0, 1),
    (ResizeEdge::Right, 2, 1),
    (ResizeEdge::BottomLeft, 0, 2),
    (ResizeEdge::Bottom, 1, 2),
    (ResizeEdge::BottomRight, 2, 2),
  ];
  let place = |(edge, x, y): (ResizeEdge, usize, usize)| (edge, Bounds::from_corners(point(across[x], down[y]), point(across[x + 1], down[y + 1])));
  places.map(place).into_iter().filter(|(_, place)| !place.is_empty()).collect()
}

pub(crate) fn content(window: Size<Pixels>, margins: Edges<Pixels>) -> Bounds<Pixels> {
  Bounds::from_corners(point(margins.left, margins.top), point(window.width - margins.right, window.height - margins.bottom))
}

/// The corners of a part that are the window's own, where the desktop leaves them round.
pub(crate) fn corners(part: Bounds<Pixels>, window: Size<Pixels>, margins: Edges<Pixels>) -> Corners<Pixels> {
  let whole = content(window, margins);
  let round = |own: Point<Pixels>, corner: Point<Pixels>, sides: [Pixels; 2]| px(if own == corner && sides.iter().all(|side| *side > px(0.)) { CORNER } else { 0. });
  Corners {
    top_left: round(part.origin, whole.origin, [margins.top, margins.left]),
    top_right: round(part.top_right(), whole.top_right(), [margins.top, margins.right]),
    bottom_right: round(part.bottom_right(), whole.bottom_right(), [margins.bottom, margins.right]),
    bottom_left: round(part.bottom_left(), whole.bottom_left(), [margins.bottom, margins.left]),
  }
}

/// Fills the part it is the first child of, round where the window is.
pub(crate) fn ground(color: Rgba) -> impl IntoElement {
  let fill = move |part: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
    let round = corners(part, window.viewport_size(), margins(joined(window.window_decorations(), window.is_maximized())));
    window.paint_quad(gpui::fill(part, color).corner_radii(round));
  };
  canvas(|_, _, _| (), fill).absolute().top_0().left_0().size_full()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::size;
  use gpui::{WindowButtonLayout, WindowControls};

  const ALL: [Option<WindowButton>; 3] = [Some(WindowButton::Minimize), Some(WindowButton::Maximize), Some(WindowButton::Close)];

  fn floating() -> Decorations {
    Decorations::Client { tiling: Tiling::default() }
  }

  fn layout(left: [Option<WindowButton>; 3], right: [Option<WindowButton>; 3]) -> WindowButtonLayout {
    WindowButtonLayout { left, right }
  }

  #[test]
  fn a_desktop_that_draws_the_frame_leaves_saga_none() {
    assert_eq!(left_to_us(Decorations::Server, layout([None; 3], ALL), WindowControls::default(), false, true), None);
  }

  #[test]
  fn a_button_the_desktop_can_t_do_is_left_out_and_close_never_is() {
    let controls = WindowControls {
      minimize: false,
      maximize: false,
      ..WindowControls::default()
    };
    let sides = |controls, layout| left_to_us(floating(), layout, controls, false, true).map(|frame| (frame.left, frame.right));

    assert_eq!(sides(controls, layout([None; 3], ALL)), Some((Vec::new(), vec![WindowButton::Close])));
    let split = layout([Some(WindowButton::Close), None, None], [Some(WindowButton::Minimize), None, None]);
    assert_eq!(sides(WindowControls::default(), split), Some((vec![WindowButton::Close], vec![WindowButton::Minimize])));
  }

  #[test]
  fn a_maximized_window_has_no_margin_even_where_the_desktop_names_no_joined_edge() {
    let margins = |maximized| left_to_us(floating(), layout([None; 3], ALL), WindowControls::default(), maximized, true).unwrap().margins();

    assert_eq!(margins(false), Edges::all(px(16.)));
    assert_eq!(margins(true), Edges::default());
    let foot = |tiling| left_to_us(Decorations::Client { tiling }, layout([None; 3], ALL), WindowControls::default(), false, true).unwrap().foot();
    let left = Tiling { left: true, ..Tiling::default() };
    assert_eq!([foot(Tiling::default()), foot(left), foot(Tiling::tiled())], [[px(10.); 2], [px(0.), px(10.)], [px(0.); 2]]);
  }

  #[test]
  fn only_the_window_s_own_corners_are_round_and_none_beside_a_joined_edge() {
    let window = size(px(800.), px(600.));
    let round = |part, tiling| corners(part, window, margins(Some(tiling)));
    let whole = content(window, margins(Some(Tiling::default())));
    let foot = Bounds::from_corners(point(px(16.), px(548.)), point(px(784.), px(584.)));
    let free = Tiling::default();

    assert_eq!(round(whole, free), Corners::all(px(10.)));
    let below = Corners {
      bottom_left: px(10.),
      bottom_right: px(10.),
      ..Corners::default()
    };
    assert_eq!(round(foot, free), below);
    let left = Tiling { left: true, ..free };
    let beside = Corners {
      top_right: px(10.),
      bottom_right: px(10.),
      ..Corners::default()
    };
    assert_eq!(round(content(window, margins(Some(left))), left), beside);
    assert_eq!(corners(content(window, Edges::default()), window, Edges::default()), Corners::default());
  }
}

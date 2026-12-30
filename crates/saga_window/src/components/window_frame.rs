use crate::components::window_buttons::OnAct;
use crate::style;
use crate::style::LINE;
use crate::title_bar;
use crate::title_bar::{Act, CORNER, Frame};
use gpui::{AnyElement, App, BoxShadow, CursorStyle, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, ResizeEdge, Size, Styled, Window, div, point, px, rgb};

const SHADOW: f32 = 10.;
const SHADOW_DROP: f32 = 3.;
const SHADOW_ALPHA: f32 = 0.5;

fn cursor(edge: ResizeEdge) -> CursorStyle {
  match edge {
    ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
    ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
    ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
    ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
  }
}

fn shadows() -> Vec<BoxShadow> {
  let line = BoxShadow {
    color: rgb(LINE).into(),
    offset: point(px(0.), px(0.)),
    blur_radius: px(0.),
    spread_radius: px(1.),
    inset: false,
  };
  let dark = BoxShadow {
    color: style::scrim(SHADOW_ALPHA).into(),
    offset: point(px(0.), px(SHADOW_DROP)),
    blur_radius: px(SHADOW),
    ..line
  };
  vec![dark, line]
}

/// The window inside its margin, with the edges that resize it, where saga draws the frame.
pub fn window_frame(frame: Option<&Frame>, shown: Div, on_act: OnAct, size: Size<Pixels>) -> AnyElement {
  let whole = div().size_full();
  let Some(frame) = frame.filter(|frame| frame.tiling.is_some()) else { return whole.child(shown).into_any_element() };
  let margins = frame.margins();
  let edges = title_bar::edges(size, margins).into_iter().map(|(edge, place)| {
    let on_act = on_act.clone();
    let strip = div().debug_selector(move || format!("edge {edge:?}")).absolute().left(place.left()).top(place.top()).w(place.size.width).h(place.size.height);
    strip.cursor(cursor(edge)).on_mouse_down(MouseButton::Left, move |_, window: &mut Window, cx: &mut App| on_act(Act::Resize(edge), window, cx))
  });
  let inner = div()
    .debug_selector(|| String::from("window-content"))
    .size_full()
    .rounded(px(if frame.maximized { 0. } else { CORNER }))
    .shadow(shadows())
    .child(shown);
  let whole = whole.relative().pt(margins.top).pr(margins.right).pb(margins.bottom).pl(margins.left);
  whole.child(inner).children(edges).into_any_element()
}

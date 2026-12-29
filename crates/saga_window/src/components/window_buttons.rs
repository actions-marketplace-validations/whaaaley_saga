use crate::grid::BAR;
use crate::icons;
use crate::icons::{CLOSE_PATH, MAXIMIZE_PATH, MINIMIZE_PATH, RESTORE_PATH, SMALL_ICON};
use crate::style::{BLUE, GRIP, GRIP_LIT, LINE, LIT, MUTED, TEXT};
use crate::title_bar;
use crate::title_bar::{Act, BUTTON, CORNER, Frame, label};
use gpui::{
  App, DispatchPhase, Div, InteractiveElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Role, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, WindowButton, WindowControlArea, canvas, div,
  prelude::FluentBuilder, px, rgb,
};
use std::cell::Cell;
use std::rc::Rc;

const DOT: f32 = 3.;

pub type OnAct = Rc<dyn Fn(Act, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hold {
  #[default]
  Free,
  Pressed,
  Moving,
}

/// How the grip is held. A desktop that moves a window keeps the release for itself, so any pointer without a button lets go.
#[derive(Clone, Default)]
pub struct Held(Rc<Cell<Hold>>);

impl Held {
  fn set(&self, hold: Hold, window: &mut Window) {
    if self.0.replace(hold) != hold {
      window.refresh();
    }
  }
}

/// Saga's part of the frame, in the row of the tabs.
#[derive(Clone)]
pub struct TitleBar {
  pub frame: Frame,
  pub width: f32,
  pub ringed: Option<WindowButton>,
  pub held: Held,
  pub on_act: OnAct,
}

fn path(button: WindowButton, maximized: bool) -> &'static str {
  match button {
    WindowButton::Minimize => MINIMIZE_PATH,
    WindowButton::Maximize if maximized => RESTORE_PATH,
    WindowButton::Maximize => MAXIMIZE_PATH,
    WindowButton::Close => CLOSE_PATH,
  }
}

fn area(button: WindowButton) -> WindowControlArea {
  match button {
    WindowButton::Minimize => WindowControlArea::Min,
    WindowButton::Maximize => WindowControlArea::Max,
    WindowButton::Close => WindowControlArea::Close,
  }
}

/// Tells a screen reader what the button does.
pub fn named(button: Stateful<Div>, name: impl Into<SharedString>) -> Stateful<Div> {
  let name = name.into();
  button.role(Role::Button).aria_label(name.clone()).debug_selector(move || format!("button {name}"))
}

/// Leaves what a part does to the system, which then acts on it itself.
fn native(part: Stateful<Div>, area: WindowControlArea) -> Stateful<Div> {
  part.window_control_area(area).child(div().debug_selector(move || format!("native {area:?}")).absolute().top_0().left_0().size_full())
}

fn mark(path: &'static str, color: u32) -> Stateful<gpui::Svg> {
  icons::icon(path, SMALL_ICON).text_color(rgb(color)).debug_selector(move || format!("mark {path} {color:06x}")).id("mark")
}

fn window_button(bar: &TitleBar, button: WindowButton) -> Stateful<Div> {
  let (frame, name) = (&bar.frame, label(button, bar.frame.maximized));
  let mark = mark(path(button, frame.maximized), if frame.active { TEXT } else { MUTED });
  let margins = frame.margins();
  let corner = |end: Option<&WindowButton>, side: gpui::Pixels| end == Some(&button) && margins.top > px(0.) && side > px(0.);
  let shown = named(div().id(name), name)
    .group(name)
    .relative()
    .flex_none()
    .flex()
    .items_center()
    .justify_center()
    .w(px(BUTTON))
    .h_full()
    .when(corner(frame.left.first(), margins.left), |shown| shown.rounded_tl(px(CORNER)))
    .when(corner(frame.right.last(), margins.right), |shown| shown.rounded_tr(px(CORNER)))
    .hover(|style| style.bg(rgb(LIT)))
    .active(|style| style.bg(rgb(LINE)))
    .child(mark.group_active(name, |style| style.text_color(rgb(MUTED))))
    .children((bar.ringed == Some(button)).then(|| div().debug_selector(|| String::from("window-ring")).absolute().top_0().left_0().size_full().border_2().border_color(rgb(BLUE))));
  if frame.native {
    return native(shown, area(button));
  }
  let on_act = bar.on_act.clone();
  shown.on_click(move |_, window, cx| {
    cx.stop_propagation();
    on_act(Act::Press(button), window, cx);
  })
}

/// The buttons of one side, as high as the row and its line together.
pub fn window_buttons(bar: &TitleBar, left: bool) -> Option<Div> {
  let side = if left { &bar.frame.left } else { &bar.frame.right };
  (!side.is_empty()).then(|| div().flex_none().self_start().flex().h(px(BAR)).children(side.iter().map(|button| window_button(bar, *button))))
}

/// Follows a held grip over the whole window, since a quick first movement is already past its edge.
fn followed(bar: &TitleBar) -> Div {
  let (held, native, moves) = (bar.held.clone(), bar.frame.native, bar.on_act.clone());
  let moved = move |event: &MouseMoveEvent, _: DispatchPhase, window: &mut Window, cx: &mut App| {
    if !event.dragging() {
      return held.set(Hold::Free, window);
    }
    if !native && held.0.get() == Hold::Pressed {
      held.set(Hold::Moving, window);
      moves(Act::Move, window, cx);
    }
  };
  div().absolute().child(canvas(|_, _, _| (), move |_, (), window, _| window.on_mouse_event(moved)).size_0())
}

fn dragged(bar: &TitleBar, area: Stateful<Div>) -> Stateful<Div> {
  let (pressed, released) = (bar.held.clone(), bar.held.clone());
  let area = area.child(followed(bar)).on_mouse_up(MouseButton::Left, move |_, window, _| released.set(Hold::Free, window));
  if bar.frame.native {
    return native(area.relative(), WindowControlArea::Drag).on_mouse_down(MouseButton::Left, move |_, window, _| pressed.set(Hold::Pressed, window));
  }
  let zooms = bar.on_act.clone();
  area.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| {
    if event.click_count == 2 {
      return zooms(Act::Press(WindowButton::Maximize), window, cx);
    }
    pressed.set(Hold::Pressed, window);
  })
}

pub fn grip(bar: &TitleBar, grows: bool) -> Stateful<Div> {
  let held = bar.held.0.get() != Hold::Free;
  let color = if held { MUTED } else { GRIP };
  let dot = || {
    let dot = div().size(px(DOT)).rounded_full().bg(rgb(color));
    if held { dot } else { dot.group_hover("grip", |style| style.bg(rgb(GRIP_LIT))) }
  };
  let column = || div().flex().flex_col().gap(px(DOT)).children([(); 3].map(|()| dot()));
  let dots = div().debug_selector(|| String::from("grip-dots")).flex().gap(px(DOT)).children([(); 2].map(|()| column()));
  let area = div()
    .id("grip")
    .group("grip")
    .debug_selector(|| String::from("grip"))
    .flex_none()
    .self_start()
    .h(px(BAR))
    .w(px(title_bar::GRIP))
    .flex()
    .items_center()
    .justify_center();
  let area = area.when(grows, |area| area.flex_1().min_w(px(title_bar::GRIP)));
  dragged(bar, area.cursor_grab().when(held, |area| area.cursor_grabbing())).child(dots)
}

/// The empty part behind the last tab, where the grip stands at the other end.
pub fn tail(bar: &TitleBar) -> Stateful<Div> {
  dragged(bar, div().id("title-tail").debug_selector(|| String::from("title-tail")).flex_1().h_full().cursor_grab())
}

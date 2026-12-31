use crate::icons::{CLOSE_PATH, MAXIMIZE_PATH, MINIMIZE_PATH, RESTORE_PATH};
use crate::log_window_integration_test::{SETTLED, drawn, draws, opened, settle};
use crate::loop_window_integration_test::{land, tabbed, titled};
use crate::style::{GRIP, GRIP_LIT, MUTED, TEXT};
use crate::title_bar::{Act, Desk, Frame, MARGIN};
use crate::{SagaWindow, fixtures};
use gpui::{Bounds, Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ResizeEdge, TestAppContext, Tiling, VisualTestContext, WindowButton, point, px, rgb, size};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

const NAMES: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];
const ALL: [WindowButton; 3] = [WindowButton::Minimize, WindowButton::Maximize, WindowButton::Close];

type Acts = Rc<RefCell<Vec<Act>>>;

fn windows() -> Frame {
  Frame {
    left: Vec::new(),
    right: ALL.to_vec(),
    maximized: false,
    active: true,
    native: true,
    tiling: None,
  }
}

fn linux() -> Frame {
  Frame {
    native: false,
    tiling: Some(Tiling::default()),
    ..windows()
  }
}

fn left_handed() -> Frame {
  Frame {
    left: vec![WindowButton::Close, WindowButton::Minimize, WindowButton::Maximize],
    right: Vec::new(),
    ..linux()
  }
}

struct Shown<'a> {
  window: Entity<SagaWindow>,
  frame: Rc<RefCell<Frame>>,
  acts: Acts,
  cx: &'a mut VisualTestContext,
}

fn framed(frame: Frame, width: f32, tabs: usize, cx: &mut TestAppContext) -> Shown<'_> {
  let (window, cx) = opened(width, SETTLED, cx);
  let (frame, acts) = (Rc::new(RefCell::new(frame)), Acts::default());
  let (told, asked) = (frame.clone(), acts.clone());
  window.update(cx, |window, cx| {
    window.desk = Desk {
      frame: Rc::new(move |_, _| Some(told.borrow().clone())),
      act: Rc::new(move |act, _| asked.borrow_mut().push(act)),
    };
    cx.notify();
  });
  land(&window, Path::new("/p"), NAMES[..tabs].iter().map(|name| titled(name, &format!("Saga {name}"))).collect(), cx);
  if tabs > 0 {
    window.update(cx, |window, cx| window.show_tab(&fixtures::tab("/p", NAMES[0]), cx));
  }
  settle(cx);
  Shown { window, frame, acts, cx }
}

impl Shown<'_> {
  fn at(&mut self, part: &str) -> Bounds<Pixels> {
    drawn(self.cx, part)
  }

  fn draws(&mut self, part: &str) -> bool {
    draws(self.cx, part)
  }

  fn becomes(&mut self, change: impl FnOnce(&mut Frame)) {
    change(&mut self.frame.borrow_mut());
    self.window.update(self.cx, |_, cx| cx.notify());
    settle(self.cx);
  }

  fn acts(&self) -> Vec<Act> {
    self.acts.take()
  }

  fn click(&mut self, part: &str) {
    let at = self.at(part).center();
    self.cx.simulate_click(at, Modifiers::none());
    settle(self.cx);
  }

  fn move_to(&mut self, at: Point<Pixels>, pressed_button: Option<MouseButton>) {
    self.cx.simulate_event(MouseMoveEvent {
      position: at,
      pressed_button,
      modifiers: Modifiers::none(),
    });
    settle(self.cx);
  }

  fn press(&mut self, at: Point<Pixels>, click_count: usize) {
    self.cx.simulate_event(MouseDownEvent {
      button: MouseButton::Left,
      position: at,
      modifiers: Modifiers::none(),
      click_count,
      first_mouse: false,
    });
    settle(self.cx);
  }

  fn release(&mut self, at: Point<Pixels>) {
    self.cx.simulate_event(MouseUpEvent {
      button: MouseButton::Left,
      position: at,
      modifiers: Modifiers::none(),
      click_count: 1,
    });
    settle(self.cx);
  }

  /// The six dots as painted: the middle of each from the middle of them all, and the color they share.
  fn dots(&mut self) -> (Vec<(f32, f32)>, Vec<u32>) {
    let middle = self.at("grip-dots").center();
    let (scale, quads) = self.cx.update(|window, _| (window.scale_factor(), window.painted_quads()));
    let pixels = |scaled: gpui::ScaledPixels| scaled.0 / scale;
    let round = |quad: &&gpui::Quad| (pixels(quad.bounds.size.width), pixels(quad.bounds.size.height)) == (3., 3.) && pixels(quad.corner_radii.top_left) >= 1.5;
    let from = |at: f32, middle: Pixels| at - f32::from(middle);
    let dots: Vec<gpui::Quad> = quads.iter().filter(round).cloned().collect();
    let mut places: Vec<(f32, f32)> = dots.iter().map(|dot| dot.bounds.center()).map(|at| (from(pixels(at.x), middle.x), from(pixels(at.y), middle.y))).collect();
    places.sort_by(|one, other| one.partial_cmp(other).unwrap());
    let colors = [GRIP, GRIP_LIT, MUTED].into_iter().filter(|color| dots.iter().any(|dot| dot.background == rgb(*color).into())).collect();
    (places, colors)
  }

  fn dots_color(&mut self) -> Vec<u32> {
    self.dots().1
  }

  fn keys(&mut self, keys: &str) {
    self.cx.simulate_keystrokes(keys);
    settle(self.cx);
  }

  fn spans(&mut self, parts: &[&str]) -> Vec<(f32, f32)> {
    parts.iter().map(|part| self.at(part)).map(|part| (f32::from(part.left()), f32::from(part.right()))).collect()
  }
}

#[gpui::test]
fn the_buttons_are_as_high_as_the_row_and_reach_the_window_s_corner(cx: &mut TestAppContext) {
  let mut shown = framed(windows(), 1200., 1, cx);

  let buttons = ["button Minimize", "button Maximize", "button Close window"];
  assert_eq!(shown.spans(&buttons), [(1062., 1108.), (1108., 1154.), (1154., 1200.)]);
  for button in buttons {
    let place = shown.at(button);
    assert_eq!((place.top(), place.size.height), (px(0.), px(48.)), "{button}");
  }
}

#[gpui::test]
fn each_mark_is_12_pixels_wide_in_the_middle_of_its_button(cx: &mut TestAppContext) {
  let mut shown = framed(windows(), 1200., 1, cx);
  let mark = |path: &str| format!("mark {path} {TEXT:06x}");
  let mut in_the_middle = |button: &str, path: &str| {
    let (button, mark) = (shown.at(button), shown.at(&mark(path)));
    assert_eq!((mark.size, mark.center()), (size(px(12.), px(12.)), button.center()), "{path}");
  };

  in_the_middle("button Minimize", MINIMIZE_PATH);
  in_the_middle("button Maximize", MAXIMIZE_PATH);
  in_the_middle("button Close window", CLOSE_PATH);
  let mut shown = framed(Frame { maximized: true, ..windows() }, 1200., 1, cx);
  let (button, mark) = (shown.at("button Restore"), shown.at(&mark(RESTORE_PATH)));
  assert_eq!((mark.size, mark.center()), (size(px(12.), px(12.)), button.center()));
}

#[gpui::test]
fn without_the_focus_the_names_and_marks_are_muted_and_with_it_they_are_not(cx: &mut TestAppContext) {
  let mut shown = framed(windows(), 1200., 2, cx);
  let parts = ["log-mark", "tab-name-0", "tab-name-1", "mark minimize-window.svg", "mark maximize-window.svg", "mark close.svg"];
  let all_are = |shown: &mut Shown, color: u32| parts.iter().all(|part| shown.draws(&format!("{part} {color:06x}")));
  assert!(all_are(&mut shown, TEXT));

  shown.becomes(|frame| frame.active = false);
  assert!(all_are(&mut shown, MUTED));

  shown.becomes(|frame| frame.active = true);
  assert!(all_are(&mut shown, TEXT));
}

#[gpui::test]
fn the_grip_takes_the_room_behind_the_last_tab_and_never_less_than_64_pixels(cx: &mut TestAppContext) {
  let mut few = framed(windows(), 1200., 2, cx);
  let (last, grip) = (few.at("tab-1"), few.at("grip"));
  assert_eq!((grip.left(), grip.right(), grip.size.height), (last.right(), px(1062.), px(48.)));
  assert_eq!(few.at("grip-dots").center(), point(grip.center().x, px(24.)));
  let columns = [-3., 3.].map(|x| [-6., 0., 6.].map(|y| (x, y))).concat();
  assert_eq!(few.dots(), (columns.clone(), vec![GRIP]));
  few.move_to(grip.center(), None);
  assert_eq!(few.dots(), (columns, vec![GRIP_LIT]));

  let mut many = framed(windows(), 1000., 8, cx);
  assert_eq!(many.at("grip").size.width, px(64.));
  assert_eq!(many.at("tab-bar").right(), many.at("grip").left());
}

#[gpui::test]
fn no_frame_of_saga_s_own_leaves_the_row_as_it_was(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  window.update(cx, |window, _| window.desk.frame = Rc::new(|_, _| None));
  land(&window, Path::new("/p"), vec![tabbed("a")], cx);
  settle(cx);

  assert!(["grip", "title-row", "button Close window", "window-content"].iter().all(|part| !draws(cx, part)));
  assert_eq!(drawn(cx, "tab-bar").right(), px(996.));
}

#[gpui::test]
fn the_desktop_s_order_and_side_are_kept_and_buttons_at_the_left_stand_before_log(cx: &mut TestAppContext) {
  let mut shown = framed(
    Frame {
      tiling: Some(Tiling::tiled()),
      ..left_handed()
    },
    1200.,
    1,
    cx,
  );

  assert_eq!(shown.spans(&["button Close window", "button Minimize", "button Maximize", "grip"]), [(0., 46.), (46., 92.), (92., 138.), (138., 202.)]);
  assert!(shown.at("log-button").left() >= px(202.));
  let (tab, tail) = (shown.at("tab-0"), shown.at("title-tail"));
  assert_eq!((tail.left(), tail.right()), (tab.right(), px(1200.)));
}

#[gpui::test]
fn each_button_asks_the_desktop_for_its_act_once_and_close_closes_no_tab(cx: &mut TestAppContext) {
  let mut shown = framed(linux(), 1200., 2, cx);

  for (button, act) in [("button Minimize", ALL[0]), ("button Maximize", ALL[1]), ("button Close window", ALL[2])] {
    shown.click(button);
    assert_eq!(shown.acts(), [Act::Press(act)]);
  }
  assert!(shown.draws("tab-0") && shown.draws("tab-1"));
  for (index, name) in ["a", "b"].into_iter().enumerate() {
    assert_eq!(shown.at(&format!("button Close Saga {name} tab")), shown.at(&format!("close-{index}")));
  }
  shown.click("close-1");
  assert_eq!((shown.acts(), shown.draws("tab-1")), (Vec::new(), false));
}

#[gpui::test]
fn where_the_system_acts_itself_a_click_and_a_drag_ask_for_nothing(cx: &mut TestAppContext) {
  let mut shown = framed(windows(), 1200., 1, cx);

  for (part, area) in [("button Minimize", "native Min"), ("button Maximize", "native Max"), ("button Close window", "native Close"), ("grip", "native Drag")] {
    assert_eq!(shown.at(area), shown.at(part));
  }
  shown.click("button Maximize");
  let grip = shown.at("grip").center();
  shown.press(grip, 1);
  assert_eq!(shown.dots_color(), [MUTED]);
  shown.move_to(grip + point(px(9.), px(0.)), Some(MouseButton::Left));
  shown.move_to(grip, None);

  assert_eq!((shown.acts(), shown.dots_color()), (Vec::new(), vec![GRIP_LIT]));
}

#[gpui::test]
fn maximize_turns_into_restore(cx: &mut TestAppContext) {
  let mut shown = framed(windows(), 1200., 1, cx);
  assert!(!shown.draws("button Restore"));

  shown.becomes(|frame| frame.maximized = true);

  assert!(shown.draws("button Restore") && !shown.draws("button Maximize"));
}

#[gpui::test]
fn dragging_the_grip_moves_the_window_once_and_a_lost_release_lets_go(cx: &mut TestAppContext) {
  for (frame, part) in [(linux(), "grip"), (left_handed(), "grip"), (left_handed(), "title-tail")] {
    let mut shown = framed(frame, 1200., 1, cx);
    let at = shown.at(part).center();

    shown.press(at, 1);
    assert_eq!((shown.acts(), shown.dots_color()), (Vec::new(), vec![MUTED]));
    shown.move_to(at + point(px(3.), px(0.)), Some(MouseButton::Left));
    shown.move_to(at + point(px(6.), px(0.)), Some(MouseButton::Left));
    assert_eq!((shown.acts(), shown.dots_color()), (vec![Act::Move], vec![MUTED]));

    shown.move_to(point(px(300.), px(500.)), None);
    assert_eq!(shown.dots_color(), [GRIP]);
    shown.move_to(at, Some(MouseButton::Left));
    assert_eq!(shown.acts(), []);
  }
}

#[gpui::test]
fn a_drag_whose_first_movement_leaves_the_grip_moves_the_window_too(cx: &mut TestAppContext) {
  let mut shown = framed(linux(), 1232., 1, cx);
  let grip = shown.at("grip");
  let starts = [(point(grip.center().x, grip.bottom() - px(1.)), px(6.)), (point(grip.center().x, grip.top() + px(1.)), px(-40.))];
  for (at, down) in starts {
    shown.press(at, 1);
    shown.move_to(at + point(px(0.), down), Some(MouseButton::Left));
    assert_eq!(shown.acts(), [Act::Move], "{down:?}");
    shown.move_to(at, None);
  }
}

#[gpui::test]
fn a_press_on_the_grip_without_a_drag_moves_nothing_and_a_double_click_maximizes(cx: &mut TestAppContext) {
  let mut shown = framed(linux(), 1200., 1, cx);
  let at = shown.at("grip").center();

  shown.press(at, 1);
  shown.release(at);
  assert_eq!((shown.acts(), shown.dots_color()), (Vec::new(), vec![GRIP_LIT]));
  shown.press(at, 2);
  shown.release(at);
  assert_eq!(shown.acts(), [Act::Press(WindowButton::Maximize)]);
}

#[gpui::test]
fn a_narrow_row_leaves_out_log_s_name_then_shortens_the_tabs_then_shows_the_switcher(cx: &mut TestAppContext) {
  let stands = |width: f32, frame: Frame, cx: &mut TestAppContext| {
    let mut shown = framed(frame, width, 1, cx);
    let grip = shown.at("grip");
    assert!(grip.size.width >= px(64.), "{width}: {grip:?}");
    assert_eq!(shown.at("title-row").right(), px(width));
    let tab = shown.draws("tab-0").then(|| shown.at("tab-0"));
    assert!(tab.is_none_or(|tab| tab.right() <= grip.left()), "{width}: {tab:?}");
    (shown.draws("log-words"), tab.is_some(), shown.draws("tabs-button"))
  };
  let whole = (true, true, false);
  let bare = (false, true, false);
  let switcher = (false, false, true);

  assert_eq!([456., 455., 399., 398., 360.].map(|width| stands(width, windows(), cx)), [whole, bare, bare, bare, bare]);
  assert_eq!([359., 320.].map(|width| stands(width, windows(), cx)), [switcher; 2]);
  let one = || Frame {
    right: vec![WindowButton::Close],
    ..windows()
  };
  assert_eq!([364., 363.].map(|width| stands(width, one(), cx)), [whole, bare]);
}

#[gpui::test]
fn a_long_name_shrinks_to_36_pixels_below_399_and_no_further(cx: &mut TestAppContext) {
  for (width, room) in [(399., 72.), (398., 36.)] {
    let mut shown = framed(windows(), width, 0, cx);
    let long = "Every report is exported to a file of its own";
    land(&shown.window, Path::new("/p"), NAMES.iter().map(|name| titled(name, long)).collect(), shown.cx);
    settle(shown.cx);
    let (tab, words, close) = (shown.at("tab-0"), shown.at("tab-words-0"), shown.at("close-0"));
    assert_eq!(words.size.width, px(room), "{width}");
    assert!(tab.left() < words.left() && words.right() <= close.left() && close.right() < tab.right(), "{width}");
  }
}

#[gpui::test]
fn the_button_in_the_tabs_place_opens_the_switcher_and_stands_only_for_tabs(cx: &mut TestAppContext) {
  let mut shown = framed(windows(), 320., 2, cx);
  shown.click("tabs-button");
  assert!(shown.window.read_with(shown.cx, |window, _| window.switcher.is_some()));

  assert!(!framed(windows(), 320., 0, cx).draws("tabs-button"));
}

#[gpui::test]
fn tab_reaches_the_window_s_buttons_and_enter_and_space_press_one(cx: &mut TestAppContext) {
  let mut shown = framed(linux(), 1200., 1, cx);
  shown.keys("tab");
  assert_eq!(shown.at("window-ring"), shown.at("button Minimize"));
  shown.keys("enter");
  shown.keys("tab space");
  shown.keys("shift-tab shift-tab enter");

  assert_eq!(shown.acts(), [ALL[0], ALL[1], ALL[2]].map(Act::Press));
  shown.becomes(|frame| frame.right.truncate(1));
  assert!(!shown.draws("window-ring"));
}

#[gpui::test]
fn the_margin_resizes_the_window_and_everything_else_stands_inside_it(cx: &mut TestAppContext) {
  let mut shown = framed(linux(), 1232., 1, cx);
  let whole = Bounds::from_corners(point(px(MARGIN), px(MARGIN)), point(px(1216.), px(984.)));
  assert_eq!(shown.at("window-content"), whole);
  assert_eq!(shown.at("button Close window").top_right(), whole.top_right());
  shown.cx.update(|window, _| window.refresh());
  shown.cx.run_until_parked();
  assert_eq!(shown.at("status-bar").bottom_right(), whole.bottom_right());

  let (left, middle, right) = (px(8.), px(500.), px(1224.));
  let expected = [
    (point(left, px(8.)), ResizeEdge::TopLeft),
    (point(middle, px(8.)), ResizeEdge::Top),
    (point(right, px(8.)), ResizeEdge::TopRight),
    (point(left, middle), ResizeEdge::Left),
    (point(right, middle), ResizeEdge::Right),
    (point(left, px(992.)), ResizeEdge::BottomLeft),
    (point(middle, px(992.)), ResizeEdge::Bottom),
    (point(right, px(992.)), ResizeEdge::BottomRight),
  ];
  for (at, edge) in expected {
    shown.press(at, 1);
    assert_eq!(shown.acts(), [Act::Resize(edge)]);
  }
  shown.press(point(middle, middle), 1);
  assert_eq!(shown.acts(), []);
}

#[gpui::test]
fn a_joined_edge_has_no_margin_and_a_maximized_window_none_at_all(cx: &mut TestAppContext) {
  let joined = Tiling { left: true, ..Tiling::default() };
  let mut shown = framed(Frame { tiling: Some(joined), ..linux() }, 1200., 1, cx);
  let content = shown.at("window-content");
  assert_eq!((content.left(), content.top(), content.right()), (px(0.), px(16.), px(1184.)));
  assert!(!shown.draws("edge Left") && !shown.draws("edge TopLeft"));

  shown.becomes(|frame| (frame.maximized, frame.tiling) = (true, Some(Tiling::tiled())));
  assert_eq!(shown.at("window-content"), Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(1000.))));
  assert!(!shown.draws("edge Top"));
}

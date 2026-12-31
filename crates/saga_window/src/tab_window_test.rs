use crate::log_window_integration_test::{MORNING, SETTLED, click, drawn, find, opened, settle};
use crate::loop_window_integration_test::{land, tabbed, titled, waiting};
use crate::{SagaWindow, fixtures, tabs};
use gpui::{Bounds, Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size};
use std::path::Path;
use std::time::Duration;

const NAMES: [&str; 12] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"];

const TITLES: [&str; 12] = ["Anchors", "Badges", "Contrast", "Decisions", "Examples", "Fixtures", "Glossary", "Headings", "Icons", "Journal", "Keywords", "Links"];

#[derive(Clone, Copy, Debug)]
struct Row {
  bar: &'static str,
  tab: &'static str,
  width: f32,
}

const TABS: Row = Row { bar: "tab-bar", tab: "tab", width: 1000. };

const LOOPS: Row = Row {
  bar: "loops-row",
  tab: "loop-field",
  width: 420.,
};

impl Row {
  fn opened(self, cx: &mut TestAppContext) -> (Entity<SagaWindow>, &mut VisualTestContext) {
    let (window, cx) = opened(self.width, SETTLED, cx);
    let reads = if self.tab == TABS.tab {
      NAMES.map(tabbed)
    } else {
      std::array::from_fn(|index| waiting(NAMES[index], TITLES[index], MORNING))
    };
    land(&window, Path::new("/p"), reads.into(), cx);
    show(&window, 0, cx);
    pass(cx, 300);
    (window, cx)
  }

  fn tab(self, cx: &mut VisualTestContext, index: usize) -> Bounds<Pixels> {
    drawn(cx, &format!("{}-{index}", self.tab))
  }

  fn left(self, cx: &mut VisualTestContext) -> Pixels {
    self.tab(cx, 0).left()
  }

  fn view(self, cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    let bar = drawn(cx, self.bar);
    (bar.left(), bar.right())
  }

  fn whole(self, cx: &mut VisualTestContext, index: usize) -> bool {
    let ((left, right), tab) = (self.view(cx), self.tab(cx, index));
    tab.left() >= left - px(0.5) && tab.right() <= right + px(0.5)
  }

  fn last_whole(self, cx: &mut VisualTestContext) -> usize {
    (0..12).rev().find(|index| self.whole(cx, *index)).unwrap()
  }

  fn click(self, cx: &mut VisualTestContext, index: usize) {
    click(cx, &format!("{}-{index}", self.tab));
  }

  fn wheel(self, cx: &mut VisualTestContext, x: f32, y: f32) {
    let over = drawn(cx, self.bar).center();
    cx.simulate_event(ScrollEvent {
      position: over,
      delta: ScrollDelta::Pixels(point(px(x), px(y))),
      ..ScrollEvent::default()
    });
    settle(cx);
  }
}

fn show(window: &Entity<SagaWindow>, index: usize, cx: &mut VisualTestContext) {
  window.update(cx, |window, cx| window.show_tab(&fixtures::tab("/p", NAMES[index]), cx));
  settle(cx);
}

fn shown(window: &Entity<SagaWindow>, cx: &mut VisualTestContext) -> String {
  window.read_with(cx, |window, _| window.shown_tab().unwrap().saga.clone())
}

fn count(window: &Entity<SagaWindow>, cx: &mut VisualTestContext) -> usize {
  window.read_with(cx, |window, _| window.tabs.tabs.len().max(window.loops.len()))
}

fn pass(cx: &mut VisualTestContext, milliseconds: u64) {
  for _ in 0..milliseconds / 10 {
    cx.executor().advance_clock(Duration::from_millis(10));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
  }
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>) {
  cx.simulate_click(at, Modifiers::none());
}

#[gpui::test]
fn click_after_click_on_the_next_tab_reaches_the_last_and_back(cx: &mut TestAppContext) {
  let tabs = [1000., 720., 480.].map(|width| Row { width, ..TABS });
  let loops = [1000., 420.].map(|width| Row { width, ..LOOPS });
  for row in tabs.into_iter().chain(loops) {
    let (window, cx) = row.opened(cx);
    let there = 1..12;
    for next in there.clone().chain(there.rev().map(|index| index - 1)) {
      assert!(row.whole(cx, next), "{next} of {row:?}");
      row.click(cx, next);
      pass(cx, 300);
      assert_eq!(shown(&window, cx), NAMES[next]);
      assert!(row.whole(cx, next));
    }
  }
}

#[gpui::test]
fn a_clicked_tab_s_neighbors_on_both_sides_slide_whole_into_view(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (_, cx) = row.opened(cx);
    let last = row.last_whole(cx);
    let before = row.left(cx);

    row.click(cx, last);
    pass(cx, 300);

    assert!(row.whole(cx, last - 1) && row.whole(cx, last) && row.whole(cx, last + 1), "{row:?}");
    assert!(row.left(cx) < before - px(20.), "{row:?}");
  }
}

#[gpui::test]
fn a_slide_takes_150_to_200_milliseconds_and_no_time_with_less_motion(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (window, cx) = row.opened(cx);
    let start = row.left(cx);
    show(&window, 11, cx);
    pass(cx, 60);
    let midway = row.left(cx);
    pass(cx, 80);
    let at_140 = row.left(cx);
    pass(cx, 60);
    let end = row.left(cx);
    pass(cx, 200);
    assert_eq!(row.left(cx), end);
    assert!(start > midway + px(1.) && midway > at_140 + px(1.) && at_140 > end + px(1.), "{row:?}: {start:?} {midway:?} {at_140:?} {end:?}");

    show(&window, 0, cx);
    pass(cx, 300);
    assert_eq!(row.left(cx), start);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    show(&window, 11, cx);
    assert_eq!(row.left(cx), end);
    cx.update(|_, cx| cx.set_reduce_motion(false));
  }
}

#[gpui::test]
fn nothing_moves_at_either_end_of_the_row(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (window, cx) = row.opened(cx);
    let first = row.left(cx);
    row.click(cx, 1);
    pass(cx, 300);
    assert_eq!(row.left(cx), first);
    assert!(row.whole(cx, 0));

    show(&window, 11, cx);
    pass(cx, 300);
    let last = row.left(cx);
    row.click(cx, 10);
    pass(cx, 300);
    assert_eq!(row.left(cx), last);
    assert!(row.whole(cx, 11));
  }
}

#[gpui::test]
fn a_second_click_during_a_slide_goes_on_from_where_the_row_is(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (window, cx) = row.opened(cx);
    show(&window, 6, cx);
    pass(cx, 300);
    let last = row.last_whole(cx);
    row.click(cx, last);
    pass(cx, 40);
    let start = row.left(cx);
    let edge = row.view(cx).0;
    let second = (0..12).find(|index| row.tab(cx, *index).center().x > edge + px(8.)).unwrap();
    assert!(!row.whole(cx, second - 1));

    let at = row.tab(cx, second).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    pass(cx, 100);
    assert_eq!(row.left(cx), start, "{row:?}");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    settle(cx);

    assert_eq!((shown(&window, cx).as_str(), row.left(cx)), (NAMES[second], start));
    pass(cx, 60);
    let midway = row.left(cx);
    pass(cx, 300);
    let end = row.left(cx);
    assert!(start < midway - px(1.) && midway < end - px(1.), "{row:?}: {start:?} {midway:?} {end:?}");
    assert!(row.whole(cx, second - 1) && row.whole(cx, second) && row.whole(cx, second + 1));
  }
}

#[gpui::test]
fn a_window_that_narrows_during_a_slide_puts_the_tab_in_view_at_once(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (window, cx) = row.opened(cx);
    show(&window, 8, cx);
    pass(cx, 40);
    assert!(!row.whole(cx, 8), "{row:?}");
    cx.simulate_resize(size(px(row.width - 60.), px(1000.)));
    settle(cx);
    let placed = row.left(cx);
    assert!(row.whole(cx, 8), "{row:?}");
    pass(cx, 300);
    assert_eq!(row.left(cx), placed);
  }
}

#[gpui::test]
fn less_motion_asked_for_during_a_slide_ends_it_with_the_next_tab(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (window, cx) = row.opened(cx);
    show(&window, 11, cx);
    pass(cx, 40);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    show(&window, 8, cx);
    let placed = row.left(cx);
    assert!([7, 8, 9].iter().all(|index| row.whole(cx, *index)), "{row:?}");
    pass(cx, 300);
    assert_eq!(row.left(cx), placed);
    cx.update(|_, cx| cx.set_reduce_motion(false));
  }
}

#[gpui::test]
fn another_tab_shown_during_a_slide_slides_into_view_too(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (window, cx) = row.opened(cx);
    show(&window, 11, cx);
    pass(cx, 40);
    show(&window, 5, cx);
    pass(cx, 300);
    assert!([4, 5, 6].iter().all(|index| row.whole(cx, *index)), "{row:?}");
  }
}

#[gpui::test]
fn the_tab_that_takes_a_closed_one_s_place_comes_into_view(cx: &mut TestAppContext) {
  let (window, cx) = TABS.opened(cx);
  TABS.wheel(cx, -600., 0.);
  assert!(!TABS.whole(cx, 0));
  cx.simulate_keystrokes("ctrl-w");
  pass(cx, 300);
  assert_eq!(shown(&window, cx), "b");
  assert!(TABS.whole(cx, 0) && TABS.whole(cx, 1));
}

#[gpui::test]
fn a_press_where_the_pointer_rests_lands_on_nothing_that_slides_under_it(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (window, cx) = row.opened(cx);
    let edge = row.view(cx).1;
    let last = (0..12).rev().find(|index| row.tab(cx, *index).center().x < edge).unwrap();
    let pressed = row.tab(cx, last);
    let closes = find(cx, format!("close-{last}")).is_some();
    let at = if closes { pressed.center() } else { point(pressed.right().min(edge) - px(6.), pressed.center().y) };
    press(cx, at);
    settle(cx);
    for _ in 0..15 {
      press(cx, at);
      press(cx, at);
      pass(cx, 10);
      assert_eq!((shown(&window, cx).as_str(), count(&window, cx)), (NAMES[last], 12), "{row:?}");
    }
    let beside = if closes { drawn(cx, &format!("close-{last}")).left() } else { row.tab(cx, last).right() };
    assert!(beside < at.x, "{row:?}: {beside:?} {at:?}");

    pass(cx, 200);
    press(cx, at);
    pass(cx, 300);
    assert_ne!((shown(&window, cx).as_str(), count(&window, cx)), (NAMES[last], 12), "{row:?}");
  }
}

#[gpui::test]
fn a_tab_shown_by_key_brings_its_neighbors_too(cx: &mut TestAppContext) {
  let (window, cx) = TABS.opened(cx);
  for (next, name) in NAMES.iter().enumerate().take(11).skip(1) {
    cx.simulate_keystrokes("ctrl-l");
    pass(cx, 300);
    assert_eq!(shown(&window, cx), *name);
    assert!(TABS.whole(cx, next - 1) && TABS.whole(cx, next) && TABS.whole(cx, next + 1), "tab {next}");
  }
}

#[gpui::test]
fn a_tab_picked_in_the_switcher_brings_its_neighbors_too(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (window, cx) = row.opened(cx);
    for wanted in [8, 2] {
      cx.simulate_keystrokes("ctrl-p");
      settle(cx);
      let (selected, listed) = window.read_with(cx, |window, _| {
        let rows = tabs::switcher_rows(&window.listing);
        (window.switcher.unwrap(), rows.iter().position(|tab| tab.saga == NAMES[wanted]).unwrap())
      });
      let key = if listed > selected { "down" } else { "up" };
      for _ in 0..listed.abs_diff(selected) {
        cx.simulate_keystrokes(key);
      }
      cx.simulate_keystrokes("enter");
      pass(cx, 300);
      assert_eq!(shown(&window, cx), NAMES[wanted]);
      assert!(row.whole(cx, wanted - 1) && row.whole(cx, wanted) && row.whole(cx, wanted + 1), "{wanted} of {row:?}");
    }
  }
}

#[gpui::test]
fn the_wheel_moves_the_row_both_ways_and_a_row_moved_by_hand_stays(cx: &mut TestAppContext) {
  for row in [TABS, LOOPS] {
    let (window, cx) = row.opened(cx);
    let start = row.left(cx);
    for ((x, y), moved) in [((0., -90.), -90.), ((-60., 0.), -150.), ((0., 50.), -100.), ((40., 0.), -60.)] {
      row.wheel(cx, x, y);
      assert_eq!(row.left(cx), start + px(moved), "{row:?}");
    }
    pass(cx, 300);
    assert_eq!(row.left(cx), start - px(60.));

    for turned in [40., -10., 0.4] {
      show(&window, 6, cx);
      pass(cx, 300);
      let (rest, last) = (row.left(cx), row.last_whole(cx));
      row.click(cx, last);
      pass(cx, 30);
      let sliding = row.left(cx);
      assert!(sliding < rest - px(1.), "{row:?}");
      row.wheel(cx, 0., turned);
      let held = row.left(cx);
      assert!((held - sliding - px(turned)).abs() < px(1.), "{row:?}");
      pass(cx, 300);
      assert_eq!(row.left(cx), held, "{row:?} after {turned}");
    }
  }
}

fn x_that_slides_under_a_click_on(clicked: usize, window: &Entity<SagaWindow>, cx: &mut VisualTestContext) -> Option<(Point<Pixels>, usize)> {
  show(window, 0, cx);
  pass(cx, 300);
  let edge = TABS.view(cx).1;
  let words = drawn(cx, &format!("tab-words-{clicked}"));
  show(window, clicked, cx);
  pass(cx, 300);
  let slid = (0..12).map(|index| (drawn(cx, &format!("close-{index}")).center(), index)).find(|(close, _)| words.contains(close) && close.x < edge);
  show(window, 0, cx);
  pass(cx, 300);
  slid
}

#[gpui::test]
fn a_second_click_at_one_place_shows_the_tab_whose_x_slid_there(cx: &mut TestAppContext) {
  let (mut its_own, mut another) = (0, 0);
  for width in (0..10).map(|step| 860. + 15. * step as f32) {
    let row = Row { width, ..TABS };
    let (window, cx) = row.opened(cx);
    let last = row.last_whole(cx);
    for clicked in [last, last + 1] {
      let Some((at, slid)) = x_that_slides_under_a_click_on(clicked, &window, cx) else { continue };
      *(if slid == clicked { &mut its_own } else { &mut another }) += 1;
      cx.simulate_mouse_move(at, None, Modifiers::none());
      press(cx, at);
      pass(cx, 300);
      assert_eq!(shown(&window, cx), NAMES[clicked]);
      press(cx, at);
      pass(cx, 300);
      assert_eq!((shown(&window, cx).as_str(), count(&window, cx)), (NAMES[slid], 12), "{clicked} at {width}");
    }
  }
  assert!(its_own > 0 && another > 0, "{its_own} {another}");
}

fn names(window: &Entity<SagaWindow>, cx: &mut VisualTestContext) -> Vec<String> {
  window.read_with(cx, |window, _| window.tabs.tabs.iter().map(|tab| tab.saga.clone()).collect())
}

#[gpui::test]
fn an_x_that_slid_under_the_mouse_closes_its_tab_once_the_mouse_has_moved(cx: &mut TestAppContext) {
  let mut tried = 0;
  for width in (0..10).map(|step| 860. + 15. * step as f32) {
    let row = Row { width, ..TABS };
    let (window, cx) = row.opened(cx);
    let last = row.last_whole(cx);
    let Some((clicked, (at, slid))) = [last, last + 1].into_iter().find_map(|clicked| Some((clicked, x_that_slides_under_a_click_on(clicked, &window, cx)?))) else {
      continue;
    };
    tried += 1;
    press(cx, at);
    pass(cx, 300);
    assert_eq!(shown(&window, cx), NAMES[clicked]);
    let away = [point(px(12.), px(0.)), point(px(0.), px(300.))][tried % 2];
    for to in [at + away, at] {
      cx.simulate_mouse_move(to, None, Modifiers::none());
    }
    let mut left = names(&window, cx);
    assert_eq!(left.remove(slid), NAMES[slid]);
    press(cx, at);
    pass(cx, 300);
    assert_eq!(names(&window, cx), left, "{width}");
  }
  assert!(tried > 1);
}

#[gpui::test]
fn presses_on_one_x_after_another_at_one_place_close_the_tab_under_the_mouse_each(cx: &mut TestAppContext) {
  for first in [0, 2] {
    let (window, cx) = TABS.opened(cx);
    let at = drawn(cx, &format!("close-{first}")).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    let mut left = names(&window, cx);
    for _ in 0..3 {
      left.remove(first);
      press(cx, at);
      pass(cx, 300);
      assert_eq!(names(&window, cx), left, "from {first}");
    }
  }
}

#[gpui::test]
fn the_x_stands_at_the_right_edge_of_every_tab(cx: &mut TestAppContext) {
  let (window, cx) = opened(TABS.width, SETTLED, cx);
  let long = "A saga whose name is far too long for the tab it stands in";
  land(&window, Path::new("/p"), vec![titled("a", "Crush"), titled("b", "Tolls"), titled("c", long)], cx);

  for shown in 0..3 {
    click(cx, &format!("tab-words-{shown}"));
    pass(cx, 300);
    let tabs = window.read_with(cx, |window, _| (window.tabs.tabs.len(), window.tabs.shown));
    assert_eq!(tabs, (3, shown));
    let widths = [0, 1, 2].map(|index| drawn(cx, &format!("tab-{index}")).size.width);
    assert_eq!((widths[0], widths[2]), (widths[1], px(240.)), "the short names have the narrowest tab, the long one the widest");
    assert!(widths[0] < px(160.), "{widths:?}");
    for index in 0..3 {
      let [tab, icon, words, close] = ["tab", "tab-icon", "tab-words", "close"].map(|part| drawn(cx, &format!("{part}-{index}")));
      let gaps = (icon.left() - tab.left(), tab.right() - close.right(), close.left() - words.right());
      assert_eq!(gaps, (px(8.), px(4.), px(8.)), "tab {index} while tab {shown} is shown: {tab:?}");
    }
  }
}

use crate::animation;
use crate::components::scroll_fade::FADE_DISTANCE;
use crate::tabs::SagaTab;
use gpui::{AnyElement, App, Bounds, DispatchPhase, Div, EntityId, InteractiveElement, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, ScrollHandle, Styled, Window, canvas, div, point, px};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

const SLIDE: Duration = Duration::from_millis(180);
const AT_REST: f32 = 4.;

struct Slide {
  from: f32,
  to: f32,
  at: f32,
  started: Instant,
  pointer: Point<Pixels>,
}

type Placed = (SagaTab, Option<(Bounds<Pixels>, Bounds<Pixels>)>);

/// A row of tabs that slides sideways to the shown one and its neighbors.
#[derive(Clone, Default)]
pub struct TabScroll {
  handle: ScrollHandle,
  placed: Rc<RefCell<Option<Placed>>>,
  slide: Rc<RefCell<Option<Slide>>>,
  clicked: Rc<Cell<Option<Point<Pixels>>>>,
}

fn at_rest(pointer: Point<Pixels>, since: Point<Pixels>) -> bool {
  (pointer - since).magnitude() < f64::from(AT_REST)
}

/// How far a row scrolls so that the stretch from one place to another is in view, moving as little as it can.
fn reached(scrolled: f32, view: f32, (from, to): (f32, f32)) -> f32 {
  let room = ((view - (to - from)) / 2.).clamp(0., FADE_DISTANCE);
  scrolled.max(to + room - view).min(from - room)
}

fn stretch(view: f32, shown: (f32, f32), before: Option<f32>, after: Option<f32>, nearer_right: bool) -> (f32, f32) {
  let (from, to) = (before.unwrap_or(shown.0), after.unwrap_or(shown.1));
  let one_side = if nearer_right { (shown.0, to) } else { (from, shown.1) };
  [(from, to), one_side].into_iter().find(|(from, to)| to - from <= view).unwrap_or(shown)
}

impl TabScroll {
  pub fn following(&self, shown: Option<(usize, &SagaTab)>, view: EntityId, window: &Window, cx: &App) -> ScrollHandle {
    let Some((index, tab)) = shown else {
      self.placed.take();
      return self.handle.clone();
    };
    let place = self.handle.bounds_for_item(index).map(|tab| (self.handle.bounds(), tab));
    let before = self.placed.replace(Some((tab.clone(), place)));
    let another = before.as_ref().is_none_or(|(before, _)| before != tab);
    if place.is_none() {
      self.handle.scroll_to_item(index);
      animation::keep_moving(view, window);
    } else if another || before.is_some_and(|(_, before)| before != place) {
      let to = self.landing(index);
      self.go(to, another && !cx.reduce_motion(), view, window, cx);
    }
    self.handle.clone()
  }

  /// Keeps a press during a slide from landing on what slid under a pointer at rest, and stops the row for any other.
  pub fn holding(&self, bar: AnyElement) -> Div {
    let row = self.clone();
    let pressed = move |event: &MouseDownEvent, _: &mut Window, cx: &mut App| {
      let mut slide = row.slide.borrow_mut();
      let Some(pointer) = slide.as_ref().map(|slide| slide.pointer).filter(|_| row.handle.bounds().contains(&event.position)) else {
        return;
      };
      if at_rest(event.position, pointer) {
        cx.stop_propagation();
      } else {
        slide.take();
      }
    };
    let clicked = self.clicked.clone();
    let moved = move |event: &MouseMoveEvent, _: DispatchPhase, _: &mut Window, _: &mut App| clicked.set(clicked.get().filter(|at| at_rest(event.position, *at)));
    let anywhere = canvas(|_, _, _| (), move |_, (), window, _| window.on_mouse_event(moved)).absolute().size_0();
    div().capture_any_mouse_down(pressed).child(bar).child(anywhere)
  }

  /// Remembers where a tab was clicked, until the mouse moves on.
  pub fn click(&self, window: &Window) {
    self.clicked.set(Some(window.mouse_position()));
  }

  /// Whether the mouse still rests where a tab was clicked, so that what it points at now has slid there.
  pub fn rests(&self, window: &Window) -> bool {
    self.clicked.get().is_some_and(|at| at_rest(window.mouse_position(), at))
  }

  fn scrolled(&self) -> f32 {
    -f32::from(self.handle.offset().x)
  }

  fn set(&self, scrolled: f32) {
    self.handle.set_offset(point(px(-scrolled), self.handle.offset().y));
  }

  fn landing(&self, index: usize) -> f32 {
    let bar = self.handle.bounds();
    let (scrolled, view) = (self.scrolled(), f32::from(bar.size.width));
    let sides = |index: usize| {
      let tab = self.handle.bounds_for_item(index)?;
      Some((f32::from(tab.left() - bar.left()), f32::from(tab.right() - bar.left())))
    };
    let Some(shown) = sides(index) else { return scrolled };
    let before = index.checked_sub(1).and_then(sides).map(|(left, _)| left);
    let after = sides(index + 1).map(|(_, right)| right);
    let nearer_right = (shown.0 + shown.1) / 2. - scrolled > view / 2.;
    let stretch = stretch(view, shown, before, after, nearer_right);
    reached(scrolled, view, stretch).clamp(0., f32::from(self.handle.max_offset().x))
  }

  fn go(&self, to: f32, slides: bool, view: EntityId, window: &Window, cx: &App) {
    let at = self.scrolled();
    if !slides {
      self.slide.take();
      return self.set(to);
    }
    let slide = Slide {
      from: at,
      to,
      at,
      started: cx.background_executor().now(),
      pointer: window.mouse_position(),
    };
    let moving = self.slide.replace((to != at).then_some(slide)).is_some();
    if !moving {
      self.next(view, window);
    }
  }

  fn next(&self, view: EntityId, window: &Window) {
    let row = self.clone();
    window.on_next_frame(move |window, cx| row.step(view, window, cx));
  }

  fn step(&self, view: EntityId, window: &Window, cx: &mut App) {
    let Some(slide) = self.slide.take().filter(|slide| slide.at == self.scrolled()) else { return };
    let gone = cx.background_executor().now().duration_since(slide.started).as_secs_f32() / SLIDE.as_secs_f32();
    let at = slide.to + (slide.from - slide.to) * animation::left_at(gone);
    self.set(at);
    cx.notify(view);
    if gone < 1. {
      self.slide.replace(Some(Slide { at, ..slide }));
      self.next(view, window);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_row_moves_as_little_as_it_can_and_keeps_clear_of_its_fades_where_there_is_room() {
    assert_eq!(reached(0., 900., (100., 550.)), 0.);
    assert_eq!(reached(0., 900., (600., 1050.)), 198.);
    assert_eq!(reached(500., 900., (300., 750.)), 252.);
    assert_eq!(reached(0., 300., (200., 500.)), 200.);
  }

  #[test]
  fn where_both_neighbors_don_t_fit_the_one_at_the_nearer_edge_does() {
    let around = |view, nearer_right| stretch(view, (150., 300.), Some(0.), Some(450.), nearer_right);
    assert_eq!(around(450., true), (0., 450.));
    assert_eq!((around(320., true), around(320., false)), ((150., 450.), (0., 300.)));
    assert_eq!(around(200., true), (150., 300.));
    assert_eq!(stretch(450., (0., 150.), None, None, false), (0., 150.));
  }
}

use crate::style::{BLUE, MUTED, TEXT};
use gpui::{
  App, Bounds, ClipboardItem, Context, Div, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, Render,
  Role, ShapedLine, SharedString, Stateful, StatefulInteractiveElement, Styled, TextRun, UTF16Selection, UnderlineStyle, Window, canvas, div, fill, point, px, rgb, rgba, size,
};
use std::ops::Range;

/// The key context that keeps the window's plain keys out of the text.
pub(crate) const FIELD: &str = "Field";

const CARET_WIDTH: f32 = 1.;
const SELECTION: u32 = (BLUE << 8) | 0x40;

/// A line of text the user types.
pub(crate) struct Field {
  pub(crate) focus: FocusHandle,
  hint: SharedString,
  text: String,
  selected: Range<usize>,
  reversed: bool,
  marked: Option<Range<usize>>,
  line: Option<(ShapedLine, Bounds<Pixels>, Pixels)>,
  selecting: bool,
}

impl Field {
  pub(crate) fn new(hint: &'static str, cx: &mut Context<Field>) -> Field {
    Field {
      focus: cx.focus_handle(),
      hint: SharedString::from(hint),
      text: String::new(),
      selected: 0..0,
      reversed: false,
      marked: None,
      line: None,
      selecting: false,
    }
  }

  pub(crate) fn text(&self) -> &str {
    &self.text
  }

  fn caret(&self) -> usize {
    if self.reversed { self.selected.start } else { self.selected.end }
  }

  fn before(&self, at: usize) -> usize {
    self.text[..at].char_indices().next_back().map_or(0, |(index, _)| index)
  }

  fn after(&self, at: usize) -> usize {
    self.text[at..].chars().next().map_or(at, |next| at + next.len_utf8())
  }

  fn go(&mut self, to: usize, extend: bool) {
    let fixed = match (extend, self.reversed) {
      (false, _) => to,
      (true, true) => self.selected.end,
      (true, false) => self.selected.start,
    };
    self.reversed = to < fixed;
    self.selected = fixed.min(to)..fixed.max(to);
  }

  fn put(&mut self, range: Range<usize>, typed: &str) {
    let typed: String = typed.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).collect();
    let end = range.start + typed.len();
    self.text.replace_range(range, &typed);
    self.selected = end..end;
    self.reversed = false;
    self.marked = None;
  }

  fn erase(&mut self, to: usize) {
    let range = if self.selected.is_empty() { self.caret().min(to)..self.caret().max(to) } else { self.selected.clone() };
    self.put(range, "");
  }

  fn copy(&self, cx: &mut Context<Self>) {
    if !self.selected.is_empty() {
      cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_string()));
    }
  }

  fn chord(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
    match key {
      "a" => (self.selected, self.reversed) = (0..self.text.len(), false),
      "c" => self.copy(cx),
      "x" => {
        self.copy(cx);
        self.erase(self.caret());
      }
      "v" => {
        let pasted = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        self.put(self.selected.clone(), &pasted);
      }
      _ => return false,
    }
    true
  }

  fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
    let (key, held) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
    let caret = self.caret();
    let done = match key {
      _ if held.secondary(cx) => self.chord(key, cx),
      "backspace" => {
        self.erase(self.before(caret));
        true
      }
      "delete" => {
        self.erase(self.after(caret));
        true
      }
      "left" if !held.shift && !self.selected.is_empty() => {
        self.go(self.selected.start, false);
        true
      }
      "right" if !held.shift && !self.selected.is_empty() => {
        self.go(self.selected.end, false);
        true
      }
      "left" => {
        self.go(self.before(caret), held.shift);
        true
      }
      "right" => {
        self.go(self.after(caret), held.shift);
        true
      }
      "home" => {
        self.go(0, held.shift);
        true
      }
      "end" => {
        self.go(self.text.len(), held.shift);
        true
      }
      _ => false,
    };
    if done {
      cx.stop_propagation();
      cx.notify();
    }
  }

  fn at(&self, place: Point<Pixels>) -> usize {
    let Some((line, bounds, moved)) = &self.line else { return self.text.len() };
    line.closest_index_for_x(place.x - bounds.left() + *moved).min(self.text.len())
  }

  fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    window.focus(&self.focus, cx);
    self.selecting = true;
    self.go(self.at(event.position), event.modifiers.shift);
    cx.stop_propagation();
    cx.notify();
  }

  fn dragged(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
    if self.selecting && event.pressed_button == Some(MouseButton::Left) {
      self.go(self.at(event.position), true);
      cx.notify();
    }
  }

  fn bytes(&self, units: &Range<usize>) -> Range<usize> {
    let byte = |unit: usize| {
      let mut read = 0;
      let mut found = self.text.char_indices().skip_while(|(_, letter)| {
        let before = read < unit;
        read += letter.len_utf16();
        before
      });
      found.next().map_or(self.text.len(), |(index, _)| index)
    };
    byte(units.start)..byte(units.end)
  }

  fn units(&self, bytes: &Range<usize>) -> Range<usize> {
    let unit = |byte: usize| self.text[..byte].encode_utf16().count();
    unit(bytes.start)..unit(bytes.end)
  }

  fn shape(&self, window: &Window) -> ShapedLine {
    let (shown, color) = if self.text.is_empty() { (self.hint.clone(), MUTED) } else { (SharedString::from(self.text.clone()), TEXT) };
    let style = window.text_style();
    let run = |len: usize, marked: bool| TextRun {
      len,
      font: style.font(),
      color: rgb(color).into(),
      background_color: None,
      underline: marked.then(|| UnderlineStyle {
        color: Some(rgb(color).into()),
        thickness: px(1.),
        wavy: false,
      }),
      strikethrough: None,
    };
    let marked = self.marked.clone().unwrap_or(0..0);
    let runs = [run(marked.start, false), run(marked.len(), true), run(shown.len() - marked.end, false)];
    let runs: Vec<TextRun> = runs.into_iter().filter(|run| run.len > 0).collect();
    window.text_system().shape_line(shown, style.font_size.to_pixels(window.rem_size()), &runs, None)
  }

  fn paint(entity: &Entity<Field>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let field = entity.read(cx);
    let (line, focus) = (field.shape(window), field.focus.clone());
    let place = |index: usize| if field.text.is_empty() { px(0.) } else { line.x_for_index(index) };
    let before = field.line.as_ref().map_or(px(0.), |(_, _, moved)| *moved);
    let caret = place(field.caret());
    let room = bounds.size.width - px(CARET_WIDTH);
    let moved = before.min(caret).max(caret - room).min((place(field.text.len()) - room).max(px(0.)));
    let left = bounds.left() - moved;
    let block = |from: Pixels, width: Pixels| Bounds::new(point(left + from, bounds.top()), size(width, bounds.size.height));
    let selected = block(place(field.selected.start), place(field.selected.end) - place(field.selected.start));
    let caret = block(caret, px(CARET_WIDTH));
    window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
      window.paint_quad(fill(selected, rgba(SELECTION)));
      let _ = line.paint(point(left, bounds.top()), bounds.size.height, gpui::TextAlign::Left, None, window, cx);
      if focus.is_focused(window) {
        window.paint_quad(fill(caret, rgb(TEXT)));
      }
    });
    entity.update(cx, |field, _| field.line = Some((line, bounds, moved)));
  }
}

impl EntityInputHandler for Field {
  fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
    let range = self.bytes(&range);
    actual.replace(self.units(&range));
    Some(self.text[range].to_string())
  }

  fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
    Some(UTF16Selection {
      range: self.units(&self.selected),
      reversed: self.reversed,
    })
  }

  fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
    self.marked.as_ref().map(|range| self.units(range))
  }

  fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
    self.marked = None;
  }

  fn replace_text_in_range(&mut self, range: Option<Range<usize>>, typed: &str, _: &mut Window, cx: &mut Context<Self>) {
    let range = range.map(|range| self.bytes(&range)).or_else(|| self.marked.clone()).unwrap_or_else(|| self.selected.clone());
    self.put(range, typed);
    cx.notify();
  }

  fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, typed: &str, selected: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
    let range = range.map(|range| self.bytes(&range)).or_else(|| self.marked.clone()).unwrap_or_else(|| self.selected.clone());
    let start = range.start;
    self.put(range, typed);
    let end = self.selected.end;
    self.marked = (end > start).then_some(start..end);
    if let Some(selected) = selected {
      let from = self.units(&(0..start)).end;
      self.selected = self.bytes(&(from + selected.start..from + selected.end));
    }
    cx.notify();
  }

  fn bounds_for_range(&mut self, range: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
    let range = self.bytes(&range);
    let (line, _, moved) = self.line.as_ref()?;
    let [start, end] = [range.start, range.end].map(|index| bounds.left() - *moved + line.x_for_index(index));
    Some(Bounds::from_corners(point(start, bounds.top()), point(end, bounds.bottom())))
  }

  fn character_index_for_point(&mut self, place: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
    let at = self.at(place);
    Some(self.units(&(0..at)).end)
  }
}

/// The field as a screen reader names it.
fn named(hint: &SharedString) -> Stateful<Div> {
  div().id("field").role(Role::TextInput).aria_label(hint.clone())
}

impl Render for Field {
  fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let entity = cx.entity();
    let line = canvas(|_, _, _| {}, move |bounds, (), window, cx| Field::paint(&entity, bounds, window, cx));
    named(&self.hint)
      .key_context(FIELD)
      .track_focus(&self.focus)
      .debug_selector(|| String::from("field"))
      .w_full()
      .cursor_text()
      .on_key_down(cx.listener(Self::key))
      .on_mouse_down(MouseButton::Left, cx.listener(Self::pressed))
      .on_mouse_move(cx.listener(Self::dragged))
      .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.selecting = false))
      .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.selecting = false))
      .child(line.w_full().h(gpui::relative(1.)))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{Element, Modifiers, TestAppContext};

  #[gpui::test]
  fn text_is_selected_cut_and_put_back_by_keyboard_and_by_mouse(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| Field::new("Optional reason", cx));
    let bounds = cx.debug_bounds("field").unwrap();
    let text = |cx: &mut gpui::VisualTestContext| field.read_with(cx, |field, _| field.text().to_string());
    let (left, right) = (point(bounds.left(), bounds.center().y), point(bounds.right() - px(1.), bounds.center().y));

    cx.simulate_click(left, Modifiers::none());
    cx.simulate_input("one two");
    cx.simulate_keystrokes("shift-left shift-left shift-left secondary-x home secondary-c secondary-v secondary-z");
    assert_eq!(text(cx), "twoone ");

    cx.simulate_keystrokes("home shift-right shift-right left x");
    assert_eq!(text(cx), "xtwoone ");
    cx.simulate_keystrokes("shift-right shift-right right right y");
    assert_eq!(text(cx), "xtwoyone ");

    cx.simulate_mouse_down(right, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(left, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(left, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(right, None, Modifiers::none());
    cx.simulate_input("new");
    assert_eq!(text(cx), "new");
  }

  #[gpui::test]
  fn an_input_method_composes_in_place_and_counts_as_the_system_does(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| Field::new("Optional reason", cx));
    let bounds = cx.debug_bounds("field").unwrap();

    field.update_in(cx, |field, window, cx| {
      field.replace_text_in_range(None, "𝄞 ok", window, cx);
      field.replace_and_mark_text_in_range(Some(3..5), "ni", Some(0..1), window, cx);
      let selected = field.selected_text_range(false, window, cx).unwrap();
      assert_eq!((field.text(), field.marked_text_range(window, cx), selected.range, selected.reversed), ("𝄞 ni", Some(3..5), 3..4, false));

      field.replace_and_mark_text_in_range(None, "に", None, window, cx);
      let mut actual = None;
      let read = field.text_for_range(1..4, &mut actual, window, cx);
      assert_eq!((field.text(), read.as_deref(), actual), ("𝄞 に", Some(" に"), Some(2..4)));
      field.unmark_text(window, cx);
      assert_eq!(field.marked_text_range(window, cx), None);

      field.replace_and_mark_text_in_range(None, "x", None, window, cx);
      field.replace_text_in_range(None, "日本", window, cx);
      assert_eq!((field.text(), field.marked_text_range(window, cx)), ("𝄞 に日本", None));
    });
    cx.run_until_parked();

    field.update_in(cx, |field, window, cx| {
      let place = field.bounds_for_range(4..5, bounds, window, cx).unwrap();
      assert!(place.left() > bounds.left() && place.right() > place.left() && place.top() == bounds.top(), "{place:?}");
      let near = |x: Pixels| point(x, place.center().y);
      let found = [bounds.left(), place.left() + px(1.), bounds.right()].map(|x| field.character_index_for_point(near(x), window, cx));
      assert_eq!(found, [Some(0), Some(4), Some(6)]);
    });
  }

  #[test]
  fn a_screen_reader_is_told_what_the_field_is_for() {
    let field = named(&SharedString::from("Optional reason"));
    let mut node = accesskit::Node::new(field.a11y_role().unwrap());
    field.write_a11y_info(&mut node);

    assert_eq!((node.role(), node.label()), (Role::TextInput, Some("Optional reason")));
  }
}

use crate::icons;
use crate::icons::{CLOSE_PATH, SMALL_ICON};
use crate::style::{LINE, LINE_RATIO, MUTED, TEXT};
use gpui::{AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Stateful, StatefulInteractiveElement, Styled, Window, div, px, rgb};

fn shape(id: &'static str, label: String, busy: bool) -> Stateful<Div> {
  let selector = format!("{id} {label}");
  div()
    .id(id)
    .debug_selector(|| selector)
    .flex()
    .flex_none()
    .items_center()
    .gap_2()
    .h(px(28.))
    .px_3()
    .rounded(px(6.))
    .bg(rgb(LINE))
    .text_color(rgb(if busy { MUTED } else { TEXT }))
    .text_size(px(13.))
    .line_height(px(13. * LINE_RATIO))
    .font_weight(FontWeight::SEMIBOLD)
    .child(label)
}

fn pressed(button: Stateful<Div>, busy: bool, on_press: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
  if busy {
    return button.into_any_element();
  }
  button.cursor_pointer().on_click(move |_, window, cx| on_press(window, cx)).into_any_element()
}

pub fn hold_button(label: String, busy: bool, on_press: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
  pressed(shape("hold", label, busy), busy, on_press)
}

pub fn pause_button(label: String, set: bool, busy: bool, on_press: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
  let off = set.then(|| div().debug_selector(|| String::from("pause-point-off")).flex_none().child(icons::icon(CLOSE_PATH, SMALL_ICON).text_color(rgb(MUTED))));
  pressed(shape("pause-point", label, busy).children(off), busy, on_press)
}

/// The header's buttons side by side, or below each other where they don't fit.
pub fn buttons(shown: [Option<AnyElement>; 2]) -> Option<AnyElement> {
  shown
    .iter()
    .any(Option::is_some)
    .then(|| div().flex().flex_wrap().justify_end().gap_2().children(shown.into_iter().flatten()).into_any_element())
}

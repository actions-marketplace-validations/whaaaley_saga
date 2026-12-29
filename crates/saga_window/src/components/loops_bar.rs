use crate::components::scroll_fade;
use crate::components::tabs::{Picked, TabState, resting_dot, state_icon};
use crate::grid::{EDGE, SLIM_BAR, STEP};
use crate::icons::BIG_ICON;
use crate::style::{HOVERED, LINE, MUTED, PANEL, RED, SURFACE, TEXT};
use gpui::{AnyElement, InteractiveElement, IntoElement, ParentElement, ScrollHandle, StatefulInteractiveElement, Styled, div, px, rgb};

const FIELD_HEIGHT: f32 = STEP * 7.;

const LABEL_WIDTH: f32 = 76.;

pub struct LoopTab {
  pub name: String,
  pub words: String,
  pub state: TabState,
}

pub struct LoopsBarInput {
  pub loops: Vec<LoopTab>,
  pub shown: Option<usize>,
  pub narrow: bool,
  pub scroll: ScrollHandle,
  pub on_show: Picked,
}

pub fn loops_bar(input: LoopsBarInput) -> AnyElement {
  let LoopsBarInput { loops, shown, narrow, scroll, on_show } = input;
  let row = div().id("loops").flex().items_center().size_full().overflow_x_scroll().track_scroll(&scroll);
  let mut row = if narrow { row } else { row.gap(px(10.)) };
  for (index, each) in loops.into_iter().enumerate() {
    let LoopTab { name, words, state } = each;
    let failed = state == TabState::Problem;
    let dotted = state == TabState::Resting;
    let drawn = format!("loop-{index} {name}: {words}");
    let icon = div()
      .flex_none()
      .debug_selector(move || format!("loop-icon-{index}"))
      .child(if dotted { resting_dot().into_any_element() } else { state_icon(&state, BIG_ICON) });
    let name = div().flex_none().debug_selector(move || format!("loop-name-{index}")).text_color(rgb(if failed && narrow { RED } else { TEXT })).child(name);
    let words = (!narrow).then(|| div().flex_none().debug_selector(move || format!("loop-words-{index}")).text_color(rgb(if failed { RED } else { MUTED })).child(words));
    let picked = on_show.clone();
    let field = div()
      .id(("loop", index))
      .debug_selector(move || format!("loop-field-{index}"))
      .flex()
      .items_center()
      .h(px(FIELD_HEIGHT))
      .rounded(px(6.))
      .pl_2()
      .pr(px(if narrow { STEP * 2. } else { EDGE }))
      .cursor_pointer()
      .child(icon)
      .child(name.ml(px(if narrow { STEP * 2. } else { EDGE })))
      .children(words.map(|words| words.ml_2()))
      .on_click(move |_, window, cx| picked(index, window, cx));
    let field = if Some(index) == shown { field.bg(rgb(SURFACE)) } else { field.hover(|style| style.bg(rgb(HOVERED))) };
    row = row.child(div().flex_none().debug_selector(move || drawn).child(field));
  }
  let label = (!narrow).then(|| {
    div()
      .flex_none()
      .debug_selector(|| String::from("loops-label"))
      .w(px(LABEL_WIDTH))
      .pl_1()
      .child(div().flex().child(div().debug_selector(|| String::from("loops-word")).child("Loops")))
  });
  let area = div()
    .debug_selector(|| String::from("loops-row"))
    .relative()
    .flex_1()
    .min_w(px(0.))
    .h_full()
    .child(row)
    .child(scroll_fade::side_fades(scroll, rgb(PANEL)));
  div()
    .debug_selector(|| String::from("loops-bar"))
    .flex()
    .flex_none()
    .items_center()
    .w_full()
    .h(px(SLIM_BAR))
    .px(px(if narrow { 4. } else { 8. }))
    .gap(px(10.))
    .bg(rgb(PANEL))
    .border_b_1()
    .border_color(rgb(LINE))
    .text_size(px(12.))
    .line_height(px(20.))
    .whitespace_nowrap()
    .text_color(rgb(MUTED))
    .children(label)
    .child(area)
    .into_any_element()
}

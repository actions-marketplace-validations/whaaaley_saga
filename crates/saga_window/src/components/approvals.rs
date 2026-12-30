use crate::components::pill::Clicked;
use crate::components::scroll::Scroll;
use crate::components::sign_off::{SignOffButtons, band_buttons};
use crate::grid::{self, BAR, BEHIND_ICON, EDGE};
use crate::icons::{self, BIG_ICON, CLOCK_PATH, RETURNED_PATH};
use crate::style::{AMBER, BACKGROUND, BAND, BLUE, LINE, LINE_RATIO, MUTED, TEXT, first_line_icon_top};
use gpui::{AnyElement, Div, InteractiveElement, IntoElement, ParentElement, Role, Stateful, StatefulInteractiveElement, Styled, div, px, relative, rgb};

pub(crate) const SMALL_SIZE: f32 = 11.;
pub(crate) const META_SIZE: f32 = 12.;
const ROW_GAP: f32 = 3.;
const RING: f32 = 2.;

/// What an open row adds under its title.
pub(crate) struct OpenRow {
  pub(crate) prompt: Option<String>,
  pub(crate) detail: Vec<String>,
  pub(crate) facts: Option<String>,
  pub(crate) next: Option<String>,
  pub(crate) screens: Option<AnyElement>,
  pub(crate) buttons: SignOffButtons,
}

pub(crate) struct ApprovalRow {
  pub(crate) title: String,
  pub(crate) place: String,
  pub(crate) ringed: bool,
  pub(crate) open: Option<OpenRow>,
  pub(crate) on_press: Clicked,
}

/// A rejection with the field for its reason.
pub(crate) struct NoteRow {
  pub(crate) title: String,
  pub(crate) place: String,
  pub(crate) field: AnyElement,
  pub(crate) writing: bool,
  pub(crate) buttons: SignOffButtons,
}

pub(crate) struct ApprovalsInput {
  pub(crate) note: Option<NoteRow>,
  pub(crate) rows: Vec<ApprovalRow>,
}

fn muted(text: String) -> Div {
  div().text_size(px(META_SIZE)).line_height(px(META_SIZE * LINE_RATIO)).text_color(rgb(MUTED)).whitespace_normal().child(text)
}

/// The bar over a part of the pane: its name, and its count at the right.
pub(crate) fn part_bar(name: &'static str, count: String) -> Div {
  let label = div().debug_selector(move || format!("{}-title", name.to_lowercase())).flex_1().child(name);
  let bar = div().flex_none().flex().items_center().h(px(BAR)).px(px(EDGE)).pt(px(1.)).border_b_1().border_color(rgb(LINE));
  bar.text_size(px(SMALL_SIZE)).text_color(rgb(MUTED)).child(label).child(count)
}

fn head(icon: AnyElement, title: String, place: String) -> Div {
  let icon = grid::column(EDGE, BEHIND_ICON).flex().pt(px(first_line_icon_top(14., 14. * LINE_RATIO, BIG_ICON))).child(icon);
  let text = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(ROW_GAP)).child(plain(title)).child(muted(place));
  div().w_full().flex().items_start().px(px(EDGE)).py_2().child(icon).child(text)
}

fn plain(text: String) -> Div {
  div().whitespace_normal().text_size(px(14.)).line_height(px(14. * LINE_RATIO)).text_color(rgb(TEXT)).child(text)
}

/// Names a row that opens to a screen reader. The window's tests find it by the same words.
fn announced(row: Stateful<Div>, said: String, open: bool) -> Stateful<Div> {
  let told = said.clone();
  let row = row.role(Role::Button).aria_label(said).aria_expanded(open);
  row.debug_selector(move || format!("button {told}, {}", if open { "open" } else { "closed" }))
}

fn open_part(open: OpenRow) -> AnyElement {
  let line = |text: String, draw: fn(String) -> Div| draw(text.clone()).debug_selector(move || format!("approval says {text}"));
  let small = open.detail.into_iter().chain(open.facts).chain(open.next).map(|text| line(text, muted));
  let said = open.prompt.map(|prompt| line(prompt, plain)).into_iter().chain(small);
  let buttons = div().pt_2().child(band_buttons(&open.buttons));
  div()
    .debug_selector(|| String::from("approval-open"))
    .pl(px(BEHIND_ICON))
    .pr(px(EDGE))
    .pt_1()
    .pb(px(EDGE))
    .flex()
    .flex_col()
    .gap(px(ROW_GAP))
    .children(said)
    .children(open.screens.map(|screens| div().pt_1().child(screens)))
    .child(buttons)
    .into_any_element()
}

fn approval_row(index: usize, row: ApprovalRow) -> AnyElement {
  let icon = icons::icon(CLOCK_PATH, BIG_ICON).flex_none().text_color(rgb(AMBER)).into_any_element();
  let (pressed, open) = (row.on_press, row.open.is_some());
  let said = format!("{}, {}", row.title, row.place);
  let head = head(icon, row.title, row.place).id(("approval", index)).cursor_pointer();
  let head = announced(head, said, open).on_click(move |event, window, cx| pressed(event, window, cx));
  let ring = row.ringed.then(|| div().absolute().inset_0().border(px(RING)).border_color(rgb(BLUE)));
  let head = div().debug_selector(move || format!("approval-{index}")).relative().child(head).children(ring);
  let shown = div().w_full().flex().flex_col().child(head).children(row.open.map(open_part));
  let shown = if open { shown.bg(rgb(BAND)) } else { shown };
  shown.into_any_element()
}

fn note_row(row: NoteRow) -> AnyElement {
  let icon = icons::icon(RETURNED_PATH, BIG_ICON).flex_none().text_color(rgb(MUTED)).into_any_element();
  let edge = if row.writing { BLUE } else { LINE };
  let field = div()
    .h(px(32.))
    .px_2()
    .py(px(5.))
    .rounded(px(6.))
    .border_1()
    .border_color(rgb(edge))
    .bg(rgb(BACKGROUND))
    .text_size(px(13.))
    .flex()
    .child(row.field);
  let under = div().pl(px(BEHIND_ICON)).pr(px(EDGE)).pt_1().pb(px(EDGE)).flex().flex_col().gap_2().child(field).child(band_buttons(&row.buttons));
  div()
    .debug_selector(|| String::from("approval-note"))
    .w_full()
    .flex()
    .flex_col()
    .child(head(icon, row.title, row.place))
    .child(under)
    .into_any_element()
}

/// The questions that wait, over the issues: as tall as they need, and at most half the pane.
pub(crate) fn approvals(input: ApprovalsInput, scroll: &Scroll) -> Option<AnyElement> {
  if input.rows.is_empty() && input.note.is_none() {
    return None;
  }
  let bar = part_bar("APPROVALS", format!("{} waiting", input.rows.len()));
  let rows = input.rows.into_iter().enumerate().map(|(index, row)| approval_row(index, row));
  let rows = div().w_full().max_h_full().py_2().flex().flex_col().children(input.note.map(note_row)).children(rows);
  let part = div().debug_selector(|| String::from("approvals")).flex_none().max_h(relative(0.5)).flex().flex_col().overflow_hidden();
  let part = part.border_b_1().border_color(rgb(LINE)).child(bar).child(scroll.area("approval-rows", rows).flex_initial().min_h(px(0.)));
  Some(part.into_any_element())
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::Element;

  #[test]
  fn a_screen_reader_is_told_a_row_s_name_and_whether_it_is_open() {
    let told = |open: bool| {
      let row = announced(div().id("row"), String::from("Keep the folders?, library / Step 12 / Waiting"), open);
      let mut node = accesskit::Node::new(row.a11y_role().unwrap());
      row.write_a11y_info(&mut node);
      (node.role(), node.label().map(String::from), node.is_expanded())
    };

    let name = Some(String::from("Keep the folders?, library / Step 12 / Waiting"));
    assert_eq!([told(false), told(true)], [(Role::Button, name.clone(), Some(false)), (Role::Button, name, Some(true))]);
  }
}

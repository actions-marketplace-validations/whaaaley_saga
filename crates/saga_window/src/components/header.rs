use crate::components::chapter_row;
use crate::components::moving;
use crate::components::tabs::TabState;
use crate::grid::EDGE;
use crate::parse::{Label, Status};
use crate::style::{AMBER, BACKGROUND, BLUE, DING, GREEN, LINE, MUTED, SEGMENT_GAP};
use crate::tabs::Lifecycle;
use crate::{animation, parse, style};
use gpui::{AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, Rgba, Styled, div, px, relative, rgb};

fn mix(low: u32, high: u32, amount: f32) -> Rgba {
  style::blend(rgb(low), rgb(high), amount)
}

pub fn segments(status: &Status, complete: bool, going: TabState) -> impl IntoElement {
  let segment = |track: &Track| -> AnyElement {
    let share = |count: usize| relative(count as f32 / track.total.max(1) as f32);
    let filled = if complete { relative(1.) } else { share(track.passed) };
    let passed = if track.active && !complete && going == TabState::Running {
      let pulse = || mix(DING, BLUE, animation::pulse_level(animation::animation_step()));
      moving::filled(pulse).h_full().w(filled).into_any_element()
    } else {
      div().h_full().w(filled).bg(rgb(if complete { GREEN } else { BLUE })).into_any_element()
    };
    div()
      .flex_1()
      .min_w(px(1.))
      .flex()
      .h(px(4.))
      .rounded_full()
      .overflow_hidden()
      .bg(rgb(LINE))
      .child(passed)
      .child(div().h_full().w(if complete { relative(0.) } else { share(track.waiting) }).bg(rgb(AMBER)))
      .into_any_element()
  };
  let shown = tracks(status);
  let gap = || div().flex_none().w(px(SEGMENT_GAP)).max_w(relative(GAP_SHARE / shown.len().max(1) as f32));
  let mut bar = div().flex().items_center();
  for (index, track) in shown.iter().enumerate() {
    if index > 0 {
      bar = bar.child(gap());
    }
    bar = bar.child(segment(track));
  }
  bar
}

pub struct Track {
  pub passed: usize,
  pub waiting: usize,
  pub total: usize,
  pub active: bool,
}

pub fn tracks(status: &Status) -> Vec<Track> {
  let chapters = status.chapters.chunk_by(|_, next| next.group.is_none());
  let track = |steps: &[parse::ChapterLine]| {
    let count = |label| parse::labeled(steps, &label);
    Track {
      passed: count(Label::Passed),
      waiting: count(Label::Waiting),
      total: steps.len() - count(Label::Skipped),
      active: count(Label::Active) > 0,
    }
  };
  chapters.map(track).filter(|track| track.total > 0).collect()
}

pub const GAP_SHARE: f32 = 0.25;

pub fn header_state(state: Lifecycle) -> (&'static str, u32) {
  match state {
    Lifecycle::Running | Lifecycle::Agent => ("IN PROGRESS", MUTED),
    Lifecycle::User => ("WAITING ON YOU", AMBER),
    Lifecycle::Paused => ("PAUSED", MUTED),
    Lifecycle::Held => ("STOPPED BY YOU", MUTED),
    Lifecycle::Complete => ("COMPLETE", GREEN),
  }
}

pub fn header(status: &Status, state: Lifecycle, going: TabState, hold: Option<AnyElement>) -> impl IntoElement {
  framed(status, parse::eyebrow(status), header_state(state), going, hold)
}

pub fn preview_header(status: &Status, eyebrow: String) -> impl IntoElement {
  framed(status, eyebrow, ("PREVIEW", MUTED), TabState::Unstarted, None)
}

const TITLE_LINE: f32 = 28.;

pub const TITLE_LEAST: f32 = 72.;

/// The name whole, with these parts wrapping beside it, or under it where the widest of them has no room there.
fn beside(name: impl IntoElement, parts: impl IntoIterator<Item = AnyElement>) -> impl IntoElement {
  let title = div().text_size(px(22.)).line_height(px(TITLE_LINE)).font_weight(FontWeight::SEMIBOLD);
  let title = title.debug_selector(|| String::from("title")).child(chapter_row::clipped(name, rgb(BACKGROUND)));
  let side = div()
    .debug_selector(|| String::from("state"))
    .flex_1()
    .whitespace_nowrap()
    .flex()
    .flex_wrap()
    .justify_end()
    .items_center()
    .gap_x_4()
    .gap_y_2()
    .children(parts);
  div().flex().flex_wrap().items_end().gap_x_4().gap_y_2().child(div().max_w_full().child(title)).child(side)
}

fn framed(status: &Status, eyebrow: String, (word, color): (&'static str, u32), going: TabState, hold: Option<AnyElement>) -> impl IntoElement {
  let complete = word == header_state(Lifecycle::Complete).0;
  let state = div().text_color(rgb(color)).child(word);
  let name = div().debug_selector(|| String::from("name")).child(status.name.clone());
  let eyebrow = div().debug_selector(|| String::from("eyebrow")).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(MUTED)).child(eyebrow);
  let state = state.text_size(px(12.)).font_weight(FontWeight::SEMIBOLD);
  let top = beside(name, [state.into_any_element()].into_iter().chain(hold));
  div()
    .flex()
    .flex_col()
    .gap(px(20.))
    .px(px(EDGE))
    .pt(px(16.))
    .pb(px(20.))
    .child(div().flex().flex_col().child(eyebrow).child(top))
    .child(segments(status, complete, going))
}

#[cfg(test)]
mod tests {
  use super::*;

  const RELEASED: &str = "Plan\nchapter 1: Build\n  passed  1. Build it\nchapter 2: Ship\n  passed  2. Ship it\nchapter 3: Next\n  active  3. Grow it\nchapter 4: Ship again\n  locked  4. Ship again\n";

  #[test]
  fn each_chapter_is_one_track_filled_by_its_passed_steps() {
    let status = parse::parse_status("Plan\nchapter 1: Build\n  passed  1. A\n  active  2. B\nchapter 2: Ship\n  locked  3. C\n");

    let fills: Vec<(usize, usize, usize, bool)> = tracks(&status).iter().map(|track| (track.passed, track.waiting, track.total, track.active)).collect();

    assert_eq!(fills, [(1, 0, 2, true), (0, 0, 1, false)]);
  }

  #[test]
  fn the_steps_before_the_first_chapter_form_one_track() {
    let status = parse::parse_status("Plan\n  passed  1. A\n  passed  2. B\nchapter 1: Build\n  active  3. C\n");

    assert_eq!(tracks(&status).iter().map(|track| track.total).collect::<Vec<_>>(), [2, 1]);
  }

  #[test]
  fn a_waiting_step_counts_toward_its_chapter_s_waiting_fill() {
    let status = parse::parse_status("Plan\nchapter 1: Build\n  passed  1. A\n  active  2. B\n    stop     sign-off\n    asks     sign-off ab12\n  locked  3. C\n");

    let fills: Vec<(usize, usize, usize, bool)> = tracks(&status).iter().map(|track| (track.passed, track.waiting, track.total, track.active)).collect();

    assert_eq!(fills, [(1, 1, 3, false)]);
  }

  #[test]
  fn each_state_of_a_saga_has_its_own_word() {
    let states = [Lifecycle::Running, Lifecycle::Agent, Lifecycle::User, Lifecycle::Paused, Lifecycle::Complete];

    assert_eq!(states.map(|state| header_state(state).0), ["IN PROGRESS", "IN PROGRESS", "WAITING ON YOU", "PAUSED", "COMPLETE"]);
  }

  #[gpui::test]
  fn a_preview_header_stands_as_tall_as_a_waiting_saga_s(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    let status = parse::parse_status(RELEASED);
    let shown = status.clone();
    cx.draw(gpui::point(px(0.), px(0.)), gpui::size(px(720.), px(900.)), move |_, _| {
      let preview = div()
        .debug_selector(|| String::from("preview"))
        .child(preview_header(&shown, String::from("PREVIEW / 4 STEPS / 0 WEAK CHECKS / NOTHING STARTED")));
      let waiting = div().debug_selector(|| String::from("waiting")).child(header(&status, Lifecycle::User, TabState::Waits, None));
      div().w(px(720.)).child(preview).child(waiting).into_any_element()
    });

    let (preview, waiting) = (cx.debug_bounds("preview").unwrap(), cx.debug_bounds("waiting").unwrap());
    assert_eq!(preview.size, waiting.size);
  }

  const SKIPPED: &str =
    "Plan\nchapter 1: Build\n  passed  1. Build it\n  skipped 2. Time it\n    reason   nothing from: true\nchapter 2: Benchmarks\n  skipped 3. Run them\n    reason   nothing from: true\nchapter 3: Next\n  active  4. Grow it\n";

  #[test]
  fn a_skipped_step_is_left_out_of_its_segment_and_a_chapter_skipped_whole_has_none() {
    let fills: Vec<(usize, usize)> = tracks(&parse::parse_status(SKIPPED)).iter().map(|track| (track.passed, track.total)).collect();

    assert_eq!(fills, [(1, 1), (0, 1)]);
  }

  #[gpui::test]
  fn nothing_cuts_a_name_that_has_room_beside_the_buttons_or_over_them(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    for (width, name, under) in [(336., 72., false), (336., 160., false), (336., 176., false), (336., 177., true), (336., 330., true), (876., 330., false)] {
      let seen = std::rc::Rc::new(std::cell::Cell::new(None));
      let probe = seen.clone();
      cx.draw(gpui::point(px(0.), px(0.)), gpui::size(px(width), px(900.)), move |_, _| {
        let text = gpui::canvas(move |bounds, window, _| probe.set(Some((bounds, window.content_mask().bounds))), |_, _, _, _| {}).size_full();
        let parts = [90., 144., 120.].map(|wide| div().flex_none().w(px(wide)).h(px(28.)).into_any_element());
        div().w(px(width)).child(beside(div().w(px(name)).h(px(28.)).child(text), parts)).into_any_element()
      });

      let (text, mask) = seen.get().unwrap();
      let state = cx.debug_bounds("state").unwrap();
      assert_eq!((text.size.width, text.intersect(&mask)), (px(name), text), "{name} in {width}");
      assert_eq!(text.bottom() <= state.top(), under, "{name} in {width}: {text:?} {state:?}");
      assert!(under || text.right() + px(16.) <= state.left(), "{name} in {width}: {text:?} {state:?}");
    }
  }
}

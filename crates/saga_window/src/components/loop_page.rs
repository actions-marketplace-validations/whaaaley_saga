use crate::components::fade::{self, Fill};
use crate::components::header::TITLE_LEAST;
use crate::components::moving;
use crate::components::{chapter_row, section_heading};
use crate::grid::{self, EDGE, ROW, STEP, STEP_TEXT, UNDER_TEXT};
use crate::icons::{self, BIG_ICON, CHECKED_PATH, PAUSE_PATH, SKIPPED_PATH, WARNING_PATH};
use crate::list_rows::PastRun;
use crate::loops::{self, AtWork, LoopRun, Outcome};
use crate::parse;
use crate::style::{BACKGROUND, BAND, BLUE, GREEN, HEADING_GAP, LIT, MUTED, RED, TEXT};
use gpui::{AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb};
use std::rc::Rc;

/// Opens the run that begins with this step, or folds it again.
pub type FoldRun = Rc<dyn Fn(usize, &mut gpui::Window, &mut gpui::App)>;

pub struct LoopHead {
  pub words: String,
  pub color: u32,
  pub name: String,
  pub button: Option<AnyElement>,
  pub facts: Vec<(&'static str, String)>,
  pub at_work: Option<AtWork>,
  pub segments: Option<AnyElement>,
}

fn mark(index: usize, outcome: Outcome) -> AnyElement {
  let (path, color) = match outcome {
    Outcome::Passed => (CHECKED_PATH, GREEN),
    Outcome::Failed => (WARNING_PATH, RED),
    Outcome::Halted => (PAUSE_PATH, MUTED),
    Outcome::Skipped => (SKIPPED_PATH, MUTED),
    Outcome::Running => return moving::spinner(BIG_ICON, BLUE).into_any_element(),
  };
  let icon = icons::icon(path, BIG_ICON).text_color(rgb(color));
  div().debug_selector(move || format!("loop-run-glyph-{index} {path}")).child(icon).into_any_element()
}

/// What a run did and how often its reviewer sent it back, after its name.
fn told(run: &LoopRun) -> String {
  let back = match run.sent_back {
    0 => None,
    1 => Some(String::from("sent back once")),
    times => Some(format!("sent back {times} times")),
  };
  [run.did.clone(), back].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

pub fn run_row(past: &PastRun, narrow: bool, fold: &FoldRun) -> AnyElement {
  let PastRun { index, run, open } = past;
  let (index, first, fold) = (*index, run.first, fold.clone());
  let time = loops::row_time(run.at, lib::process::now_millis());
  let took = run.took.map(|took| parse::span(took / 1000));
  let told = told(run);
  let words = if told.is_empty() { run.text.clone() } else { format!("{}: {told}", run.text) };
  let drawn = format!("loop-run-{index} {:?} {time}: {words}, {}", run.outcome, took.as_deref().unwrap_or("no time"));
  let color = match run.outcome {
    Outcome::Failed => RED,
    Outcome::Skipped => MUTED,
    _ => TEXT,
  };
  let background = rgb(if *open { LIT } else { BACKGROUND });
  let (text, under) = if narrow && !told.is_empty() { (run.text.clone(), Some(told)) } else { (words, None) };
  let under = under.map(|told| {
    let told = div().debug_selector(move || format!("loop-run-told-{index}")).child(told);
    div().pl(px(UNDER_TEXT)).pr(px(EDGE)).pb_1().text_size(px(13.)).line_height(px(STEP * 5.)).text_color(rgb(MUTED)).child(told)
  });
  let text = fade::trailing(text, Fill { background, hovered: None }).debug_selector(move || format!("loop-run-text-{index}"));
  let icon = div().debug_selector(move || format!("loop-run-icon-{index}")).child(mark(index, run.outcome));
  let time_said = div().debug_selector(move || format!("loop-run-time-{index}")).whitespace_nowrap().text_size(px(13.)).text_color(rgb(MUTED)).child(time);
  let took = div().debug_selector(move || format!("loop-run-took-{index}")).flex_none().pl(px(EDGE)).text_size(px(13.)).text_color(rgb(MUTED)).children(took);
  let row = div()
    .debug_selector(move || format!("loop-run-row-{index}"))
    .flex()
    .w_full()
    .items_center()
    .h(px(ROW))
    .px(px(EDGE))
    .child(grid::column(EDGE, STEP_TEXT).child(time_said))
    .child(grid::column(STEP_TEXT, UNDER_TEXT).flex().child(icon))
    .child(text.flex_1().min_w(px(0.)).text_color(rgb(color)))
    .child(took);
  div()
    .id(("loop-run", first))
    .debug_selector(move || drawn)
    .w_full()
    .bg(background)
    .cursor_pointer()
    .on_click(move |_, window, cx| fold(first, window, cx))
    .child(row)
    .children(under)
    .into_any_element()
}

pub fn runs_heading() -> AnyElement {
  let heading = section_heading::section_heading("Last runs", None, None, None, rgb(MUTED), rgb(MUTED));
  div().px(px(EDGE)).pt(px(HEADING_GAP)).pb(px(4.)).child(heading).into_any_element()
}

pub fn no_runs() -> AnyElement {
  div().debug_selector(|| String::from("loop-runs-none")).px(px(EDGE)).py_2().text_color(rgb(MUTED)).child("No run yet").into_any_element()
}

fn working(at_work: AtWork) -> AnyElement {
  let AtWork { who, what, since } = at_work;
  let since = since.map(|since| format!("since {}", loops::when(since)));
  let detail = [Some(what).filter(|what| !what.is_empty()), since].into_iter().flatten().collect::<Vec<_>>().join(", ");
  let drawn = format!("loop-at-work {who}: {detail}");
  let color = if who == "Failed" { RED } else { TEXT };
  div()
    .debug_selector(move || drawn)
    .flex_none()
    .flex()
    .flex_wrap()
    .gap_x_3()
    .px(px(EDGE))
    .py_2()
    .bg(rgb(BAND))
    .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(rgb(color)).child(who))
    .child(div().min_w(px(0.)).text_color(rgb(MUTED)).child(detail))
    .into_any_element()
}

pub fn loop_head(head: LoopHead) -> AnyElement {
  let LoopHead {
    words,
    color,
    name,
    button,
    facts,
    at_work,
    segments,
  } = head;
  let words = words.to_uppercase();
  let (said, titled) = (format!("loop-standing {words}"), format!("loop-title {name}"));
  let standing = div()
    .debug_selector(move || said)
    .text_size(px(12.))
    .font_weight(FontWeight::SEMIBOLD)
    .text_color(rgb(color))
    .child(chapter_row::clipped(words, rgb(BACKGROUND)));
  let title = div()
    .debug_selector(move || titled)
    .flex_1()
    .min_w(px(TITLE_LEAST))
    .text_size(px(22.))
    .line_height(px(28.))
    .font_weight(FontWeight::SEMIBOLD)
    .child(chapter_row::clipped(name, rgb(BACKGROUND)));
  let named = div().flex().items_end().gap_4().child(title).children(button.map(|button| div().flex_shrink(1.).min_w(px(0.)).child(button)));
  let top = div().flex_none().flex().flex_col().px(px(EDGE)).pt(px(16.)).pb(px(EDGE)).child(standing).child(named);
  let fact = |(key, value): (&'static str, String)| {
    let known = format!("loop-fact {key}: {value}");
    div().flex().gap_2().child(key).child(div().debug_selector(move || known).text_color(rgb(TEXT)).child(value))
  };
  let facts = div().flex_none().flex().flex_wrap().gap_x_6().px(px(EDGE)).pt(px(4.)).pb(px(16.)).text_color(rgb(MUTED)).children(facts.into_iter().map(fact));
  let segments = segments.map(|segments| div().debug_selector(|| String::from("loop-segments")).flex_none().px(px(EDGE)).pb(px(12.)).child(segments));
  div().flex_none().flex().flex_col().child(top).children(segments).child(facts).children(at_work.map(working)).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use gpui::{Context, Render, TestAppContext, Window};

  struct Shown;

  const OUTCOMES: [(Outcome, Option<&str>); 5] = [
    (Outcome::Passed, Some(CHECKED_PATH)),
    (Outcome::Failed, Some(WARNING_PATH)),
    (Outcome::Halted, Some(PAUSE_PATH)),
    (Outcome::Skipped, Some(SKIPPED_PATH)),
    (Outcome::Running, None),
  ];

  impl Render for Shown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
      let fold: FoldRun = Rc::new(|_, _, _| {});
      let row = |(index, (outcome, _)): (usize, &(Outcome, Option<&str>))| {
        let run = LoopRun {
          first: index,
          last: index,
          outcome: *outcome,
          at: 0,
          text: String::from("Round 1"),
          took: None,
          did: None,
          sent_back: 0,
        };
        run_row(&PastRun { index, run, open: false }, false, &fold)
      };
      div().size_full().children(OUTCOMES.iter().enumerate().map(row).collect::<Vec<_>>())
    }
  }

  #[gpui::test]
  fn each_outcome_of_a_run_has_its_own_icon(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Shown);
    cx.run_until_parked();

    for (index, (outcome, path)) in OUTCOMES.iter().enumerate() {
      let glyphs = [CHECKED_PATH, WARNING_PATH, PAUSE_PATH, SKIPPED_PATH];
      let drawn: Vec<&str> = glyphs.into_iter().filter(|path| cx.debug_bounds(format!("loop-run-glyph-{index} {path}").leak()).is_some()).collect();
      assert_eq!(drawn, path.iter().copied().collect::<Vec<_>>(), "{outcome:?}");
      assert!(cx.debug_bounds(format!("loop-run-icon-{index}").leak()).is_some());
    }
  }
}

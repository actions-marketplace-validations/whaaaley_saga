use crate::components::fade::{self, Fill};
use crate::components::header::TITLE_LEAST;
use crate::components::moving;
use crate::components::scroll::Scroll;
use crate::components::{chapter_row, section_heading};
use crate::icons::{self, CHECKED_PATH, PAUSE_PATH, SMALL_ICON, WARNING_PATH};
use crate::loops::{self, LoopRun, Outcome};
use crate::parse;
use crate::style::{BACKGROUND, BLUE, EDGE, GREEN, LINE, MUTED, RED, TEXT};
use gpui::{AnyElement, App, FontWeight, InteractiveElement, IntoElement, ListAlignment, ListState, ParentElement, Styled, Window, div, px, rgb};

pub struct LoopPage {
  pub words: String,
  pub color: u32,
  pub name: String,
  pub button: Option<AnyElement>,
  pub runs: Vec<LoopRun>,
  pub narrow: bool,
}

const ROW_HEIGHT: f32 = 36.;

pub struct RunsList {
  state: ListState,
  pub scroll: Scroll,
}

impl RunsList {
  pub fn new() -> RunsList {
    let state = ListState::new(0, ListAlignment::Top, px(ROW_HEIGHT));
    RunsList {
      scroll: Scroll::over_list(state.clone(), rgb(LINE)),
      state,
    }
  }

  pub fn open(&self) {
    self.state.reset(0);
  }

  /// Keeps the rows in view in place when a new run lands above them.
  fn hold(&self, count: usize) {
    let had = self.state.item_count();
    if count < had {
      self.state.reset(count);
    }
    self.state.splice(0..0, count.saturating_sub(had));
  }
}

struct Sizes {
  icon: f32,
  time: f32,
  took: f32,
  gap: f32,
}

fn sizes(runs: &[LoopRun], narrow: bool) -> Sizes {
  let dated = runs.iter().any(|run| loops::when(run.at).len() > "21:12".len());
  match narrow {
    true => Sizes {
      icon: 16.,
      time: if dated { 96. } else { 40. },
      took: 32.,
      gap: 10.,
    },
    false => Sizes {
      icon: 20.,
      time: if dated { 100. } else { 60. },
      took: 60.,
      gap: 12.,
    },
  }
}

fn mark(outcome: Outcome) -> AnyElement {
  let glyph = |path, color| icons::icon(path, SMALL_ICON).text_color(rgb(color)).into_any_element();
  match outcome {
    Outcome::Passed => glyph(CHECKED_PATH, GREEN),
    Outcome::Failed => glyph(WARNING_PATH, RED),
    Outcome::Halted => glyph(PAUSE_PATH, MUTED),
    Outcome::Running => moving::spinner(SMALL_ICON, BLUE).into_any_element(),
  }
}

fn run_row(index: usize, run: &LoopRun, sizes: &Sizes) -> AnyElement {
  let time = loops::when(run.at);
  let took = run.took.map(|took| parse::span(took / 1000));
  let drawn = format!("loop-run-{index} {:?} {time}: {}, {}", run.outcome, run.text, took.as_deref().unwrap_or("no time"));
  let color = if run.outcome == Outcome::Failed { RED } else { TEXT };
  let fill = Fill { background: rgb(BACKGROUND), hovered: None };
  let text = fade::trailing(run.text.clone(), fill).debug_selector(move || format!("loop-run-text-{index}"));
  div()
    .debug_selector(move || drawn)
    .flex()
    .w_full()
    .items_center()
    .h(px(ROW_HEIGHT))
    .px(px(EDGE))
    .gap(px(sizes.gap))
    .child(div().flex_none().w(px(sizes.icon)).child(mark(run.outcome)))
    .child(div().flex_none().w(px(sizes.time)).whitespace_nowrap().text_color(rgb(MUTED)).child(time))
    .child(text.flex_1().min_w(px(0.)).text_color(rgb(color)))
    .child(div().flex_none().w(px(sizes.took)).flex().justify_end().text_size(px(13.)).text_color(rgb(MUTED)).children(took))
    .into_any_element()
}

pub fn loop_page(page: LoopPage, list: &RunsList) -> AnyElement {
  let LoopPage { words, color, name, button, runs, narrow } = page;
  let words = words.to_uppercase();
  let (said, titled) = (format!("loop-standing {words}"), format!("loop-title {name}"));
  let good = runs.iter().find(|run| run.outcome == Outcome::Passed).map_or_else(|| String::from("none yet"), |run| loops::when(run.at));
  let known = format!("loop-last-good {good}");
  let title = div()
    .flex_1()
    .min_w(px(TITLE_LEAST))
    .flex()
    .flex_col()
    .child(div().debug_selector(move || said).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(color)).child(words))
    .child(
      div()
        .debug_selector(move || titled)
        .text_size(px(22.))
        .line_height(px(28.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(chapter_row::clipped(name, rgb(BACKGROUND))),
    );
  let head = div()
    .flex_none()
    .flex()
    .items_end()
    .gap_4()
    .px(px(EDGE))
    .pt(px(16.))
    .pb(px(EDGE))
    .child(title)
    .children(button.map(|button| div().flex_shrink(1.).min_w(px(0.)).child(button)));
  let fact = div()
    .flex_none()
    .flex()
    .gap_2()
    .px(px(EDGE))
    .pt(px(4.))
    .pb(px(16.))
    .text_color(rgb(MUTED))
    .child("Last good run")
    .child(div().debug_selector(move || known).text_color(rgb(TEXT)).child(good));
  let heading = section_heading::section_heading("Last runs", None, None, None, rgb(MUTED), rgb(MUTED));
  let heading = div().flex_none().px(px(EDGE)).pt_2().pb(px(4.)).child(heading);
  let sizes = sizes(&runs, narrow);
  let none = runs.is_empty().then(|| div().debug_selector(|| String::from("loop-runs-none")).px(px(EDGE)).py_2().text_color(rgb(MUTED)).child("No run yet"));
  list.hold(runs.len());
  let rows = gpui::list(list.state.clone(), move |index, _: &mut Window, _: &mut App| run_row(index, &runs[index], &sizes));
  let area = list.scroll.list_area(rows).flex_1().min_h(px(0.));
  div().flex_1().min_h(px(0.)).flex().flex_col().child(head).child(fact).child(heading).children(none).child(area).into_any_element()
}

use crate::components::fade;
use crate::components::fade::Fill;
use crate::components::scroll_fade;
use crate::components::tabs::state_icon;
use crate::grid;
use crate::grid::{EDGE, ROW_TEXT, SLIM_ROW, STEP_TEXT, UNDER_TEXT};
use crate::icons;
use crate::icons::{BIG_ICON, CHECK_PATH, CHECKED_PATH, CLOCK_PATH, FIXED_PATH, RETURNED_PATH, SKIPPED_PATH};
use crate::log::{Entry, Kind, LogList, LogRow};
use crate::now::Now;
use crate::style::{AMBER, BACKGROUND, BLUE, FAINT, GREEN, HOVERED, LINE, LINE_RATIO, MONO_FAMILY, MUTED, RED, TEXT};
use gpui::{AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, list, px, rgb};
use lib::local_time::Moment;
use std::rc::Rc;

const HOUR_HEIGHT: f32 = 44.;
const TIME_SIZE: f32 = 12.;

pub(crate) type PickLine = Rc<dyn Fn(&Entry, &mut Window, &mut App)>;

pub(crate) type Live = Rc<dyn Fn(&Entry) -> bool>;

pub(crate) type GoTo = Rc<dyn Fn(&Now, &mut Window, &mut App)>;

pub(crate) struct LogInput {
  pub(crate) narrow: bool,
  pub(crate) live: Live,
  /// Whether `Now` shows what the line says.
  pub(crate) told: Live,
  pub(crate) on_pick: PickLine,
  pub(crate) on_go: GoTo,
}

fn face(kind: Kind) -> (&'static str, u32) {
  match kind {
    Kind::Step => (CHECK_PATH, GREEN),
    Kind::Chapter | Kind::Complete => (CHECKED_PATH, GREEN),
    Kind::Rejected => (RETURNED_PATH, RED),
    Kind::Answered => (FIXED_PATH, BLUE),
    Kind::Waiting | Kind::Stuck => (CLOCK_PATH, AMBER),
    Kind::Skipped => (SKIPPED_PATH, MUTED),
  }
}

fn text_color(kind: Kind) -> u32 {
  match kind {
    Kind::Chapter | Kind::Complete => TEXT,
    Kind::Waiting | Kind::Stuck => AMBER,
    Kind::Step | Kind::Rejected | Kind::Answered | Kind::Skipped => MUTED,
  }
}

fn heading_row(names: [String; 2], label: &str, words: String) -> AnyElement {
  let [drawn, named] = names;
  let row = div().debug_selector(move || drawn).flex().items_center().gap(px(EDGE)).w_full().h(px(HOUR_HEIGHT)).px(px(EDGE));
  let name = div().debug_selector(move || named).text_color(rgb(TEXT)).font_weight(FontWeight::SEMIBOLD).child(String::from(label));
  let rule = div().flex_1().h(px(1.)).bg(rgb(LINE));
  let row = row.text_size(px(TIME_SIZE)).text_color(rgb(MUTED));
  row.child(name).child(rule).child(words).into_any_element()
}

struct Line<'a> {
  group: &'static str,
  index: usize,
  clock: String,
  mark: AnyElement,
  name: &'a str,
  text: &'a str,
  color: u32,
  time_color: u32,
  doing: Option<(&'a str, u32)>,
  live: bool,
}

fn line_row(line: Line, narrow: bool) -> Stateful<Div> {
  let Line { group, index, .. } = line;
  let named = |part: &str| {
    let name = format!("{group}-{part}-{index}");
    move || name
  };
  let hovered = line.live.then(|| (SharedString::from("log-line"), rgb(HOVERED)));
  let faded = |text: &str| {
    let fill = Fill {
      background: rgb(BACKGROUND),
      hovered: hovered.clone(),
    };
    fade::trailing(String::from(text), fill)
  };
  let timed = format!("{group}-time-{index} {}", line.clock);
  let time = div().debug_selector(move || timed).font_family(MONO_FAMILY).text_size(px(TIME_SIZE)).text_color(rgb(line.time_color)).child(line.clock);
  let mark = div().debug_selector(named("icon")).child(line.mark);
  let name = faded(line.name).debug_selector(named("name"));
  let text = faded(line.text).debug_selector(named("text"));
  let doing = line
    .doing
    .map(|(words, color)| div().debug_selector(named("doing")).flex_none().ml(px(EDGE)).text_size(px(TIME_SIZE)).text_color(rgb(color)).child(String::from(words)));
  let head = div().flex().items_center().h(px(SLIM_ROW));
  let head = head.child(grid::column(EDGE, STEP_TEXT).child(time)).child(grid::column(STEP_TEXT, UNDER_TEXT).flex().child(mark));
  let row = if narrow {
    div().flex().flex_col().child(head.child(name.flex_1()).children(doing)).child(text.h(px(SLIM_ROW)))
  } else {
    head.child(grid::column(UNDER_TEXT, ROW_TEXT).pr(px(EDGE)).child(name)).child(text.flex_1()).children(doing)
  };
  let colored = format!("{group}-color-{index} {:06x}", line.color);
  let row = row.debug_selector(move || colored).w_full().text_color(rgb(line.color));
  let row = div().child(row).w_full().px(px(EDGE)).id((group, index)).group("log-line");
  if line.live { row.cursor_pointer().hover(|style| style.bg(rgb(HOVERED))) } else { row }
}

fn entry_row(index: usize, entry: &Rc<Entry>, input: &LogInput) -> AnyElement {
  let kind = entry.said.kind;
  let (live, told) = ((input.live)(entry), (input.told)(entry));
  let (path, color) = face(kind);
  let line = Line {
    group: "log",
    index,
    clock: entry.when.to_second(),
    mark: icons::icon(path, BIG_ICON).text_color(rgb(color)).into_any_element(),
    name: &entry.name,
    text: &entry.said.text,
    color: if told { MUTED } else { text_color(kind) },
    time_color: FAINT,
    doing: None,
    live,
  };
  let drawn = format!("log {}: {:?} {} | {}", index, kind, entry.name, entry.said.text);
  let row = line_row(line, input.narrow).debug_selector(move || drawn);
  let row = if matches!(kind, Kind::Chapter | Kind::Complete) { row.font_weight(FontWeight::SEMIBOLD) } else { row };
  if !live {
    return row.into_any_element();
  }
  let (entry, on_pick) = (entry.clone(), input.on_pick.clone());
  row.on_click(move |_, window, cx| on_pick(&entry, window, cx)).into_any_element()
}

fn now_row(index: usize, now: &Rc<Now>, input: &LogInput) -> AnyElement {
  let stated = format!("now-state-{index} {:?}", now.state);
  let [color, time_color, doing_color] = if now.waits() { [AMBER; 3] } else { [TEXT, FAINT, MUTED] };
  let line = Line {
    group: "now",
    index,
    clock: now.at.map(|at| Moment::at(at).to_second()).unwrap_or_default(),
    mark: div().debug_selector(move || stated).child(state_icon(&now.state, BIG_ICON)).into_any_element(),
    name: &now.name,
    text: &now.title,
    color,
    time_color,
    doing: Some((&now.doing, doing_color)),
    live: true,
  };
  let drawn = format!("now {}: {} | {} | {}", index, now.name, now.title, now.doing);
  let (now, on_go) = (now.clone(), input.on_go.clone());
  line_row(line, input.narrow).debug_selector(move || drawn).on_click(move |_, window, cx| on_go(&now, window, cx)).into_any_element()
}

pub(crate) fn log_view(log: &LogList, input: LogInput) -> AnyElement {
  let today = format!("today: {} done", log.today.words());
  let counted = today.clone();
  let title = div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).debug_selector(|| String::from("log-title")).child("Log");
  let head = div().flex_none().flex().items_baseline().justify_between().px(px(EDGE)).pt(px(if input.narrow { EDGE } else { 28. })).pb(px(EDGE));
  let head = head.child(title).child(div().debug_selector(move || counted).text_color(rgb(MUTED)).child(today));
  let (rows, above) = (log.rows.clone(), log.above());
  let drawn = list(log.state.clone(), move |index, _, _| match &rows[index] {
    LogRow::Heading(words) => heading_row([format!("now: {words}"), String::from("now-label")], "Now", words.clone()),
    LogRow::Now(now) => now_row(index - 1, now, &input),
    LogRow::Hour { label, count, .. } => {
      let (index, words) = (index - above, count.words());
      heading_row([format!("hour {index}: {words}"), format!("hour-label-{index} {label}")], label, words)
    }
    LogRow::Entry(entry) => entry_row(index - above, entry, &input),
  });
  let fade = scroll_fade::fade_height(f32::from(log.scroll.view().size.height));
  let area = scroll_fade::scroll_fade(log.scroll.list_area(drawn), log.scroll.scrolled(), rgb(BACKGROUND), fade).flex_1();
  div().flex_1().min_h(px(0.)).flex().flex_col().line_height(px(14. * LINE_RATIO)).child(head).child(area.pb_2()).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_skipped_step_is_muted_with_the_skip_icon() {
    assert_eq!((face(Kind::Skipped), text_color(Kind::Skipped)), ((SKIPPED_PATH, MUTED), MUTED));
  }
}

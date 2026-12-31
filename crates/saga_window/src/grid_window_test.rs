use crate::log_window_integration_test::{MORNING, SETTLED, click, drawn, draws, now, opened, poll, read, settle};
use crate::loop_window_integration_test::{self, tabbed, waiting};
use crate::loops::row_time;
use crate::parse::View;
use crate::{SagaWindow, fixtures, parse, small_window_test};
use gpui::{Entity, Pixels, TestAppContext, VisualTestContext, px};
use lib::local_time::Moment;
use std::path::Path;

const WIDE: f32 = 1264.;
const NARROW: f32 = 420.;

fn stand_at(cx: &mut VisualTestContext, from: Pixels, lines: &[(&str, f32)]) {
  let found: Vec<(&str, f32)> = lines.iter().map(|(part, _)| (*part, f32::from(drawn(cx, part).left() - from))).collect();
  assert_eq!(found, lines);
}

fn end_at(cx: &mut VisualTestContext, right: f32, parts: &[&str]) {
  let found: Vec<(&str, f32)> = parts.iter().map(|part| (*part, f32::from(drawn(cx, part).right()))).collect();
  assert_eq!(found, parts.iter().map(|part| (*part, right)).collect::<Vec<_>>());
}

fn are_high(cx: &mut VisualTestContext, parts: &[(&str, f32)]) {
  let found: Vec<(&str, f32)> = parts.iter().map(|(part, _)| (*part, f32::from(drawn(cx, part).size.height))).collect();
  assert_eq!(found, parts);
}

fn are_an_icon_wide(cx: &mut VisualTestContext, icons: &[&str]) {
  let found: Vec<(&str, f32)> = icons.iter().map(|icon| (*icon, f32::from(drawn(cx, icon).size.width))).collect();
  assert_eq!(found, icons.iter().map(|icon| (*icon, 16.)).collect::<Vec<_>>());
}

fn reviewing() -> View {
  marked("Process 1 command_succeed\nProcess 2 agent_review\nProcess 1000 command_succeed\n")
}

fn marked(marks: &str) -> View {
  let steps = "Process\nchapter 1: Publish\n  passed  1. Write it\n  active  2. Review it (round 1)\n    round 1\n      open     1. src/a.rs:3: wrong\n  locked  1000. Ship it\n";
  let current = "Process: running step 2 of 1000\nprompt: Review it\ncheck: the reviewer approves\nnext: stop\n";
  let exited = |printed: &str| fixtures::exited(3, printed);
  parse::view(exited(steps), exited(current), exited(marks))
}

fn with_panels(width: f32, cx: &mut TestAppContext) -> (Entity<SagaWindow>, &mut VisualTestContext) {
  let (window, cx) = small_window_test::opened(reviewing(), width, cx);
  let finding = r#"{"rule": "r", "at": "a.rs:1", "lines": "x", "problem": "It is lost.", "level": "certain"}"#;
  let printed = format!("reviewer step 2: Review it\nended 1000 2000 rejected\nrun: started 1000 reviewer round 1\n{{\"verdict\": \"reject\", \"id\": \"k\", \"findings\": [{finding}]}}\nrun: ended 2000 rejected\n");
  window.update(cx, |window, cx| {
    let read = crate::tabs::agent_read(fixtures::exited(0, &printed), false, Path::new("/p")).unwrap();
    window.states.values_mut().for_each(|state| state.agent = read.prepared.clone());
    window.sidebar_open = true;
    cx.notify();
  });
  settle(cx);
  (window, cx)
}

#[gpui::test]
fn the_log_stands_on_the_grid_at_every_width(cx: &mut TestAppContext) {
  for width in [NARROW, 719., 720., WIDE] {
    let (window, cx) = opened(width, SETTLED, cx);
    poll(&window, vec![read("csv", &[(MORNING, "Step 1 passed: Write it")])], cx);
    let time = format!("log-time-1 {}", Moment::at(MORNING).to_second());

    let text = if width < 720. { 12. } else { 232. };
    stand_at(cx, px(0.), &[("log-title", 12.), (&time, 12.), ("log-icon-1", 88.), ("log-name-1", 120.), ("log-text-1", text)]);
    stand_at(cx, px(0.), &[("log-icon", 12.), ("log-words", 44.)]);
    are_an_icon_wide(cx, &["log-icon-1", "log-icon"]);
    are_high(cx, &[("log 1: Step CSV export | Write it", if width < 720. { 56. } else { 28. })]);
    assert_eq!(drawn(cx, "log-text-1").right(), px(width - 12.));
  }
}

#[gpui::test]
fn a_step_and_what_stands_under_it_stand_on_the_grid_at_every_width(cx: &mut TestAppContext) {
  for width in [NARROW, WIDE] {
    let (_, cx) = small_window_test::opened(reviewing(), width, cx);

    for step in [1, 2, 1000] {
      let [number, icon, text, mark, row] = ["number", "icon", "text", "mark", "row"].map(|part| format!("step-{part}-{step}"));
      stand_at(cx, px(0.), &[(&number, 12.), (&icon, 56.), (&text, 88.)]);
      end_at(cx, width - 12., &[&mark]);
      are_an_icon_wide(cx, &[&icon, &mark]);
      are_high(cx, &[(&row, 32.)]);
      assert!(drawn(cx, &number).right() <= px(56.), "{number}");
    }
    stand_at(cx, px(0.), &[("chapter-heading", 12.), ("round-label", 88.), ("finding-icon", 88.), ("finding-text", 120.)]);
    are_an_icon_wide(cx, &["finding-icon"]);
    are_high(cx, &[("finding-row", 28.), ("round-row", 28.)]);
  }
}

#[gpui::test]
fn the_gate_icons_in_the_lines_are_a_little_smaller_than_the_big_ones(cx: &mut TestAppContext) {
  for width in [NARROW, WIDE] {
    for (gate, glyph) in [("command_succeed", "gate"), ("agent_review", "robot"), ("user_review", "person")] {
      let (_, cx) = small_window_test::opened(marked(&format!("Process 1 {gate}\n")), width, cx);
      let [glyph, slot] = [format!("gate-glyph {glyph}.svg 14"), String::from("step-mark-1")].map(|part| drawn(cx, &part));

      assert_eq!(glyph.size.map(f32::from), gpui::size(14., 14.), "{gate} at {width}");
      assert_eq!((glyph.center(), f32::from(slot.size.width)), (slot.center(), 16.), "{gate} at {width}");
    }
  }
}

#[gpui::test]
fn a_chapter_s_pause_icon_is_a_small_filled_one_in_line_with_the_gate_icons(cx: &mut TestAppContext) {
  for width in [NARROW, WIDE] {
    let (_, cx) = small_window_test::opened(reviewing(), width, cx);
    let [pause, name, gate] = ["pause-glyph pause-fill.svg 8", "heading-name CHAPTER 1", "step-mark-1"].map(|part| drawn(cx, part));

    assert_eq!(pause.size.map(f32::from), gpui::size(8., 8.), "{width}");
    assert_eq!(pause.center().x, gate.center().x, "{width}");
    assert!((pause.center().y - name.center().y).abs() <= px(0.5), "{width}: {pause:?} {name:?}");
    assert_eq!([pause.origin.x, pause.origin.y].map(|at| f32::from(at).fract()), [0., 0.], "off the pixels at {width}: {pause:?}");
  }
}

#[gpui::test]
fn the_gate_icons_beside_the_active_step_and_in_the_shortcuts_stay_big(cx: &mut TestAppContext) {
  let (window, cx) = small_window_test::opened(marked("Process 2 agent_review\n"), WIDE, cx);
  let big = |cx: &mut VisualTestContext, glyph: &str| drawn(cx, &format!("gate-glyph {glyph}.svg 16")).size.map(f32::from);
  assert_eq!(big(cx, "robot"), gpui::size(16., 16.));

  window.update(cx, |window, cx| {
    window.showing_shortcuts = true;
    cx.notify();
  });
  settle(cx);
  for glyph in ["gate", "robot", "person"] {
    assert_eq!(big(cx, glyph), gpui::size(16., 16.), "{glyph}");
  }
}

#[gpui::test]
fn a_step_out_of_a_chapter_stands_where_one_in_a_chapter_does(cx: &mut TestAppContext) {
  let (_, cx) = small_window_test::opened(fixtures::polled(fixtures::AT_2, fixtures::ON_2), WIDE, cx);

  stand_at(cx, px(0.), &[("step-number-1", 12.), ("step-icon-1", 56.), ("step-text-1", 88.)]);
}

#[gpui::test]
fn the_block_at_the_foot_of_a_saga_stands_on_the_grid(cx: &mut TestAppContext) {
  let (_, wide) = small_window_test::opened(reviewing(), WIDE, cx);
  for row in ["step", "agent review gate", "next"] {
    let [key, icon, text] = [format!("band-key-{row}"), format!("band-icon-{row}"), format!("band-{row}")];
    stand_at(wide, px(0.), &[(&key, 12.), (&icon, 200.), (&text, 232.)]);
    are_an_icon_wide(wide, &[&icon]);
  }
  stand_at(wide, px(0.), &[("band-number-step", 156.)]);
  are_high(wide, &[("band", 112.)]);

  let (_, narrow) = small_window_test::opened(reviewing(), NARROW, cx);
  for row in ["step", "agent review gate", "next"] {
    let [key, icon, text] = [format!("band-key-{row}"), format!("band-icon-{row}"), format!("band-{row}")];
    stand_at(narrow, px(0.), &[(&icon, 12.), (&key, 44.), (&text, 12.)]);
    are_an_icon_wide(narrow, &[&icon]);
  }
}

#[gpui::test]
fn the_run_log_stands_on_the_grid_counted_from_its_own_edge(cx: &mut TestAppContext) {
  for width in [900., 1111., WIDE, 1600.] {
    let (_, cx) = with_panels(width, cx);

    let panel = drawn(cx, "run-log");
    assert_eq!((panel.right(), f32::from(panel.size.width) % 4.), (px(width), 0.), "{panel:?}");
    let own_edge = panel.left() + px(1.);
    stand_at(cx, own_edge, &[("run-log-title", 12.), ("run-step", 12.), ("result-number-1", 12.), ("result-finding-1", 44.)]);
    are_high(cx, &[("run-head", 72.)]);
  }
}

#[gpui::test]
fn the_bar_at_the_foot_stands_on_the_grid_at_every_width(cx: &mut TestAppContext) {
  for width in [NARROW, WIDE] {
    let (_, cx) = small_window_test::opened(reviewing(), width, cx);

    stand_at(cx, px(0.), &[("issues-toggle-icon", 12.), ("status-words", 44.)]);
    end_at(cx, width - 12., &["sidebar-toggle-icon"]);
    are_an_icon_wide(cx, &["issues-toggle-icon", "sidebar-toggle-icon"]);
    are_high(cx, &[("status-bar", 36.)]);
  }
}

#[gpui::test]
fn the_loops_and_a_loop_s_last_runs_stand_on_the_grid_at_every_width(cx: &mut TestAppContext) {
  for width in [NARROW, WIDE] {
    let (_, cx) = loop_window_integration_test::window_of(width, vec![tabbed("csv"), waiting("decisions", "Decisions", MORNING)], cx);

    let bar = drawn(cx, "loops-bar");
    assert_eq!((bar.top(), bar.size.height), (px(48.), px(36.)));
    if width == WIDE {
      stand_at(cx, px(0.), &[("loops-word", 12.)]);
    } else {
      stand_at(cx, px(0.), &[("loop-icon-0", 12.)]);
    }
    click(cx, "loop-field-0");
    stand_at(cx, px(0.), &[("loop-title Decisions", 12.), ("loop-run-time-0", 12.), ("loop-run-icon-0", 88.), ("loop-run-text-0", 120.)]);
    are_an_icon_wide(cx, &["loop-run-icon-0"]);
    are_high(cx, &[("loop-run-row-0", 32.)]);
    let right = if width == WIDE { f32::from(drawn(cx, "run-log").left()) } else { width };
    end_at(cx, right - 12., &["loop-run-took-0"]);
  }
}

#[test]
fn a_run_says_its_time_today_its_weekday_on_the_six_days_before_and_else_its_date() {
  let at = |written: &str| Moment::read(written).unwrap().millis().unwrap();
  let cases = [
    ("2026-12-28 09:00", "2026-12-28 00:00", "00:00"),
    ("2026-12-28 09:00", "2026-12-27 23:59", "Sun 23:59"),
    ("2026-12-28 09:00", "2026-12-22 00:00", "Tue 00:00"),
    ("2026-12-28 09:00", "2026-12-21 23:59", "Dec 21"),
    ("2026-12-28 09:00", "2026-12-21 15:00", "Dec 21"),
    ("2026-03-10 00:30", "2026-03-04 00:00", "Wed 00:00"),
    ("2026-03-10 00:30", "2026-03-03 23:30", "Mar 3"),
    ("2026-03-10 00:30", "2026-03-02 23:59", "Mar 2"),
    ("2026-11-02 23:30", "2026-10-27 00:00", "Tue 00:00"),
    ("2026-11-02 23:30", "2026-10-26 23:59", "Oct 26"),
  ];
  for (now, began, said) in cases {
    assert_eq!(row_time(at(began), at(now)), said, "{began} at {now}");
  }
}

#[gpui::test]
fn a_run_s_row_begins_with_its_time(cx: &mut TestAppContext) {
  for at in [now() - 2 * 86_400_000, MORNING] {
    let (_, cx) = loop_window_integration_test::window_of(WIDE, vec![waiting("decisions", "Decisions", at)], cx);
    click(cx, "loop-field-0");

    let said = row_time(at, now());
    assert!(draws(cx, &format!("loop-run-0 Passed {said}: Round 1, 18m")), "{said}");
  }
}

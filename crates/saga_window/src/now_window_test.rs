use crate::components::moving;
use crate::components::tabs::TabState;
use crate::log_window_integration_test::{MORNING, Read, SETTLED, asking, click, drawn, draws, in_view, now, opened, poll, read, settle, shown_saga, stopped, window_of, work};
use crate::sign_off::DialogTarget;
use crate::style::{AMBER, LINE, MUTED, TEXT};
use crate::{SagaWindow, fixtures, loop_window_integration_test};
use gpui::{Bounds, Entity, Pixels, Quad, Rgba, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, linear_color_stop, linear_gradient, point, px, rgb};
use lib::local_time::Moment;

const MINUTE: u64 = 60_000;

const PASSED: &str = "Step 2 passed: Review it";

fn running(saga: &'static str, name: &str, gate: &str, events: &[(u64, &str)]) -> Read {
  let steps = format!("{name}\n  passed  1. Write it\n  passed  2. Review it\n  active  3. Ship {name}. Then rest\n");
  let current = fixtures::ON_3.replace("prompt: ", &format!("running: {gate}\nprompt: "));
  Read {
    view: fixtures::polled(&steps, &current),
    ..read(saga, events)
  }
}

fn ago(minutes: u64) -> u64 {
  now() - minutes * MINUTE
}

fn redraw(window: &Entity<SagaWindow>, cx: &mut VisualTestContext) {
  window.update(cx, |_, cx| cx.notify());
  settle(cx);
}

fn no_now(cx: &mut VisualTestContext) -> bool {
  !draws(cx, "now-label") && !draws(cx, "now-text-0")
}

#[gpui::test]
fn now_stands_above_the_newest_hour_with_what_waits_first_and_then_the_oldest(cx: &mut TestAppContext) {
  let last = ago(2);
  let newest = Moment::at(last);
  let reads = vec![
    running("csv", "CSV: every value", "check", &[(last, PASSED)]),
    running("pdf", "PDF", "review", &[(ago(19), PASSED)]),
    stopped("agent", &[(ago(4), PASSED)]),
    asking("late", &[(ago(5), "Step 2 waits for the user: sign-off: Show it. Is it right?")]),
    asking("early", &[(ago(12), "Step 2 waits for the user: sign-off: Show it")]),
    running("art", "Art", "build", &[(ago(6), PASSED)]),
  ];
  let (window, cx) = window_of(reads, cx);
  work(&window, "agent", (1, 13), cx);
  redraw(&window, cx);

  let rows = [
    "now: 4 at work, 2 wait for you",
    "now 0: Saga | Show it | Waits for you, 12m",
    "now 1: Saga | Show it | Waits for you, 5m",
    "now 2: PDF | Ship PDF | Reviewing step 3, 19m",
    "now 3: Art | Ship Art | Building step 3, 6m",
    "now 4: Saga | Ship it | Working on step 3, 4m",
    "now 5: CSV | Ship CSV: every value | Checking step 3, 2m",
  ];
  let mut tops = rows.map(|row| drawn(cx, row).top()).to_vec();
  let hour = format!("{:02}:00", newest.hour);
  let dated = format!("{}, {hour}", newest.day.short());
  let hour = if draws(cx, &format!("hour-label-0 {hour}")) { hour } else { dated };
  tops.extend([format!("hour-label-0 {hour}").as_str(), "log 1: Step CSV | Review it"].map(|row| drawn(cx, row).top()));
  assert!(tops.is_sorted_by(|a, b| a < b), "{tops:?}");
  assert!(!draws(cx, "now-text-6"));
}

#[gpui::test]
fn the_heading_leaves_out_what_is_none_and_the_group_is_gone_with_nothing_to_show(cx: &mut TestAppContext) {
  let works = || running("pdf", "PDF", "check", &[(ago(1), PASSED)]);
  let waits = || asking("csv", &[(ago(1), "Step 2 waits for the user: sign-off: Show it")]);
  let (window, cx) = window_of(vec![works()], cx);
  assert!(draws(cx, "now: 1 at work") && draws(cx, "now-label"));

  poll(&window, vec![waits()], cx);
  assert!(draws(cx, "now: 1 waits for you"));

  poll(&window, vec![read("csv", &[(MORNING, PASSED)])], cx);
  assert!(no_now(cx));
  assert!(draws(cx, "log-text-1"));
}

#[gpui::test]
fn the_hours_and_now_have_the_heading_of_every_view(cx: &mut TestAppContext) {
  let when = Moment::at(MORNING);
  let hour = format!("{}, {:02}:00", when.day.short(), when.hour).to_uppercase();
  let morning = (read("csv", &[(MORNING, PASSED)]), "hour 0: 0 chapters, 1 step", hour);
  for (shown, row, name) in [morning, (running("pdf", "PDF", "check", &[]), "now: 1 at work", String::from("NOW"))] {
    let (_, cx) = window_of(vec![shown], cx);
    let [row, name, line, left, right] = [row, &format!("heading-name {name}"), "heading-line", "heading-fade-left", "heading-fade-right"].map(|part| drawn(cx, part));

    assert!(row.contains(&name.center()) && row.contains(&line.center()) && name.right() < line.left(), "{name:?} {line:?} in {row:?}");
    assert_eq!((left.left(), right.right()), (line.left(), line.right()));
    assert!(left.size.width > px(0.) && left.right() < line.center().x && right.left() > line.center().x, "{left:?} {right:?}");

    let (scale, quads) = cx.update(|window, _| (window.scale_factor(), window.painted_quads()));
    let painted = |end: Bounds<Pixels>| {
      let middle = |quad: &Quad| (px(quad.bounds.center().x.0 / scale), px(quad.bounds.center().y.0 / scale));
      let on = |(x, y): (Pixels, Pixels)| end.left() < x && x < end.right() && (y - end.center().y).abs() <= px(1.);
      quads.iter().filter(|quad| on(middle(quad))).map(|quad| quad.background).collect::<Vec<_>>()
    };
    let (clear, whole) = (linear_color_stop(Rgba { a: 0., ..rgb(LINE) }, 0.), linear_color_stop(rgb(LINE), 1.));
    let fades = [90., 270.].map(|angle| vec![linear_gradient(angle, clear, whole)]);
    assert_eq!([left, right].map(painted), fades, "each end fades out from the line to nothing");
  }
}

#[gpui::test]
fn only_what_really_runs_or_waits_for_the_user_stands_under_now(cx: &mut TestAppContext) {
  let shown = |heading: &str, saga| Read {
    view: fixtures::polled(fixtures::AT_3, &format!("Saga: {heading}\nprompt: Ship it\ncheck: file a.txt\nnext: work\n")),
    ..read(saga, &[(ago(3), PASSED)])
  };
  let done = Read {
    view: fixtures::polled("Saga\n  passed  1. Write it\nSaga complete\n", "Saga complete\n"),
    ..read("done", &[(ago(3), "Saga complete")])
  };
  let reads = vec![
    running("when", "When", "when", &[(ago(3), PASSED)]),
    shown("paused at step 3 of 3", "paused"),
    stopped("unread", &[(ago(3), PASSED)]),
    stopped("quiet", &[(ago(3), PASSED)]),
    done,
  ];
  let (window, cx) = window_of(reads, cx);
  work(&window, "quiet", (190, 0), cx);
  redraw(&window, cx);

  assert!(no_now(cx));

  work(&window, "quiet", (0, 15), cx);
  redraw(&window, cx);
  drawn(cx, "now: 1 at work");
}

#[gpui::test]
fn a_line_begins_with_the_newest_event_of_its_saga_even_one_the_log_has_no_line_for(cx: &mut TestAppContext) {
  let checked = (ago(5), "Run ended on step 3: check check passed 51416 3319 0 0 0 0 203180 2050781");
  let (window, cx) = window_of(vec![running("pdf", "PDF", "review", &[(ago(30), PASSED), checked])], cx);
  drawn(cx, "now 0: PDF | Ship PDF | Reviewing step 3, 5m");
  drawn(cx, &format!("now-time-0 {}", Moment::at(checked.0).to_second()));

  poll(&window, vec![running("pdf", "PDF", "review", &[(ago(30), PASSED), checked, (now(), "Findings answered on step 3")])], cx);
  drawn(cx, "now 0: PDF | Ship PDF | Reviewing step 3, just now");
}

#[gpui::test]
fn a_saga_with_no_event_yet_begins_with_its_chapter_and_else_shows_no_time(cx: &mut TestAppContext) {
  let began = ago(7);
  let view = |chapter: &str| Read {
    view: fixtures::polled(
      &format!("New\nchapter 1: First\n{chapter}  active  1. Write it\n"),
      "New: running step 1 of 1\nrunning: check\nprompt: Write it\ncheck: file a.txt\nnext: work\n",
    ),
    ..read("new", &[])
  };
  let (window, cx) = window_of(vec![view(&format!("    began {began}\n"))], cx);
  drawn(cx, "now 0: New | Write it | Checking step 1, 7m");
  assert!(!draws(cx, "nothing has happened yet"));

  poll(&window, vec![view("")], cx);
  drawn(cx, "now 0: New | Write it | Checking step 1");
  drawn(cx, "now-time-0 ");
}

#[gpui::test]
fn a_step_that_ends_leaves_now_and_gets_its_line_in_the_log(cx: &mut TestAppContext) {
  let before = [(ago(9), PASSED)];
  let (window, cx) = window_of(vec![running("pdf", "PDF", "check", &before)], cx);
  assert!(draws(cx, "now-text-0") && draws(cx, "log 1: Step PDF | Review it"));

  let ended = Read {
    view: fixtures::polled("PDF\n  passed  3. Ship PDF\nSaga complete\n", "Saga complete\n"),
    ..read("pdf", &[before[0], (now(), "Step 3 passed: Ship PDF")])
  };
  poll(&window, vec![ended], cx);
  assert!(no_now(cx));
  assert!(draws(cx, "log 1: Step PDF | Ship PDF"));
}

#[gpui::test]
fn a_click_on_a_line_under_now_goes_to_its_step(cx: &mut TestAppContext) {
  let steps = |active: usize| -> String {
    let label = |step| {
      if step < active {
        "passed"
      } else if step == active {
        "active"
      } else {
        "locked"
      }
    };
    (1..=80).map(|step| format!("  {}  {step}. Step {step} of it\n", label(step))).collect()
  };
  let far = Read {
    view: fixtures::polled(&format!("Far\n{}", steps(60)), "Far: running step 60 of 80\nrunning: check\nprompt: Go\ncheck: file a.txt\nnext: work\n"),
    ..read("far", &[(ago(1), "Step 59 passed: Step 59 of it")])
  };
  let (window, cx) = window_of(vec![read("csv", &[]), far], cx);

  click(cx, "now 0: Far | Step 60 of it | Checking step 60, 1m");

  assert_eq!(shown_saga(&window, cx), "far");
  assert!(in_view(60, cx) && !in_view(3, cx));
}

#[gpui::test]
fn each_line_under_now_has_the_icon_of_its_tab_and_only_saga_s_own_work_spins(cx: &mut TestAppContext) {
  let reads = vec![
    asking("csv", &[(ago(5), "Step 2 waits for the user: sign-off: Show it")]),
    running("pdf", "PDF", "review", &[(ago(4), PASSED)]),
    running("art", "Art", "check", &[(ago(3), PASSED)]),
    stopped("agent", &[(ago(2), PASSED)]),
  ];
  let (window, cx) = window_of(reads, cx);
  let spinning = |cx: &mut VisualTestContext| window.read_with(cx, |window, cx| moving::kept(&window.parts.as_ref().unwrap().body.read(cx).marks));
  work(&window, "agent", (1, 13), cx);
  redraw(&window, cx);

  for (index, state, color) in [(0, TabState::Waits, AMBER), (1, TabState::Running, TEXT), (2, TabState::Running, TEXT), (3, TabState::Working, TEXT)] {
    drawn(cx, &format!("now-state-{index} {state:?}"));
    drawn(cx, &format!("now-color-{index} {color:06x}"));
  }
  assert_eq!(spinning(cx), 2);

  let mut agent = stopped("agent", &[(ago(2), PASSED)]);
  agent.sign_offs.worked = Some(crate::glance::Worked { at: ago(1), until: now() + 13 * 60_000 });
  poll(&window, vec![asking("csv", &[(ago(5), "Step 2 waits for the user: sign-off: Show it")]), agent], cx);
  redraw(&window, cx);
  drawn(cx, "now-state-1 Working");
  assert_eq!(spinning(cx), 0);
}

#[gpui::test]
fn a_saga_that_asks_while_it_goes_on_has_one_line_for_its_question(cx: &mut TestAppContext) {
  let events = [(ago(8), "Step 2 waits for the user: sign-off: Show it. Is it right?"), (ago(3), "Step 1 passed: Write it")];
  let steps = "Saga\n  passed  1. Write it\n  waiting 2. Show it. Is it right?\n    asks     sign-off 91b7\n  active  3. Ship it\n";
  let both = Read {
    view: fixtures::polled(steps, &fixtures::ON_3.replace("prompt: ", "running: check\nprompt: ")),
    ..asking("both", &events)
  };
  let (window, cx) = window_of(vec![read("csv", &[]), both], cx);

  drawn(cx, "now: 1 waits for you");
  assert!(!draws(cx, "now-text-1"));
  click(cx, "now 0: Saga | Show it | Waits for you, 8m");
  assert_eq!(shown_saga(&window, cx), "both");
  assert!(draws(cx, "dialog-close"));
}

#[gpui::test]
fn a_question_is_the_open_one_whatever_the_events_say(cx: &mut TestAppContext) {
  let steps = "Saga\n  passed  1. Write it\n  waiting 2. Show it. Is it right?\n    asks     sign-off 91b7\n  active  3. Ship it\n  locked  4. Look back\n";
  let another = [(ago(8), "Step 4 waits for the user: sign-off: Look back")];
  for events in [&[][..], &another[..]] {
    let both = Read {
      view: fixtures::polled(steps, &fixtures::ON_3.replace("prompt: ", "running: check\nprompt: ")),
      ..asking("both", events)
    };
    let (window, cx) = window_of(vec![read("csv", &[]), both], cx);

    drawn(cx, "now-time-0 ");
    click(cx, "now 0: Saga | Show it | Waits for you");
    assert_eq!(shown_saga(&window, cx), "both");
    let went_to = window.read_with(cx, |window, _| window.dialog_view(&DialogTarget::Saga).map(|(title, _, _)| title));
    assert!(went_to.is_some());
  }
}

#[gpui::test]
fn the_log_s_line_for_a_question_under_now_is_gray_until_the_question_is_gone(cx: &mut TestAppContext) {
  let at = ago(12);
  let old = (at, "Step 1 waits for the user: sign-off: Look first");
  let events = [old, (at, "Step 1 passed: Look first"), (at, "Step 2 waits for the user: sign-off: Show it")];
  let (window, cx) = window_of(vec![asking("csv", &events)], cx);
  assert!(draws(cx, "log 1: Waiting Saga | Waits for you: Show it"));
  let colored = |cx: &mut VisualTestContext, line: usize, color: u32| draws(cx, &format!("log-color-{line} {color:06x}"));
  assert!(colored(cx, 1, MUTED) && colored(cx, 3, AMBER));

  poll(&window, vec![read("csv", &events)], cx);
  assert!(draws(cx, "log 1: Waiting Saga | Waits for you: Show it") && colored(cx, 1, AMBER));
}

#[gpui::test]
fn a_line_of_the_log_no_longer_ends_in_what_its_saga_does(cx: &mut TestAppContext) {
  let (_, cx) = window_of(vec![running("pdf", "PDF", "check", &[(ago(2), PASSED)])], cx);
  let (line, text) = (drawn(cx, "log 1: Step PDF | Review it"), drawn(cx, "log-text-1"));
  assert_eq!(text.right(), line.right() - px(12.));
}

#[gpui::test]
fn a_log_scrolled_down_stays_in_place_while_lines_come_and_go_under_now(cx: &mut TestAppContext) {
  let events: Vec<(u64, &str)> = vec![(MORNING, "Step 1 passed: Write it"); 80];
  let works = |saga, name| running(saga, name, "check", &[]);
  let (window, cx) = window_of(vec![read("csv", &events), works("pdf", "PDF")], cx);
  assert!(draws(cx, "now-text-0"));
  cx.simulate_event(ScrollEvent {
    position: point(px(500.), px(500.)),
    delta: ScrollDelta::Pixels(point(px(0.), px(-900.))),
    ..ScrollEvent::default()
  });
  settle(cx);
  let before = drawn(cx, "log-text-40").top();
  assert!(!draws(cx, "now-text-0"));

  for reads in [
    vec![read("csv", &events), works("pdf", "PDF"), works("art", "Art"), works("map", "Map")],
    vec![read("csv", &events), works("map", "Map")],
    vec![read("csv", &events)],
    vec![read("csv", &events), works("pdf", "PDF")],
  ] {
    poll(&window, reads, cx);
    settle(cx);
    assert_eq!(drawn(cx, "log-text-40").top(), before);
  }
}

#[gpui::test]
fn someone_who_reads_within_now_keeps_the_line_they_read_when_another_comes_in_above(cx: &mut TestAppContext) {
  let events: Vec<(u64, &str)> = vec![(MORNING, "Step 1 passed: Write it"); 80];
  let works = |saga, name, minutes| running(saga, name, "check", &[(ago(minutes), PASSED)]);
  let reads = || vec![read("csv", &events), works("pdf", "PDF", 30), works("art", "Art", 20), works("map", "Map", 10)];
  for (scrolled, was, is) in [(20., "now-label", "now-label"), (110., "now-text-2", "now-text-3")] {
    let (window, cx) = window_of(reads(), cx);
    cx.simulate_event(ScrollEvent {
      position: point(px(500.), px(500.)),
      delta: ScrollDelta::Pixels(point(px(0.), px(-scrolled))),
      ..ScrollEvent::default()
    });
    settle(cx);
    let before = drawn(cx, was).top();

    let mut more = reads();
    more.push(works("old", "Old", 40));
    poll(&window, more, cx);
    settle(cx);
    assert!(draws(cx, "now: 4 at work") || scrolled > 44.);
    assert_eq!(drawn(cx, is).top(), before, "{scrolled}");
  }
}

#[gpui::test]
fn a_log_at_its_top_shows_now_as_soon_as_something_runs(cx: &mut TestAppContext) {
  let events: Vec<(u64, &str)> = vec![(MORNING, "Step 1 passed: Write it"); 80];
  let (window, cx) = window_of(vec![read("csv", &events)], cx);
  poll(&window, vec![read("csv", &events), running("pdf", "PDF", "check", &[])], cx);
  settle(cx);
  let head = drawn(cx, "now: 1 at work");
  assert!(head.top() > px(48.) && head.bottom() < drawn(cx, "log-text-1").top());
}

#[gpui::test]
fn a_line_under_now_has_the_log_s_columns_and_takes_two_lines_in_a_small_window(cx: &mut TestAppContext) {
  for width in [420., 719., 720., 1600.] {
    let (window, cx) = opened(width, SETTLED, cx);
    let at = ago(2);
    poll(&window, vec![running("pdf", "PDF", "check", &[(at, PASSED)])], cx);
    let clock = Moment::at(at).to_second();
    let line = drawn(cx, "now 0: PDF | Ship PDF | Checking step 3, 2m");
    let [time, icon, name, text, doing] = [&format!("now-time-0 {clock}"), "now-icon-0", "now-name-0", "now-text-0", "now-doing-0"].map(|part| drawn(cx, part));
    let below = [&format!("log-time-1 {clock}"), "log-icon-1", "log-name-1", "log-text-1"].map(|part| drawn(cx, part));

    assert_eq!((line.left(), line.right()), (px(0.), px(width)), "{width}");
    assert_eq!([time, icon, name, text].map(|part| part.left()), below.map(|part| part.left()), "{width}");
    assert_eq!((time.left(), doing.right()), (px(12.), px(width - 12.)), "{width}");
    assert_eq!(doing.center().y, name.center().y, "{width}");
    assert_eq!(text.top() > name.bottom(), width < 720., "{width}");
    if width < 720. {
      assert_eq!((text.left(), text.right()), (px(12.), px(width - 12.)), "{width}");
    } else {
      assert!(text.right() <= doing.left(), "{width}");
    }
  }
}

#[gpui::test]
fn a_loop_stands_under_now_while_its_round_runs_and_not_while_it_waits(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  let project = std::path::Path::new("/p");
  loop_window_integration_test::land(&window, project, vec![loop_window_integration_test::waiting("decisions", "Decisions", ago(60))], cx);
  assert!(no_now(cx));

  loop_window_integration_test::land(&window, project, vec![loop_window_integration_test::running("decisions", "Decisions", ago(60), ago(4))], cx);
  settle(cx);
  drawn(cx, "now 0: Decisions | Collect it | Checking step 4, 4m");
  drawn(cx, "now: 1 at work");
}

#[gpui::test]
fn a_failed_loop_is_not_at_work_though_its_agent_was_a_moment_ago(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  loop_window_integration_test::land(&window, std::path::Path::new("/p"), vec![loop_window_integration_test::failed("decisions", "Decisions", ago(60), ago(4))], cx);

  work(&window, "decisions", (1, 13), cx);
  redraw(&window, cx);

  assert!(no_now(cx));
}

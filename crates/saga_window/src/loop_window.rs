use crate::log_window::{MORNING, SETTLED, click, drawn, draws, find, now, opened, settle, shown_saga};
use crate::notices::{HeardPoll, Polled, RunKey, events_read};
use crate::parse::View;
use crate::sign_off::SignOffs;
use crate::tabs::{Lifecycle, Listed, SagaTab};
use crate::{SagaWindow, fixtures, parse};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px};
use lib::local_time::Moment;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MINUTE: u64 = 60_000;

pub(crate) struct Read {
  pub(crate) saga: &'static str,
  pub(crate) view: View,
  pub(crate) sign_offs: SignOffs,
  pub(crate) events: Vec<(u64, String)>,
}

pub(crate) fn plain(saga: &'static str, steps: &str, current: &str) -> Read {
  Read {
    sign_offs: SignOffs::default(),
    ..looped(saga, view(steps, current), &[])
  }
}

fn view(steps: &str, current: &str) -> View {
  parse::view(fixtures::exited(1, steps), fixtures::exited(1, current), fixtures::unmarked())
}

fn looped(saga: &'static str, view: View, events: &[(u64, &str)]) -> Read {
  Read {
    saga,
    view,
    sign_offs: SignOffs { looped: true, ..SignOffs::default() },
    events: events.iter().map(|(at, event)| (*at, String::from(*event))).collect(),
  }
}

pub(crate) fn tabbed(saga: &'static str) -> Read {
  titled(saga, "Saga")
}

pub(crate) fn titled(saga: &'static str, title: &str) -> Read {
  let [steps, current] = [fixtures::AT_3, fixtures::ON_3].map(|text| text.replacen("Saga", title, 1));
  Read {
    sign_offs: SignOffs::default(),
    ..looped(saga, view(&steps, &current), &[])
  }
}

fn round_one(at: u64) -> String {
  format!("chapter 1 / round muted: Round 1\n    began {}\n  passed  1. Collect it\n  passed  2. Commit it\n", at - 18 * MINUTE)
}

fn events_of_one(at: u64) -> Vec<(u64, &'static str)> {
  vec![(at - MINUTE, "Step 1 passed: Collect it"), (at, "Step 2 passed: Commit it"), (at, "Chapter 1 passed: Round 1")]
}

const LATER: &str = "chapter 3 / round muted: Round 2\n  locked  4. Collect it\n  locked  5. Commit it\n";

pub(crate) fn waiting(saga: &'static str, name: &str, at: u64) -> Read {
  let steps = format!("{name}\n{}chapter 2 / wait muted: Wait for round 2\n    began {}\n  active  3. Waited\n{LATER}", round_one(at), at + 7 * MINUTE);
  let current = format!("{name}: running step 3 of 5\nrunning: when\nprompt: Nothing to do\ncheck: command `true` must pass\nnext: stop\n");
  looped(saga, view(&steps, &current), &events_of_one(at))
}

fn second_round(name: &str, at: u64, began: u64) -> String {
  format!(
    "{name}\n{}chapter 2 / wait muted: Wait for round 2\n    began {}\n  skipped 3. Waited\n    reason   nothing from: wait\nchapter 3 / round muted: Round 2\n    began {began}\n",
    round_one(at),
    at + 7 * MINUTE
  )
}

pub(crate) fn running(saga: &'static str, name: &str, at: u64, began: u64) -> Read {
  let steps = format!("{}  active  4. Collect it\n  locked  5. Commit it\n", second_round(name, at, began));
  let current = format!("{name}: running step 4 of 5\nrunning: check\nprompt: Collect\ncheck: command `true` must pass\nnext: stop\n");
  looped(saga, view(&steps, &current), &events_of_one(at))
}

const FAILURE: &str = "Check failed on step 5: the list is empty (exit status: 1, expected 0)";

fn failed(saga: &'static str, name: &str, at: u64, failed_at: u64) -> Read {
  let steps = format!(
    "{}  passed  4. Collect it\n  active  5. Commit it\n    stop     check failed: exit status: 1, expected 0\n",
    second_round(name, at, failed_at - 30 * MINUTE)
  );
  let current = format!("{name}: stopped at step 5 of 5, for the agent\nstop: check failed: exit status: 1, expected 0\nprompt: Commit\ncheck: command `true` must pass\nnext: fix what failed\n");
  let mut events = events_of_one(at);
  events.extend([(failed_at - 20 * MINUTE, "Step 4 passed: Collect it"), (failed_at, FAILURE)]);
  looped(saga, view(&steps, &current), &events)
}

fn standing(saga: &'static str, name: &str, head: &str, said: &str) -> Read {
  let steps = format!("{name}\nchapter 1: Round 1\n    began {MORNING}\n  active  1. Collect it\n  locked  2. Commit it\n");
  looped(saga, view(&steps, &format!("{name}: {head}\n{said}prompt: Collect\ncheck: file a\nnext: stop\n")), &[])
}

fn asking(saga: &'static str) -> Read {
  Read {
    sign_offs: SignOffs {
      sign_off: Some(fixtures::review_sign_off()),
      looped: true,
      ..SignOffs::default()
    },
    ..looped(saga, fixtures::asking("sign-off: Show it"), &[])
  }
}

fn polled_as(project: &Path, reads: Vec<Read>, run: u64, read_events: bool) -> (Polled, HeardPoll) {
  let mut heard = Vec::new();
  let mut sagas = Vec::new();
  for read in reads {
    let lines: String = read.events.iter().enumerate().map(|(index, (at, event))| format!("{} {} {}\n", index + 1, at, event)).collect();
    let tab = SagaTab {
      project: project.to_path_buf(),
      saga: String::from(read.saga),
    };
    heard.push((RunKey { tab, run }, events_read(fixtures::exited(0, &lines)).filter(|_| read_events)));
    let listed = Listed {
      name: String::from(read.saga),
      lifecycle: Lifecycle::Running,
      run,
    };
    sagas.push((listed, read.view, read.sign_offs));
  }
  ((project.to_path_buf(), Ok(sagas)), (project.to_path_buf(), Some(heard)))
}

fn land_all(window: &Entity<SagaWindow>, polled: Vec<(Polled, HeardPoll)>, cx: &mut VisualTestContext) {
  let open = polled.iter().map(|((project, _), _)| project.clone()).collect();
  window.update(cx, |window, cx| window.polled(polled.into_iter().unzip(), open, 0, cx));
  settle(cx);
}

pub(crate) fn land(window: &Entity<SagaWindow>, project: &Path, reads: Vec<Read>, cx: &mut VisualTestContext) {
  land_all(window, vec![polled_as(project, reads, 1, true)], cx);
}

fn window_of(width: f32, reads: Vec<Read>, cx: &mut TestAppContext) -> (Entity<SagaWindow>, &mut VisualTestContext) {
  let (window, cx) = opened(width, SETTLED, cx);
  land(&window, Path::new("/p"), reads, cx);
  (window, cx)
}

fn clock(at: u64) -> String {
  let moment = Moment::at(at);
  if moment.day == Moment::now().day {
    moment.to_minute()
  } else {
    format!("{}, {}", moment.day.short(), moment.to_minute())
  }
}

fn above_and_below(part: Bounds<Pixels>, whole: Bounds<Pixels>) -> (Pixels, Pixels) {
  (part.top() - whole.top(), whole.bottom() - part.bottom())
}

#[gpui::test]
fn a_loop_stands_under_the_tabs_and_not_among_them(cx: &mut TestAppContext) {
  let (window, cx) = window_of(1600., vec![waiting("rounds", "Rounds", MORNING), tabbed("csv"), waiting("decisions", "Decisions", MORNING)], cx);

  assert_eq!(window.read_with(cx, |window, _| window.tabs.tabs.clone()), [fixtures::tab("/p", "csv")]);
  let words = format!("Waits since {}", clock(MORNING));
  let first = drawn(cx, &format!("loop-0 Decisions: {words}"));
  let second = drawn(cx, &format!("loop-1 Rounds: {words}"));
  let label = drawn(cx, "loops-label");
  assert!(label.right() <= first.left() && first.right() < second.left(), "{label:?} {first:?} {second:?}");
  assert_eq!(drawn(cx, "loops-bar").top(), px(crate::style::TOP_BAR_HEIGHT));
  click(cx, "tab-0");
  assert!(draws(cx, "loops-bar") && draws(cx, "title"));
  assert_eq!(drawn(cx, "issues-sidebar").top(), drawn(cx, "loops-bar").bottom());
}

#[gpui::test]
fn a_window_with_no_loop_has_no_second_bar(cx: &mut TestAppContext) {
  let (window, cx) = window_of(1000., vec![tabbed("csv"), waiting("decisions", "Decisions", MORNING)], cx);
  assert!(draws(cx, "loops-bar"));

  land(&window, Path::new("/p"), vec![tabbed("csv")], cx);

  assert!(!draws(cx, "loops-bar"));
}

#[gpui::test]
fn everything_in_the_loops_bar_is_centered_top_and_bottom(cx: &mut TestAppContext) {
  for width in [1000., 420.] {
    let (_, cx) = window_of(width, vec![tabbed("csv"), failed("decisions", "Decisions", MORNING, MORNING), waiting("rounds", "Rounds", MORNING)], cx);

    let bar = drawn(cx, "loops-bar");
    let line = px(1.);
    let room = Bounds::from_corners(bar.origin, gpui::point(bar.right(), bar.bottom() - line));
    assert_eq!(bar.size.height, px(37.));
    let parts: &[&str] = if width == 1000. { &["icon", "name", "words"] } else { &["icon", "name"] };
    if width == 1000. {
      let (above, below) = above_and_below(drawn(cx, "loops-label"), room);
      assert_eq!(above, below);
    }
    for opened in 0..2 {
      click(cx, &format!("loop-field-{opened}"));
      assert!(draws(cx, &format!("loop-title {}", ["Decisions", "Rounds"][opened])));
      for index in 0..2 {
        let field = drawn(cx, &format!("loop-field-{index}"));
        assert_eq!((above_and_below(field, room), field.size.height), ((px(5.), px(5.)), px(26.)));
        for part in parts {
          let (above, below) = above_and_below(drawn(cx, &format!("loop-{part}-{index}")), field);
          assert_eq!(above, below, "{part} of {index} at {width} with {opened} open");
        }
      }
    }
  }
}

#[gpui::test]
fn a_loop_says_where_it_stands(cx: &mut TestAppContext) {
  let at = now();
  let today = Moment::at(at).written();
  let (day, _) = today.split_once(' ').unwrap();
  let refused = looped("refused", View::Refused(String::from("line 4")), &[]);
  let fresh = standing("fresh", "Fresh", "running step 1 of 2", "running: when\n");
  let reads = vec![
    asking("asks"),
    looped("done", view("Done\nchapter 1: Round 1\n  passed  1. Collect it\ncomplete\n", "Done: complete\n"), &[]),
    failed("failed", "Failed", MORNING, at),
    fresh,
    standing("idle", "Idle", "running step 1 of 2", ""),
    standing("paused", "Paused", "paused at step 1 of 2", ""),
    refused,
    running("runs", "Runs", MORNING, at - 4 * MINUTE),
    running("starts", "Starts", MORNING, at),
    standing("timed", "Timed", "waiting at step 1 of 2", "stop: waits until 2020-12-08 09:05\n"),
    standing("today", "Today", "waiting at step 1 of 2", &format!("stop: waits until {day} 03:07\n")),
    standing("tonight", "Tonight", "waiting at step 1 of 2", &format!("stop: waits until {day} 21:52\n")),
  ];
  let (_, cx) = window_of(3000., reads, cx);

  let first_wait = format!("Waits since {}", clock(MORNING));
  let failed_at = format!("Failed at {}", clock(at));
  let said = [
    ("Done", "Complete"),
    ("Failed", failed_at.as_str()),
    ("Fresh", first_wait.as_str()),
    ("Idle", "Not running"),
    ("Paused", "Paused"),
    ("refused", "Can't be read"),
    ("Runs", "Running for 4m"),
    ("Saga", "Waits for you"),
    ("Starts", "Running"),
    ("Timed", "Next at Dec 8, 09:05"),
    ("Today", "Next at 03:07"),
    ("Tonight", "Next at 21:52"),
  ];
  for (index, (name, words)) in said.iter().enumerate() {
    drawn(cx, &format!("loop-{index} {name}: {words}"));
  }
}

#[gpui::test]
fn a_press_on_a_loop_shows_its_runs_and_not_its_steps(cx: &mut TestAppContext) {
  let at = now();
  let (window, cx) = window_of(1000., vec![tabbed("csv"), failed("decisions", "Decisions", at - 60 * MINUTE, at)], cx);

  click(cx, "loop-field-0");

  drawn(cx, &format!("loop-standing FAILED AT {}", clock(at)));
  drawn(cx, "loop-title Decisions");
  drawn(cx, &format!("loop-last-good {}", clock(at - 60 * MINUTE)));
  let newest = drawn(cx, &format!("loop-run-0 Failed {}: the list is empty (exit status: 1, expected 0), 30m", clock(at)));
  let before = drawn(cx, &format!("loop-run-1 Passed {}: Round 1, 18m", clock(at - 60 * MINUTE)));
  assert_eq!(newest.bottom(), before.top());
  assert_eq!([newest, before].map(|row| row.size.height), [px(36.); 2]);
  assert!(!draws(cx, "loop-run-text-2") && !draws(cx, "step-text-1") && !draws(cx, "title"));
  let words = format!("status-glance Failed at {}", clock(at));
  assert!(draws(cx, &words));
  assert!(window.read_with(cx, |window, _| window.signing.is_none()));
}

#[gpui::test]
fn a_loop_whose_review_rejects_says_what_it_found(cx: &mut TestAppContext) {
  let at = now();
  let mut rejected = failed("decisions", "Decisions", MORNING, at - 9 * MINUTE);
  rejected.events.push((at, String::from("Review rejected on step 5: 1. src/export.rs:12: The comma is lost. So is the quote.")));
  let (_, cx) = window_of(1000., vec![rejected], cx);
  drawn(cx, &format!("loop-0 Decisions: Failed at {}", clock(at)));

  click(cx, "loop-field-0");

  drawn(cx, &format!("loop-run-0 Failed {}: Review found something: src/export.rs:12: The comma is lost, 39m", clock(at)));
}

#[gpui::test]
fn a_run_under_way_shows_how_long_it_has_gone_and_an_earlier_day_its_date(cx: &mut TestAppContext) {
  let at = now();
  let (_, cx) = window_of(1000., vec![running("decisions", "Decisions", MORNING, at - 4 * MINUTE)], cx);

  click(cx, "loop-field-0");

  drawn(cx, &format!("loop-run-0 Running {}: Round 2, 4m", clock(at - 4 * MINUTE)));
  drawn(cx, &format!("loop-run-1 Passed {}: Round 1, 18m", clock(MORNING)));
}

#[gpui::test]
fn a_loop_that_never_ran_says_so(cx: &mut TestAppContext) {
  let (_, cx) = window_of(1000., vec![standing("decisions", "Decisions", "running step 1 of 2", "running: when\n")], cx);

  click(cx, "loop-field-0");

  assert!(draws(cx, "loop-last-good none yet") && draws(cx, "loop-runs-none"));
}

#[gpui::test]
fn a_small_window_keeps_a_loop_s_icon_and_name(cx: &mut TestAppContext) {
  let (_, cx) = window_of(420., vec![waiting("decisions", "Decisions", MORNING), failed("rounds", "Rounds", MORNING, MORNING)], cx);

  assert!(draws(cx, "loop-icon-0") && draws(cx, "loop-name-0"));
  assert!(!draws(cx, "loops-label") && !draws(cx, "loop-words-0") && !draws(cx, "loop-words-1"));
  click(cx, "loop-field-1");
  let row = drawn(cx, "loop-run-text-0");
  assert!(row.right() <= px(420.), "{row:?}");
}

#[gpui::test]
fn more_loops_than_fit_scroll_sideways(cx: &mut TestAppContext) {
  let names = ["Decisions", "Mistakes", "Process", "Marketing", "Standards", "Translations", "Measurements"];
  let reads = names.iter().map(|name| waiting(name, name, MORNING)).collect();
  let (window, cx) = window_of(420., reads, cx);
  assert!(drawn(cx, "loop-field-6").left() > px(420.));

  cx.update(|_, cx| cx.set_reduce_motion(true));
  window.update(cx, |window, cx| window.show_tab(&fixtures::tab("/p", "Translations"), cx));
  settle(cx);

  let shown = drawn(cx, "loop-field-6");
  assert!(shown.left() >= px(0.) && shown.right() <= px(420.), "{shown:?}");
}

#[gpui::test]
fn the_tab_keys_pass_a_loop_by_and_the_log_goes_back_to_it(cx: &mut TestAppContext) {
  let (window, cx) = window_of(1000., vec![tabbed("csv"), tabbed("pdf"), waiting("decisions", "Decisions", MORNING)], cx);
  click(cx, "tab-1");
  click(cx, "loop-field-0");
  let tabs = window.read_with(cx, |window, _| window.tabs.clone());

  cx.simulate_keystrokes("ctrl-w ctrl-shift-l ctrl-g up down");
  settle(cx);
  assert!(draws(cx, "loop-title Decisions"));
  assert_eq!(window.read_with(cx, |window, _| window.tabs.clone()), tabs);

  click(cx, "log-button");
  assert!(!draws(cx, "loop-title Decisions"));
  click(cx, "log-button");
  assert!(draws(cx, "loop-title Decisions"));

  cx.simulate_keystrokes("ctrl-h");
  settle(cx);
  assert!(draws(cx, "title") && !draws(cx, "loop-title Decisions"));
  assert_eq!(shown_saga(&window, cx), "csv");
}

#[gpui::test]
fn a_loop_s_line_in_the_log_and_its_row_in_the_switcher_show_its_page(cx: &mut TestAppContext) {
  let (_, cx) = window_of(1000., vec![waiting("decisions", "Decisions", MORNING)], cx);
  click(cx, "log 1: Chapter Decisions | Round 1");
  assert!(draws(cx, "loop-title Decisions"));

  click(cx, "log-button");
  cx.simulate_keystrokes("ctrl-p enter");
  settle(cx);
  assert!(draws(cx, "loop-title Decisions"));
}

#[gpui::test]
fn a_loop_that_asks_opens_its_dialog_and_keeps_its_buttons_on_its_page(cx: &mut TestAppContext) {
  let (_, cx) = window_of(1000., vec![tabbed("csv"), asking("decisions")], cx);

  cx.simulate_keystrokes("ctrl-enter");
  settle(cx);
  assert!(draws(cx, "dialog-close") && draws(cx, "loop-title Saga"));

  click(cx, "dialog-close");
  assert!(!draws(cx, "dialog-close") && draws(cx, "accept") && draws(cx, "reject"));
  assert!(draws(cx, "loop-standing WAITS FOR YOU"));
}

#[gpui::test]
fn a_window_asked_for_a_loop_opens_on_it(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  window.update(cx, |window, _| window.opening = Some(fixtures::tab("/p", "decisions")));

  land(&window, Path::new("/p"), vec![tabbed("csv"), waiting("decisions", "Decisions", MORNING)], cx);

  assert!(draws(cx, "loop-title Decisions"));
}

#[gpui::test]
fn a_project_added_to_the_window_that_holds_only_a_loop_shows_it(cx: &mut TestAppContext) {
  let (window, cx) = opened(1000., SETTLED, cx);
  window.update(cx, |window, _| window.adding = vec![PathBuf::from("/p")]);

  land(&window, Path::new("/p"), vec![waiting("decisions", "Decisions", MORNING)], cx);

  assert!(draws(cx, "loop-title Decisions"));
}

#[gpui::test]
fn of_projects_added_together_the_last_one_sent_is_shown_be_it_a_loop_or_not(cx: &mut TestAppContext) {
  let [plain, loops] = ["/plain", "/loops"].map(PathBuf::from);
  for (added, shown) in [([&loops, &plain], "loop-title Decisions"), ([&plain, &loops], "title")] {
    let (window, cx) = opened(1000., SETTLED, cx);
    window.update(cx, |window, _| window.adding = added.map(PathBuf::clone).to_vec());

    let polled = vec![polled_as(&plain, vec![tabbed("csv")], 1, true), polled_as(&loops, vec![waiting("decisions", "Decisions", MORNING)], 1, true)];
    land_all(&window, polled, cx);

    drawn(cx, shown);
  }
}

#[gpui::test]
fn a_run_that_ends_on_a_skipped_step_ended_with_that_step(cx: &mut TestAppContext) {
  let ended = MORNING + 20 * MINUTE;
  let mut skipping = waiting("decisions", "Decisions", MORNING);
  let steps = format!(
    "Decisions\nchapter 1 / round muted: Round 1\n    began {MORNING}\n  passed  1. Collect it\n  skipped 2. Commit it\n    reason   nothing from: list\nchapter 2 / wait muted: Wait for round 2\n    began {ended}\n  active  3. Waited\n{LATER}"
  );
  skipping.view = view(&steps, "Decisions: running step 3 of 5\nrunning: when\nprompt: Nothing to do\ncheck: command `true` must pass\nnext: stop\n");
  skipping.events = vec![(MORNING + MINUTE, String::from("Step 1 passed: Collect it")), (ended, String::from("Step 2 skipped: Commit it: nothing from: list"))];
  let (_, cx) = window_of(1000., vec![skipping], cx);
  drawn(cx, &format!("loop-0 Decisions: Waits since {}", clock(ended)));

  click(cx, "loop-field-0");

  drawn(cx, &format!("loop-run-0 Passed {}: Round 1, 20m", clock(ended)));
}

#[gpui::test]
fn a_loop_started_anew_shows_nothing_of_the_run_before_it(cx: &mut TestAppContext) {
  let at = now();
  let (window, cx) = window_of(1000., vec![failed("decisions", "Decisions", MORNING, at)], cx);
  drawn(cx, &format!("loop-0 Decisions: Failed at {}", clock(at)));

  land_all(&window, vec![polled_as(Path::new("/p"), vec![failed("decisions", "Decisions", MORNING, at)], 2, false)], cx);

  drawn(cx, &format!("loop-0 Decisions: Failed at {}", clock(at - 30 * MINUTE)));
  click(cx, "loop-field-0");
  assert!(draws(cx, "loop-run-text-1"));
  land_all(&window, vec![polled_as(Path::new("/p"), vec![running("decisions", "Decisions", MORNING, at)], 3, false)], cx);
  land_all(&window, vec![polled_as(Path::new("/p"), vec![waiting("decisions", "Decisions", MORNING)], 4, false)], cx);
  assert!(draws(cx, "loop-run-text-0") && !draws(cx, "loop-run-text-1"));
}

#[gpui::test]
fn a_shown_loop_that_ends_gives_way_to_the_tab_shown_last(cx: &mut TestAppContext) {
  let (window, cx) = window_of(1000., vec![tabbed("csv"), waiting("decisions", "Decisions", MORNING)], cx);
  click(cx, "loop-field-0");

  land(&window, Path::new("/p"), vec![tabbed("csv")], cx);

  assert!(draws(cx, "title") && !draws(cx, "loop-title Decisions"));
}

#[gpui::test]
fn a_loop_whose_project_can_t_be_read_keeps_its_place(cx: &mut TestAppContext) {
  let (window, cx) = window_of(1000., vec![waiting("decisions", "Decisions", MORNING)], cx);
  click(cx, "loop-field-0");

  let refused = (vec![(PathBuf::from("/p"), Err(View::Refused(String::from("no saga"))))], Vec::new());
  window.update(cx, |window, cx| window.polled(refused, vec![PathBuf::from("/p")], 0, cx));
  settle(cx);
  assert!(draws(cx, "loop-0 decisions: Can't be read") && draws(cx, "unreadable") && !draws(cx, "close-pill"));

  window.update(cx, |window, cx| window.polled((Vec::new(), Vec::new()), Vec::new(), 0, cx));
  settle(cx);
  assert!(!draws(cx, "loops-bar"));
}

pub(crate) fn wait_for(cx: &mut VisualTestContext, mut met: impl FnMut(&mut VisualTestContext) -> bool) {
  let not_yet = |_: &i32| {
    std::thread::sleep(Duration::from_millis(25));
    settle(cx);
    !met(cx)
  };
  (0..400).take_while(not_yet).count();
}

fn failed_loop<'a>(cx: &'a mut TestAppContext, folder: &str, answer: &str) -> (Entity<SagaWindow>, &'a mut VisualTestContext, PathBuf) {
  let folder = fixtures::socket_folder(folder);
  let program = fixtures::program(&folder, &format!("#!/bin/sh\necho \"$*\" >> said\n{answer}\n"));
  let (window, cx) = opened(1000., SETTLED, cx);
  window.update(cx, |window, _| window.sagas = vec![program]);
  land(&window, &folder, vec![failed("decisions", "Decisions", MORNING, MORNING)], cx);
  click(cx, "loop-field-0");
  (window, cx, folder)
}

pub(crate) fn said(folder: &Path) -> Vec<String> {
  let said = std::fs::read_to_string(folder.join("said")).unwrap_or_default();
  said.lines().filter(|line| line.starts_with("go ") || line.starts_with("stop ")).map(String::from).collect()
}

fn toasts(window: &Entity<SagaWindow>, cx: &VisualTestContext) -> usize {
  window.read_with(cx, |window, _| window.toasts.showing.len())
}

const AGAIN: &str = "go --saga decisions --run 1";

#[gpui::test]
fn run_again_makes_a_failed_loop_go_on_and_stop_works_meanwhile(cx: &mut TestAppContext) {
  let (window, cx, folder) = failed_loop(cx, "loop-again", "[ \"$1\" = go ] || exit 0; echo 'Decisions: stopped at step 5 of 5, for the agent'; exit 2");

  click(cx, "hold Run again");
  wait_for(cx, |_| !said(&folder).is_empty());
  assert!(window.read_with(cx, |window, _| window.retrying.is_empty()));
  window.update(cx, |window, _| {
    let tab = window.shown_loop.clone().unwrap();
    window.retrying.insert(RunKey { tab, run: 1 });
  });
  click(cx, "hold Run again");
  land(&window, &folder, vec![running("decisions", "Decisions", MORNING, MORNING)], cx);
  click(cx, "hold Stop after this check");
  wait_for(cx, |_| said(&folder).len() > 1);

  let said = said(&folder);
  let shown = toasts(&window, cx);
  let _ = std::fs::remove_dir_all(&folder);
  assert_eq!((said.iter().map(String::as_str).collect::<Vec<_>>(), shown), (vec![AGAIN, "stop --hold --saga decisions"], 0));
}

#[gpui::test]
fn run_again_says_why_saga_refused_however_late_and_can_be_pressed_anew(cx: &mut TestAppContext) {
  let (window, cx, folder) = failed_loop(cx, "loop-refused", "[ -f late ] || { touch late; sleep 3.2; }; echo 'cannot read decisions.toml' >&2; exit 2");

  click(cx, "hold Run again");
  wait_for(cx, |cx| toasts(&window, cx) > 0);
  assert_eq!(toasts(&window, cx), 1);
  window.update(cx, |window, cx| {
    window.toasts.showing.clear();
    cx.notify();
  });
  settle(cx);
  click(cx, "hold Run again");
  wait_for(cx, |_| said(&folder).len() > 1);

  let said = said(&folder);
  let _ = std::fs::remove_dir_all(&folder);
  assert_eq!(said, [AGAIN, AGAIN]);
}

#[gpui::test]
fn a_loop_at_work_has_a_saga_s_own_button_and_one_nothing_runs_can_run_again(cx: &mut TestAppContext) {
  let idle = standing("idle", "Idle", "running step 1 of 2", "");
  let (_, cx) = window_of(1000., vec![idle, waiting("decisions", "Decisions", MORNING)], cx);

  click(cx, "loop-field-0");
  assert!(draws(cx, "hold Stop") && !draws(cx, "hold Run again"));

  click(cx, "loop-field-1");
  assert!(draws(cx, "hold Run again") && !draws(cx, "hold Stop"));
}

fn page_down(cx: &mut VisualTestContext) {
  cx.simulate_keystrokes("space");
  for _ in 0..20 {
    cx.executor().advance_clock(Duration::from_millis(50));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
  }
}

#[gpui::test]
fn the_keys_that_scroll_a_list_scroll_a_loop_s_last_50_runs(cx: &mut TestAppContext) {
  let rounds: String = (1..=60).map(|round| format!("chapter {round}: Round {round}\n    began {MORNING}\n  passed  {round}. Do it\n")).collect();
  let steps = format!("Decisions\n{rounds}chapter 61: Wait\n    began {MORNING}\n  active  61. Waited\n");
  let current = "Decisions: running step 61 of 61\nrunning: when\nprompt: Wait\ncheck: file a\nnext: stop\n";
  let (_, cx) = window_of(1000., vec![looped("decisions", view(&steps, current), &[])], cx);
  click(cx, "loop-field-0");
  let top = drawn(cx, "loop-run-text-0").top();
  assert!(!draws(cx, "loop-run-text-49"));

  page_down(cx);
  assert!(find(cx, String::from("loop-run-text-0")).is_none_or(|row| row.top() < top - px(200.)));

  for _ in 0..9 {
    page_down(cx);
  }
  let last = drawn(cx, "loop-run-text-49");
  assert!(last.top() > top && last.bottom() < px(1000.), "{last:?}");
  assert!(!draws(cx, "loop-run-text-50"));
}

#[gpui::test]
fn a_loop_s_words_are_drawn_anew_once_they_change(cx: &mut TestAppContext) {
  let at = now();
  let (window, cx) = window_of(1000., vec![running("decisions", "Decisions", MORNING, at - 4 * MINUTE)], cx);
  drawn(cx, "loop-0 Decisions: Running for 4m");
  let again = running("decisions", "Decisions", MORNING, at - 5 * MINUTE);
  window.update(cx, |window, cx| {
    window.states.values_mut().for_each(|state| state.view = Some(again.view.clone()));
    window.tick_tabs(cx);
  });
  settle(cx);

  drawn(cx, "loop-0 Decisions: Running for 5m");
}

#[gpui::test]
fn a_tab_has_as_much_room_before_its_icon_as_above_it_and_twice_that_after(cx: &mut TestAppContext) {
  let (_, cx) = window_of(1000., vec![tabbed("csv")], cx);

  for (frame, icon, words) in [("tab-0", "tab-icon-0", "tab-words-0"), ("log-button", "log-icon", "log-words")] {
    let (frame, icon, words) = (drawn(cx, frame), drawn(cx, icon), drawn(cx, words));
    let spaces = (icon.top() - frame.top(), frame.bottom() - icon.bottom(), icon.left() - frame.left(), words.left() - icon.right());
    assert_eq!(spaces, (px(6.), px(6.), px(6.), px(12.)));
  }
}

#[gpui::test]
fn the_line_beside_a_chapter_heading_fades_only_at_its_ends(cx: &mut TestAppContext) {
  let with_a_chapter = Read {
    view: view("Saga\nchapter 1: Export\n  passed  1. Write it\n  active  2. Review it\n", fixtures::ON_2),
    ..tabbed("csv")
  };
  let (_, cx) = window_of(1000., vec![with_a_chapter], cx);
  click(cx, "tab-0");

  let line = drawn(cx, "heading-line");
  let [left, right] = ["heading-fade-left", "heading-fade-right"].map(|end| drawn(cx, end));
  let share = |end: Bounds<Pixels>| end.size.width / line.size.width;
  assert!([left, right].iter().all(|end| (share(*end) - 0.08).abs() < 0.01), "{left:?} {right:?} of {line:?}");
  assert_eq!((left.left(), right.right()), (line.left(), line.right()));
  assert_eq!(line.size.height, px(1.));
}

use crate::list_rows::ListRow;
use crate::log_window_integration_test::{MORNING, SETTLED, click, drawn, draws, find, now, opened, settle, shown_saga};
use crate::notices::{HeardPoll, Polled, RunKey, events_read};
use crate::parse::{Label, Mark, View};
use crate::sign_off::{DialogTarget, OPENING_FOCUS, SignOffs};
use crate::socket::Filed;
use crate::tabs::{Lifecycle, Listed, SagaTab};
use crate::{SagaWindow, fixtures, parse};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px};
use lib::local_time::Moment;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MINUTE: u64 = 60_000;

#[derive(Clone)]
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

pub(crate) fn failed(saga: &'static str, name: &str, at: u64, failed_at: u64) -> Read {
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

pub(crate) fn window_of(width: f32, reads: Vec<Read>, cx: &mut TestAppContext) -> (Entity<SagaWindow>, &mut VisualTestContext) {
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

fn row_clock(at: u64) -> String {
  crate::loops::row_time(at, now())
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
  assert_eq!(drawn(cx, "loops-bar").top(), px(crate::grid::BAR));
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
    assert_eq!(bar.size.height, px(36.));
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
        assert_eq!((above_and_below(field, room), field.size.height), ((px(3.5), px(3.5)), px(28.)));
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

fn standing_words(words: &str) -> String {
  format!("loop-standing {}", words.to_uppercase())
}

#[gpui::test]
fn a_press_on_a_loop_shows_its_round_on_top_and_the_runs_before_it_below(cx: &mut TestAppContext) {
  let at = now();
  let (window, cx) = window_of(1000., vec![tabbed("csv"), failed("decisions", "Decisions", at - 60 * MINUTE, at)], cx);

  click(cx, "loop-field-0");

  drawn(cx, &standing_words(&format!("Failed at {} / 1 of 2 passed", clock(at))));
  drawn(cx, "loop-title Decisions");
  drawn(cx, &format!("loop-fact Last good run: {}", clock(at - 60 * MINUTE)));
  drawn(cx, "loop-at-work Failed: the list is empty (exit status: 1, expected 0)");
  let steps = [4, 5].map(|step| drawn(cx, &format!("step-text-{step}")));
  let before = drawn(cx, &format!("loop-run-0 Passed {}: Round 1, 18m", row_clock(at - 60 * MINUTE)));
  assert!(steps[0].bottom() < steps[1].top() && steps[1].bottom() < before.top(), "{steps:?} {before:?}");
  assert_eq!(before.size.height, px(crate::grid::ROW));
  assert!(![1, 2, 3].iter().any(|step| draws(cx, &format!("step-text-{step}"))) && !draws(cx, "loop-run-text-1") && !draws(cx, "title"));
  let words = format!("status-glance Failed at {}", clock(at));
  assert!(draws(cx, &words));
  assert!(window.read_with(cx, |window, _| window.signing.is_none()));
}

#[gpui::test]
fn a_failed_loop_says_why_and_when_once_an_edit_gave_its_step_another_number(cx: &mut TestAppContext) {
  let at = now();
  let steps = format!(
    "Decisions\n{}chapter 2 / round muted: Round 2\n    began {}\n  passed  3. Collect it\n  active  4. Commit it\n    stop     check failed: exit status: 1, expected 0\n",
    round_one(at - 60 * MINUTE),
    at - 30 * MINUTE
  );
  let current = "Decisions: stopped at step 4 of 4, for the agent\nstop: check failed: exit status: 1, expected 0\nprompt: Commit\ncheck: command `true` must pass\nnext: fix what failed\n";
  let reviewed = "Review rejected on step 5: 1. src/export.rs:12: The comma is lost. So is the quote.";
  for (failure, why) in [(FAILURE, "the list is empty (exit status: 1, expected 0)"), (reviewed, "Review found something: src/export.rs:12: The comma is lost")] {
    let mut events = events_of_one(at - 60 * MINUTE);
    events.extend([
      (at - 25 * MINUTE, "Check failed on step 4: no network"),
      (at - 20 * MINUTE, "Step 4 passed: Collect it"),
      (at - 5 * MINUTE, failure),
      (at, "Took the edited saga"),
    ]);
    let (_, cx) = window_of(1000., vec![tabbed("csv"), looped("decisions", view(&steps, current), &events)], cx);

    click(cx, "loop-field-0");

    drawn(cx, &format!("loop-at-work Failed: {why}"));
    drawn(cx, &standing_words(&format!("Failed at {} / 1 of 2 passed", clock(at - 5 * MINUTE))));
  }
}

#[gpui::test]
fn a_round_opened_again_by_a_new_step_says_why_that_step_failed_after_an_edit_renumbered_it(cx: &mut TestAppContext) {
  let at = now();
  let steps = format!(
    "Decisions\n{}chapter 2 / round muted: Round 2\n    began {}\n  passed  3. Collect it\n  passed  4. Commit it\n  active  5. Send it\n    stop     check failed: exit status: 1, expected 0\n",
    round_one(at - 60 * MINUTE),
    at - 30 * MINUTE
  );
  let current = "Decisions: stopped at step 5 of 5, for the agent\nstop: check failed: exit status: 1, expected 0\nprompt: Send\ncheck: command `true` must pass\nnext: fix what failed\n";
  let mut events = events_of_one(at - 60 * MINUTE);
  events.extend([
    (at - 25 * MINUTE, "Step 4 passed: Collect it"),
    (at - 20 * MINUTE, "Step 5 passed: Commit it"),
    (at - 20 * MINUTE, "Chapter 2 passed: Round 2"),
    (at - 15 * MINUTE, "Took the edited saga"),
    (at - 5 * MINUTE, "Check failed on step 6: the list is empty (exit status: 1, expected 0)"),
    (at, "Took the edited saga"),
  ]);
  let (_, cx) = window_of(1000., vec![tabbed("csv"), looped("decisions", view(&steps, current), &events)], cx);

  click(cx, "loop-field-0");

  drawn(cx, "loop-at-work Failed: the list is empty (exit status: 1, expected 0)");
  drawn(cx, &standing_words(&format!("Failed at {} / 2 of 3 passed", clock(at - 5 * MINUTE))));
}

#[gpui::test]
fn where_a_loop_stands_takes_one_line_over_its_name_and_its_button(cx: &mut TestAppContext) {
  let read = running("decisions", "Decisions", MORNING, now() - 43 * MINUTE);
  let standing = standing_words("Running for 43m / 0 of 2 passed");
  let of = |width: f32, cx: &mut TestAppContext| {
    let (_, cx) = window_of(width, vec![read.clone()], cx);
    click(cx, "loop-field-0");
    [standing.as_str(), "loop-title Decisions", "hold Stop after this check"].map(|part| drawn(cx, part))
  };
  let height = of(1000., cx)[0].size.height;
  for width in [360., 393.] {
    let [standing, title, button] = of(width, cx);

    assert_eq!((standing.size.height, standing.right()), (height, px(width - 12.)), "{width}");
    assert!(standing.bottom() <= title.top() && standing.bottom() <= button.top() && title.right() < button.left(), "{width}: {title:?} {button:?}");
  }
}

#[gpui::test]
fn a_loop_whose_review_rejects_says_what_it_found(cx: &mut TestAppContext) {
  let at = now();
  let mut rejected = failed("decisions", "Decisions", MORNING, at - 9 * MINUTE);
  rejected.events.push((at, String::from("Review rejected on step 5: 1. src/export.rs:12: The comma is lost. So is the quote.")));
  let (_, cx) = window_of(1000., vec![rejected], cx);
  drawn(cx, &format!("loop-0 Decisions: Failed at {}", clock(at)));

  click(cx, "loop-field-0");

  drawn(cx, "loop-at-work Failed: Review found something: src/export.rs:12: The comma is lost");
}

#[gpui::test]
fn a_round_under_way_stands_on_top_and_an_earlier_day_shows_its_date(cx: &mut TestAppContext) {
  let at = now();
  let (_, cx) = window_of(1000., vec![running("decisions", "Decisions", MORNING, at - 4 * MINUTE)], cx);

  click(cx, "loop-field-0");

  drawn(cx, &standing_words("Running for 4m / 0 of 2 passed"));
  drawn(cx, "loop-segments");
  drawn(cx, "loop-fact Next run: set when this one ends");
  drawn(cx, &format!("loop-run-0 Passed {}: Round 1, 18m", row_clock(MORNING)));
  assert!(draws(cx, "step-text-4") && draws(cx, "step-text-5") && !draws(cx, "loop-run-text-1"));
}

/// Round 2 at its fifth step, at the gate named.
fn at_gate(at: u64, running: &str, check: &str, agent: Option<&str>) -> Read {
  let steps = format!(
    "{}  passed  4. Collect it\n  active  5. Review it (round 2)\n    round 1\n      answered 1. decisions.md:404: The row says more than the user did\n    round 2\n  locked  6. Commit it\n",
    second_round("Decisions", MORNING, at - 16 * MINUTE)
  );
  let current = format!("Decisions: running step 5 of 6, round 2\nrunning: {running}\nprompt: Review\ncheck: {check}\nnext: stop\n");
  let marks = "Decisions 4 command_succeed\nDecisions 5 agent_review\nDecisions 6 command_succeed\n";
  let view = parse::view(fixtures::exited(1, &steps), fixtures::exited(1, &current), fixtures::exited(1, marks));
  let mut read = looped("decisions", view, &events_of_one(MORNING));
  read.sign_offs.agent = agent.map(|printed| crate::tabs::agent_read(fixtures::exited(0, printed), false, Path::new("/p")));
  read
}

#[gpui::test]
fn a_loop_s_page_says_who_works_on_the_round_and_since_when(cx: &mut TestAppContext) {
  let at = now();
  let began = at - 3 * MINUTE;
  let ran = |agent: &str, step: usize| format!("{agent} step {step}: Review it\nrunning {}\nrun: started {began} {agent} round 2\n{{\"model\":\"Codex Astra medium\"}}\n", at - 9 * MINUTE);
  let (reviewer, builder, elsewhere) = (ran("reviewer", 5), ran("builder", 5), ran("reviewer", 4));
  let check = format!("check step 5: Review it\nrunning {began}\n");
  let command = "command `scripts/check test` must pass";
  let approves = "the reviewer approves";
  let since = format!("since {}", clock(began));
  let cases = [
    ("check", command, Some(check.as_str()), format!("Command: `scripts/check test`, {since}")),
    ("check", command, None, String::from("Command: `scripts/check test`")),
    ("review", approves, Some(reviewer.as_str()), format!("Reviewer: Codex Astra medium, {since}")),
    ("review", approves, Some(elsewhere.as_str()), String::from("Reviewer: ")),
    ("build", command, Some(builder.as_str()), format!("Builder: Codex Astra medium, {since}")),
  ];
  for (gate, check, agent, said) in cases {
    let (_, cx) = window_of(1000., vec![at_gate(at, gate, check, agent)], cx);

    click(cx, "loop-field-0");

    drawn(cx, &format!("loop-at-work {said}"));
  }
}

fn rows_of(window: &Entity<SagaWindow>, cx: &VisualTestContext) -> Vec<ListRow> {
  window.read_with(cx, |window, _| window.lazy.borrow().rows.to_vec())
}

fn has_finding(rows: &[ListRow]) -> bool {
  rows.iter().any(|row| matches!(row, ListRow::Detail(step) if step.title.contains("says more than the user did")))
}

#[gpui::test]
fn each_step_of_the_round_names_its_gate_and_a_review_shows_what_it_found(cx: &mut TestAppContext) {
  let (window, cx) = window_of(1000., vec![at_gate(now(), "review", "the reviewer approves", None)], cx);

  click(cx, "loop-field-0");

  let rows = rows_of(&window, cx);
  let marks: Vec<(usize, Option<Mark>)> = rows
    .iter()
    .filter_map(|row| match row {
      ListRow::Step(step) => Some((step.number, step.mark)),
      _ => None,
    })
    .collect();
  assert_eq!(marks, [(4, Some(Mark::Check)), (5, Some(Mark::Review)), (6, Some(Mark::Check))]);
  assert!(has_finding(&rows), "{rows:?}");
}

/// Two rounds of a loop, the first with a review that sent it back once.
fn reviewed_once() -> Read {
  let steps = format!(
    "Decisions\nchapter 1 / round muted: Round 1\n    began {}\n  passed  1. Collect it\n  passed  2. Review it (2 rounds)\n    round 1\n      answered 1. decisions.md:404: The row says more than the user did\n    round 2\nchapter 2 / round muted: Round 2\n  active  3. Collect it\n",
    MORNING - 18 * MINUTE
  );
  let current = "Decisions: waiting at step 3 of 3\nstop: waits until 2030-12-08 09:05\nprompt: Collect\ncheck: file a\nnext: stop\n";
  let marks = "Decisions 1 command_succeed\nDecisions 2 agent_review\nDecisions 3 command_succeed\n";
  let mut reviewed = waiting("decisions", "Decisions", MORNING);
  reviewed.view = parse::view(fixtures::exited(1, &steps), fixtures::exited(1, current), fixtures::exited(1, marks));
  reviewed
}

#[gpui::test]
fn a_press_on_a_run_opens_its_steps_with_what_the_reviewer_found_and_another_folds_it(cx: &mut TestAppContext) {
  let review = ["detail round 1", "detail 1. decisions.md:404: The row says more than the user did", "detail round 2", "detail no findings"];
  for width in [420., 1000.] {
    let (_, cx) = window_of(width, vec![reviewed_once()], cx);
    click(cx, "loop-field-0");
    assert!(!draws(cx, "step-text-1") && !review.iter().any(|part| draws(cx, part)), "{width}");

    click(cx, "loop-run-text-0");
    let opened: Vec<Bounds<Pixels>> = ["loop-run-text-0", "step-text-1", "step-text-2"].iter().chain(&review).map(|part| drawn(cx, part)).collect();
    assert!(opened.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()), "{width}: {opened:?}");
    assert!(opened.iter().all(|part| part.right() <= px(width - 12.)), "{width}: {opened:?}");

    click(cx, "loop-run-text-0");
    assert!(!draws(cx, "step-text-1") && !review.iter().any(|part| draws(cx, part)), "{width}");
  }
}

#[gpui::test]
fn a_press_on_a_step_of_an_opened_run_shows_what_ran_there(cx: &mut TestAppContext) {
  let folder = fixtures::socket_folder("loop-step");
  let answer = "for step; do :; done\n[ \"$step\" = --agent-output ] && step=3\nprintf 'check step %s: Ran at %s\\nended 1 2 check passed\\nrun: started 1 check round 1\\ntool: true\\nrun: ended 2 check passed\\n' \"$step\" \"$step\"";
  let program = fixtures::program(&folder, &format!("#!/bin/sh\n{answer}\n"));
  let (window, cx) = opened(1000., SETTLED, cx);
  window.update(cx, |window, _| window.sagas = vec![program]);
  land(&window, &folder, vec![reviewed_once()], cx);
  let shown = |cx: &mut VisualTestContext| {
    let title = window.read_with(cx, |window, _| Some(window.shown_state()?.agent.as_ref()?.run.title.clone()));
    title.filter(|_| draws(cx, "run-step"))
  };
  click(cx, "loop-field-0");
  click(cx, "loop-run-text-0");

  for step in [1, 2] {
    click(cx, &format!("step-text-{step}"));
    let title = Some(format!("Ran at {step}"));
    wait_for(cx, |cx| shown(cx) == title);
    assert_eq!(shown(cx), title);
  }
  let _ = std::fs::remove_dir_all(&folder);
}

#[gpui::test]
fn a_loop_that_rests_shows_its_next_round_not_yet_lit_and_when_it_begins(cx: &mut TestAppContext) {
  let (year, now) = (Moment::now().written(), now());
  let (day, _) = year.split_once(' ').unwrap();
  let until = |stop: &str| {
    let steps = format!("Decisions\n{}chapter 2 / round muted: Round 2\n  active  3. Collect it\n  locked  4. Commit it\n", round_one(now));
    looped(
      "decisions",
      view(&steps, &format!("Decisions: waiting at step 3 of 4\n{stop}prompt: Collect\ncheck: file a\nnext: stop\n")),
      &events_of_one(now),
    )
  };
  let cases = [
    (until(&format!("stop: waits until {day} 09:07\n")), "09:07", [3, 4]),
    (until("stop: waits until 2020-12-08 09:05\n"), "Dec 8, 09:05", [3, 4]),
    (waiting("decisions", "Decisions", MORNING), "when its wait is over", [4, 5]),
  ];
  for (read, next, steps) in cases {
    let (window, cx) = window_of(1000., vec![read], cx);

    click(cx, "loop-field-0");

    drawn(cx, &format!("loop-fact Next run: {next}"));
    let shown: Vec<(usize, Label)> = rows_of(&window, cx)
      .into_iter()
      .filter_map(|row| match row {
        ListRow::Step(step) => Some((step.number, step.label)),
        _ => None,
      })
      .collect();
    assert_eq!(shown, steps.map(|step| (step, Label::Locked)));
    assert!(draws(cx, "loop-run-text-0") && !draws(cx, "loop-segments"));
  }
}

#[gpui::test]
fn a_round_with_another_already_written_says_the_next_comes_after_it(cx: &mut TestAppContext) {
  let mut read = running("decisions", "Decisions", MORNING, now());
  let steps = format!(
    "{}  active  4. Collect it\nchapter 4 / wait muted: Wait for round 3\n  locked  5. Waited\nchapter 5 / round muted: Round 3\n  locked  6. Collect it\n",
    second_round("Decisions", MORNING, now())
  );
  read.view = view(&steps, "Decisions: running step 4 of 6\nrunning: check\nprompt: Collect\ncheck: command `true` must pass\nnext: stop\n");
  let (_, cx) = window_of(1000., vec![read], cx);

  click(cx, "loop-field-0");

  drawn(cx, "loop-fact Next run: after this one");
  assert!(draws(cx, "step-text-4") && !draws(cx, "step-text-6"));
}

#[gpui::test]
fn a_loop_that_never_ran_says_so(cx: &mut TestAppContext) {
  let (_, cx) = window_of(1000., vec![standing("decisions", "Decisions", "running step 1 of 2", "running: when\n")], cx);

  click(cx, "loop-field-0");

  assert!(draws(cx, "loop-fact Last good run: none yet") && draws(cx, "loop-runs-none"));
}

#[gpui::test]
fn a_small_window_keeps_a_loop_s_icon_and_name(cx: &mut TestAppContext) {
  let (_, cx) = window_of(420., vec![waiting("decisions", "Decisions", MORNING), failed("rounds", "Rounds", MORNING, MORNING)], cx);

  assert!(draws(cx, "loop-icon-0") && draws(cx, "loop-name-0"));
  assert!(!draws(cx, "loops-label") && !draws(cx, "loop-words-0") && !draws(cx, "loop-words-1"));
  click(cx, "loop-field-1");
  for row in ["loop-run-text-0", "step-text-5", "loop-at-work Failed: the list is empty (exit status: 1, expected 0)"] {
    let row = drawn(cx, row);
    assert!(row.right() <= px(420.), "{row:?}");
  }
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
  assert!(draws(cx, "loop-standing WAITS FOR YOU / 1 OF 3 PASSED"));
}

/// The room between the card's edge and its content on each side: the border and the padding.
const CARD_ROOM: f32 = 25.;

#[gpui::test]
fn the_key_hints_of_a_dialog_stay_inside_it_at_any_width(cx: &mut TestAppContext) {
  for width in [320., 328., 360., 393., 420., 440., 480., 560., 700., 1100.] {
    let (_, cx) = window_of(width, vec![tabbed("csv"), asking("decisions")], cx);
    cx.simulate_keystrokes("ctrl-enter");
    settle(cx);
    for chosen in ["Accept", "Reject"] {
      let tab = if width < 520. { "" } else { "Tab and Shift+Tab choose, " };
      let (card, hint) = (drawn(cx, "dialog-card"), drawn(cx, &format!("dialog-hint {tab}Enter presses {chosen}, Esc closes")));

      let room = px(CARD_ROOM - 0.5);
      assert!(hint.left() >= card.left() + room && hint.right() <= card.right() - room, "{width}: {hint:?} in {card:?}");
      assert!(hint.size.height < px(30.), "{width}: more than one line, {hint:?}");
      cx.simulate_keystrokes("tab");
      settle(cx);
    }
  }
}

#[gpui::test]
fn the_key_hints_of_requests_answered_together_stay_inside_their_dialog(cx: &mut TestAppContext) {
  let project = PathBuf::from("/p");
  let request = |id: &str| Filed {
    id: String::from(id),
    tool: String::from("canon"),
    kind: String::from("accept"),
    title: format!("Take rule {id}"),
    detail: String::new(),
    saga: String::new(),
    at: None,
  };
  for (width, expected) in [(320., 2), (328., 2), (360., 1), (520., 1), (528., 1), (560., 0), (1100., 0)] {
    let (window, cx) = window_of(width, vec![tabbed("csv")], cx);
    window.update(cx, |window, cx| {
      window.others.insert(project.clone(), vec![request("a1"), request("b2")]);
      let target = DialogTarget::Request {
        project: project.clone(),
        tool: String::from("canon"),
        id: String::from("a1"),
      };
      window.open_dialog(target, OPENING_FOCUS, cx);
    });
    settle(cx);
    for chosen in ["Accept all", "Reject all"] {
      let short = format!("Enter presses {chosen}, Esc closes");
      let words = [format!("Tab and Shift+Tab choose, {short}"), short, format!("Enter: {chosen}, Esc: close")].map(|words| format!("dialog-hint {words}"));
      let said = words.iter().position(|words| draws(cx, words)).expect("a hint for the chosen button");
      let (card, hint) = (drawn(cx, "dialog-card"), drawn(cx, &words[said]));

      let room = px(CARD_ROOM - 0.5);
      assert!(hint.left() >= card.left() + room && hint.right() <= card.right() - room, "{width}: {hint:?} in {card:?}");
      assert_eq!(said, expected, "{width}: {}", words[said]);
      cx.simulate_keystrokes("tab");
      settle(cx);
    }
  }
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

  drawn(cx, &format!("loop-run-0 Passed {}: Round 1, 20m", row_clock(ended)));
}

#[gpui::test]
fn a_run_says_what_it_did_how_often_it_was_sent_back_and_how_long_it_worked(cx: &mut TestAppContext) {
  for (printed, sent_back, words) in [
    ("tool+ Decisions added: 12, overruled: 1\n", 2, "Round 1: Decisions added: 12, overruled: 1, sent back 2 times"),
    ("tool+ Decisions added: 12\n", 1, "Round 1: Decisions added: 12, sent back once"),
    ("tool+ [main 3f2] docs: add\ntool+  1 file changed\n", 0, "Round 1"),
    ("", 0, "Round 1"),
  ] {
    let folder = fixtures::socket_folder("loop-did");
    let output = format!("check step 2: Commit it\nended 1 2 check passed\nrun: started 1 check round 1\ntool: scripts/decided --finish\n{printed}run: ended 2 check passed\n");
    std::fs::write(folder.join("output"), output).unwrap();
    let program = fixtures::program(&folder, "#!/bin/sh\n[ \"$*\" = 'status --saga decisions --agent-output --step 2' ] && cat output\nexit 0\n");
    let (window, cx) = opened(1000., SETTLED, cx);
    window.update(cx, |window, _| window.sagas = vec![program]);
    let mut read = waiting("decisions", "Decisions", MORNING);
    let rejected = std::iter::repeat_n((MORNING, String::from("Review rejected on step 2: 1. a.md:1: Wrong")), sent_back);
    read.events.extend(rejected);
    read.events.push((MORNING, String::from("Run ended on step 1: builder check passed 240000 1 0 0 0 0 0 0")));
    read.events.push((MORNING, String::from("Run ended on step 2: check check passed 60000 1 0 0 0 0 0 0")));
    read.events.push((MORNING, String::from("Run ended on step 4: check check passed 990000 1 0 0 0 0 0 0")));
    land(&window, &folder, vec![read], cx);

    click(cx, "loop-field-0");

    let row = format!("loop-run-0 Passed {}: {words}, 5m", row_clock(MORNING));
    wait_for(cx, |cx| draws(cx, &row));
    drawn(cx, &row);
    let _ = std::fs::remove_dir_all(&folder);
  }
}

#[gpui::test]
fn a_round_that_asks_whether_its_next_step_is_due_has_nobody_at_work(cx: &mut TestAppContext) {
  let mut read = running("decisions", "Decisions", MORNING, now());
  let steps = format!("{}  passed  4. Collect it\n  active  5. Commit it\n", second_round("Decisions", MORNING, now()));
  read.view = view(&steps, "Decisions: running step 5 of 5\nrunning: when\nprompt: Commit\ncheck: command `true` must pass\nnext: stop\n");
  let (window, cx) = window_of(1000., vec![read], cx);

  click(cx, "loop-field-0");

  drawn(cx, &standing_words("Running / 1 of 2 passed"));
  let state = window.read_with(cx, |window, _| window.shown_state().unwrap().view.clone());
  assert_eq!(crate::loops::of(state.as_ref(), &[], now()).unwrap().at_work(None), None);
}

#[gpui::test]
fn a_small_window_says_what_a_run_did_whole_on_lines_of_its_own(cx: &mut TestAppContext) {
  let mut read = waiting("decisions", "Decisions", MORNING);
  read.events.push((MORNING, String::from("Review rejected on step 2: 1. a.md:1: Wrong")));
  for (width, under) in [(420., true), (719., true), (720., false)] {
    let (_, cx) = window_of(width, vec![read.clone()], cx);
    click(cx, "loop-field-0");

    let label = drawn(cx, "loop-run-text-0");
    assert_eq!(draws(cx, "loop-run-told-0"), under, "{width}");
    if under {
      let told = drawn(cx, "loop-run-told-0");
      assert!(told.top() >= label.bottom() && told.left() == label.left() && told.right() <= px(width - 12.), "{width}: {told:?} {label:?}");
    }
  }
}

#[gpui::test]
fn rounds_with_nothing_to_do_stand_in_one_line_and_a_wait_in_none(cx: &mut TestAppContext) {
  let skipped = |chapter: usize, step: usize| format!("chapter {chapter} / round muted: Round {chapter}\n  skipped {step}. Collect it\n    reason   nothing from: list\n");
  let steps = format!(
    "Decisions\n{}{}{}chapter 4 / wait muted: Wait\n  skipped 5. Waited\n    reason   nothing from: wait\nchapter 5 / round muted: Round 5\n  active  6. Collect it\n",
    round_one(MORNING),
    skipped(2, 3),
    skipped(3, 4)
  );
  let mut read = waiting("decisions", "Decisions", MORNING);
  read.view = view(&steps, "Decisions: waiting at step 6 of 6\nstop: waits until 2030-12-08 09:05\nprompt: Collect\ncheck: file a\nnext: stop\n");
  read.events.push((MORNING + 2 * MINUTE, String::from("Step 4 skipped: Collect it: nothing from: list")));
  for width in [420., 1000.] {
    let (_, cx) = window_of(width, vec![read.clone()], cx);

    click(cx, "loop-field-0");

    drawn(cx, &format!("loop-run-0 Skipped {}: 2 rounds skipped, not due, no time", row_clock(MORNING + 2 * MINUTE)));
    drawn(cx, "loop-run-glyph-0 skipped.svg");
    drawn(cx, &format!("loop-run-1 Passed {}: Round 1, 18m", row_clock(MORNING)));
    drawn(cx, "loop-run-glyph-1 checked.svg");
    assert!(!draws(cx, "loop-run-text-2"));
    click(cx, "loop-run-text-0");
    assert!(draws(cx, "step-text-3") && draws(cx, "step-text-4") && !draws(cx, "step-text-1"));
  }
}

/// Two rounds passed over with a wait between them, then the next round.
fn skipped_around_a_wait(wait: &str) -> Read {
  let skipped = |chapter: usize, step: usize| format!("chapter {chapter} / round muted: Round {chapter}\n  skipped {step}. Collect it\n    reason   nothing from: list\n");
  let steps = format!(
    "Decisions\n{}{}chapter 3 / wait muted: Wait\n{wait}{}chapter 5 / round muted: Round 5\n  active  6. Collect it\n",
    round_one(MORNING),
    skipped(2, 3),
    skipped(4, 5)
  );
  let mut read = waiting("decisions", "Decisions", MORNING);
  read.view = view(&steps, "Decisions: waiting at step 6 of 6\nstop: waits until 2030-12-08 09:05\nprompt: Collect\ncheck: file a\nnext: stop\n");
  read.events.push((MORNING + 2 * MINUTE, String::from("Step 5 skipped: Collect it: nothing from: list")));
  read
}

#[gpui::test]
fn rounds_skipped_on_both_sides_of_a_wait_open_without_its_step(cx: &mut TestAppContext) {
  let (_, cx) = window_of(1000., vec![skipped_around_a_wait("  skipped 4. Waited\n    reason   nothing from: wait\n")], cx);
  click(cx, "loop-field-0");
  drawn(cx, &format!("loop-run-0 Skipped {}: 2 rounds skipped, not due, no time", row_clock(MORNING + 2 * MINUTE)));

  click(cx, "loop-run-text-0");

  assert_eq!([3, 4, 5].map(|step| draws(cx, &format!("step-text-{step}"))), [true, false, true]);
}

#[gpui::test]
fn a_wait_that_is_over_is_no_run_and_no_good_one(cx: &mut TestAppContext) {
  let mut read = skipped_around_a_wait("  passed  4. Waited\n");
  read.events.push((MORNING + 9 * MINUTE, String::from("Step 4 passed: Waited")));
  let (_, cx) = window_of(1000., vec![read], cx);

  click(cx, "loop-field-0");

  drawn(cx, &format!("loop-fact Last good run: {}", clock(MORNING)));
  assert!(draws(cx, "loop-run-text-1") && !draws(cx, "loop-run-text-2"));
  click(cx, "loop-run-text-0");
  assert_eq!([3, 4, 5].map(|step| draws(cx, &format!("step-text-{step}"))), [true, false, true]);
}

#[gpui::test]
fn a_wait_whose_command_runs_is_still_a_wait(cx: &mut TestAppContext) {
  let mut read = waiting("decisions", "Decisions", MORNING);
  let steps = format!("Decisions\n{}chapter 2 / wait muted: Wait for round 2\n    began {}\n  active  3. Waited\n{LATER}", round_one(MORNING), MORNING + 7 * MINUTE);
  read.view = view(&steps, "Decisions: running step 3 of 5\nrunning: check\nprompt: Nothing to do\ncheck: command `scripts/due` must pass\nnext: stop\n");
  let (_, cx) = window_of(1000., vec![read], cx);
  drawn(cx, &format!("loop-0 Decisions: Waits since {}", clock(MORNING)));

  click(cx, "loop-field-0");

  drawn(cx, "loop-fact Next run: when its wait is over");
  assert!(draws(cx, "loop-run-text-0") && !draws(cx, "loop-run-text-1"));
}

#[gpui::test]
fn who_worked_on_the_step_before_isn_t_said_of_a_new_run_or_a_new_check(cx: &mut TestAppContext) {
  let at = now();
  let began = at - 3 * MINUTE;
  let agent = format!("reviewer step 5: Review it\nrunning {began}\nrun: started {began} reviewer round 2\n{{\"model\":\"Codex Astra medium\"}}\n");
  let known = at_gate(at, "review", "the reviewer approves", Some(&agent));
  let untold = at_gate(at, "review", "the reviewer approves", None);
  let checked = at_gate(at, "check", "command `true` must pass", None);
  for (between, run) in [(None, 2), (Some(checked), 1)] {
    let (window, cx) = window_of(1000., vec![known.clone()], cx);
    click(cx, "loop-field-0");
    land(&window, Path::new("/p"), vec![untold.clone()], cx);
    drawn(cx, &format!("loop-at-work Reviewer: Codex Astra medium, since {}", clock(began)));

    for (read, run) in between.map(|read| (read, 1)).into_iter().chain([(untold.clone(), run)]) {
      land_all(&window, vec![polled_as(Path::new("/p"), vec![read], run, false)], cx);
    }

    drawn(cx, "loop-at-work Reviewer: ");
  }
}

#[gpui::test]
fn a_loop_says_how_often_it_runs_in_its_file_s_own_words(cx: &mut TestAppContext) {
  let mut read = waiting("decisions", "Decisions", MORNING);
  let steps = format!("Decisions\n    runs every 6 hours\n{}chapter 2 / round muted: Round 2\n  active  3. Collect it\n", round_one(MORNING));
  read.view = view(&steps, "Decisions: waiting at step 3 of 3\nstop: waits until 2030-12-08 09:05\nprompt: Collect\ncheck: file a\nnext: stop\n");
  let (_, cx) = window_of(1000., vec![read, waiting("rounds", "Rounds", MORNING)], cx);

  click(cx, "loop-field-0");
  drawn(cx, "loop-fact Runs: every 6 hours");

  click(cx, "loop-field-1");
  assert!(!draws(cx, "loop-fact Runs: every 6 hours"));
}

#[gpui::test]
fn a_loop_started_anew_shows_nothing_of_the_run_before_it(cx: &mut TestAppContext) {
  let at = now();
  let (window, cx) = window_of(1000., vec![failed("decisions", "Decisions", MORNING, at)], cx);
  drawn(cx, &format!("loop-0 Decisions: Failed at {}", clock(at)));

  land_all(&window, vec![polled_as(Path::new("/p"), vec![failed("decisions", "Decisions", MORNING, at)], 2, false)], cx);

  drawn(cx, &format!("loop-0 Decisions: Failed at {}", clock(at - 30 * MINUTE)));
  click(cx, "loop-field-0");
  assert!(draws(cx, "loop-run-text-0") && draws(cx, "step-text-5"));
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
    assert_eq!(spaces, (px(8.), px(8.), px(8.), px(16.)));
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

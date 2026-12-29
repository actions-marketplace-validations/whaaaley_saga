use crate::focus::Ringed;
use crate::log_window::{SETTLED, click, drawn, draws, opened, settle};
use crate::parse::View;
use crate::sign_off::{self, Answer, SignOffs};
use crate::tabs::{Lifecycle, Listed, SagaTab};
use crate::{SagaWindow, fixtures, parse, screens, socket};
use gpui::{Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const HEIGHT: f32 = 1000.;

/// Writes each call down with the project it ran in, and refuses while `refuses` is there.
const PROGRAM: &str = "#!/bin/sh\nprintf '%s|' \"${PWD##*/}\" >> ../calls\nfor word in \"$@\"; do printf '%s|' \"$word\"; done >> ../calls\necho >> ../calls\ntest ! -e ../refuses || { echo 'the reason was refused' >&2; exit 2; }\n";

struct Asks {
  project: &'static str,
  saga: &'static str,
  name: &'static str,
  step: usize,
  title: String,
  detail: &'static str,
  id: String,
  at: u64,
}

fn asks(project: &'static str, name: &'static str, step: usize, title: &str, id: &str, at: u64) -> Asks {
  Asks {
    project,
    saga: "plan",
    name,
    step,
    title: String::from(title),
    detail: "",
    id: String::from(id),
    at,
  }
}

fn three() -> Vec<Asks> {
  vec![
    asks("mail", "Invite emails", 4, "Use this invitation wording?", "a1", 100),
    asks("reports", "Print layout", 8, "Repeat the headings on every page?", "b2", 200),
    asks("library", "Import history", 12, "Keep the original folders and tags when two lists contain the same link?", "c3", 300),
  ]
}

fn many(count: usize) -> Vec<Asks> {
  let ids = (0..count).map(|index| format!("{index:04x}"));
  ids
    .enumerate()
    .map(|(index, id)| Asks {
      saga: Box::leak(format!("plan{index}").into_boxed_str()),
      ..asks("mail", "Invite emails", 4, &format!("Question {index}?"), &id, index as u64)
    })
    .collect()
}

fn view(asked: &Asks, status: Option<&str>) -> View {
  let Asks { name, step, title, id, .. } = asked;
  let usual = format!(
    "{name}\nchapter 1: Write\n  passed  1. Write it\n  active  {step}. {title}\n    stop     sign-off: {title}\n    asks     sign-off {id}\n  locked  {}. Ship it\n",
    step + 1
  );
  let current = format!("{name}: stopped at step {step} of 20, for the user\nstop: sign-off: {title}\nid: {id}\nprompt: {title}\ncheck: the user signs off\n\nnext: stop\n");
  parse::view(fixtures::exited(1, status.unwrap_or(&usual)), fixtures::exited(3, &current), fixtures::exited(0, "plan 1 agent_review\n"))
}

/// Files the question's request where saga does, at the time it was asked.
fn file(home: &Path, project: &Path, asked: &Asks) {
  let folder = home.join("saga/unlock").join(project.strip_prefix("/").unwrap()).join("saga");
  fs::create_dir_all(&folder).unwrap();
  let path = folder.join(format!("{}.toml", asked.id));
  let title = format!("{}: step {}. {}", asked.saga, asked.step, asked.title);
  fs::write(&path, format!("tool = \"saga\"\nkind = \"sign-off\"\ntitle = '{title}'\ndetail = '''{}'''\n", asked.detail)).unwrap();
  let at = UNIX_EPOCH + Duration::from_secs(asked.at);
  fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
}

/// A saga nobody is asked by, in a tab of its own, so the pane has issues and a tab to stand beside.
fn quiet() -> View {
  let current = "CSV export: stopped at step 2 of 2, for the agent\nstop: check failed: exit status: 1, expected 0\nprompt: Read it back\ncheck: command true must pass\nnext: fix it\n";
  parse::view(fixtures::exited(1, "CSV export\n  passed  1. Write it\n  active  2. Read it back\n"), fixtures::exited(1, current), fixtures::unmarked())
}

struct Shown<'a> {
  root: PathBuf,
  window: Entity<SagaWindow>,
  cx: &'a mut VisualTestContext,
}

impl Shown<'_> {
  fn poll(&mut self, asked: &[Asks]) {
    self.poll_as(asked, None);
  }

  /// Reads the questions, with a status of the test's own if it gives one.
  fn poll_as(&mut self, asked: &[Asks], status: Option<&str>) {
    let mut projects: Vec<PathBuf> = vec![self.root.join("csv")];
    let mut results = vec![(self.root.join("csv"), Ok(vec![(listed("export", Lifecycle::Agent), quiet(), SignOffs::default())]))];
    let home = self.root.join("state");
    let _ = fs::remove_dir_all(&home);
    for question in asked {
      let project = self.root.join(question.project);
      let view = view(question, status);
      let sign_offs = SignOffs {
        sign_off: sign_off::sign_off(question.saga, &view, &[]),
        ..SignOffs::default()
      };
      let read = (listed(question.saga, Lifecycle::User), view, sign_offs);
      file(&home, &project, question);
      match results.iter_mut().find(|(known, _)| *known == project) {
        Some((_, Ok(sagas))) => sagas.push(read),
        _ => {
          projects.push(project.clone());
          results.push((project, Ok(vec![read])));
        }
      }
    }
    let started = self.window.read_with(self.cx, |window, _| window.polls_started + 1);
    self.window.update(self.cx, |window, cx| {
      window.polls_started = started;
      window.others = projects.iter().map(|project| (project.clone(), socket::requests_under(&home, project))).collect();
      window.polled((results, Vec::new()), projects, started, cx);
    });
    settle(self.cx);
  }

  fn calls(&self) -> Vec<String> {
    fs::read_to_string(self.root.join("calls"))
      .unwrap_or_default()
      .lines()
      .filter(|line| line.contains("|accept|") || line.contains("|reject|"))
      .map(String::from)
      .collect()
  }

  fn keys(&mut self, keys: &str) {
    self.cx.simulate_keystrokes(keys);
    settle(self.cx);
  }

  fn click(&mut self, selector: &str) {
    click(self.cx, selector);
  }

  fn draws(&mut self, selector: &str) -> bool {
    self.cx.update(|window, _| window.refresh());
    self.cx.run_until_parked();
    draws(self.cx, selector)
  }

  fn dialog(&self) -> bool {
    self.window.read_with(self.cx, |window, _| window.signing.is_some())
  }

  fn typed(&self) -> Option<String> {
    self.window.read_with(self.cx, |window, cx| window.reason.as_ref().map(|reason| reason.read(cx).text().to_string()))
  }
}

impl Drop for Shown<'_> {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.root);
  }
}

fn listed(name: &str, lifecycle: Lifecycle) -> Listed {
  Listed { name: String::from(name), lifecycle, run: 7 }
}

/// The window on the tab of the quiet saga, with the questions' own tabs closed.
fn window<'a>(name: &str, width: f32, asked: &[Asks], cx: &'a mut TestAppContext) -> Shown<'a> {
  let root = std::env::temp_dir().join(format!("saga-approvals-{}-{}", name, std::process::id()));
  let _ = fs::remove_dir_all(&root);
  for project in ["csv", "mail", "reports", "library"] {
    fs::create_dir_all(root.join(project)).unwrap();
  }
  let program = fixtures::program(&root, PROGRAM);
  let (window, cx) = opened(width, SETTLED, cx);
  window.update(cx, |window, _| {
    window.sagas = vec![program];
    window.sidebar_open = false;
  });
  let mut shown = Shown { root, window, cx };
  shown.poll(asked);
  let csv = tab(&shown.root, "csv", "export");
  shown.window.update(shown.cx, |window, cx| {
    for index in (0..window.tabs.tabs.len()).rev() {
      if window.tabs.tabs[index] != csv {
        window.close_tab(index, cx);
      }
    }
    window.show_tab(&csv, cx);
  });
  settle(shown.cx);
  shown
}

fn tab(root: &Path, project: &str, saga: &str) -> SagaTab {
  SagaTab {
    project: root.join(project),
    saga: String::from(saga),
  }
}

#[gpui::test]
fn questions_of_closed_tabs_stand_above_the_issues(cx: &mut TestAppContext) {
  let shown = window("above", 1200., &three(), cx);

  let tabs = shown.window.read_with(shown.cx, |window, _| window.tabs.tabs.len());
  let rows: Vec<String> = shown.window.read_with(shown.cx, |window, _| window.waiting.iter().map(|approval| approval.place.clone()).collect());
  let parts = ["approvals-title", "approval-0", "approval-1", "approval-2", "issues-title"].map(|part| drawn(shown.cx, part));

  assert_eq!(tabs, 1);
  assert_eq!(rows, ["mail / Invite emails / Step 4 / Waiting", "reports / Print layout / Step 8 / Waiting", "library / Import history / Step 12 / Waiting"]);
  assert!(parts.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()), "{:?}", parts);
  assert_eq!((parts[0].left(), parts[4].left()), (px(12.), px(12.)));
}

#[gpui::test]
fn the_approvals_are_as_tall_as_their_rows_and_gone_with_the_last(cx: &mut TestAppContext) {
  let mut shown = window("tall", 1200., &three(), cx);
  let (part, pane, last) = (drawn(shown.cx, "approvals"), drawn(shown.cx, "issues-sidebar"), drawn(shown.cx, "approval-2"));
  assert_eq!((part.top(), part.left()), (pane.top(), pane.left()));
  assert!(part.bottom() - last.bottom() <= px(12.) && part.size.height < pane.size.height / 2., "{:?} {:?} {:?}", part, last, pane);

  shown.poll(&[]);

  assert!(!shown.draws("approvals"));
  assert!(drawn(shown.cx, "issues-title").top() < pane.top() + px(48.));
}

#[gpui::test]
fn more_questions_than_fit_scroll_in_half_the_pane(cx: &mut TestAppContext) {
  let shown = window("many", 1200., &many(30), cx);
  let (part, pane, issues) = (drawn(shown.cx, "approvals"), drawn(shown.cx, "issues-sidebar"), drawn(shown.cx, "issues-title"));
  let before = drawn(shown.cx, "approval-0");

  shown.cx.simulate_event(ScrollEvent {
    position: part.center(),
    delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
    ..Default::default()
  });
  settle(shown.cx);

  let after = [drawn(shown.cx, "approval-0"), drawn(shown.cx, "issues-title")];
  assert!((part.size.height - pane.size.height / 2.).abs() <= px(1.), "{:?} {:?}", part, pane);
  assert!(issues.top() >= part.bottom() && issues.bottom() < pane.bottom());
  assert_eq!((before.top() - after[0].top(), after[1]), (px(200.), issues));
}

#[gpui::test]
fn a_question_opens_in_place_and_an_accept_there_answers_it_alone(cx: &mut TestAppContext) {
  let mut shown = window("accept", 1200., &three(), cx);
  assert!(!shown.draws("accept"));

  shown.click("approval-1");
  let (row, open, next) = (drawn(shown.cx, "approval-1"), drawn(shown.cx, "approval-open"), drawn(shown.cx, "approval-2"));
  shown.click("accept");

  assert!(row.bottom() <= open.top() && open.bottom() <= next.top(), "{:?} {:?} {:?}", row, open, next);
  assert_eq!(shown.calls(), ["reports|accept|--id|b2|"]);
  assert_eq!((shown.dialog(), shown.typed()), (false, None));
  let left: Vec<Asks> = three().into_iter().filter(|asked| asked.id != "b2").collect();
  shown.poll(&left);
  assert!(!shown.draws("approval-open") && !shown.draws("approval-2"));
}

/// A project with one new file.
fn repository(project: &Path) {
  let made = std::process::Command::new("git").args(["init", "-q"]).env_remove("GIT_DIR").current_dir(project).status();
  assert!(made.unwrap().success());
  fs::write(project.join("invite.md"), "Hello\nCome to the fair\n").unwrap();
}

#[gpui::test]
fn an_open_row_shows_all_there_is_to_judge(cx: &mut TestAppContext) {
  let mut shown = window("judge", 1200., &three(), cx);
  let mail = shown.root.join("mail");
  repository(&mail);
  let long = "Read the invitation in mail/invite.md, then the list of guests. Is it friendly, and does it name the day?";
  let asked = Asks {
    detail: "Subject: Come to the fair\n\nTo: 40 guests",
    ..asks("mail", "Invite emails", 4, long, "a1", 100)
  };
  let status = "Invite emails\nchapter 1: Write\n  passed  1. Read by a reviewer\n  active  4. Use this invitation wording?\n    stop     sign-off: it\n    asks     sign-off a1\n  locked  5. Send them\n";
  shown.poll_as(&[asked], Some(status));
  let picture = shown.root.join("invite.png");
  fs::write(&picture, include_bytes!("../tests/fixtures/dot.png")).unwrap();
  let plan = tab(&shown.root, "mail", "plan");
  shown.window.update(shown.cx, |window, _| window.states.get_mut(&plan).unwrap().screens = vec![(4, screens::decoded(vec![picture]))]);

  shown.click("approval-0");

  let lines = [
    long,
    "Subject: Come to the fair",
    "To: 40 guests",
    "1 file, +2 -0 changed / Reviews: 1 passed, 0 findings resolved",
    "Accept goes on with: Send them",
  ];
  let mut drawn_at: Vec<_> = lines.iter().map(|line| drawn(shown.cx, &format!("approval says {line}"))).collect();
  drawn_at.push(drawn(shown.cx, "screen-thumb-0"));
  drawn_at.push(drawn(shown.cx, "accept"));
  assert!(drawn_at.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()), "{drawn_at:?}");
  assert!(drawn_at[0].size.height > drawn_at[1].size.height * 2., "the prompt is cut: {drawn_at:?}");
  shown.click("screen-thumb-0");
  assert!(shown.window.read_with(shown.cx, |window, _| window.viewing.is_some()), "a picture opens larger");
}

#[gpui::test]
fn a_screen_reader_hears_the_question_its_place_and_whether_it_is_open(cx: &mut TestAppContext) {
  let mut shown = window("heard", 1200., &three(), cx);
  let row = |state: &str| format!("button Use this invitation wording?, mail / Invite emails / Step 4 / Waiting, {state}");
  let closed = [shown.draws(&row("closed")), shown.draws(&row("open"))];

  shown.click("approval-0");

  assert_eq!((closed, [shown.draws(&row("closed")), shown.draws(&row("open"))]), ([true, false], [false, true]));
}

#[gpui::test]
fn two_answers_to_one_question_run_one_command(cx: &mut TestAppContext) {
  for pane_first in [true, false] {
    let mut shown = window(&format!("twice{pane_first}"), 1200., &three(), cx);
    shown.click("approval-0");

    shown.window.update(shown.cx, |window, cx| {
      let asked = window.open_approval.clone().unwrap();
      let from_the_dialog = |window: &mut SagaWindow, cx: &mut gpui::Context<SagaWindow>| window.press_with(asked.tab.clone(), asked.sign_off.clone(), Answer::Reject, cx);
      if !pane_first {
        from_the_dialog(window, cx);
      }
      window.press_approval(asked.clone(), true, cx);
      window.press_approval(asked.clone(), true, cx);
      from_the_dialog(window, cx);
    });
    settle(shown.cx);

    let expected = if pane_first { "mail|accept|--id|a1|" } else { "mail|reject|--id|a1|ask the user in the chat what to change|" };
    assert_eq!(shown.calls(), [expected]);
  }
}

#[gpui::test]
fn the_keyboard_goes_on_working_after_the_last_question(cx: &mut TestAppContext) {
  for answer in ["tab enter tab enter", "tab enter tab tab enter"] {
    let mut shown = window(&format!("last{}", answer.len()), 1200., &three()[..1], cx);
    shown.keys(answer);
    let rejected = shown.draws("approval-note");
    shown.poll(&[]);
    if rejected {
      shown.keys("tab tab enter");
    }

    let focused = shown.window.update_in(shown.cx, |window, on, _| window.focus.is_focused(on));
    let gone = !shown.draws("approvals");
    shown.keys("ctrl-b");

    assert_eq!(shown.calls().len(), 1);
    assert!(gone && focused, "{answer}: the window has no keyboard");
    assert!(!shown.draws("issues-sidebar"), "{answer}: a key does nothing");
  }
}

#[gpui::test]
fn one_row_is_open_at_a_time_and_a_second_click_or_esc_closes_it(cx: &mut TestAppContext) {
  let mut shown = window("open", 1200., &three(), cx);
  let open = |shown: &Shown| shown.window.read_with(shown.cx, |window, _| window.open_approval.as_ref().map(|open| open.sign_off.id.clone()));

  shown.click("approval-0");
  let first = open(&shown);
  shown.click("approval-1");
  let second = open(&shown);
  shown.click("approval-1");
  let closed = open(&shown);
  shown.click("approval-1");
  shown.keys("escape");

  assert_eq!((first.as_deref(), second.as_deref(), closed, open(&shown)), (Some("a1"), Some("b2"), None, None));
  assert_eq!(shown.calls(), Vec::<String>::new());
}

#[gpui::test]
fn a_reject_answers_at_once_and_a_typed_reason_follows_it(cx: &mut TestAppContext) {
  let mut shown = window("reject", 1200., &three(), cx);

  shown.click("approval-0");
  shown.click("reject");
  let sent = shown.calls();
  shown.poll(&three()[1..]);
  let (note, first) = (drawn(shown.cx, "approval-note"), drawn(shown.cx, "approval-0"));
  shown.cx.simulate_input("Too formal, just say hi");
  shown.keys("enter");

  assert_eq!(sent, ["mail|reject|--id|a1|ask the user in the chat what to change|"]);
  assert!(note.bottom() <= first.top());
  assert_eq!(shown.calls()[1..], ["mail|reject|--id|a1|--note|Too formal, just say hi|"]);
  assert!(!shown.draws("approval-note"));
  let focused = shown.window.update_in(shown.cx, |window, on, _| window.focus.is_focused(on));
  assert!(focused, "the window has no keyboard");
}

#[gpui::test]
fn the_last_rejection_keeps_the_part_for_its_reason_until_it_is_dismissed(cx: &mut TestAppContext) {
  let mut shown = window("dismiss", 1200., &three()[..1], cx);

  shown.click("approval-0");
  shown.click("reject");
  shown.poll(&[]);
  let kept = shown.draws("approval-note");
  shown.click("reject");

  assert!(kept && !shown.draws("approvals"));
  assert_eq!(shown.calls().len(), 1);
}

#[gpui::test]
fn a_blank_reason_runs_nothing_and_a_refused_one_keeps_its_text(cx: &mut TestAppContext) {
  let mut shown = window("refused", 1200., &three(), cx);
  shown.click("approval-0");
  shown.click("reject");
  shown.poll(&three()[1..]);

  shown.keys("space enter");
  let blank = shown.calls().len();
  fs::write(shown.root.join("refuses"), "").unwrap();
  shown.cx.simulate_input("too long");
  shown.click("accept");

  assert_eq!((blank, shown.calls().len()), (1, 2));
  assert_eq!(shown.typed().as_deref(), Some(" too long"));
  let toasts = shown.window.read_with(shown.cx, |window, _| window.toasts.showing.len());
  assert_eq!((toasts, shown.draws("approval-note")), (1, true));
}

#[gpui::test]
fn a_failed_answer_leaves_the_question_and_asks_for_no_reason(cx: &mut TestAppContext) {
  let mut shown = window("failed", 1200., &three(), cx);
  fs::write(shown.root.join("refuses"), "").unwrap();

  shown.click("approval-0");
  shown.click("reject");

  assert!(shown.draws("approval-open") && !shown.draws("approval-note"));
}

#[gpui::test]
fn keys_that_move_the_window_type_into_the_reason(cx: &mut TestAppContext) {
  let mut shown = window("keys", 1200., &three(), cx);
  shown.click("approval-0");
  shown.click("reject");

  shown.keys("j k space j left left backspace delete end x home y secondary-a secondary-c end secondary-v");

  assert_eq!(shown.typed().as_deref(), Some("yjjxyjjx"));
  shown.keys("escape");
  assert_eq!((shown.typed().as_deref(), shown.window.read_with(shown.cx, |window, _| window.writing)), (Some("yjjxyjjx"), false));
}

#[gpui::test]
fn the_keyboard_opens_a_question_answers_it_and_never_lands_on_the_next_answer(cx: &mut TestAppContext) {
  let mut shown = window("ring", 1200., &three(), cx);
  let ring = |shown: &Shown| {
    shown.window.read_with(shown.cx, |window, _| match window.ring.clone() {
      Some(Ringed::Approval(asked)) => format!("row {}", asked.sign_off.id),
      Some(Ringed::Approve(asked, accept)) => format!("{} {}", if accept { "accept" } else { "reject" }, asked.sign_off.id),
      other => format!("{other:?}"),
    })
  };
  assert_eq!(ring(&shown), "None");

  shown.keys("tab");
  let first = ring(&shown);
  shown.keys("enter tab");
  let accept = ring(&shown);
  shown.keys("enter");

  assert_eq!([first, accept, ring(&shown)], ["row a1", "accept a1", "row b2"]);
  assert_eq!(shown.calls(), ["mail|accept|--id|a1|"]);
  shown.poll(&three()[1..]);
  shown.keys("enter tab tab enter");
  shown.cx.simulate_input("few");
  shown.keys("tab shift-tab");
  shown.cx.simulate_input("er");
  shown.keys("tab enter");
  assert_eq!(shown.calls()[1..], ["reports|reject|--id|b2|ask the user in the chat what to change|", "reports|reject|--id|b2|--note|fewer|"]);
}

#[gpui::test]
fn no_dialog_opens_by_itself_over_an_open_row_or_a_reason(cx: &mut TestAppContext) {
  let mut shown = window("dialog", 1200., &three()[..2], cx);
  shown.click("approval-0");
  shown.poll(&three());
  let over_row = shown.dialog();
  shown.click("reject");
  shown.poll(&three()[1..]);
  let over_reason = shown.dialog();

  shown.keys("escape");
  shown.poll(&three()[1..]);

  assert_eq!((over_row, over_reason, shown.dialog()), (false, false, true));
}

#[gpui::test]
fn a_reason_leaves_the_keyboard_to_what_was_opened_meanwhile(cx: &mut TestAppContext) {
  let mut shown = window("meanwhile", 1200., &three(), cx);
  shown.click("approval-0");

  shown.window.update(shown.cx, |window, cx| {
    let asked = window.open_approval.clone().unwrap();
    window.press_approval(asked, false, cx);
    window.showing_shortcuts = true;
  });
  settle(shown.cx);

  let (focused, writing) = shown.window.update_in(shown.cx, |window, on, _| (window.focus.is_focused(on), window.writing));
  assert_eq!((focused, writing, shown.typed().as_deref()), (true, false, Some("")));
}

#[gpui::test]
fn a_row_closed_before_its_facts_are_read_stays_closed(cx: &mut TestAppContext) {
  let mut shown = window("closed", 1200., &three(), cx);
  repository(&shown.root.join("mail"));

  shown.window.update(shown.cx, |window, cx| {
    let asked = window.waiting[0].asked.clone();
    window.toggle_approval(&asked, cx);
    window.toggle_approval(&asked, cx);
  });
  settle(shown.cx);

  let facts = shown.window.read_with(shown.cx, |window, _| window.approval_change.clone());
  assert_eq!((facts, shown.draws("approval-open")), (None, false));
}

#[gpui::test]
fn a_question_of_a_saga_that_can_t_be_read_still_opens(cx: &mut TestAppContext) {
  let mut shown = window("unread", 1200., &three(), cx);
  let plan = tab(&shown.root, "mail", "plan");
  shown.window.update(shown.cx, |window, cx| {
    window.states.get_mut(&plan).unwrap().view = Some(View::Refused(String::from("sagas/plan.toml is not a valid saga")));
    window.read_approvals();
    cx.notify();
  });

  shown.click("approval-0");
  shown.click("accept");

  assert_eq!(shown.calls(), ["mail|accept|--id|a1|"]);
}

#[gpui::test]
fn a_narrow_window_answers_nothing_out_of_view(cx: &mut TestAppContext) {
  let mut shown = window("unseen", 360., &three(), cx);

  shown.keys("tab enter tab enter");

  assert_eq!(shown.calls(), Vec::<String>::new());
  assert!(!shown.draws("issues-sidebar"));
}

#[gpui::test]
fn a_hidden_pane_lets_go_of_the_ring_and_the_keyboard(cx: &mut TestAppContext) {
  let mut shown = window("letgo", 1200., &three(), cx);
  shown.keys("tab enter tab ctrl-b enter");
  assert_eq!(shown.calls(), Vec::<String>::new());

  shown.keys("ctrl-b");
  shown.click("reject");
  shown.poll(&three()[1..]);
  shown.cx.simulate_input("too");
  shown.keys("ctrl-b");
  shown.cx.simulate_input("lost");
  let focused = shown.window.update_in(shown.cx, |window, on, _| window.focus.is_focused(on));

  assert_eq!((focused, shown.typed().as_deref()), (true, Some("too")));
  shown.keys("ctrl-b");
  assert!(shown.draws("approval-note"), "the reason is gone with the pane");
}

#[gpui::test]
fn a_closed_pane_holds_no_dialog_back(cx: &mut TestAppContext) {
  for (width, open) in [(1200., ""), (360., "ctrl-b")] {
    let mut shown = window(&format!("back{width}"), width, &three()[..2], cx);
    shown.keys(open);
    shown.click("approval-0");
    shown.keys("ctrl-b");

    shown.poll(&three());

    assert!(!shown.draws("issues-sidebar") && shown.dialog(), "{width}");
  }
}

#[gpui::test]
fn a_question_that_changed_under_the_press_is_not_answered(cx: &mut TestAppContext) {
  let mut shown = window("stale", 1200., &three(), cx);
  shown.click("approval-0");
  let seen = shown.window.read_with(shown.cx, |window, _| window.open_approval.clone().unwrap());
  let mut changed = three();
  changed[0].id = String::from("d4");
  shown.poll(&changed);

  shown.window.update(shown.cx, |window, cx| window.press_approval(seen, true, cx));
  settle(shown.cx);

  assert_eq!((shown.calls().len(), shown.draws("approval-open")), (0, false));
}

#[gpui::test]
fn a_narrow_window_opens_the_pane_over_its_left_edge_and_moves_nothing(cx: &mut TestAppContext) {
  for width in [360., 393., 600.] {
    let mut shown = window(&format!("narrow{width}"), width, &three(), cx);
    let list = drawn(shown.cx, "step-row-2");
    assert!(!shown.draws("issues-sidebar"), "{width}");

    shown.keys("ctrl-b");
    let pane = drawn(shown.cx, "issues-sidebar");
    let row = drawn(shown.cx, "approval-2");
    let kept = drawn(shown.cx, "step-row-2");
    shown.keys("escape");
    let closed = !shown.draws("issues-sidebar");
    shown.keys("ctrl-b");
    shown.cx.simulate_click(point(px(width - 10.), px(HEIGHT / 2.)), Modifiers::none());
    settle(shown.cx);
    let beside = shown.draws("issues-sidebar");
    shown.keys("ctrl-b ctrl-b");

    assert!(!beside, "{width}: a click beside the pane closes it");
    assert_eq!((pane.left(), pane.size.width), (px(0.), px((width - 80.).min(380.))));
    assert!(row.right() <= pane.right() && kept == list && closed, "{:?} {:?}", row, pane);
    assert!(!shown.draws("issues-sidebar"), "{width}: a second Ctrl+B closes it");
  }
}

#[gpui::test]
fn the_pane_over_the_list_leaves_the_run_log_where_it_is(cx: &mut TestAppContext) {
  let mut shown = window("log", 1000., &three(), cx);
  shown.window.update(shown.cx, |window, _| window.sidebar_open = true);
  assert!(!shown.draws("issues-sidebar"));
  let before = ["run-log-title", "step-row-2"].map(|part| drawn(shown.cx, part));

  shown.keys("ctrl-b");

  assert!(shown.draws("issues-sidebar"));
  assert_eq!(["run-log-title", "step-row-2"].map(|part| drawn(shown.cx, part)), before);
}

#[gpui::test]
fn a_wide_window_hides_and_shows_the_pane_beside_the_list(cx: &mut TestAppContext) {
  let mut shown = window("wide", 1200., &three(), cx);
  let mut seen = vec![shown.draws("issues-sidebar")];
  for _ in 0..2 {
    shown.keys("ctrl-b");
    seen.push(shown.draws("issues-sidebar"));
  }
  shown.cx.simulate_resize(size(px(1200.), px(HEIGHT)));

  assert_eq!(seen, [true, false, true]);
  assert!(!shown.draws("beside-pane"));
}

#[gpui::test]
fn a_long_reason_keeps_its_end_in_view(cx: &mut TestAppContext) {
  let mut shown = window("long", 1200., &three(), cx);
  shown.click("approval-0");
  shown.click("reject");
  let field = drawn(shown.cx, "field");

  shown.cx.simulate_input(&"a long reason ".repeat(12));
  settle(shown.cx);
  shown.cx.simulate_click(point(field.right() - px(1.), field.center().y), Modifiers::none());
  shown.cx.simulate_input("!");

  assert_eq!(drawn(shown.cx, "field"), field);
  assert!(shown.typed().is_some_and(|typed| typed.trim_end().ends_with('!')), "{:?}", shown.typed());
}

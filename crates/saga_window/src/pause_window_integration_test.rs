use crate::log_window_integration_test::{SETTLED, click, drawn, draws, opened, settle};
use crate::loop_window_integration_test::{Read, land, plain, said, wait_for};
use crate::sign_off::{Pressing, SignOffs};
use crate::tabs::SagaTab;
use crate::{SagaWindow, fixtures, unstarted};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px};
use std::path::{Path, PathBuf};
use std::time::Duration;

const WORKING: &str = "stopped at step 3 of 5, for the agent\nstop: check failed: exit status: 1, expected 0";
const ASKING: &str = "stopped at step 3 of 5, for the user\nstop: sign-off: look at it";

fn chapters_one_passed_two_active_three_locked(pauses: Option<usize>) -> String {
  let line = |chapter: usize| if pauses == Some(chapter) { "    pauses\n" } else { "" };
  format!(
    "Ship\nchapter 1: Build\n  passed  1. Write it\nchapter 2: Dock\n{}  passed  2. Moor it\n  active  3. Tie it\nchapter 3: Sail\n{}  locked  4. Go out\n  locked  5. Come back\n",
    line(2),
    line(3)
  )
}

fn ship(heading: &str, pauses: Option<usize>) -> Read {
  let steps = chapters_one_passed_two_active_three_locked(pauses);
  let point = pauses.map_or(String::new(), |chapter| format!("pause point: after chapter {}, step {}\n", chapter, chapter * 2 - 1));
  plain("ship", &steps, &format!("Ship: {heading}\n{point}prompt: Tie it\ncheck: command `true` must pass\nnext: fix it\n"))
}

fn shown(width: f32, read: Read, cx: &mut TestAppContext) -> (Entity<SagaWindow>, &mut VisualTestContext) {
  let (window, cx) = opened(width, SETTLED, cx);
  land(&window, Path::new("/p"), vec![read], cx);
  click(cx, "tab-0");
  (window, cx)
}

fn opened_loop(width: f32, read: Read, cx: &mut TestAppContext) -> (Entity<SagaWindow>, &mut VisualTestContext) {
  let (window, cx) = opened(width, SETTLED, cx);
  land(&window, Path::new("/p"), vec![read], cx);
  click(cx, "loop-field-0");
  (window, cx)
}

fn answering<'a>(folder: &str, answer: &str, read: Read, cx: &'a mut TestAppContext) -> (Entity<SagaWindow>, &'a mut VisualTestContext, PathBuf) {
  let folder = fixtures::socket_folder(folder);
  let program = fixtures::program(&folder, &format!("#!/bin/sh\necho \"$*\" >> said\n{answer}\n"));
  let (window, cx) = opened(1000., SETTLED, cx);
  window.update(cx, |window, _| window.sagas = vec![program]);
  let looped = read.sign_offs.looped;
  land(&window, &folder, vec![read], cx);
  if !looped {
    click(cx, "tab-0");
  }
  (window, cx, folder)
}

#[gpui::test]
fn the_header_holds_a_button_that_pauses_after_the_chapter_or_takes_that_away(cx: &mut TestAppContext) {
  let buttons = [
    (900., None, "pause-point Pause after this chapter"),
    (900., Some(3), "pause-point Pauses after chapter 3"),
    (420., None, "pause-point Pause after chapter"),
    (420., Some(3), "pause-point After chapter 3"),
  ];
  for (width, pauses, button) in buttons {
    for heading in [WORKING, ASKING, "paused at step 3 of 5", "stopped by the user at step 3 of 5"] {
      let (_, cx) = shown(width, ship(heading, pauses), cx);

      let (button, title) = (drawn(cx, button), drawn(cx, "title"));

      assert!(button.right() <= px(width) && title.right() <= button.left(), "{heading} at {width}: {button:?} {title:?}");
      assert_eq!(draws(cx, "pause-point-off"), pauses.is_some(), "the X stands on a set point alone");
      assert!(drawn(cx, "eyebrow").size.height < px(30.), "the line above the title takes one line at {width}");
    }
  }
}

#[gpui::test]
fn every_chapter_not_done_has_its_icon_and_the_chosen_one_says_so(cx: &mut TestAppContext) {
  for width in [420., 900.] {
    let (_, cx) = shown(width, ship(WORKING, None), cx);
    assert_eq!([1, 2, 3].map(|chapter| draws(cx, &format!("pause-after-{chapter}"))), [false, true, true]);
    assert!(!draws(cx, "pauses-after-2 Pauses after this") && !draws(cx, "pauses-after-3 Pauses after this"));

    let (_, cx) = shown(width, ship(WORKING, Some(3)), cx);
    let (icon, words) = (drawn(cx, "pause-after-3"), drawn(cx, "pauses-after-3 Pauses after this"));
    assert!(!draws(cx, "pauses-after-2 Pauses after this"));
    assert!(icon.right() <= px(width) && words.right() <= icon.left(), "{words:?} {icon:?}");
  }
}

#[gpui::test]
fn the_icon_says_what_it_does_under_the_pointer_and_moves_nothing(cx: &mut TestAppContext) {
  let (_, cx) = shown(900., ship(WORKING, None), cx);
  let before = drawn(cx, "pause-after-3");

  cx.simulate_mouse_move(before.center(), None, Modifiers::none());
  cx.executor().advance_clock(Duration::from_secs(1));
  settle(cx);

  assert!(draws(cx, "pause-after-words Pause after this one"));
  assert_eq!(drawn(cx, "pause-after-3"), before);
}

#[gpui::test]
fn each_press_runs_the_command_for_its_chapter_once(cx: &mut TestAppContext) {
  let presses = [
    (None, "pause-point Pause after this chapter", "stop --hold --saga ship --after 2"),
    (None, "pause-after-3", "stop --hold --saga ship --after 3"),
    (Some(2), "pause-after-3", "stop --hold --saga ship --after 3"),
    (Some(3), "pause-point Pauses after chapter 3", "stop --hold --saga ship --after none"),
    (Some(3), "pause-after-3", "stop --hold --saga ship --after none"),
  ];
  for (index, (pauses, button, command)) in presses.into_iter().enumerate() {
    let (window, cx, folder) = answering(&format!("pause-{index}"), "", ship(WORKING, pauses), cx);
    let open = |window: &mut SagaWindow| window.shown_tab().cloned().map(|tab| window.busy.insert(tab, Pressing { run: 1, exited_at: None }));

    window.update(cx, |window, cx| {
      open(window);
      cx.notify();
    });
    settle(cx);
    click(cx, button);
    assert!(said(&folder).is_empty(), "{button} ran while another command was open");
    window.update(cx, |window, cx| {
      window.busy.clear();
      cx.notify();
    });
    settle(cx);
    click(cx, button);
    click(cx, button);

    let said = said(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(said, [command], "{button}");
  }
}

#[gpui::test]
fn a_refused_press_is_told(cx: &mut TestAppContext) {
  let (window, cx, folder) = answering("pause-refused", "echo 'chapter 2 of ship has passed' >&2; exit 2", ship(WORKING, None), cx);

  click(cx, "pause-point Pause after this chapter");
  wait_for(cx, |cx| window.read_with(cx, |window, _| !window.toasts.showing.is_empty()));

  let told = window.read_with(cx, |window, _| window.toasts.showing.len());
  let _ = std::fs::remove_dir_all(&folder);
  assert_eq!(told, 1);
}

#[gpui::test]
fn a_saga_that_is_done_and_one_outside_a_labeled_chapter_have_no_such_button(cx: &mut TestAppContext) {
  let complete = plain("ship", "Ship\nchapter 1: Build\n  passed  1. Write it\n", "Ship: complete\n");
  let current = "Ship: stopped at step 1 of 2, for the agent\nstop: check failed: exit status: 1, expected 0\nprompt: Write it\ncheck: file a\nnext: fix it\n";
  let unlabeled = plain("ship", "Ship\n  active  1. Write it\n  locked  2. Ship it\n", current);
  for read in [complete, unlabeled] {
    let (_, cx) = shown(900., read, cx);

    drawn(cx, "title");
    assert!(!draws(cx, "pause-point Pause after this chapter") && ![1, 2, 3].iter().any(|chapter| draws(cx, &format!("pause-after-{chapter}"))));
  }
}

#[gpui::test]
fn a_preview_has_neither_control(cx: &mut TestAppContext) {
  let steps = "Ship\nchapter 1: Build\n  locked  1. Write it\nchapter 2: Sail\n  locked  2. Go out\n";
  let printed = unstarted::Printed {
    show: fixtures::exited(0, steps),
    inputs: fixtures::exited(0, "/p/ship.toml\n"),
    marks: fixtures::exited(0, ""),
  };
  let read = unstarted::read(Path::new("/p"), "ship.toml", None, printed);
  let tab = SagaTab {
    project: PathBuf::from("/p"),
    saga: unstarted::tab_saga("ship"),
  };
  let landed = Read {
    view: read.view.clone(),
    ..plain("preview: ship", steps, "Ship: complete\n")
  };
  let (window, cx) = opened(900., SETTLED, cx);
  window.update(cx, |window, _| window.preview_reads.insert(tab, read));
  land(&window, Path::new("/p"), vec![landed], cx);
  click(cx, "tab-0");

  drawn(cx, "title");
  assert!(window.read_with(cx, |window, _| window.shown_preview().is_some()));
  assert!(!draws(cx, "pause-point Pause after this chapter") && ![1, 2].iter().any(|chapter| draws(cx, &format!("pause-after-{chapter}"))));
}

#[gpui::test]
fn a_loop_s_page_shows_a_set_point_which_one_press_takes_away(cx: &mut TestAppContext) {
  let looped = |pauses: Option<usize>| Read {
    sign_offs: SignOffs { looped: true, ..SignOffs::default() },
    ..ship(WORKING, pauses)
  };
  for (width, button) in [(420., "pause-point After chapter 3"), (1000., "pause-point Pauses after chapter 3")] {
    let (_, cx) = opened_loop(width, looped(Some(3)), cx);
    let (button, title) = (drawn(cx, button), drawn(cx, "loop-title Ship"));
    assert!(button.right() <= px(width) && title.right() <= button.left(), "{width}: {button:?} {title:?}");
  }

  let (_, cx) = opened_loop(1000., looped(None), cx);
  drawn(cx, "loop-title Ship");
  assert!(!draws(cx, "pause-point Pause after this chapter"));

  let (_, cx, folder) = answering("pause-loop", "", looped(Some(3)), cx);
  click(cx, "loop-field-0");
  click(cx, "pause-point Pauses after chapter 3");
  let said = said(&folder);
  let _ = std::fs::remove_dir_all(&folder);
  assert_eq!(said, ["stop --hold --saga ship --after none"]);
}

#[gpui::test]
fn a_saga_s_name_shows_whole_in_a_small_window(cx: &mut TestAppContext) {
  for width in [360., 393., 420., 900.] {
    for pauses in [None, Some(3)] {
      for (name, long) in [("Bakery", false), ("Boat Rental", false), ("The autumn window", true)] {
        let read = ship(WORKING, pauses);
        let steps = chapters_one_passed_two_active_three_locked(pauses).replacen("Ship", name, 1);
        let current = format!("{name}: {WORKING}\nprompt: Tie it\ncheck: command `true` must pass\nnext: fix it\n");
        let (_, cx) = shown(
          width,
          Read {
            view: plain("ship", &steps, &current).view,
            ..read
          },
          cx,
        );

        let [text, title, state] = ["name", "title", "state"].map(|part| drawn(cx, part));

        let at = format!("{name} at {width}, {pauses:?}: {text:?} {title:?} {state:?}");
        assert!(text.size.width > px(40.) && text.right() <= title.right() && title.right() <= px(width), "{at}");
        assert!(state.right() <= px(width), "{at}");
        let (beside, under) = (title.right() <= state.left(), title.bottom() <= state.top());
        assert!(beside || under, "{at}");
        assert!(if name == "Bakery" { beside } else { !long || width > 500. || under }, "{at}");
      }
    }
  }
}

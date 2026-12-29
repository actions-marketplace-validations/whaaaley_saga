use crate::sign_off::{DialogTarget, Opened};
use gpui::WindowButton;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ringed {
  Answer(DialogTarget, bool),
  /// A row of the approvals, and the buttons of the open one.
  Approval(Opened),
  Approve(Opened, bool),
  /// The field for a reason, and the buttons under it.
  Reason,
  Note(bool),
  Window(WindowButton),
}

impl Ringed {
  pub(crate) fn answer(&self) -> Option<(&DialogTarget, bool)> {
    match self {
      Ringed::Answer(target, accept) => Some((target, *accept)),
      _ => None,
    }
  }

  pub(crate) fn window(&self) -> Option<WindowButton> {
    match self {
      Ringed::Window(button) => Some(*button),
      _ => None,
    }
  }
}

pub(crate) fn focus_order(pairs: &[DialogTarget], pane: impl IntoIterator<Item = Ringed>, window: impl IntoIterator<Item = WindowButton>) -> Vec<Ringed> {
  let answers = pairs.iter().flat_map(|target| [true, false].map(|accept| Ringed::Answer(target.clone(), accept)));
  answers.chain(pane).chain(window.into_iter().map(Ringed::Window)).collect()
}

pub(crate) fn ring_moved(order: &[Ringed], ringed: Option<&Ringed>, back: bool) -> Option<Ringed> {
  let count = order.len();
  if count == 0 {
    return None;
  }
  let at = ringed.and_then(|ringed| order.iter().position(|button| button == ringed));
  let next = match (at, back) {
    (None, false) => 0,
    (None, true) => count - 1,
    (Some(at), false) => (at + 1) % count,
    (Some(at), true) => (at + count - 1) % count,
  };
  Some(order[next].clone())
}

pub(crate) fn ring_kept(order: &[Ringed], ringed: Option<&Ringed>) -> Option<Ringed> {
  ringed.filter(|ringed| order.contains(ringed)).cloned()
}

#[derive(Debug, PartialEq)]
pub(crate) struct WindowKeys {
  pub(crate) sign_off: bool,
  pub(crate) window: bool,
}

pub(crate) fn window_keys(dialog: bool, shortcuts: bool) -> WindowKeys {
  WindowKeys {
    sign_off: !dialog,
    window: !dialog && !shortcuts,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_open_shortcuts_leave_only_the_sign_off_key_and_a_dialog_leaves_none() {
    let acting = |dialog, shortcuts| {
      let keys = window_keys(dialog, shortcuts);
      (keys.sign_off, keys.window)
    };

    assert_eq!([acting(false, false), acting(false, true)], [(true, true), (true, false)]);
    assert_eq!([acting(true, false), acting(true, true)], [(false, false), (false, false)]);
  }
  use std::path::PathBuf;

  fn request(id: &str) -> DialogTarget {
    DialogTarget::Request {
      project: PathBuf::from("/p"),
      tool: String::from("other"),
      id: String::from(id),
    }
  }

  fn order() -> Vec<Ringed> {
    focus_order(&[DialogTarget::Saga, request("a1")], [], [])
  }

  #[test]
  fn the_ring_visits_the_saga_s_pair_then_the_strip_s_accept_before_reject() {
    let expected = vec![
      Ringed::Answer(DialogTarget::Saga, true),
      Ringed::Answer(DialogTarget::Saga, false),
      Ringed::Answer(request("a1"), true),
      Ringed::Answer(request("a1"), false),
    ];

    assert_eq!(order(), expected);
  }

  #[test]
  fn tab_with_no_ring_lands_on_the_first_button_and_shift_tab_on_the_last() {
    assert_eq!(ring_moved(&order(), None, false), Some(Ringed::Answer(DialogTarget::Saga, true)));
    assert_eq!(ring_moved(&order(), None, true), Some(Ringed::Answer(request("a1"), false)));
  }

  #[test]
  fn tab_moves_on_one_button_and_shift_tab_back_one() {
    let ringed = Ringed::Answer(DialogTarget::Saga, false);

    assert_eq!(ring_moved(&order(), Some(&ringed), false), Some(Ringed::Answer(request("a1"), true)));
    assert_eq!(ring_moved(&order(), Some(&ringed), true), Some(Ringed::Answer(DialogTarget::Saga, true)));
  }

  #[test]
  fn tab_wraps_from_the_last_button_to_the_first_and_shift_tab_from_the_first_to_the_last() {
    let (first, last) = (Ringed::Answer(DialogTarget::Saga, true), Ringed::Answer(request("a1"), false));

    assert_eq!(ring_moved(&order(), Some(&last), false), Some(first.clone()));
    assert_eq!(ring_moved(&order(), Some(&first), true), Some(last));
  }

  #[test]
  fn tab_from_a_ringed_button_now_gone_lands_on_the_first_button() {
    assert_eq!(ring_moved(&order(), Some(&Ringed::Answer(request("b2"), true)), false), Some(Ringed::Answer(DialogTarget::Saga, true)));
  }

  #[test]
  fn the_window_s_own_buttons_follow_the_pane_and_lead_back_to_the_first() {
    let order = focus_order(&[DialogTarget::Saga, request("a1")], [Ringed::Note(true)], [WindowButton::Minimize, WindowButton::Close]);
    let (first, last) = (Ringed::Answer(DialogTarget::Saga, true), Ringed::Answer(request("a1"), false));
    let (minimize, close) = (Ringed::Window(WindowButton::Minimize), Ringed::Window(WindowButton::Close));

    assert_eq!((last.window(), last.answer()), (None, Some((&request("a1"), false))));
    assert_eq!((minimize.window(), minimize.answer()), (Some(WindowButton::Minimize), None));
    assert_eq!(ring_moved(&order, Some(&last), false), Some(Ringed::Note(true)));
    assert_eq!(ring_moved(&order, Some(&Ringed::Note(true)), false), Some(minimize.clone()));
    assert_eq!(ring_moved(&order, Some(&minimize), true), Some(Ringed::Note(true)));
    assert_eq!(ring_moved(&order, Some(&minimize), false), Some(close.clone()));
    assert_eq!(ring_moved(&order, Some(&close), false), Some(first.clone()));
    assert_eq!(ring_moved(&order, Some(&first), true), Some(close));
  }

  #[test]
  fn no_buttons_leave_no_ring() {
    assert_eq!(ring_moved(&[], None, false), None);
  }

  #[test]
  fn a_read_keeps_a_ringed_button_still_drawn_and_clears_one_gone() {
    let drawn = Ringed::Answer(request("a1"), true);

    assert_eq!(ring_kept(&order(), Some(&drawn)), Some(drawn));
    assert_eq!(ring_kept(&order(), Some(&Ringed::Answer(request("b2"), true))), None);
  }
}

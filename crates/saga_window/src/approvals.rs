use crate::glance::{self, Worked};
use crate::parse::View;
use crate::sign_off::{Opened, SignOff, sign_offs};
use crate::socket::Filed;
use crate::tabs::{self, SagaTab};

/// A question of one saga, as its row above the issues shows it.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Approval {
  pub(crate) asked: Opened,
  pub(crate) title: String,
  pub(crate) prompt: Option<String>,
  pub(crate) place: String,
  pub(crate) detail: Vec<String>,
  /// What an Accept leads to, unless the saga's steps can't be read.
  pub(crate) next: Option<String>,
  filed_at: Option<u64>,
}

/// What the window knows of one saga.
pub(crate) struct Known<'a> {
  pub(crate) tab: &'a SagaTab,
  pub(crate) run: u64,
  pub(crate) view: &'a View,
  pub(crate) requests: &'a [Filed],
  pub(crate) worked: Option<Worked>,
}

fn went_on(known: &Known, asked: &SignOff) -> bool {
  matches!(known.view, View::Saga { current: Some(current), .. } if current.number != Some(asked.number))
}

fn asks_again(known: &Known) -> bool {
  matches!(known.view, View::Saga { current: Some(current), .. } if current.question.is_some())
}

fn next(known: &Known, asked: &SignOff) -> Option<String> {
  let View::Saga { status, .. } = known.view else { return None };
  let next = status.chapters.iter().find(|line| line.number == asked.number + 1);
  let told = next.map_or_else(|| String::from("Accept completes the saga"), |line| format!("Accept goes on with: {}", line.title));
  Some(if went_on(known, asked) { format!("{}, once the work under way has ended", told) } else { told })
}

fn doing(known: &Known, asked: &SignOff, now: u64) -> String {
  let said = (went_on(known, asked) && !asks_again(known)).then(|| glance::glance(Some(known.view), false, known.worked, now)).flatten();
  said.map_or_else(|| String::from("Waiting"), |said| said.text)
}

/// Where a step stands: its project's folder, its saga and its number. A saga named as its folder is named once.
pub(crate) fn place(tab: &SagaTab, saga: &str, number: usize) -> String {
  let folder = tabs::tab_name(&tab.project);
  let source = if folder.eq_ignore_ascii_case(saga) { String::from(saga) } else { format!("{} / {}", folder, saga) };
  format!("{} / Step {}", source, number)
}

fn approval(known: &Known, sign_off: SignOff, now: u64) -> Approval {
  let filed = known.requests.iter().find(|filed| filed.id == sign_off.id);
  let line = match known.view {
    View::Saga { status, .. } => status.chapters.iter().find(|line| line.number == sign_off.number),
    _ => None,
  };
  let title = line.map_or_else(|| sign_off.title.clone(), |line| line.title.clone());
  let whole = title.split_whitespace().eq(sign_off.title.split_whitespace());
  let place = place(known.tab, &tabs::saga_tab(known.tab, Some(known.view)), sign_off.number);
  Approval {
    place: format!("{} / {}", place, doing(known, &sign_off, now)),
    prompt: (!whole).then(|| sign_off.title.clone()),
    detail: filed.iter().flat_map(|filed| filed.detail.lines()).filter(|line| !line.trim().is_empty()).map(String::from).collect(),
    next: next(known, &sign_off),
    filed_at: filed.and_then(|filed| filed.at),
    title,
    asked: Opened {
      tab: known.tab.clone(),
      run: known.run,
      sign_off,
    },
  }
}

/// Every question that waits, the oldest first.
pub(crate) fn waiting<'a>(known: impl IntoIterator<Item = Known<'a>>, now: u64) -> Vec<Approval> {
  let of = |known: Known<'a>| {
    sign_offs(&known.tab.saga, known.view, known.requests)
      .into_iter()
      .map(move |sign_off| approval(&known, sign_off, now))
      .collect::<Vec<Approval>>()
  };
  let mut found: Vec<Approval> = known.into_iter().flat_map(of).collect();
  found.sort_by_cached_key(|approval| {
    let asked = &approval.asked;
    (approval.filed_at.unwrap_or(u64::MAX), asked.tab.project.clone(), asked.tab.saga.clone(), asked.sign_off.number)
  });
  found
}

/// The rejection a reason can still follow.
#[derive(Debug, PartialEq, Clone)]
pub(crate) struct SentBack {
  pub(crate) tab: SagaTab,
  pub(crate) id: String,
  pub(crate) title: String,
  pub(crate) place: String,
  pub(crate) busy: bool,
}

pub(crate) fn sent_back(asked: &Opened, saga: &str) -> SentBack {
  let folder = tabs::tab_name(&asked.tab.project);
  SentBack {
    tab: asked.tab.clone(),
    id: asked.sign_off.id.clone(),
    title: format!("{} sent back for changes", saga),
    place: format!("{} / Step {} / Rejected", folder, asked.sign_off.number),
    busy: false,
  }
}

pub(crate) fn note_command(id: &str, reason: &str) -> Option<Vec<String>> {
  let reason = reason.trim();
  (!reason.is_empty()).then(|| ["reject", "--id", id, "--note", reason].map(String::from).to_vec())
}

/// The row that is open, unless its question has changed or gone.
pub(crate) fn still_open(waiting: &[Approval], open: Option<&Opened>) -> Option<Opened> {
  open.filter(|open| waiting.iter().any(|approval| approval.asked == **open)).cloned()
}

pub(crate) fn toggled(open: Option<&Opened>, pressed: &Opened) -> Option<Opened> {
  (open != Some(pressed)).then(|| pressed.clone())
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::parse::Run;
  use crate::{fixtures, parse};

  const NOW: u64 = 1_766_500_000_000;

  fn exited(printed: String) -> Run {
    fixtures::exited(1, &printed)
  }

  fn view(name: &str, status: &str, current: &str) -> View {
    parse::view(exited(format!("{name}\n{status}")), exited(format!("{name}: {current}")), fixtures::unmarked())
  }

  fn asking(name: &str, step: usize, title: &str, id: &str) -> View {
    let status = format!("  passed  1. Write it\n  active  {step}. {title}\n    stop     sign-off: {title}\n    asks     sign-off {id}\n  locked  9. Ship it\n");
    let current = format!("stopped at step {step} of 9, for the user\nstop: sign-off: {title}\nid: {id}\nprompt: {title}\ncheck: the user signs off\n\nnext: stop\n");
    view(name, &status, &current)
  }

  fn went_on(name: &str, id: &str, head: &str) -> View {
    let status = "  waiting 8. Repeat the headings on every page?\n  active  9. Check the layout\n";
    view(
      name,
      status,
      &format!("{head}\nmeanwhile: step 8 waits for the user: Repeat the headings on every page? ({id})\nprompt: Check the layout\ncheck: command true must pass\nnext: stop\n"),
    )
  }

  fn filed(id: &str, at: u64) -> Filed {
    Filed {
      id: String::from(id),
      tool: String::from("saga"),
      kind: String::from("sign-off"),
      title: format!("plan: step 4. Question {id}"),
      detail: String::new(),
      saga: String::from("plan"),
      at: Some(at),
    }
  }

  fn known<'a>(tab: &'a SagaTab, view: &'a View, requests: &'a [Filed]) -> Known<'a> {
    Known { tab, run: 1, view, requests, worked: None }
  }

  #[test]
  fn questions_of_every_project_stand_with_the_oldest_first() {
    let tabs = [fixtures::tab("/w/mail", "invites"), fixtures::tab("/w/reports", "print"), fixtures::tab("/w/library", "import")];
    let views = [
      asking("Invite emails", 4, "Use this wording?", "a1"),
      asking("Print layout", 8, "Repeat the headings?", "b2"),
      asking("Import history", 2, "Keep the folders?", "c3"),
    ];
    let requests = [vec![filed("a1", 300)], vec![], vec![filed("c3", 100)]];

    let found = waiting([0, 1, 2].map(|at| known(&tabs[at], &views[at], &requests[at])), NOW);

    let rows: Vec<(&str, &str)> = found.iter().map(|row| (row.title.as_str(), row.place.as_str())).collect();
    let expected = [
      ("Keep the folders?", "library / Import history / Step 2 / Waiting"),
      ("Use this wording?", "mail / Invite emails / Step 4 / Waiting"),
      ("Repeat the headings?", "reports / Print layout / Step 8 / Waiting"),
    ];
    assert_eq!(rows, expected);
  }

  #[test]
  fn a_question_the_saga_went_on_past_says_what_the_saga_does_meanwhile() {
    let tab = fixtures::tab("/w/reports", "print");
    let heads = ["running step 9 of 9\nrunning: check", "stopped at step 9 of 9, for the agent\nstop: check failed: exit status: 1, expected 0"];

    let places = heads.map(|head| waiting([known(&tab, &went_on("Print layout", "b2", head), &[])], NOW)[0].place.clone());

    assert_eq!(places, ["reports / Print layout / Step 8 / Checking step 9", "reports / Print layout / Step 8 / On step 9"]);
  }

  #[test]
  fn a_saga_that_went_on_and_asks_again_has_a_row_for_each_question() {
    let tab = fixtures::tab("/w/reports", "print");
    let status = "  waiting 8. Repeat the headings?\n  active  9. Is this layout fine?\n    stop     sign-off: Is this layout fine?\n    asks     sign-off c3\n";
    let current = "stopped at step 9 of 9, for the user\nstop: sign-off: Is this layout fine?\nmeanwhile: step 8 waits for the user: Repeat the headings? (b2)\nid: c3\nprompt: Is this layout fine?\ncheck: the user signs off\nnext: stop\n";

    let found = waiting([known(&tab, &view("Print layout", status, current), &[filed("b2", 100), filed("c3", 200)])], NOW);

    let rows: Vec<(&str, &str)> = found.iter().map(|row| (row.asked.sign_off.id.as_str(), row.place.as_str())).collect();
    assert_eq!(rows, [("b2", "reports / Print layout / Step 8 / Waiting"), ("c3", "reports / Print layout / Step 9 / Waiting")]);
  }

  #[test]
  fn the_earlier_of_two_questions_says_its_answer_waits_for_the_work_under_way() {
    let tab = fixtures::tab("/w/reports", "print");
    let status = "  waiting 7. Repeat the headings?\n  locked  8. Print it\n  active  9. Is this layout fine?\n    stop     sign-off: Is this layout fine?\n    asks     sign-off c3\n";
    let current = "stopped at step 9 of 9, for the user\nstop: sign-off: Is this layout fine?\nmeanwhile: step 7 waits for the user: Repeat the headings? (b2)\nid: c3\nprompt: Is this layout fine?\ncheck: the user signs off\nnext: stop\n";

    let found = waiting([known(&tab, &view("Print layout", status, current), &[filed("b2", 100), filed("c3", 200)])], NOW);

    let next: Vec<Option<&str>> = found.iter().map(|row| row.next.as_deref()).collect();
    assert_eq!(next, [Some("Accept goes on with: Print it, once the work under way has ended"), Some("Accept completes the saga")]);
  }

  #[test]
  fn a_saga_named_as_its_folder_is_named_once() {
    let tab = fixtures::tab("/w/saga", "user-gates");

    assert_eq!(place(&tab, "Saga", 3), "Saga / Step 3");
    assert_eq!(place(&tab, "Print layout", 3), "saga / Print layout / Step 3");
  }

  #[test]
  fn a_saga_whose_status_is_refused_shows_the_questions_it_filed() {
    let tab = fixtures::tab("/w/mail", "plan");
    let refused = View::Refused(String::from("sagas/plan.toml is not a valid saga"));
    let other = Filed {
      saga: String::from("other"),
      ..filed("e5", 50)
    };

    let found = waiting([known(&tab, &refused, &[filed("a1", 300), filed("d4", 200), other])], NOW);

    let titles: Vec<&str> = found.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["Question d4", "Question a1"]);
  }

  #[test]
  fn a_long_prompt_waits_behind_its_step_s_title() {
    let tab = fixtures::tab("/w/mail", "invites");
    let status = "  active  4. Use this wording?\n    stop     sign-off: Use this wording?\n    asks     sign-off a1\n";
    let current = "stopped at step 4 of 9, for the user\nstop: sign-off: Use this wording?\nid: a1\nprompt: Read the invitation in mail/invite.md\n  and say whether it may go out\ncheck: the user signs off\nnext: stop\n";
    let detailed = Filed {
      detail: String::from("left to the user: the tone is a matter of taste\n\n"),
      ..filed("a1", 1)
    };

    let long = waiting([known(&tab, &view("Invite emails", status, current), &[detailed])], NOW);
    let short = waiting([known(&tab, &asking("Invite emails", 4, "Use this wording?", "a1"), &[])], NOW);

    assert_eq!(
      (long[0].title.as_str(), long[0].detail.as_slice()),
      ("Use this wording?", [String::from("left to the user: the tone is a matter of taste")].as_slice())
    );
    assert!(long[0].prompt.as_deref().is_some_and(|prompt| prompt.starts_with("Read the invitation in mail/invite.md")), "{:?}", long[0].prompt);
    assert_eq!((short[0].title.as_str(), short[0].prompt.as_deref()), ("Use this wording?", None));
  }

  #[test]
  fn an_open_row_says_what_an_accept_leads_to() {
    let tab = fixtures::tab("/w/reports", "print");
    let last = "  active  9. Is this layout fine?\n    stop     sign-off: Is this layout fine?\n    asks     sign-off c3\n";
    let current = "stopped at step 9 of 9, for the user\nstop: sign-off: Is this layout fine?\nid: c3\nprompt: Is this layout fine?\ncheck: the user signs off\nnext: stop\n";
    let running = went_on("Print layout", "b2", "running step 9 of 9\nrunning: check");
    let views = [asking("Print layout", 8, "Fine?", "a1"), view("Print layout", last, current), running];

    let next = views.each_ref().map(|view| waiting([known(&tab, view, &[])], NOW)[0].next.clone());

    let expected = ["Accept goes on with: Ship it", "Accept completes the saga", "Accept goes on with: Check the layout, once the work under way has ended"];
    assert_eq!(next, expected.map(|told| Some(String::from(told))));
  }

  #[test]
  fn an_open_row_closes_once_its_question_has_changed() {
    let tab = fixtures::tab("/w/mail", "invites");
    let view = asking("Invite emails", 4, "Use this wording?", "a1");
    let found = waiting([known(&tab, &view, &[])], NOW);
    let open = found[0].asked.clone();
    let next_run = waiting([Known { run: 2, ..known(&tab, &view, &[]) }], NOW);

    assert_eq!(still_open(&found, Some(&open)), Some(open.clone()));
    assert_eq!([still_open(&next_run, Some(&open)), still_open(&[], Some(&open)), still_open(&found, None)], [None, None, None]);
    assert_eq!([toggled(None, &open), toggled(Some(&open), &open), toggled(Some(&next_run[0].asked), &open)], [Some(open.clone()), None, Some(open)]);
  }

  #[test]
  fn a_reason_names_the_rejection_it_follows_and_a_blank_one_runs_nothing() {
    assert_eq!(note_command("a1", " Too formal "), Some(fixtures::args(&["reject", "--id", "a1", "--note", "Too formal"])));
    assert_eq!([note_command("a1", ""), note_command("a1", "  ")], [None, None]);
  }

  #[test]
  fn a_rejection_says_which_saga_was_sent_back() {
    let tab = fixtures::tab("/w/mail", "invites");
    let found = waiting([known(&tab, &asking("Invite emails", 4, "Use this wording?", "a1"), &[])], NOW);

    let sent = sent_back(&found[0].asked, "Invite emails");

    assert_eq!((sent.title.as_str(), sent.place.as_str(), sent.id.as_str()), ("Invite emails sent back for changes", "mail / Step 4 / Rejected", "a1"));
  }
}

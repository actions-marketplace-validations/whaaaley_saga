use crate::approvals::{self, Known};
use crate::components::approvals::{ApprovalRow, ApprovalsInput, NoteRow, OpenRow, approvals};
use crate::components::field::Field;
use crate::components::pill::Clicked;
use crate::components::sign_off::{Pressed, SignOffButtons};
use crate::components::{agent_output, issues_sidebar};
use crate::focus::Ringed;
use crate::parse::{self, View};
use crate::sign_off::{self, Answer, Opened};
use crate::style::AMBER;
use crate::{Project, SagaWindow, epoch_millis, project_facts, questions, screens, sign_off_facts};
use gpui::{AnyElement, AppContext, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, px};
use std::rc::Rc;

/// What a pane over the edge of a narrow window leaves of what lies under it.
const LEAVES: f32 = 80.;

/// The least a list keeps beside the pane.
const LIST_ROOM: f32 = 320.;

const NOTE_LABELS: (&str, &str) = ("Dismiss", "Add note");

impl SagaWindow {
  pub(crate) fn issues_shown(&self, window_width: f32) -> bool {
    let width = issues_sidebar::ISSUES_SIDEBAR_WIDTH;
    window_width >= width + LIST_ROOM && agent_output::issues_fit(window_width, width, (self.issues_open, self.sidebar_open && self.sidebar_available()))
  }

  pub(crate) fn pane_lies_over(&self, window_width: f32) -> bool {
    self.pane_over && !self.issues_shown(window_width) && self.shown_tab().is_some()
  }

  pub(crate) fn pane_width(&self, window_width: f32) -> f32 {
    let width = issues_sidebar::ISSUES_SIDEBAR_WIDTH;
    if self.issues_shown(window_width) { width } else { width.min(window_width - LEAVES) }
  }

  pub(crate) fn toggle_issues(&mut self, window: &Window, cx: &mut Context<Self>) {
    if self.on_log {
      return;
    }
    let width = self.content_width(window);
    if self.pane_lies_over(width) {
      self.pane_over = false;
    } else if self.issues_shown(width) {
      self.issues_open = false;
    } else {
      self.issues_open = true;
      self.pane_over = !self.issues_shown(width);
    }
    cx.notify();
  }

  /// The pane over the left edge, with all beside it closing it at a click.
  pub(crate) fn pane_over_edge(&self, pane: AnyElement, window_width: f32, cx: &mut Context<Self>) -> AnyElement {
    let beside = div().id("beside-pane").debug_selector(|| String::from("beside-pane")).absolute().inset_0().occlude().on_click(cx.listener(|this, _, _, cx| {
      this.pane_over = false;
      cx.notify();
    }));
    let pane = div().absolute().top_0().bottom_0().left_0().w(px(self.pane_width(window_width))).occlude().shadow_lg().child(pane);
    div().absolute().inset_0().child(beside).child(pane).into_any_element()
  }

  pub(crate) fn read_approvals(&mut self) {
    let now = epoch_millis();
    let known = self.listing.iter().filter_map(|(tab, _)| {
      let state = self.states.get(tab)?;
      Some(Known {
        tab,
        run: self.runs.get(tab).copied().unwrap_or_default(),
        view: state.view.as_ref()?,
        requests: self.others.get(&tab.project).map_or(&[], Vec::as_slice),
        worked: state.worked,
      })
    });
    self.waiting = approvals::waiting(known, now);
    self.open_approval = approvals::still_open(&self.waiting, self.open_approval.as_ref());
  }

  /// The stops of the focus ring in the pane, from top to bottom.
  pub(crate) fn pane_order(&self) -> Vec<Ringed> {
    if !self.pane_shown {
      return Vec::new();
    }
    let note = self.sent_back.iter().flat_map(|_| [Ringed::Reason, Ringed::Note(true), Ringed::Note(false)]);
    let rows = self.waiting.iter().flat_map(|approval| {
      let asked = &approval.asked;
      let open = self.open_approval.as_ref() == Some(asked);
      let buttons = [true, false].map(|accept| Ringed::Approve(asked.clone(), accept));
      std::iter::once(Ringed::Approval(asked.clone())).chain(buttons.into_iter().filter(move |_| open))
    });
    note.chain(rows).collect()
  }

  fn row_of(&self, asked: &Opened) -> Option<usize> {
    let index = self.waiting.iter().position(|approval| approval.asked == *asked)?;
    Some(index + usize::from(self.sent_back.is_some()))
  }

  /// Takes the keyboard to or from the field as the ring moves, and scrolls the ringed row into view.
  pub(crate) fn follow_ring(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let reason = self.reason.as_ref().map(|reason| reason.read(cx).focus.clone());
    match (&self.ring, reason) {
      (Some(Ringed::Reason), Some(reason)) => window.focus(&reason, cx),
      _ if self.writing => window.focus(&self.focus, cx),
      _ => {}
    }
    let index = match &self.ring {
      Some(Ringed::Approval(asked) | Ringed::Approve(asked, _)) => self.row_of(asked),
      Some(Ringed::Reason | Ringed::Note(_)) => Some(0),
      _ => None,
    };
    index.into_iter().for_each(|index| self.approval_scroll.show(index));
  }

  /// Hands the keyboard over as the pane and its field come and go. A hidden pane holds neither it nor the ring.
  pub(crate) fn meet_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let width = self.content_width(window);
    self.pane_shown = !self.on_log && self.shown_tab().is_some() && (self.issues_shown(width) || self.pane_lies_over(width));
    self.writing = self.reason.as_ref().is_some_and(|reason| reason.read(cx).focus.is_focused(window));
    if !self.pane_shown {
      let kept = std::mem::take(&mut self.writing) || self.focus_next.is_some();
      self.focus_next = kept.then(|| self.focus.clone());
    }
    if let Some(focus) = self.focus_next.take() {
      cx.on_next_frame(window, move |_, window, cx| window.focus(&focus, cx));
    }
    if self.writing {
      self.ring = Some(Ringed::Reason);
    } else {
      self.ring.take_if(|ring| *ring == Ringed::Reason);
    }
  }

  /// Leaves what the pane has open, the innermost first.
  pub(crate) fn leave_pane(&mut self) {
    if self.writing {
      self.focus_next = Some(self.focus.clone());
      self.writing = false;
      self.ring = None;
    } else if self.open_approval.take().is_none() {
      self.pane_over = false;
    }
  }

  pub(crate) fn toggle_approval(&mut self, asked: &Opened, cx: &mut Context<Self>) {
    self.open_approval = approvals::toggled(self.open_approval.as_ref(), asked);
    self.approval_change = None;
    if self.open_approval.is_some() {
      let asker = questions::Asker::Run { tab: asked.tab.clone(), run: asked.run };
      self.met.add(asker, &asked.sign_off.id);
      self.unopened.retain(|missed| missed.id != asked.sign_off.id);
      self.row_of(asked).into_iter().for_each(|index| self.approval_scroll.show(index));
      self.read_change(asked.clone(), cx);
    } else {
      self.open_new_sign_off(cx);
    }
    cx.notify();
  }

  fn read_change(&self, asked: Opened, cx: &mut Context<Self>) {
    let project = asked.tab.project.clone();
    cx.spawn(async move |this, cx| {
      let (changed, _, _) = cx.background_executor().spawn(async move { project_facts(&project) }).await;
      let _ = this.update(cx, |this, cx| {
        if this.open_approval.as_ref() == Some(&asked) {
          this.approval_change = changed;
          cx.notify();
        }
      });
    })
    .detach();
  }

  pub(crate) fn press_approval(&mut self, asked: Opened, accept: bool, cx: &mut Context<Self>) {
    let Some(at) = self.waiting.iter().position(|approval| approval.asked == asked) else { return };
    if self.busy.contains_key(&asked.tab) {
      return;
    }
    let next = self.waiting.iter().skip(at + 1).chain(self.waiting.iter().take(at)).next();
    self.ring = self.ring.take().and(next).map(|next| Ringed::Approval(next.asked.clone()));
    let sent = (!accept).then(|| approvals::sent_back(&asked, &self.saga_name(&asked.tab)));
    let then = move |this: &mut SagaWindow, cx: &mut Context<SagaWindow>| sent.into_iter().for_each(|sent| this.ask_reason(sent, cx));
    self.press_then(asked.tab, asked.sign_off, Answer::pressed(accept), then, cx);
  }

  fn ask_reason(&mut self, sent: approvals::SentBack, cx: &mut Context<Self>) {
    let reason = cx.new(|cx| Field::new("Optional reason", cx));
    if !self.dialog_open() {
      self.focus_next = Some(reason.read(cx).focus.clone());
    }
    self.reason = Some(reason);
    self.sent_back = Some(sent);
    self.approval_scroll.show(0);
  }

  fn end_reason(&mut self) {
    self.sent_back = None;
    self.reason = None;
    if std::mem::take(&mut self.writing) || matches!(self.ring, Some(Ringed::Note(_))) {
      self.ring = None;
      self.focus_next = Some(self.focus.clone());
    }
  }

  /// Adds the reason to the rejection it follows, or leaves it at that.
  pub(crate) fn press_note(&mut self, add: bool, cx: &mut Context<Self>) {
    let Some(sent) = self.sent_back.clone().filter(|sent| !sent.busy) else { return };
    cx.notify();
    if !add {
      return self.end_reason();
    }
    let typed = self.reason.as_ref().map(|reason| reason.read(cx).text().to_string()).unwrap_or_default();
    let Some(command) = approvals::note_command(&sent.id, &typed) else { return };
    self.sent_back.iter_mut().for_each(|sent| sent.busy = true);
    let (sagas, project) = (self.sagas.clone(), sent.tab.project.clone());
    cx.spawn(async move |this, cx| {
      let run = async move { parse::run_with_input(&sagas, &project, &command, None) };
      let result = cx.background_executor().spawn(run).await;
      let _ = this.update(cx, |this, cx| {
        let failure = sign_off::button_failure(&result);
        if let Some(failure) = &failure {
          this.failed(NOTE_LABELS.1, "saga", &sent.tab.project, failure);
        }
        let stands = this.sent_back.as_ref().is_some_and(|now| now.id == sent.id);
        match failure {
          None if stands => this.end_reason(),
          _ => this.sent_back.iter_mut().for_each(|now| now.busy &= !stands),
        }
        cx.notify();
      });
    })
    .detach();
  }

  fn note_row(&self, window: &gpui::Entity<SagaWindow>) -> Option<NoteRow> {
    let (sent, reason) = self.sent_back.as_ref().zip(self.reason.clone())?;
    let entity = window.clone();
    let on_press: Pressed = Rc::new(move |add, _, cx| entity.update(cx, |this, cx| this.press_note(add, cx)));
    let ringed = match self.ring {
      Some(Ringed::Note(add)) => Some(add),
      _ => None,
    };
    Some(NoteRow {
      title: sent.title.clone(),
      place: sent.place.clone(),
      field: reason.into_any_element(),
      writing: self.writing,
      buttons: SignOffButtons {
        busy: sent.busy,
        on_press,
        labels: NOTE_LABELS,
        row: Some(usize::MAX / 8),
        accent: AMBER,
        ringed,
      },
    })
  }

  fn open_row(&self, approval: &approvals::Approval, window: &gpui::Entity<SagaWindow>) -> OpenRow {
    let asked = approval.asked.clone();
    let (tab, number) = (&asked.tab, asked.sign_off.number);
    let state = self.states.get(tab);
    let reviews = match state {
      Some(Project { view: Some(View::Saga { status, .. }), .. }) => sign_off_facts::chapter_of(&status.chapters, number).and_then(|(chapter, _)| sign_off_facts::reviews(&status.chapters, chapter)),
      _ => None,
    };
    let facts: Vec<String> = self
      .approval_change
      .iter()
      .map(|changed| format!("{} changed", changed))
      .chain(reviews.map(|reviews| format!("Reviews: {}", reviews)))
      .collect();
    let listed = state
      .and_then(|state| state.screens.iter().find(|(shown, screens)| *shown == number && !screens.is_empty()))
      .map(|(_, screens)| screens.clone());
    let pictures = listed.map(|listed| {
      let (entity, of) = (window.clone(), tab.clone());
      screens::screens_strip(number, &listed, Rc::new(move |place, _, cx| entity.update(cx, |this, cx| this.open_screen_of(&of, number, place, cx))))
    });
    let ringed = match &self.ring {
      Some(Ringed::Approve(ringed, accept)) if *ringed == asked => Some(*accept),
      _ => None,
    };
    let (entity, busy) = (window.clone(), self.busy.contains_key(tab));
    let on_press: Pressed = Rc::new(move |accept, _, cx| entity.update(cx, |this, cx| this.press_approval(asked.clone(), accept, cx)));
    OpenRow {
      prompt: approval.prompt.clone(),
      detail: approval.detail.clone(),
      facts: (!facts.is_empty()).then(|| facts.join(" / ")),
      next: approval.next.clone(),
      screens: pictures,
      buttons: SignOffButtons {
        busy,
        on_press,
        labels: sign_off::LABELS,
        row: Some(usize::MAX / 8 + 1),
        accent: AMBER,
        ringed,
      },
    }
  }

  pub(crate) fn approvals_part(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let window = cx.entity();
    let row = |approval: &approvals::Approval| {
      let (entity, asked) = (window.clone(), approval.asked.clone());
      let on_press: Clicked = Rc::new(move |_, _, cx| entity.update(cx, |this, cx| this.toggle_approval(&asked, cx)));
      ApprovalRow {
        title: approval.title.clone(),
        place: approval.place.clone(),
        ringed: matches!(&self.ring, Some(Ringed::Approval(ringed)) if *ringed == approval.asked),
        open: (self.open_approval.as_ref() == Some(&approval.asked)).then(|| self.open_row(approval, &window)),
        on_press,
      }
    };
    let input = ApprovalsInput {
      note: self.note_row(&window),
      rows: self.waiting.iter().map(row).collect(),
    };
    approvals(input, &self.approval_scroll)
  }
}

use crate::format::saga::{Check, Saga};
use crate::gates::check::EXPECTED;
use crate::gates::findings;
use crate::gates::outcome::Answer;
use crate::progression::answers;
pub(crate) use crate::progression::answers::{asking_again, noted, noted_aside, uncapped};
pub(crate) use crate::progression::editing::{shared_edit, take, taken};
pub(crate) use crate::progression::moving::onto_copy;
use crate::progression::next::{self, Count, Settled, Verdict};
pub(crate) use crate::progression::next::{Decision, Ready, Stop};
use crate::progression::passing;
use crate::progression::point;
use crate::progression::progress;
pub(crate) use crate::progression::progress::{breaks, index_of, is_skipped, is_worked_past, left_waiting, passed_by, pending, place_of, settle, settle_for, since, why_skipped, with_attempt, with_phase, without_attempt};
use crate::progression::types::{Active, Aside, Attempt, Finding, Reply, State, Stopped};
use crate::requests::question;
use saga_format::finding::marked;

pub(crate) enum Event {
  Begin,
  Asked { answer: Answer, cap: usize },
  Checked { answer: Answer, cap: usize },
  Reviewed { answer: Answer, cap: usize },
  Accepted,
  Rejected { about: String, reason: String, answers: usize },
}

impl From<Reply> for Event {
  fn from(reply: Reply) -> Event {
    match reply {
      Reply::Accepted => Event::Accepted,
      Reply::Rejected { about, reason, answers } => Event::Rejected { about, reason, answers },
    }
  }
}

pub(crate) struct Applied {
  pub(crate) state: State,
  pub(crate) line: String,
  pub(crate) events: Vec<String>,
}

pub(crate) struct Progression<'a> {
  saga: &'a Saga,
  state: State,
}

impl<'a> Progression<'a> {
  pub(crate) fn new(saga: &'a Saga, state: State) -> Self {
    Progression { saga, state }
  }

  pub(crate) fn decide(&self, now: u64) -> Decision {
    next::decide(next::facts(self.saga, &self.state, now))
  }

  pub(crate) fn apply(self, event: Event) -> anyhow::Result<Applied> {
    let Progression { saga, state } = self;
    match event {
      Event::Begin => {
        let state = progress::open_next(saga, answers::answered(state));
        let (state, events) = asked(saga, state);
        Ok(Applied { events, ..silent(state) })
      }
      Event::Asked { answer, cap } => answered(saga, state, answer, cap),
      Event::Checked { answer, cap } => checked(saga, State { refused: None, ..state }, answer, cap),
      Event::Reviewed { answer, cap } => reviewed(saga, State { refused: None, ..state }, answer, cap),
      Event::Accepted => Ok(moved(saga, passing::pass_answered(saga, answers::answered(state)))),
      Event::Rejected { about, reason, answers } => Ok(user_rejected(saga, state, (&about, answers), &reason)),
    }
  }
}

fn silent(state: State) -> Applied {
  Applied {
    state,
    line: String::new(),
    events: Vec::new(),
  }
}

fn moved(saga: &Saga, passed: Applied) -> Applied {
  let (state, went_on) = in_turn(saga, passed.state);
  let (state, reached) = point::looked_at(saga, state);
  let mut events = passed.events;
  events.extend(went_on);
  let end = if state.complete() { events.len().saturating_sub(1) } else { events.len() };
  events.splice(end..end, reached);
  if state.paused.is_some() {
    return Applied { state, events, ..passed };
  }
  let (state, asks) = asked(saga, state);
  events.extend(asks.into_iter().filter(|_| state.reply.is_none()));
  Applied { state, events, ..passed }
}

fn user_rejected(saga: &Saga, state: State, question: (&str, usize), reason: &str) -> Applied {
  let number = state.at(saga) + 1;
  Applied {
    line: format!("rejected step {}: {}", number, reason),
    events: vec![format!("Rejected by the user on step {}: {}", number, reason)],
    state: answers::rejected(saga, state, question, reason),
  }
}

fn told(saga: &Saga, state: &State, why: &str) -> String {
  let first = first_line(why);
  let chapter = &saga.chapter[state.at(saga)];
  let working = state.fixing().and_then(|fix| chapter.steps.get(fix)).unwrap_or(chapter);
  if let Some(run) = working.check.run()
    && first.ends_with(EXPECTED)
  {
    let last = why.split_once('\n').and_then(|(_, printed)| printed.lines().map(str::trim).rfind(|line| !line.is_empty()));
    return last.map_or_else(|| format!("`{}` ({})", first_line(run), first), |last| format!("{} ({})", last, first));
  }
  String::from(first)
}

fn first_line(why: &str) -> &str {
  why.lines().next().unwrap_or_default()
}

fn counting(state: &State, cap: usize) -> Count {
  Count {
    failures: state.failures(),
    counted: state.running().as_ref().is_some_and(|attempt| attempt.counted),
    cap,
  }
}

fn not_yet(saga: &Saga, state: State, why: String, told: &str, count: Count) -> Applied {
  let number = state.at(saga) + 1;
  let capped = next::settle(Verdict::Reject, count, None, 0) == Settled::Cap;
  let waits = capped.then(|| stuck(number, &question::failed_times(count.after(), told)));
  Applied {
    line: format!("not yet: {}", why),
    events: std::iter::once(format!("Check failed on step {}: {}", number, told)).chain(waits).collect(),
    state: stopped(state, count.after(), if capped { Stopped::Capped { why } } else { Stopped::Failed { why } }),
  }
}

fn answered(saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Applied> {
  Ok(match answer {
    Answer::Nothing => moved(saga, passing::skip_active(saga, state)),
    Answer::Approve => {
      let (state, events) = past_when(saga, state);
      Applied { events, ..silent(state) }
    }
    refused => {
      let (_, why) = next::verdict_of(refused, true)?;
      let count = counting(&state, cap);
      let told = String::from(first_line(&why));
      not_yet(saga, state, why, &told, count)
    }
  })
}

/// Past what stood before the step: on to the next such thing, or to the step itself.
pub(crate) fn past_when(saga: &Saga, state: State) -> (State, Vec<String>) {
  let chapter = saga.chapter.get(state.at(saga));
  let mut state = progress::cleared(state);
  for active in state.active.iter_mut() {
    progress::ask_on(progress::whens_of(chapter), active);
  }
  asked(saga, state)
}

fn checked(saga: &Saga, mut state: State, answer: Answer, cap: usize) -> anyhow::Result<Applied> {
  let chapter = &saga.chapter[state.at(saga)];
  let (verdict, why) = next::verdict_of(answer, false)?;
  let count = counting(&state, cap);
  Ok(match next::settle(verdict, count, state.fixing(), chapter.steps.len()) {
    Settled::NextFix(fixing) => {
      let line = format!("passed fix {}", state.fixing().unwrap_or_default() + 1);
      for active in state.active.iter_mut() {
        progress::on_fix(saga, active, fixing);
        active.stopped = None;
      }
      Applied { state, line, events: Vec::new() }
    }
    Settled::Pass => moved(saga, passing::pass_active(saga, state)),
    Settled::Cap | Settled::Fail | Settled::Escalate => {
      let told = told(saga, &state, &why);
      let working = state.fixing().and_then(|fix| chapter.steps.get(fix)).unwrap_or(chapter);
      let built = matches!(working.check, Check::Build { .. });
      state.active.iter_mut().for_each(|active| active.failed = built.then(|| why.clone()));
      not_yet(saga, state, why, &told, count)
    }
  })
}

pub(crate) fn asked(saga: &Saga, state: State) -> (State, Vec<String>) {
  if state.stopped().is_some() || !progress::asks_user(saga, &state) {
    return (state, Vec::new());
  }
  let index = state.at(saga);
  let failures = state.failures();
  let event = format!("Step {} waits for the user: sign-off: {}", index + 1, saga.chapter[index].title);
  (stopped(state, failures, Stopped::SignOff), vec![event])
}

/// Takes up the reply the user gave while the saga went on. A rejection counts as findings nobody has read, so the next run shows it before it asks again.
pub(crate) fn taken_up(saga: &Saga, state: &State) -> anyhow::Result<Option<Applied>> {
  let Some(reply) = state.reply.clone() else { return Ok(None) };
  let unshown = matches!(reply, Reply::Rejected { .. });
  let state = State { reply: None, unshown, ..state.clone() };
  Progression::new(saga, state).apply(Event::from(reply)).map(Some)
}

/// Past a question of the user: takes up the reply they gave while the saga went on, or else goes on with a chapter that needs nothing from it.
pub(crate) fn past_question(saga: &Saga, state: &State) -> anyhow::Result<Option<Applied>> {
  if let Some(mut applied) = taken_up(saga, state)? {
    applied.events.extend(pause_event(saga, &applied.state));
    return Ok(Some(applied));
  }
  let asking = state.at(saga) + 1;
  Ok(progress::go_past(saga, state.clone()).map(|state| {
    let gone_on = format!("Went on to step {} while step {} waits for the user", state.at(saga) + 1, asking);
    let (state, asks) = asked(saga, state);
    Applied {
      events: std::iter::once(gone_on).chain(asks).collect(),
      ..silent(state)
    }
  }))
}

pub(crate) fn step_of(saga: &Saga, aside: &Active) -> usize {
  index_of(saga, &aside.entry, aside.inner).unwrap_or_default() + 1
}

/// Goes on with the work an edit put before the chapter under way, which waits its turn from then on.
pub(crate) fn in_turn(saga: &Saga, state: State) -> (State, Option<String>) {
  let step = state.at(saga) + 1;
  let state = progress::put_off(saga, state);
  let now = state.at(saga) + 1;
  let went_on = (now != step).then(|| format!("Went on to step {} while step {} waits its turn", now, step));
  (state, went_on)
}

/// Keeps the user's reply to a question the saga went on past, until the chapter it went on with has ended.
pub(crate) fn replied(saga: &Saga, state: State, reply: Reply) -> Applied {
  let step = state.aside.as_ref().map_or(0, |aside| step_of(saga, &aside.active));
  let said = match &reply {
    Reply::Accepted => format!("accepted step {}", step),
    Reply::Rejected { reason, .. } => format!("rejected step {}: {}", step, reason),
  };
  let aside = state.aside.map(|aside| Aside { reply: Some(reply), ..aside });
  let line = format!("{}, taken up once this chapter ends", said);
  let event = format!("Answered by the user: {}", said);
  Applied {
    state: State { aside, ..state },
    line,
    events: vec![event],
  }
}

fn stuck(number: usize, why: &str) -> String {
  format!("Step {} is stuck: {}", number, why)
}

pub(crate) fn closing_event(saga: &Saga, state: &State) -> Option<String> {
  let closes = state.fixing().is_none() && state.findings().iter().any(|finding| !finding.answered);
  closes.then(|| format!("Findings answered on step {}", state.at(saga) + 1))
}

/// How the history says that a review rejected, before the step's number.
pub(crate) const REJECTED: &str = "Review rejected on step ";

/// How the history says that a pause took hold, before the step's number.
pub(crate) const PAUSED: &str = "Paused at step ";

pub(crate) fn pause_event(saga: &Saga, state: &State) -> Option<String> {
  let pauses = state.paused.is_some() && state.running().is_none() && !state.complete();
  pauses.then(|| format!("{}{}", PAUSED, state.at(saga) + 1))
}

fn stopped(mut state: State, failures: usize, stop: Stopped) -> State {
  let at_stop = |active| Active { failures, stopped: Some(stop), ..active };
  state.active = state.active.map(at_stop);
  state
}

pub(crate) fn left_to_user(saga: &Saga, state: State, why: &str) -> (State, Vec<String>) {
  let mut state = progress::keep_findings(state);
  let why = why.split_whitespace().collect::<Vec<&str>>().join(" ");
  for active in state.active.iter_mut() {
    active.failures = 0;
    active.stopped = None;
    active.left = Some(why.clone());
  }
  asked(saga, state)
}

pub(crate) const APPROVED_FOR_THE_USER: &str = " (approved for the user)";

fn approved(saga: &Saga, state: State, for_user: bool) -> Applied {
  let mut applied = moved(saga, passing::pass_active(saga, state));
  if let Some(passed) = applied.events.first_mut().filter(|_| for_user) {
    passed.push_str(APPROVED_FOR_THE_USER);
  }
  applied
}

fn reviewed(saga: &Saga, state: State, answer: Answer, cap: usize) -> anyhow::Result<Applied> {
  let chapter = &saga.chapter[state.at(saga)];
  let number = state.at(saga) + 1;
  let found = if let Answer::Found(findings) = &answer { findings.clone() } else { Vec::new() };
  let (verdict, text) = match next::verdict_of(answer, true)? {
    (Verdict::Reject, text) if chapter.by_user && text == findings::TIMED_OUT => (Verdict::Escalate, text),
    judged => judged,
  };
  let count = Count {
    failures: state.failures(),
    counted: true,
    cap,
  };
  let line = format!("not yet: {}", text);
  let settled = next::settle(verdict, count, None, chapter.steps.len());
  Ok(match settled {
    Settled::Pass | Settled::NextFix(_) => approved(saga, state, chapter.by_user),
    Settled::Escalate if chapter.by_user => {
      let (state, events) = left_to_user(saga, progress::keep_last_round(progress::keep_findings(state)), &text);
      Applied { state, line, events }
    }
    Settled::Escalate => Applied {
      line,
      events: vec![stuck(number, &text)],
      state: stopped(progress::keep_last_round(progress::keep_findings(state)), count.failures, Stopped::Escalated { reason: text }),
    },
    Settled::Cap | Settled::Fail => {
      let capped = settled == Settled::Cap;
      let mut rejected = progress::keep_findings(state);
      let why = format!("review rejected: {}", found.first().map_or(&text, |finding| &finding.text));
      let said = if found.is_empty() {
        text.clone()
      } else {
        next::numbered(found.iter().map(|finding| marked(finding.marks, &finding.text)))
      };
      let findings = if found.is_empty() { vec![Finding::said(text)] } else { found };
      for active in rejected.active.iter_mut() {
        active.findings = findings.clone();
        active.judged = active.running.as_ref().map(|attempt| attempt.judged.clone()).unwrap_or_default();
        active.rejected += 1;
        if !capped && !chapter.steps.is_empty() {
          progress::on_fix(saga, active, Some(0));
          active.fixes = chapter.steps.iter().map(|fix| fix.title.clone()).collect();
        }
      }
      let raised = format!("{}{}: {}", REJECTED, number, said);
      if capped && chapter.by_user {
        let (state, events) = left_to_user(saga, rejected, &question::failed_times(count.after(), &why));
        let events = std::iter::once(raised).chain(events).collect();
        return Ok(Applied { state, line, events });
      }
      let waits = capped.then(|| stuck(number, &question::failed_times(count.after(), &why)));
      let stop = if capped { Stopped::Capped { why } } else { Stopped::Rejected { by_user: false } };
      Applied {
        line,
        state: stopped(rejected, count.after(), stop),
        events: std::iter::once(raised).chain(waits).collect(),
      }
    }
  })
}

pub(crate) fn fresh() -> State {
  State::default()
}

pub(crate) fn started(mut state: State, attempt: Attempt) -> State {
  state.attempts = attempt.number;
  state.active = state.active.map(|active| Active { running: Some(attempt), ..active });
  state
}

/// The user pauses the saga. One already paused keeps the time it was paused at.
pub(crate) fn paused(state: State) -> State {
  let paused = state.paused.or_else(|| Some(lib::process::now_millis()));
  State { paused, ..state }
}

/// The user lets a paused saga go on. It counts as an answer, so a driver wakes the agent even for a stop it reported before.
pub(crate) fn resumed(state: State) -> State {
  State {
    paused: None,
    answers: state.answers + 1,
    ..state
  }
}

pub(crate) fn review_begun(mut state: State) -> State {
  for active in state.active.iter_mut() {
    active.stopped = None;
    active.reviewed = true;
    active.findings.iter_mut().for_each(|finding| finding.answered = true);
  }
  state
}

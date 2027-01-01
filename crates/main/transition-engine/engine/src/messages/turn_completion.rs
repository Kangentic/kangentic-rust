//! Waiting for an agent to finish its turn.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, ready};
use kangentic_activity_tracking::TimerId;
use kangentic_shared_types::ActivityState;
use serde::Serialize;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::main_thread::{Listening, MainThread};
use crate::messages::paint_give_up::PAINT_GIVE_UP;
use crate::short;

/// Told a session and what it does now.
pub type ActivityListener = Rc<dyn Fn(&str, ActivityState)>;
/// Told a session.
pub type SessionListener = Rc<dyn Fn(&str)>;

/// What a wait for a turn's end asks of the session manager.
pub trait TurnSessions {
    /// `getActivityCache()[sessionId]`
    fn activity(&self, session_id: &str) -> Option<ActivityState>;

    /// `isTurnHeldByBackgroundWork`: the agent is done, and only waits for what it left running.
    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool;

    /// Tells every session's `activity` events, until the answer is dropped. So do the ones below.
    fn on_activity(&self, listener: ActivityListener) -> Listening;

    /// `output-seen`
    fn on_output_seen(&self, listener: SessionListener) -> Listening;

    /// `exit`
    fn on_exit(&self, listener: SessionListener) -> Listening;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnCompletion {
    Completed,
    Timeout,
    Exited,
    Aborted,
}

impl TurnCompletion {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Timeout => "timeout",
            Self::Exited => "exited",
            Self::Aborted => "aborted",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TurnCompletionOptions {
    /// How long the terminal has to draw nothing.
    pub quiet: Duration,
    pub timeout: Duration,
    pub signal: CancellationToken,
    /// Whether an agent that only waits for its background work counts as done.
    pub accept_held: bool,
    /// How long an agent may be done and still draw, before its turn counts as over all the same.
    pub idle_without_quiet: Option<Duration>,
}

impl Default for TurnCompletionOptions {
    fn default() -> Self {
        Self {
            quiet: Duration::from_millis(1_500),
            timeout: PAINT_GIVE_UP,
            signal: CancellationToken::new(),
            accept_held: false,
            idle_without_quiet: None,
        }
    }
}

struct Turn {
    activity: Option<ActivityState>,
    last_output_at: f64,
    complete_since: Option<f64>,
}

enum Verdict {
    Over,
    /// Nothing but an event changes it.
    Working,
    CheckIn(Duration),
}

/// One wait. An event decides it while it is told, so the first one wins, however late the waiting code runs.
struct Wait {
    main: MainThread,
    sessions: Rc<dyn TurnSessions>,
    session_id: String,
    options: TurnCompletionOptions,
    turn: RefCell<Turn>,
    quiet_timer: Cell<Option<TimerId>>,
    hard_timer: Cell<Option<TimerId>>,
    listening: Cell<Option<[Listening; 3]>>,
    /// `None` once the wait is over.
    answer: RefCell<Option<oneshot::Sender<TurnCompletion>>>,
}

/// Waits until the agent is idle and its terminal quiet. It listens from this call on, and not from the first
/// poll.
#[must_use]
pub fn wait_for_turn_completion(
    main: &MainThread,
    sessions: &Rc<dyn TurnSessions>,
    session_id: &str,
    options: TurnCompletionOptions,
) -> LocalBoxFuture<'static, TurnCompletion> {
    if options.signal.is_cancelled() {
        return Box::pin(ready(TurnCompletion::Aborted));
    }
    let (answer, answered) = oneshot::channel();
    let wait = Rc::new(Wait {
        main: main.clone(),
        sessions: Rc::clone(sessions),
        session_id: session_id.to_owned(),
        turn: RefCell::new(Turn {
            activity: sessions.activity(session_id),
            last_output_at: main.timers.now_ms(),
            complete_since: None,
        }),
        quiet_timer: Cell::default(),
        hard_timer: Cell::default(),
        listening: Cell::default(),
        answer: RefCell::new(Some(answer)),
        options,
    });
    wait.listening.set(Some(wait.listen()));
    let hard_timer = wait.after(wait.options.timeout, |wait| {
        wait.finish(TurnCompletion::Timeout)
    });
    wait.hard_timer.set(Some(hard_timer));
    wait.evaluate();
    Box::pin(async move {
        tokio::select! {
            biased;
            answer = answered => answer.unwrap_or(TurnCompletion::Aborted),
            () = wait.options.signal.cancelled() => TurnCompletion::Aborted,
        }
    })
}

impl Wait {
    fn finish(&self, result: TurnCompletion) {
        let Some(answer) = self.answer.take() else {
            return;
        };
        self.let_go();
        // A cancel that came before this event was the first.
        let is_aborted = self.options.signal.is_cancelled();
        let result = if is_aborted {
            TurnCompletion::Aborted
        } else {
            result
        };
        // Nobody waits any more when this fails.
        let _ = answer.send(result);
    }

    fn let_go(&self) {
        drop(self.listening.take());
        for timer in [&self.quiet_timer, &self.hard_timer] {
            self.clear(timer);
        }
    }

    fn clear(&self, timer: &Cell<Option<TimerId>>) {
        if let Some(timer) = timer.take() {
            self.main.timers.clear(timer);
        }
    }

    fn after(self: &Rc<Self>, delay: Duration, work: impl FnOnce(&Rc<Self>) + 'static) -> TimerId {
        let this = Rc::downgrade(self);
        self.main.timers.after(delay, move || {
            if let Some(this) = this.upgrade() {
                work(&this);
            }
        })
    }

    fn evaluate(self: &Rc<Self>) {
        if self.answer.borrow().is_none() {
            return;
        }
        self.clear(&self.quiet_timer);
        let now = self.main.timers.now_ms();
        let verdict =
            self.turn
                .borrow_mut()
                .verdict(now, &self.options, &*self.sessions, &self.session_id);
        match verdict {
            Verdict::Over => self.finish(TurnCompletion::Completed),
            Verdict::Working => {}
            Verdict::CheckIn(delay) => {
                let check = self.after(delay, Self::evaluate);
                self.quiet_timer.set(Some(check));
            }
        }
    }

    fn listen(self: &Rc<Self>) -> [Listening; 3] {
        let only_this = |work: fn(&Rc<Self>)| -> SessionListener {
            let this = Rc::downgrade(self);
            Rc::new(move |of_session| {
                if let Some(this) = this.upgrade().filter(|this| of_session == this.session_id) {
                    work(&this);
                }
            })
        };
        let this = Rc::downgrade(self);
        let on_activity: ActivityListener = Rc::new(move |of_session, state| {
            if let Some(this) = this.upgrade().filter(|this| of_session == this.session_id) {
                this.turn.borrow_mut().activity = Some(state);
                this.evaluate();
            }
        });
        [
            self.sessions.on_activity(on_activity),
            self.sessions.on_output_seen(only_this(|this| {
                this.turn.borrow_mut().last_output_at = this.main.timers.now_ms();
                this.evaluate();
            })),
            self.sessions
                .on_exit(only_this(|this| this.finish(TurnCompletion::Exited))),
        ]
    }
}

impl Drop for Wait {
    fn drop(&mut self) {
        self.let_go();
    }
}

impl Turn {
    fn verdict(
        &mut self,
        now: f64,
        options: &TurnCompletionOptions,
        sessions: &dyn TurnSessions,
        session_id: &str,
    ) -> Verdict {
        let is_complete = self.activity == Some(ActivityState::Idle)
            || (options.accept_held && sessions.is_turn_held_by_background_work(session_id));
        if !is_complete {
            self.complete_since = None;
            return Verdict::Working;
        }
        let complete_since = *self.complete_since.get_or_insert(now);
        let quiet_for = now - self.last_output_at;
        let quiet = options.quiet.as_secs_f64() * 1000.0;
        if quiet_for >= quiet {
            return Verdict::Over;
        }
        let mut next_check = quiet - quiet_for;
        if let Some(give_up) = options.idle_without_quiet {
            let give_up = give_up.as_secs_f64() * 1000.0;
            let complete_for = now - complete_since;
            if complete_for >= give_up {
                tracing::warn!(
                    "[turn-completion] Session {} has been idle {}s with its terminal still painting, so its turn is taken as over.",
                    short(session_id),
                    (complete_for / 1000.0).round()
                );
                return Verdict::Over;
            }
            next_check = next_check.min(give_up - complete_for);
        }
        Verdict::CheckIn(Duration::from_secs_f64(next_check / 1000.0))
    }
}

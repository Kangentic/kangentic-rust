//! Waiting for an agent to finish its turn.

use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_types::ActivityState;
use serde::Serialize;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::main_thread::{Listening, MainThread};
use crate::paint_give_up::PAINT_GIVE_UP;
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

enum Seen {
    Activity(ActivityState),
    /// The terminal drew something at this time.
    Output(f64),
    Exit,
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
    let mut turn = Turn {
        activity: sessions.activity(session_id),
        last_output_at: main.timers.now_ms(),
        complete_since: None,
    };
    let (tell, mut events) = mpsc::unbounded_channel();
    let listening = listen(main, sessions, session_id, &tell);
    let ran_out = main.sleep(options.timeout);
    let (main, sessions, session_id) = (main.clone(), Rc::clone(sessions), session_id.to_owned());
    Box::pin(async move {
        // The channel stays open while the listeners have it.
        let _listening = (listening, tell);
        tokio::pin!(ran_out);
        loop {
            let verdict = turn.verdict(main.timers.now_ms(), &options, &*sessions, &session_id);
            let next_check = match verdict {
                Verdict::Over => return TurnCompletion::Completed,
                Verdict::Working => None,
                Verdict::CheckIn(delay) => Some(main.sleep(delay)),
            };
            let next_check = async {
                match next_check {
                    Some(sleep) => sleep.await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                () = options.signal.cancelled() => return TurnCompletion::Aborted,
                Some(event) = events.recv() => match event {
                    Seen::Activity(state) => turn.activity = Some(state),
                    Seen::Output(at) => turn.last_output_at = at,
                    Seen::Exit => return TurnCompletion::Exited,
                },
                () = &mut ran_out => return TurnCompletion::Timeout,
                () = next_check => {}
            }
        }
    })
}

fn listen(
    main: &MainThread,
    sessions: &Rc<dyn TurnSessions>,
    session_id: &str,
    tell: &mpsc::UnboundedSender<Seen>,
) -> [Listening; 3] {
    let only_this = |event: Box<dyn Fn() -> Seen>| -> SessionListener {
        let (tell, session_id) = (tell.clone(), session_id.to_owned());
        Rc::new(move |of_session| {
            if of_session == session_id {
                // The wait is over when this fails.
                let _ = tell.send(event());
            }
        })
    };
    let on_activity: ActivityListener = {
        let (tell, session_id) = (tell.clone(), session_id.to_owned());
        Rc::new(move |of_session, state| {
            if of_session == session_id {
                let _ = tell.send(Seen::Activity(state));
            }
        })
    };
    let timers = Rc::clone(&main.timers);
    [
        sessions.on_activity(on_activity),
        sessions.on_output_seen(only_this(Box::new(move || Seen::Output(timers.now_ms())))),
        sessions.on_exit(only_this(Box::new(|| Seen::Exit))),
    ]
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

//! Holds the app's own keys while a session cannot take them. A permission prompt would take them as its
//! answer.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use kangentic_activity_tracking::TimerId;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_shared_domain::js;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::TypingSessions;
use crate::events::{EventKind, ManagerEvent};

/// A prompt that only the screen shows has no event for its end, so the screen is read again.
pub const SCREEN_RECHECK: Duration = Duration::from_secs(1);

/// How often a hold with no end is named in the log.
pub const AUTOMATED_KEYS_HOLD_LOG: Duration = Duration::from_mins(10);

/// The keys were typed, and a permission prompt had opened before them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The keys reached a permission prompt, so they may have answered it.")]
pub struct KeysReachedPermissionPromptError;

/// `AutomatedKeysWait`: how a wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clearance {
    Clear,
    /// Only for a wait with a limit.
    Timeout,
    Exited,
    Aborted,
}

/// `sessionId.slice(0, 8)`
fn short(session_id: &str) -> &str {
    js::first_units(session_id, 8)
}

/// Asks whether the app may type, waits until it may, and logs each reason once. The app has one, shared by
/// everything that types.
#[derive(Default)]
pub struct AutomatedKeys {
    /// The last reason logged for each session.
    logged: RefCell<HashMap<String, String>>,
}

impl AutomatedKeys {
    fn log_refusal(&self, session_id: &str, reason: &str, source: &str) {
        let mut logged = self.logged.borrow_mut();
        if logged.get(session_id).is_some_and(|last| last == reason) {
            return;
        }
        logged.insert(session_id.to_owned(), reason.to_owned());
        drop(logged);
        let id = short(session_id);
        tracing::info!("[automated-keys] {source}: holding keys for session {id}: {reason}");
    }

    /// Why the app may not type now.
    pub fn refusal(
        &self,
        sessions: &dyn TypingSessions,
        session_id: &str,
        source: &str,
    ) -> Option<String> {
        // An empty reason is none, as in JavaScript, but it is still the answer.
        let reason = sessions.automated_keys_blocker(session_id);
        match reason.as_deref().filter(|reason| !reason.is_empty()) {
            Some(reason) => self.log_refusal(session_id, reason, source),
            None => self.forget_session(session_id),
        }
        reason
    }

    /// The same without a log line, and with the last reason when only the screen shows one.
    pub fn hold_reason(&self, sessions: &dyn TypingSessions, session_id: &str) -> Option<String> {
        sessions
            .automated_keys_blocker(session_id)
            .or_else(|| self.logged.borrow().get(session_id).cloned())
    }

    /// The session is gone.
    pub fn forget_session(&self, session_id: &str) {
        self.logged.borrow_mut().remove(session_id);
    }

    /// `waitForAutomatedKeysClearance`. It listens from this call on. Dropping the answer gives the wait up,
    /// as `signal` does.
    pub fn wait_for_clearance(
        self: &Rc<Self>,
        main: &MainThread,
        sessions: &Rc<dyn TypingSessions>,
        session_id: &str,
        source: &str,
        signal: Option<CancellationToken>,
        timeout: Duration,
    ) -> impl Future<Output = Clearance> + 'static {
        let is_aborted = signal.as_ref().is_some_and(CancellationToken::is_cancelled);
        let signal = signal.unwrap_or_default();
        let (answer, answered) = oneshot::channel();
        let holding = Rc::new(Holding {
            keys: self.clone(),
            main: main.clone(),
            sessions: sessions.clone(),
            session_id: session_id.to_owned(),
            source: source.to_owned(),
            signal: signal.clone(),
            answer: Cell::new(Some(answer)),
            // One that never starts forgets nothing.
            is_settled: Cell::new(is_aborted),
            is_reading_screen: Cell::default(),
            timeout_timer: Cell::default(),
            screen_timer: Cell::default(),
            listening: RefCell::default(),
        });
        let ending = Ending(holding.clone());
        if !is_aborted {
            holding.start(timeout);
        }
        async move {
            let _ending = ending;
            tokio::select! {
                biased;
                Ok(cleared) = answered => cleared,
                () = signal.cancelled() => Clearance::Aborted,
            }
        }
    }

    /// `waitUntilAutomatedKeysClear`: with no limit, and a log line every so often.
    pub async fn wait_until_clear(
        self: Rc<Self>,
        main: MainThread,
        sessions: Rc<dyn TypingSessions>,
        session_id: String,
        source: String,
        signal: Option<CancellationToken>,
    ) -> Clearance {
        let started_at = main.timers.now_ms();
        loop {
            let (signal, limit) = (signal.clone(), AUTOMATED_KEYS_HOLD_LOG);
            let waited =
                self.wait_for_clearance(&main, &sessions, &session_id, &source, signal, limit);
            match waited.await {
                Clearance::Timeout => {}
                cleared => return cleared,
            }
            let minutes = js::round((main.timers.now_ms() - started_at) / 60_000.0);
            let reason = self.hold_reason(&*sessions, &session_id);
            let reason = reason.as_deref().unwrap_or("it cannot take keys");
            let id = short(&session_id);
            tracing::info!(
                "[automated-keys] {source}: still holding keys for session {id} after {minutes} min: {reason}"
            );
        }
    }
}

struct Holding {
    keys: Rc<AutomatedKeys>,
    main: MainThread,
    sessions: Rc<dyn TypingSessions>,
    session_id: String,
    source: String,
    signal: CancellationToken,
    answer: Cell<Option<oneshot::Sender<Clearance>>>,
    is_settled: Cell<bool>,
    is_reading_screen: Cell<bool>,
    timeout_timer: Cell<Option<TimerId>>,
    screen_timer: Cell<Option<TimerId>>,
    listening: RefCell<Vec<Box<dyn Any>>>,
}

/// Gives the wait up when nobody waits any more.
struct Ending(Rc<Holding>);

impl Drop for Ending {
    fn drop(&mut self) {
        if !self.0.is_settled.get() {
            // The next wait names its reason again.
            self.0.keys.forget_session(&self.0.session_id);
            self.0.end();
        }
    }
}

impl Holding {
    fn start(self: &Rc<Self>, timeout: Duration) {
        let this = Rc::downgrade(self);
        let timer = self.main.timers.after(timeout, move || {
            if let Some(this) = this.upgrade() {
                this.finish(Clearance::Timeout);
            }
        });
        self.timeout_timer.set(Some(timer));
        for kind in [
            EventKind::Event,
            EventKind::Activity,
            EventKind::AgentRan,
            EventKind::Exit,
        ] {
            let this = Rc::downgrade(self);
            let listening = self.sessions.events().on(kind, move |event| {
                if let Some(this) = this.upgrade() {
                    this.hear(event);
                }
            });
            self.listening.borrow_mut().push(Box::new(listening));
        }
        self.check();
    }

    fn hear(self: &Rc<Self>, event: &ManagerEvent) {
        match event {
            ManagerEvent::Exit { session_id, .. } if *session_id == self.session_id => {
                self.finish(Clearance::Exited);
            }
            ManagerEvent::Event { session_id, .. }
            | ManagerEvent::Activity { session_id, .. }
            | ManagerEvent::AgentRan { session_id }
                if *session_id == self.session_id =>
            {
                self.check();
            }
            _ => {}
        }
    }

    fn clear_timer(&self, timer: &Cell<Option<TimerId>>) {
        if let Some(timer) = timer.take() {
            self.main.timers.clear(timer);
        }
    }

    fn end(&self) {
        self.is_settled.set(true);
        self.clear_timer(&self.timeout_timer);
        self.clear_timer(&self.screen_timer);
        drop(self.listening.take());
    }

    /// It has its answer, or was given up and has only to be told.
    fn is_over(&self) -> bool {
        self.is_settled.get() || self.signal.is_cancelled()
    }

    fn finish(&self, cleared: Clearance) {
        if self.is_over() {
            return;
        }
        self.end();
        if let Some(answer) = self.answer.take() {
            // Nobody waits any more when this fails.
            let _ = answer.send(cleared);
        }
    }

    fn check(self: &Rc<Self>) {
        if self.is_over() || self.is_reading_screen.get() {
            return;
        }
        self.clear_timer(&self.screen_timer);
        let reason = self.sessions.automated_keys_blocker(&self.session_id);
        if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
            self.keys
                .log_refusal(&self.session_id, &reason, &self.source);
            return;
        }
        self.is_reading_screen.set(true);
        let read = self
            .sessions
            .automated_keys_screen_blocker(&self.session_id);
        let this = self.clone();
        self.main.spawn(async move {
            let reason = read.await;
            this.is_reading_screen.set(false);
            this.screen_was_read(reason);
        });
    }

    fn screen_was_read(self: &Rc<Self>, reason: Option<String>) {
        if self.is_over() {
            return;
        }
        if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
            self.keys
                .log_refusal(&self.session_id, &reason, &self.source);
            let this = Rc::downgrade(self);
            let timer = self.main.timers.after(SCREEN_RECHECK, move || {
                if let Some(this) = this.upgrade() {
                    this.check();
                }
            });
            self.screen_timer.set(Some(timer));
            return;
        }
        let refusal = self
            .keys
            .refusal(&*self.sessions, &self.session_id, &self.source);
        if refusal.is_none() {
            self.finish(Clearance::Clear);
        }
    }
}

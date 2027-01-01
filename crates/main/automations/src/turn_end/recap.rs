//! `turn-end/recap-turns.ts`: sessions whose first turn only answers a recap of the conversation before it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_shared_domain::js;
use tokio::sync::oneshot;

use crate::runner::started::timer_delay;

/// Why a session starts with a recap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecapKind {
    /// Its conversation had expired. The recap asks the agent to wait for the user.
    Expired,
    /// Its conversation comes back after a column had one of its own.
    Return,
}

struct Recap {
    kind: RecapKind,
    session_id: String,
    first_idle_at: Option<f64>,
    is_prompted_after_idle: bool,
    waiters: Vec<oneshot::Sender<bool>>,
    timeout_ms: Option<f64>,
    is_wait_paused: bool,
    timer: Option<TimerId>,
}

type SharedRecap = Rc<RefCell<Recap>>;

/// The sessions that have a recap to answer.
pub struct RecapTurns {
    timers: Rc<Timers>,
    sessions: RefCell<HashMap<String, SharedRecap>>,
}

impl RecapTurns {
    #[must_use]
    pub fn new(timers: Rc<Timers>) -> Rc<Self> {
        Rc::new(Self {
            timers,
            sessions: RefCell::default(),
        })
    }

    fn entry(&self, session_id: &str) -> Option<SharedRecap> {
        self.sessions.borrow().get(session_id).cloned()
    }

    fn stop_timer(&self, recap: &SharedRecap) {
        let timer = recap.borrow_mut().timer.take();
        if let Some(timer) = timer {
            self.timers.clear(timer);
        }
    }

    fn settle(&self, recap: &SharedRecap, proceed: bool) {
        self.stop_timer(recap);
        let waiters = std::mem::take(&mut recap.borrow_mut().waiters);
        for waiter in waiters {
            // Nobody has to wait any more.
            let _ = waiter.send(proceed);
        }
    }

    /// `markRecapSession`
    pub fn mark(&self, session_id: &str, kind: RecapKind) {
        if let Some(previous) = self.entry(session_id) {
            self.settle(&previous, true);
        }
        let recap = Recap {
            kind,
            session_id: session_id.to_owned(),
            first_idle_at: None,
            is_prompted_after_idle: false,
            waiters: Vec::new(),
            timeout_ms: None,
            is_wait_paused: false,
            timer: None,
        };
        let recap = Rc::new(RefCell::new(recap));
        self.sessions
            .borrow_mut()
            .insert(session_id.to_owned(), recap);
    }

    /// `noteRecapSessionIdle`, at a time in milliseconds since 1970.
    pub fn note_idle(&self, session_id: &str, at: f64) {
        if let Some(recap) = self.entry(session_id) {
            recap.borrow_mut().first_idle_at.get_or_insert(at);
        }
    }

    /// `noteRecapSessionPrompt`
    pub fn note_prompt(&self, session_id: &str) {
        if let Some(recap) = self.entry(session_id) {
            let mut recap = recap.borrow_mut();
            recap.is_prompted_after_idle |= recap.first_idle_at.is_some();
        }
    }

    /// `isRecapTurn`: whether the turn that began then only answered the recap.
    #[must_use]
    pub fn is_recap_turn(&self, session_id: &str, turn_started_at: Option<f64>) -> bool {
        let Some(recap) = self.entry(session_id) else {
            return false;
        };
        let recap = recap.borrow();
        if recap.kind == RecapKind::Return {
            return true;
        }
        turn_started_at.is_some_and(|started_at| {
            !recap.is_prompted_after_idle
                || recap
                    .first_idle_at
                    .is_some_and(|idle_at| started_at < idle_at)
        })
    }

    /// `recapKindOf`
    #[must_use]
    pub fn kind(&self, session_id: &str) -> Option<RecapKind> {
        self.entry(session_id).map(|recap| recap.borrow().kind)
    }

    /// `isExpiredRecapSession`
    #[must_use]
    pub fn is_expired(&self, session_id: &str) -> bool {
        self.kind(session_id) == Some(RecapKind::Expired)
    }

    /// `whenRecapTurnEnds`: whether what waited may go on. The wait counts from the call on.
    pub fn ended(
        self: &Rc<Self>,
        session_id: &str,
        timeout_ms: f64,
    ) -> LocalBoxFuture<'static, bool> {
        let Some(recap) = self.entry(session_id) else {
            return Box::pin(async { true });
        };
        let (sender, answer) = oneshot::channel();
        {
            let mut recap = recap.borrow_mut();
            recap.waiters.push(sender);
            recap.timeout_ms.get_or_insert(timeout_ms);
        }
        self.arm(&recap);
        // Its session went with the app, so nothing goes on.
        Box::pin(async move { answer.await.unwrap_or(false) })
    }

    fn arm(self: &Rc<Self>, recap: &SharedRecap) {
        let state = recap.borrow();
        let Some(timeout_ms) = state.timeout_ms else {
            return;
        };
        if state.timer.is_some() || state.is_wait_paused {
            return;
        }
        drop(state);
        let (recaps, entry) = (Rc::downgrade(self), Rc::downgrade(recap));
        let timer = self.timers.after(timer_delay(timeout_ms), move || {
            let (Some(recaps), Some(entry)) = (recaps.upgrade(), entry.upgrade()) else {
                return;
            };
            entry.borrow_mut().timer = None;
            let session_id = entry.borrow().session_id.clone();
            let current = recaps.entry(&session_id);
            if !current.is_some_and(|current| Rc::ptr_eq(&current, &entry)) {
                return;
            }
            tracing::info!(
                "[recap-turns] The recap turn of session {} did not end within {} minutes; what waited on it goes now.",
                js::first_units(&session_id, 8),
                js::round(timeout_ms / 60_000.0)
            );
            recaps.forget(&session_id, true);
        });
        recap.borrow_mut().timer = Some(timer);
    }

    /// `pauseRecapTurnWait`
    pub fn pause_wait(&self, session_id: &str) {
        if let Some(recap) = self.entry(session_id) {
            recap.borrow_mut().is_wait_paused = true;
            self.stop_timer(&recap);
        }
    }

    /// `carryRecapAcross`: replaces a session, and gives the new one what waits for the old one's recap. What
    /// waits is told to stop when there is no new session.
    ///
    /// # Errors
    /// When `replace` or `replacement_of` fails.
    pub async fn carry_across<T, E>(
        self: &Rc<Self>,
        from_session_id: &str,
        replace: impl AsyncFnOnce() -> Result<T, E>,
        replacement_of: impl FnOnce() -> Result<Option<String>, E>,
    ) -> Result<T, E> {
        let carried = self.sessions.borrow_mut().remove(from_session_id);
        let Some(recap) = carried else {
            return replace().await;
        };
        self.stop_timer(&recap);
        let replaced = async {
            let result = replace().await?;
            Ok((result, replacement_of()?))
        };
        let (result, replacement) = match replaced.await {
            Ok((result, Some(replacement))) => (result, replacement),
            Ok((result, None)) => {
                self.settle(&recap, false);
                return Ok(result);
            }
            Err(error) => {
                self.settle(&recap, false);
                return Err(error);
            }
        };
        if let Some(existing) = self.entry(&replacement) {
            let mut carried = recap.borrow_mut();
            let mut state = existing.borrow_mut();
            state.waiters.append(&mut carried.waiters);
            state.timeout_ms = state.timeout_ms.or(carried.timeout_ms);
            drop((carried, state));
            self.arm(&existing);
            return Ok(result);
        }
        {
            let mut state = recap.borrow_mut();
            if replacement != from_session_id {
                state.first_idle_at = None;
                state.is_prompted_after_idle = false;
            }
            state.session_id.clone_from(&replacement);
            state.is_wait_paused = false;
        }
        self.sessions
            .borrow_mut()
            .insert(replacement, recap.clone());
        self.arm(&recap);
        Ok(result)
    }

    /// `forgetRecapSession`. `proceed` is what those who wait are told.
    pub fn forget(&self, session_id: &str, proceed: bool) {
        let recap = self.sessions.borrow_mut().remove(session_id);
        if let Some(recap) = recap {
            self.settle(&recap, proceed);
        }
    }
}

impl fmt::Debug for RecapTurns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("RecapTurns").finish_non_exhaustive()
    }
}

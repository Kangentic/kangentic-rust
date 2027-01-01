//! `own-call-turn-wait.ts`: a session whose own tool call ends it gets to finish its turn first.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_domain::js;
use kangentic_shared_types::SessionStatus;
use kangentic_transition_engine::messages::turn_completion::{
    TurnCompletion, TurnCompletionOptions, TurnSessions, wait_for_turn_completion,
};
use tokio_util::sync::CancellationToken;

use crate::app::{MainThread, Sessions};

/// `OWN_CALL_TURN_WAIT_MS`
pub const OWN_CALL_TURN_WAIT: Duration = Duration::from_secs(30);

/// The sessions whose own call takes effect right now. A clone is the same one.
#[derive(Debug, Clone, Default)]
pub struct OwnCalls(Rc<RefCell<HashMap<String, usize>>>);

/// One such call, until this is dropped.
#[derive(Debug)]
#[must_use = "the call is over when this is dropped"]
pub struct OwnCall {
    calls: OwnCalls,
    session_id: String,
}

impl OwnCalls {
    /// `markOwnCallSession`
    pub fn mark(&self, session_id: &str) -> OwnCall {
        *self
            .0
            .borrow_mut()
            .entry(session_id.to_owned())
            .or_default() += 1;
        OwnCall {
            calls: self.clone(),
            session_id: session_id.to_owned(),
        }
    }

    /// `isSessionInOwnCall`
    #[must_use]
    pub fn is_in_own_call(&self, session_id: &str) -> bool {
        self.0.borrow().contains_key(session_id)
    }
}

impl Drop for OwnCall {
    fn drop(&mut self) {
        let mut calls = self.calls.0.borrow_mut();
        if let Some(count) = calls.get_mut(&self.session_id) {
            *count -= 1;
            if *count == 0 {
                calls.remove(&self.session_id);
            }
        }
    }
}

/// Waits for the turn in which a session made a call.
#[derive(Clone)]
pub struct OwnTurns {
    pub main: MainThread,
    pub sessions: Rc<dyn Sessions>,
    pub turns: Rc<dyn TurnSessions>,
}

impl OwnTurns {
    /// `waitForOwnAgentTurn`: until the turn is over, for half a minute at most. `call` says what the session did,
    /// for the log. It listens from this call on.
    #[must_use]
    pub fn wait(
        &self,
        session_id: &str,
        call: &str,
        signal: Option<CancellationToken>,
    ) -> LocalBoxFuture<'static, ()> {
        let status = self.sessions.get(session_id).map(|session| session.status);
        if status != Some(SessionStatus::Running) {
            return Box::pin(ready(()));
        }
        let timers = Rc::clone(&self.main.timers);
        let started_at = timers.now_ms();
        let options = TurnCompletionOptions {
            timeout: OWN_CALL_TURN_WAIT,
            signal: signal.unwrap_or_default(),
            ..TurnCompletionOptions::default()
        };
        let turn = wait_for_turn_completion(&self.main, &self.turns, session_id, options);
        let (session, call) = (js::first_units(session_id, 8).to_string(), call.to_owned());
        Box::pin(async move {
            let settled = turn.await;
            let waited = timers.now_ms() - started_at;
            if settled == TurnCompletion::Completed {
                tracing::info!(
                    "[OWN_CALL] Session {session} ended the turn in which it {call} ({waited} ms); ending the session now."
                );
            } else {
                tracing::warn!(
                    "[OWN_CALL] Session {session} {call}, and the wait for its turn ended {} after {waited} ms; ending the session now.",
                    settled.as_str()
                );
            }
        })
    }
}

impl fmt::Debug for OwnTurns {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("OwnTurns").finish_non_exhaustive()
    }
}

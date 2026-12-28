//! Ends a turn the agent's hooks never say has ended: after a Ctrl+C in the terminal, or when the agent
//! shows its idle prompt while its hooks still hold the turn open.
//!
//! Either opens a window, so the hooks can settle the turn by themselves. When the session still works at
//! its end, an `interrupted` event is made up.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use kangentic_shared_types::{ActivityState, EventType, SessionEvent};

use crate::engine::{EngineState, TurnEngine};
use crate::events::new_event;
use crate::timers::{TimerId, Timers};

/// How long the hooks get.
const SETTLE_WINDOW: Duration = Duration::from_secs(3);

/// Why a window was opened. It is the made-up event's `detail`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserInterruptReason {
    UserCtrlC,
    IdlePrompt,
}

impl UserInterruptReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserCtrlC => "user-ctrl-c",
            Self::IdlePrompt => "idle-prompt",
        }
    }
}

/// Takes the made-up event into the activity log. The engine gets it right after.
pub trait InterruptHost {
    fn push_event(&self, session_id: &str, event: &SessionEvent);
}

struct Window {
    timer: TimerId,
    reason: UserInterruptReason,
    /// The latest Ctrl+C.
    ctrl_c_at_ms: Option<f64>,
}

/// One coordinator for all sessions.
pub struct UserInterruptCoordinator {
    this: Weak<Self>,
    timers: Rc<Timers>,
    engine: Rc<dyn TurnEngine>,
    host: Rc<dyn InterruptHost>,
    windows: RefCell<HashMap<String, Window>>,
    disposed: Cell<bool>,
}

impl UserInterruptCoordinator {
    #[must_use]
    pub fn new(
        timers: Rc<Timers>,
        engine: Rc<dyn TurnEngine>,
        host: Rc<dyn InterruptHost>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            timers,
            engine,
            host,
            windows: RefCell::default(),
            disposed: Cell::new(false),
        })
    }

    /// Opens a window. A second Ctrl+C starts it again and a second idle prompt does not, because a screen
    /// that repaints would hold it off for ever. A Ctrl+C stays the reason.
    pub fn notify(&self, session_id: &str, reason: UserInterruptReason) {
        if self.disposed.get() {
            return;
        }
        if reason == UserInterruptReason::IdlePrompt && self.open_reason(session_id).is_some() {
            return;
        }
        self.close_window(session_id);
        let (this, id) = (self.this.clone(), session_id.to_owned());
        let timer = self.timers.after(SETTLE_WINDOW, move || {
            if let Some(coordinator) = this.upgrade() {
                coordinator.settle(&id);
            }
        });
        let ctrl_c_at_ms = (reason == UserInterruptReason::UserCtrlC).then(|| self.timers.now_ms());
        let window = Window {
            timer,
            reason,
            ctrl_c_at_ms,
        };
        self.windows
            .borrow_mut()
            .insert(session_id.to_owned(), window);
    }

    /// The agent showed that it still works, so the idle prompt was no end. A Ctrl+C's window stays.
    pub fn cancel_idle_prompt(&self, session_id: &str) {
        if self.open_reason(session_id) == Some(UserInterruptReason::IdlePrompt) {
            self.close_window(session_id);
        }
    }

    /// The agent's hook reported a prompt. One sent after the Ctrl+C proves the stopped turn is over, so the
    /// window closes, and what that turn left open is dropped now. Gives back whether something was.
    ///
    /// A prompt from before the Ctrl+C is the stopped turn's own, whose report came late.
    pub fn note_prompt_submitted(&self, session_id: &str, prompt_ts: f64) -> bool {
        let ctrl_c_at_ms = self
            .windows
            .borrow()
            .get(session_id)
            .and_then(|window| window.ctrl_c_at_ms);
        // A time that is no number closes the window too, as in the original.
        if ctrl_c_at_ms.is_none_or(|ctrl_c_at_ms| prompt_ts <= ctrl_c_at_ms) {
            return false;
        }
        self.close_window(session_id);
        let still_works = self
            .engine
            .state(session_id)
            .is_some_and(|state| would_end(&state, UserInterruptReason::UserCtrlC));
        if still_works {
            self.engine.discard_interrupted_turn_work(session_id);
        }
        still_works
    }

    /// Closes every window, and opens none again.
    pub fn dispose(&self) {
        self.disposed.set(true);
        for (_, window) in self.windows.take() {
            self.timers.clear(window.timer);
        }
    }

    fn open_reason(&self, session_id: &str) -> Option<UserInterruptReason> {
        self.windows
            .borrow()
            .get(session_id)
            .map(|window| window.reason)
    }

    fn close_window(&self, session_id: &str) {
        let window = self.windows.borrow_mut().remove(session_id);
        if let Some(window) = window {
            self.timers.clear(window.timer);
        }
    }

    fn settle(&self, session_id: &str) {
        let Some(reason) = self.open_reason(session_id) else {
            return;
        };
        self.close_window(session_id);
        if !self
            .engine
            .state(session_id)
            .is_some_and(|state| would_end(&state, reason))
        {
            return;
        }
        let mut event = new_event(self.timers.now_ms(), EventType::Interrupted);
        event.detail = Some(reason.as_str().to_owned());
        self.host.push_event(session_id, &event);
        self.engine.process_event(session_id, &event);
    }
}

/// Whether a window ends this turn. A subagent that runs settles its parent's turn by itself. A Ctrl+C still
/// ends its open tool calls, because the user asked, and an idle prompt never does.
fn would_end(state: &EngineState, reason: UserInterruptReason) -> bool {
    let subagent_runs = state.subagent_depth > 0;
    let open_work = state.pending_tool_count > 0 || (state.turn_active && !subagent_runs);
    state.activity == ActivityState::Thinking
        && open_work
        && !(reason == UserInterruptReason::IdlePrompt && subagent_runs)
}

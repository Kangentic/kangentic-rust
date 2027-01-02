//! What a pane does with the sizes its program takes. [`super::pty_echo`] decides.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_ui_stores_board::Subscription;
use kangentic_window_api::messages::sessions::OnPtyResized;
use serde_json::json;

use super::TerminalPane;
use super::held_grid::{fit, grid_of};
use super::pty_echo::{
    EchoFacts, EchoSkipReason, PtyEcho, ReassertAttempts, ReassertDecision, TerminalGrid,
    resolve_pty_echo_reassert,
};
use super::replay::ReloadOptions;

/// How long the sizes have to be still before the pane asks for its own.
const ECHO_REASSERT_DEBOUNCE_MS: f64 = 150.0;

#[derive(Default)]
pub(super) struct EchoState {
    timer: RefCell<Option<Subscription>>,
    attempts: RefCell<Option<ReassertAttempts>>,
    refused_at: Cell<Option<f64>>,
    last: Cell<Option<PtyEcho>>,
    /// Whether the last size has to be looked at again once the terminal shows its session.
    owes_recheck: Cell<bool>,
}

impl EchoState {
    fn forget(&self) {
        drop(self.timer.take());
        self.attempts.take();
        self.refused_at.set(None);
        self.last.set(None);
        self.owes_recheck.set(false);
    }

    fn defer(&self, reason: EchoSkipReason) {
        if reason.is_deferred_to_replay_settle() {
            self.owes_recheck.set(true);
        }
    }
}

impl TerminalPane {
    /// Follows the sizes of a session's program until what comes back is dropped.
    pub(super) fn follow_pty_size(self: &Rc<Self>, session_id: &str) -> Subscription {
        let (pane, session_id) = (Rc::downgrade(self), session_id.to_owned());
        let hears = self.frame.hear::<OnPtyResized>(move |resized| {
            let Some(pane) = pane.upgrade().filter(|_| resized.session_id == session_id) else {
                return;
            };
            let echo = PtyEcho {
                grid: grid_of(resized.cols, resized.rows),
                origin: resized.origin,
            };
            let own = pane.terminal().map(|terminal| terminal.grid());
            if own.is_some_and(|own| own != echo.grid) {
                pane.replay.size_changed();
            }
            pane.echo.last.set(Some(echo));
            pane.echo.owes_recheck.set(false);
            pane.judge_pty_echo(&session_id, echo, "echo");
        });
        let pane = Rc::downgrade(self);
        Subscription::new(move || {
            drop(hears);
            if let Some(pane) = pane.upgrade() {
                pane.echo.forget();
            }
        })
    }

    pub(super) fn recheck_pty_echo(self: &Rc<Self>) {
        if !self.echo.owes_recheck.replace(false) {
            return;
        }
        if let (Some(session_id), Some(echo)) = (self.session_id(), self.echo.last.get()) {
            self.judge_pty_echo(&session_id, echo, "replay-settle");
        }
    }

    fn judge_pty_echo(self: &Rc<Self>, session_id: &str, echo: PtyEcho, trigger: &str) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        let TerminalGrid { cols, rows } = echo.grid;
        if self.is_frame_held() {
            self.trace("pty-resize-echo", || {
                json!({
                    "cols": cols, "rows": rows, "trigger": trigger, "action": "skip", "reason": "frame-hold",
                })
            });
            return;
        }
        let own = terminal.grid();
        let decision = resolve_pty_echo_reassert(EchoFacts {
            echo,
            own,
            replay_pending: self.replay.is_pending.get(),
            parked: self.page.parked.is_parked(session_id),
            own_resize_pending: self.resize_timer.borrow().is_some(),
            previous_attempts: self.echo.attempts.borrow().as_ref(),
            last_refusal_at: self.echo.refused_at.get(),
            now: self.now(),
        });
        self.trace("pty-resize-echo", || {
            let mut line = json!({
                "cols": cols, "rows": rows, "origin": echo.origin, "ownCols": own.cols, "ownRows": own.rows,
                "trigger": trigger, "action": "reassert",
            });
            if let ReassertDecision::Skip { reason, .. } = &decision {
                line["action"] = "skip".into();
                line["reason"] = json!(reason);
            }
            line
        });
        match decision {
            ReassertDecision::Skip { reason, .. } => self.echo.defer(reason),
            ReassertDecision::Reassert { next_attempts, .. } => {
                self.echo.attempts.replace(Some(next_attempts));
                let session_id = session_id.to_owned();
                let timer = self.later(ECHO_REASSERT_DEBOUNCE_MS, move |pane| {
                    pane.echo.timer.take();
                    drop(pane.start(Rc::clone(pane).reassert_own_grid(session_id)));
                });
                self.echo.timer.replace(Some(timer));
            }
        }
    }

    /// Asks for the pane's own size again, and then for the screen the program has at it.
    async fn reassert_own_grid(self: Rc<Self>, session_id: String) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        let is_parked = || self.page.parked.is_parked(&session_id);
        if self.replay.is_pending.get() || is_parked() {
            let reason = if is_parked() {
                EchoSkipReason::Parked
            } else {
                EchoSkipReason::ReplayInFlight
            };
            self.echo.defer(reason);
            self.trace("echo-reassert-deferred", || json!({ "reason": reason }));
            return;
        }
        if self.is_frame_held() {
            self.trace(
                "echo-reassert-deferred",
                || json!({ "reason": "frame-hold" }),
            );
            return;
        }
        let was_at_bottom = self.is_at_bottom.get();
        self.release_held_grid("echo-reassert");
        // Its size goes out whether or not it fitted, as in the original.
        let _ = fit(&*terminal);
        if was_at_bottom {
            terminal.scroll_to_bottom();
        }
        let grid = terminal.grid();
        let TerminalGrid { cols, rows } = grid;
        drop(self.resize_timer.take());
        let Ok(answer) = self.request_grid(&session_id, grid, "echo-reassert").await else {
            return;
        };
        if answer.refused == Some(true) {
            self.echo.refused_at.set(Some(self.now()));
            self.trace(
                "echo-reassert-refused",
                || json!({ "cols": cols, "rows": rows }),
            );
            return;
        }
        let is_same = self
            .terminal()
            .is_some_and(|now| Rc::ptr_eq(&now, &terminal));
        if self.replay.is_pending.get() || is_parked() || !is_same {
            return;
        }
        self.trace("echo-reassert", || json!({ "cols": cols, "rows": rows }));
        self.reload_scrollback(ReloadOptions::QUIET);
    }
}
